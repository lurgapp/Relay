package dev.relay.mesh.transport

import android.annotation.SuppressLint
import android.bluetooth.BluetoothDevice
import android.bluetooth.BluetoothGatt
import android.bluetooth.BluetoothGattCallback
import android.bluetooth.BluetoothGattCharacteristic
import android.bluetooth.BluetoothGattDescriptor
import android.bluetooth.BluetoothProfile
import android.bluetooth.BluetoothStatusCodes
import android.content.Context
import android.os.Build
import android.util.Log
import dev.relay.mesh.data.RelayRepository
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import java.util.ArrayDeque
import java.util.concurrent.ConcurrentHashMap

/**
 * Manages outbound BLE GATT client sessions, serialized characteristic writes,
 * connection backoff cooldowns, and GATT client callbacks.
 */
internal class BleGattClientManager(
    private val context: Context,
    private val repository: RelayRepository,
    private val scope: CoroutineScope,
    private val onInbound: (address: String, bytes: ByteArray) -> Unit,
    private val onMetricsChanged: () -> Unit,
) {
    private val clients = ConcurrentHashMap<String, ClientSession>()
    private val clientWriteQueues = ConcurrentHashMap<String, ArrayDeque<ByteArray>>()
    private val connectLock = Any()
    private val connectCooldowns = ConcurrentHashMap<String, ConnectBackoff>()

    fun readyRouteHexes(): List<String> = clients.values
        .filter { it.state == ClientState.READY }
        .map { it.routeHex }

    fun readyClientMtus(): List<Int> = clients.values
        .filter { it.state == ClientState.READY }
        .map { it.mtu }

    fun enqueueFrame(bytes: ByteArray, targets: Set<String>) {
        for ((address, session) in clients) {
            if (session.state != ClientState.READY) continue
            val peerKey = "ble:${session.routeHex}"
            if (targets.isNotEmpty() && peerKey !in targets) continue
            val queue = clientWriteQueues.getOrPut(address) { ArrayDeque() }
            var startDrain = false
            synchronized(queue) {
                queue.addLast(bytes)
                if (!session.writing) startDrain = true
            }
            if (startDrain) {
                scope.launch { drainClientQueue(address) }
            }
        }
    }

    @SuppressLint("MissingPermission")
    fun connectIfAllowed(
        routeHex: String,
        device: BluetoothDevice,
        matchAddress: Boolean = false,
        logOnConnect: String? = null,
    ) {
        synchronized(connectLock) {
            val alreadyActive = clients.values.any {
                val peerMatches = if (matchAddress) {
                    it.device.address == device.address || it.routeHex == routeHex
                } else {
                    it.routeHex == routeHex
                }
                peerMatches && it.state != ClientState.CLOSED
            }
            if (alreadyActive) return
            val backoff = connectCooldowns[routeHex]
            if (backoff != null && System.currentTimeMillis() < backoff.nextAttemptAtMs) {
                return
            }
            if (logOnConnect != null) {
                Log.w(BleTransport.TAG, logOnConnect)
            }
            connect(routeHex, device)
        }
    }

    fun closeSessionsForPeer(routeHex: String, deviceAddress: String) {
        clients.values
            .filter { it.routeHex == routeHex || it.device.address == deviceAddress }
            .forEach { closeClientSession(it.device.address, recordFailure = false) }
    }

    @SuppressLint("MissingPermission")
    fun stopAll() {
        clients.values.forEach { session ->
            session.state = ClientState.CLOSED
            runCatching { session.gatt.disconnect() }
            runCatching { session.gatt.close() }
        }
        clients.clear()
        clientWriteQueues.clear()
        connectCooldowns.clear()
    }

    @SuppressLint("MissingPermission")
    fun connect(routeHex: String, device: BluetoothDevice) {
        val gatt = runCatching {
            device.connectGatt(context, false, clientCallback, BluetoothDevice.TRANSPORT_LE)
        }.getOrNull() ?: return
        val session = ClientSession(routeHex, device, gatt)
        clients[device.address] = session
        // Guard against hung connectGatt calls that never deliver a state change.
        scope.launch {
            delay(15_000)
            val current = clients[device.address]
            if (current === session &&
                session.state != ClientState.READY &&
                session.state != ClientState.CLOSED
            ) {
                Log.w(BleTransport.TAG, "GATT connect/setup timeout for $routeHex (${device.address})")
                closeClientSession(device.address, recordFailure = true)
            }
        }
    }

    @SuppressLint("MissingPermission")
    fun closeClientSession(address: String, recordFailure: Boolean) {
        val session = clients.remove(address) ?: return
        val wasReady = session.state == ClientState.READY
        session.state = ClientState.CLOSED
        runCatching { session.gatt.disconnect() }
        runCatching { session.gatt.close() }
        clientWriteQueues.remove(address)
        if (recordFailure && !wasReady) {
            val prev = connectCooldowns[session.routeHex]?.failures ?: 0
            val failures = prev + 1
            val waitMs = (1_500L shl (failures - 1).coerceAtMost(4)).coerceAtMost(20_000L)
            connectCooldowns[session.routeHex] = ConnectBackoff(
                failures = failures,
                nextAttemptAtMs = System.currentTimeMillis() + waitMs,
            )
        } else {
            connectCooldowns[session.routeHex] = ConnectBackoff(
                failures = 0,
                nextAttemptAtMs = System.currentTimeMillis() + 800L,
            )
        }
        onMetricsChanged()
    }

    private val clientCallback = object : BluetoothGattCallback() {
        @SuppressLint("MissingPermission")
        override fun onConnectionStateChange(gatt: BluetoothGatt, status: Int, newState: Int) {
            val address = gatt.device.address
            val session = clients[address] ?: return
            if (newState == BluetoothProfile.STATE_CONNECTED && status == BluetoothGatt.GATT_SUCCESS) {
                session.discoveryAttempts = 0
                runCatching { gatt.requestMtu(BleTransport.MAX_ATT_MTU) }
                // Some controllers never deliver an MTU callback; fall back to
                // service discovery only after giving requestMtu plenty of time
                // (2.5s+ on some links) so the two GATT operations do not collide.
                scope.launch {
                    delay(4_500)
                    if (clients[address] === session && session.state == ClientState.CONNECTING) {
                        session.state = ClientState.DISCOVERING
                        runCatching { gatt.discoverServices() }
                    }
                }
            } else if (newState == BluetoothProfile.STATE_DISCONNECTED || status != BluetoothGatt.GATT_SUCCESS) {
                closeClientSession(address, recordFailure = true)
            }
        }

        @SuppressLint("MissingPermission")
        override fun onMtuChanged(gatt: BluetoothGatt, mtu: Int, status: Int) {
            val address = gatt.device.address
            val session = clients[address] ?: return
            if (status == BluetoothGatt.GATT_SUCCESS) {
                session.mtu = mtu
                onMetricsChanged()
            }
            if (session.state == ClientState.CONNECTING) {
                session.state = ClientState.DISCOVERING
                runCatching { gatt.discoverServices() }
            }
        }

        @SuppressLint("MissingPermission")
        override fun onServicesDiscovered(gatt: BluetoothGatt, status: Int) {
            val address = gatt.device.address
            val session = clients[address] ?: return
            if (session.state == ClientState.READY || session.state == ClientState.CLOSED) return

            val service = gatt.getService(BleTransport.SERVICE_UUID)
            val characteristic = service?.getCharacteristic(BleTransport.FRAME_CHAR_UUID)
            if (status != BluetoothGatt.GATT_SUCCESS || service == null || characteristic == null) {
                if (session.discoveryAttempts < 5) {
                    session.discoveryAttempts += 1
                    val attempt = session.discoveryAttempts
                    scope.launch {
                        delay(500L * attempt)
                        if (clients[address] === session && session.state == ClientState.DISCOVERING) {
                            runCatching { gatt.discoverServices() }
                        }
                    }
                } else {
                    closeClientSession(address, recordFailure = true)
                }
                return
            }

            session.discoveryAttempts = 0
            session.characteristic = characteristic
            runCatching { gatt.setCharacteristicNotification(characteristic, true) }
            val descriptor = characteristic.getDescriptor(BleTransport.CCCD_UUID)
            if (descriptor != null) {
                session.state = ClientState.SUBSCRIBING
                if (!writeCccd(gatt, descriptor)) {
                    scope.launch {
                        var subscribed = false
                        for (attempt in 1..3) {
                            delay(250L * attempt)
                            if (clients[address] !== session || session.state != ClientState.SUBSCRIBING) return@launch
                            if (writeCccd(gatt, descriptor)) {
                                subscribed = true
                                break
                            }
                        }
                        if (!subscribed && clients[address] === session && session.state == ClientState.SUBSCRIBING) {
                            markClientReady(session)
                        }
                    }
                }
                scope.launch {
                    delay(2_500)
                    if (clients[address] === session && session.state == ClientState.SUBSCRIBING) {
                        markClientReady(session)
                    }
                }
            } else {
                markClientReady(session)
            }
        }

        override fun onDescriptorWrite(
            gatt: BluetoothGatt,
            descriptor: BluetoothGattDescriptor,
            status: Int,
        ) {
            if (descriptor.uuid != BleTransport.CCCD_UUID) return
            val session = clients[gatt.device.address] ?: return
            if (session.state != ClientState.SUBSCRIBING) return
            if (status == BluetoothGatt.GATT_SUCCESS) {
                markClientReady(session)
            } else {
                Log.w(BleTransport.TAG, "CCCD write failed ($status) for ${session.routeHex}")
                closeClientSession(gatt.device.address, recordFailure = true)
            }
        }

        override fun onCharacteristicChanged(
            gatt: BluetoothGatt,
            characteristic: BluetoothGattCharacteristic,
            value: ByteArray,
        ) {
            if (characteristic.uuid != BleTransport.FRAME_CHAR_UUID) return
            onInbound(gatt.device.address, value)
        }

        @Deprecated("Deprecated in Java")
        override fun onCharacteristicChanged(
            gatt: BluetoothGatt,
            characteristic: BluetoothGattCharacteristic,
        ) {
            if (characteristic.uuid != BleTransport.FRAME_CHAR_UUID) return
            @Suppress("DEPRECATION")
            val value = characteristic.value ?: return
            onInbound(gatt.device.address, value)
        }

        override fun onCharacteristicWrite(
            gatt: BluetoothGatt,
            characteristic: BluetoothGattCharacteristic,
            status: Int,
        ) {
            clients[gatt.device.address]?.writing = false
            scope.launch { drainClientQueue(gatt.device.address) }
        }
    }

    @SuppressLint("MissingPermission")
    private fun writeCccd(gatt: BluetoothGatt, descriptor: BluetoothGattDescriptor): Boolean {
        return if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            runCatching {
                gatt.writeDescriptor(descriptor, BluetoothGattDescriptor.ENABLE_NOTIFICATION_VALUE)
            }.getOrDefault(BluetoothStatusCodes.ERROR_UNKNOWN) == BluetoothStatusCodes.SUCCESS
        } else {
            @Suppress("DEPRECATION")
            run {
                descriptor.value = BluetoothGattDescriptor.ENABLE_NOTIFICATION_VALUE
                runCatching { gatt.writeDescriptor(descriptor) }.getOrDefault(false)
            }
        }
    }

    private fun markClientReady(session: ClientSession) {
        if (session.state == ClientState.READY || session.state == ClientState.CLOSED) return
        session.state = ClientState.READY
        connectCooldowns.remove(session.routeHex)
        Log.i(BleTransport.TAG, "Client ready: ${session.routeHex} (${session.device.address}, mtu=${session.mtu})")
        onMetricsChanged()
        scope.launch { repository.onLinkUp(session.routeHex) }
        if (clientWriteQueues[session.device.address]?.isNotEmpty() == true) {
            scope.launch { drainClientQueue(session.device.address) }
        }
    }

    @SuppressLint("MissingPermission")
    private suspend fun drainClientQueue(address: String) {
        val session = clients[address] ?: return
        if (session.state != ClientState.READY) return
        val queue = clientWriteQueues.getOrPut(address) { ArrayDeque() }
        while (true) {
            val value: ByteArray
            synchronized(queue) {
                if (session.writing) {
                    if (System.currentTimeMillis() - session.writeStartedAtMs < 2_000L) return
                    session.writing = false
                }
                value = queue.pollFirst() ?: run {
                    clientWriteQueues.remove(address)
                    return
                }
                session.writing = true
                session.writeStartedAtMs = System.currentTimeMillis()
            }
            val characteristic = session.characteristic
            if (characteristic == null) {
                session.writing = false
                return
            }
            var ok = writeClientCharacteristic(session.gatt, characteristic, value)
            if (!ok) {
                delay(30)
                if (clients[address] === session && session.state == ClientState.READY) {
                    ok = writeClientCharacteristic(session.gatt, characteristic, value)
                }
            }
            if (ok) {
                val startedAt = session.writeStartedAtMs
                scope.launch {
                    delay(2_000)
                    if (clients[address] === session && session.writing && session.writeStartedAtMs == startedAt) {
                        session.writing = false
                        drainClientQueue(address)
                    }
                }
                return
            }
            session.writing = false
        }
    }

    @SuppressLint("MissingPermission")
    private fun writeClientCharacteristic(
        gatt: BluetoothGatt,
        characteristic: BluetoothGattCharacteristic,
        value: ByteArray,
    ): Boolean {
        return if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            runCatching {
                gatt.writeCharacteristic(
                    characteristic,
                    value,
                    BluetoothGattCharacteristic.WRITE_TYPE_DEFAULT,
                )
            }.getOrDefault(BluetoothStatusCodes.ERROR_UNKNOWN) == BluetoothStatusCodes.SUCCESS
        } else {
            @Suppress("DEPRECATION")
            run {
                characteristic.writeType = BluetoothGattCharacteristic.WRITE_TYPE_DEFAULT
                characteristic.value = value
                runCatching { gatt.writeCharacteristic(characteristic) }.getOrDefault(false)
            }
        }
    }
}
