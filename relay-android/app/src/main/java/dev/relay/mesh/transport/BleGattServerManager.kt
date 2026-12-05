package dev.relay.mesh.transport

import android.annotation.SuppressLint
import android.bluetooth.BluetoothDevice
import android.bluetooth.BluetoothGatt
import android.bluetooth.BluetoothGattCharacteristic
import android.bluetooth.BluetoothGattDescriptor
import android.bluetooth.BluetoothGattServer
import android.bluetooth.BluetoothGattServerCallback
import android.bluetooth.BluetoothGattService
import android.bluetooth.BluetoothManager
import android.bluetooth.BluetoothProfile
import android.bluetooth.BluetoothStatusCodes
import android.content.Context
import android.os.Build
import android.util.Log
import dev.relay.mesh.data.RelayRepository
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import java.util.ArrayDeque
import java.util.concurrent.ConcurrentHashMap

/**
 * Hosts the local BLE GATT server, tracks CCCD-confirmed subscribers, handles
 * reverse client fallback when a peer writes without CCCD, and serializes
 * server notifications against `onNotificationSent`.
 */
internal class BleGattServerManager(
    private val context: Context,
    private val manager: BluetoothManager?,
    private val repository: RelayRepository,
    private val scope: CoroutineScope,
    private val peerRegistry: BlePeerRegistry,
    private val clientManager: BleGattClientManager,
    private val isRunning: () -> Boolean,
    private val onMetricsChanged: () -> Unit,
) {
    private var server: BluetoothGattServer? = null
    private val subscribers = ConcurrentHashMap<String, BluetoothDevice>()
    private val cccdSubscribed = ConcurrentHashMap.newKeySet<String>()
    private val pendingCccdJobs = ConcurrentHashMap<String, Job>()
    private val serverMtus = ConcurrentHashMap<String, Int>()
    private val serverNotifyFailures = ConcurrentHashMap<String, Int>()
    private val serverNotifyQueue = ArrayDeque<PendingNotification>()
    @Volatile private var serverNotifying = false
    @Volatile private var serverNotifyAddress: String? = null
    @Volatile private var serverNotifyStartedAtMs = 0L

    fun subscriberAddresses(): Set<String> = subscribers.keys

    fun subscriberCount(): Int = subscribers.size

    fun mtuValues(): Collection<Int> = serverMtus.values

    fun hasConfirmedSubscriberForRoute(routeHex: String): Boolean =
        cccdSubscribed.any { peerRegistry.routeFor(it) == routeHex }

    fun enqueueFrame(bytes: ByteArray, targets: Set<String>) {
        if (subscribers.isEmpty()) return
        var startServerDrain = false
        synchronized(serverNotifyQueue) {
            for ((address, device) in subscribers) {
                val peerKey = "ble:${peerRegistry.routeFor(address) ?: address}"
                if (targets.isNotEmpty() && peerKey !in targets) continue
                serverNotifyQueue.addLast(PendingNotification(address, device, bytes))
            }
            if (!serverNotifying && serverNotifyQueue.isNotEmpty()) startServerDrain = true
        }
        if (startServerDrain) {
            scope.launch { drainServerQueue() }
        }
    }

    @SuppressLint("MissingPermission")
    fun startServer() {
        val gattServer = manager?.openGattServer(context, serverCallback) ?: return
        val service = BluetoothGattService(BleTransport.SERVICE_UUID, BluetoothGattService.SERVICE_TYPE_PRIMARY)
        val characteristic = BluetoothGattCharacteristic(
            BleTransport.FRAME_CHAR_UUID,
            BluetoothGattCharacteristic.PROPERTY_WRITE or BluetoothGattCharacteristic.PROPERTY_NOTIFY,
            BluetoothGattCharacteristic.PERMISSION_WRITE,
        )
        characteristic.addDescriptor(
            BluetoothGattDescriptor(
                BleTransport.CCCD_UUID,
                BluetoothGattDescriptor.PERMISSION_READ or BluetoothGattDescriptor.PERMISSION_WRITE,
            ),
        )
        service.addCharacteristic(characteristic)
        gattServer.addService(service)
        server = gattServer
    }

    @SuppressLint("MissingPermission")
    fun stopServer() {
        synchronized(serverNotifyQueue) {
            serverNotifyQueue.clear()
            serverNotifying = false
            serverNotifyAddress = null
        }
        runCatching { server?.clearServices() }
        runCatching { server?.close() }
        server = null
        pendingCccdJobs.values.forEach { it.cancel() }
        pendingCccdJobs.clear()
        cccdSubscribed.clear()
        subscribers.clear()
        serverMtus.clear()
        serverNotifyFailures.clear()
    }

    @SuppressLint("MissingPermission")
    private fun scheduleReverseClientFallback(device: BluetoothDevice) {
        val address = device.address
        if (cccdSubscribed.contains(address)) return
        if (pendingCccdJobs.containsKey(address)) return
        pendingCccdJobs[address] = scope.launch {
            delay(2_500)
            pendingCccdJobs.remove(address)
            if (!isRunning() || cccdSubscribed.contains(address)) return@launch
            val routeHex = peerRegistry.routeFor(address) ?: address
            clientManager.connectIfAllowed(
                routeHex = routeHex,
                device = device,
                matchAddress = true,
                logOnConnect = "Peer $address ($routeHex) wrote without CCCD; opening reverse GATT client",
            )
        }
    }

    private fun activateServerSubscriber(device: BluetoothDevice) {
        pendingCccdJobs.remove(device.address)?.cancel()
        cccdSubscribed.add(device.address)
        val routeHex = peerRegistry.routeFor(device.address)
        if (routeHex != null) {
            clientManager.closeSessionsForPeer(routeHex, device.address)
        }
        val added = subscribers.putIfAbsent(device.address, device) == null
        if (added) {
            serverNotifyFailures.remove(device.address)
            Log.i(BleTransport.TAG, "Server subscriber (CCCD) added: ${device.address} (total=${subscribers.size})")
            onMetricsChanged()
            scope.launch { repository.onLinkUp(routeHex ?: device.address) }
            if (!peerRegistry.hasBlePeers()) {
                val id = routeHex ?: device.address
                peerRegistry.upsertPeer(
                    MeshPeer(
                        id = id,
                        label = "BLE ${id.take(6)}",
                        kind = TransportKind.BLE,
                    ),
                )
            }
        }
    }

    private fun removeServerSubscriber(address: String) {
        pendingCccdJobs.remove(address)?.cancel()
        cccdSubscribed.remove(address)
        subscribers.remove(address)
        serverMtus.remove(address)
        serverNotifyFailures.remove(address)
        var kickDrain = false
        synchronized(serverNotifyQueue) {
            val iter = serverNotifyQueue.iterator()
            while (iter.hasNext()) {
                if (iter.next().address == address) iter.remove()
            }
            if (serverNotifying && serverNotifyAddress == address) {
                serverNotifying = false
                serverNotifyAddress = null
                kickDrain = serverNotifyQueue.isNotEmpty()
            }
        }
        onMetricsChanged()
        if (kickDrain) scope.launch { drainServerQueue() }
    }

    private val serverCallback = object : BluetoothGattServerCallback() {
        override fun onConnectionStateChange(device: BluetoothDevice, status: Int, newState: Int) {
            if (newState == BluetoothProfile.STATE_CONNECTED && status == BluetoothGatt.GATT_SUCCESS) {
                Log.i(BleTransport.TAG, "Server client connected: ${device.address}")
            } else if (newState == BluetoothProfile.STATE_DISCONNECTED) {
                Log.i(BleTransport.TAG, "Server client disconnected: ${device.address}")
                removeServerSubscriber(device.address)
            }
        }

        override fun onMtuChanged(device: BluetoothDevice, mtu: Int) {
            serverMtus[device.address] = mtu
            onMetricsChanged()
        }

        override fun onDescriptorWriteRequest(
            device: BluetoothDevice,
            requestId: Int,
            descriptor: BluetoothGattDescriptor,
            preparedWrite: Boolean,
            responseNeeded: Boolean,
            offset: Int,
            value: ByteArray,
        ) {
            if (descriptor.uuid == BleTransport.CCCD_UUID) {
                if (value.contentEquals(BluetoothGattDescriptor.ENABLE_NOTIFICATION_VALUE)) {
                    activateServerSubscriber(device)
                } else if (value.contentEquals(BluetoothGattDescriptor.DISABLE_NOTIFICATION_VALUE)) {
                    removeServerSubscriber(device.address)
                }
            }
            if (responseNeeded) {
                server?.sendResponse(device, requestId, BluetoothGatt.GATT_SUCCESS, offset, null)
            }
        }

        override fun onCharacteristicWriteRequest(
            device: BluetoothDevice,
            requestId: Int,
            characteristic: BluetoothGattCharacteristic,
            preparedWrite: Boolean,
            responseNeeded: Boolean,
            offset: Int,
            value: ByteArray,
        ) {
            if (characteristic.uuid == BleTransport.FRAME_CHAR_UUID) {
                if (!cccdSubscribed.contains(device.address)) {
                    if (value.size > 20) {
                        val inferred = (value.size + 3).coerceAtMost(BleTransport.MAX_ATT_MTU)
                        if (inferred > (serverMtus[device.address] ?: 0)) {
                            serverMtus[device.address] = inferred
                        }
                    }
                    scheduleReverseClientFallback(device)
                }
                peerRegistry.deliver(device.address, value)
            }
            if (responseNeeded) {
                server?.sendResponse(device, requestId, BluetoothGatt.GATT_SUCCESS, offset, null)
            }
        }

        override fun onNotificationSent(device: BluetoothDevice, status: Int) {
            Log.i(BleTransport.TAG, "onNotificationSent: ${device.address} status=$status")
            synchronized(serverNotifyQueue) {
                serverNotifying = false
                serverNotifyAddress = null
            }
            if (status == BluetoothGatt.GATT_SUCCESS) {
                serverNotifyFailures.remove(device.address)
            } else {
                val fails = (serverNotifyFailures[device.address] ?: 0) + 1
                serverNotifyFailures[device.address] = fails
                if (fails >= 3) {
                    Log.w(BleTransport.TAG, "Resetting subscriber ${device.address} after $fails notify failures")
                    removeServerSubscriber(device.address)
                    runCatching { server?.cancelConnection(device) }
                    return
                }
            }
            scope.launch {
                delay(18)
                drainServerQueue()
            }
        }
    }

    @SuppressLint("MissingPermission")
    private suspend fun drainServerQueue() {
        while (isRunning()) {
            val next: PendingNotification
            synchronized(serverNotifyQueue) {
                if (serverNotifying) {
                    if (System.currentTimeMillis() - serverNotifyStartedAtMs < 2_000L) return
                    serverNotifying = false
                }
                next = serverNotifyQueue.pollFirst() ?: return
                if (!subscribers.containsKey(next.address)) return@synchronized
                serverNotifying = true
                serverNotifyAddress = next.address
                serverNotifyStartedAtMs = System.currentTimeMillis()
            }
            if (!subscribers.containsKey(next.address)) {
                synchronized(serverNotifyQueue) {
                    if (serverNotifyAddress == next.address) {
                        serverNotifying = false
                        serverNotifyAddress = null
                    }
                }
                continue
            }
            var ok = notifyDevice(next.device, next.bytes)
            if (!ok) {
                delay(30)
                if (subscribers.containsKey(next.address)) {
                    ok = notifyDevice(next.device, next.bytes)
                }
            }
            if (ok) {
                serverNotifyFailures.remove(next.address)
                val startedAt = serverNotifyStartedAtMs
                scope.launch {
                    delay(2_000)
                    val shouldRetry = synchronized(serverNotifyQueue) {
                        if (serverNotifying && serverNotifyStartedAtMs == startedAt) {
                            serverNotifying = false
                            serverNotifyAddress = null
                            true
                        } else {
                            false
                        }
                    }
                    if (shouldRetry) drainServerQueue()
                }
                return
            }
            synchronized(serverNotifyQueue) {
                serverNotifying = false
                serverNotifyAddress = null
            }
            val fails = (serverNotifyFailures[next.address] ?: 0) + 1
            serverNotifyFailures[next.address] = fails
            if (fails >= 3) {
                Log.w(BleTransport.TAG, "Dropping unresponsive subscriber ${next.address} after $fails immediate notify errors")
                removeServerSubscriber(next.address)
                runCatching { server?.cancelConnection(next.device) }
            }
        }
    }

    @SuppressLint("MissingPermission")
    private fun notifyDevice(device: BluetoothDevice, value: ByteArray): Boolean {
        val gattServer = server ?: return false
        val characteristic = gattServer
            .getService(BleTransport.SERVICE_UUID)
            ?.getCharacteristic(BleTransport.FRAME_CHAR_UUID) ?: return false
        val ok = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            val rc = runCatching {
                gattServer.notifyCharacteristicChanged(device, characteristic, false, value)
            }.getOrDefault(BluetoothStatusCodes.ERROR_UNKNOWN)
            if (rc != BluetoothStatusCodes.SUCCESS) {
                Log.w(BleTransport.TAG, "notifyCharacteristicChanged(${device.address}, ${value.size}B) rc=$rc")
            } else {
                Log.i(BleTransport.TAG, "notifyCharacteristicChanged(${device.address}, ${value.size}B) queued")
            }
            rc == BluetoothStatusCodes.SUCCESS
        } else {
            @Suppress("DEPRECATION")
            run {
                characteristic.value = value
                runCatching {
                    gattServer.notifyCharacteristicChanged(device, characteristic, false)
                }.getOrDefault(false)
            }
        }
        return ok
    }
}
