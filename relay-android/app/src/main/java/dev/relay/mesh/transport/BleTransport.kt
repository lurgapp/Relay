package dev.relay.mesh.transport

import android.Manifest
import android.annotation.SuppressLint
import android.bluetooth.BluetoothAdapter
import android.bluetooth.BluetoothDevice
import android.bluetooth.BluetoothGatt
import android.bluetooth.BluetoothGattCallback
import android.bluetooth.BluetoothGattCharacteristic
import android.bluetooth.BluetoothGattDescriptor
import android.bluetooth.BluetoothGattServer
import android.bluetooth.BluetoothGattServerCallback
import android.bluetooth.BluetoothGattService
import android.bluetooth.BluetoothManager
import android.bluetooth.BluetoothProfile
import android.bluetooth.BluetoothStatusCodes
import android.bluetooth.le.AdvertiseCallback
import android.bluetooth.le.AdvertiseData
import android.bluetooth.le.AdvertiseSettings
import android.bluetooth.le.ScanCallback
import android.bluetooth.le.ScanResult
import android.bluetooth.le.ScanSettings
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.content.pm.PackageManager
import android.os.Build
import android.os.ParcelUuid
import android.os.PowerManager
import android.util.Log
import androidx.core.content.ContextCompat
import dev.relay.mesh.core.OutboundPacket
import dev.relay.mesh.data.RelayRepository
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import java.security.MessageDigest
import java.util.ArrayDeque
import java.util.UUID
import java.util.concurrent.ConcurrentHashMap

/**
 * GATT-based mesh link.
 *
 * Every node advertises a compact 8-byte route id in manufacturer data and runs
 * a GATT server. The node with the lexicographically smaller route id opens the
 * GATT client connection; the other side accepts it. This avoids double links.
 * Both client writes and server notifications are serialized against their
 * completion callbacks so multi-frame packets and batches are never dropped.
 */
class BleTransport(
    private val context: Context,
    private val repository: RelayRepository,
) : MeshTransport {
    companion object {
        private const val TAG = "RelayBle"
        val SERVICE_UUID: UUID = UUID.fromString("8c6d2f10-3f7d-4f4b-9e3a-6a1f0d9b2c71")
        val FRAME_CHAR_UUID: UUID = UUID.fromString("8c6d2f10-3f7d-4f4b-9e3a-6a1f0d9b2c72")
        val CCCD_UUID: UUID = UUID.fromString("00002902-0000-1000-8000-00805f9b34fb")
        const val COMPANY_ID = 0xFFFF
        const val PROTOCOL_FLAG = 1
        const val MAX_ATT_MTU = 517
    }

    private enum class ClientState {
        CONNECTING,
        DISCOVERING,
        SUBSCRIBING,
        READY,
        CLOSED,
    }

    private data class ConnectBackoff(
        val failures: Int,
        val nextAttemptAtMs: Long,
    )

    private data class PendingNotification(
        val address: String,
        val device: BluetoothDevice,
        val bytes: ByteArray,
    )

    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
    private val manager = context.getSystemService(BluetoothManager::class.java)
    private val adapter: BluetoothAdapter? = manager?.adapter

    private val _peers = MutableStateFlow<Set<MeshPeer>>(emptySet())
    override val peers: StateFlow<Set<MeshPeer>> = _peers.asStateFlow()

    private val _running = MutableStateFlow(false)
    override val running: StateFlow<Boolean> = _running.asStateFlow()

    private val _frameMtu = MutableStateFlow(480)
    val frameMtu: StateFlow<Int> = _frameMtu.asStateFlow()
    private val _activeLinks = MutableStateFlow(0)
    val activeLinks: StateFlow<Int> = _activeLinks.asStateFlow()

    private val clients = ConcurrentHashMap<String, ClientSession>()
    private val clientWriteQueues = ConcurrentHashMap<String, ArrayDeque<ByteArray>>()
    private val connectLock = Any()
    private val connectCooldowns = ConcurrentHashMap<String, ConnectBackoff>()
    private val addressToRoute = ConcurrentHashMap<String, String>()
    private val peerFirstSeen = ConcurrentHashMap<String, Long>()
    private val peerLastSeen = ConcurrentHashMap<String, Long>()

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

    private var localRouteId: ByteArray = ByteArray(8)
    private var scanning = false
    private var advertising = false
    @Volatile private var interactive = true
    private var advertiseRetry: Job? = null
    private var pruneJob: Job? = null
    private var identityJob: Job? = null
    private var scanDutyJob: Job? = null

    private val screenReceiver = object : BroadcastReceiver() {
        override fun onReceive(context: Context, intent: Intent) {
            when (intent.action) {
                Intent.ACTION_SCREEN_ON -> applyPowerProfile(true)
                Intent.ACTION_SCREEN_OFF -> applyPowerProfile(false)
            }
        }
    }

    private val scanCallback = object : ScanCallback() {
        @SuppressLint("MissingPermission")
        override fun onScanResult(callbackType: Int, result: ScanResult) {
            val data = result.scanRecord?.getManufacturerSpecificData(COMPANY_ID) ?: return
            if (data.size < 10 || data[0].toInt() != PROTOCOL_FLAG) return
            val remoteId = data.copyOfRange(1, 9)
            if (remoteId.contentEquals(localRouteId)) return

            val routeHex = remoteId.joinToString("") { "%02x".format(it) }
            val address = result.device.address
            val now = System.currentTimeMillis()
            addressToRoute[address] = routeHex
            peerFirstSeen.putIfAbsent(routeHex, now)
            peerLastSeen[routeHex] = now
            upsertPeer(
                MeshPeer(
                    id = routeHex,
                    label = "BLE ${routeHex.take(6)}",
                    kind = TransportKind.BLE,
                    rssi = result.rssi,
                ),
                replaceAddress = address,
            )

            // Prefer single-link deterministic central (smaller route id dials),
            // but fall back to dialing after 6 s if no confirmed CCCD subscriber
            // exists for this peer (covers zombie GATT handles / broken CCCD).
            val isInitiator = lexicographicallySmaller(localRouteId, remoteId)
            val hasConfirmedServer = cccdSubscribed.any { addressToRoute[it] == routeHex }
            val fallbackAllowed = !hasConfirmedServer &&
                now - (peerFirstSeen[routeHex] ?: now) >= 6_000L
            if (!isInitiator && !fallbackAllowed) return
            synchronized(connectLock) {
                if (clients.values.any { it.routeHex == routeHex && it.state != ClientState.CLOSED }) {
                    return
                }
                val backoff = connectCooldowns[routeHex]
                if (backoff != null && System.currentTimeMillis() < backoff.nextAttemptAtMs) {
                    return
                }
                connect(routeHex, result.device)
            }
        }

        override fun onScanFailed(errorCode: Int) {
            Log.w(TAG, "BLE scan failed: $errorCode")
            scanning = false
        }
    }

    @SuppressLint("MissingPermission")
    override suspend fun start() {
        if (adapter == null || !adapter.isEnabled) return
        if (!hasPermissions()) return
        if (_running.value) return
        localRouteId = routeId()
        interactive = (context.getSystemService(Context.POWER_SERVICE) as? PowerManager)?.isInteractive ?: true
        val screenFilter = IntentFilter().apply {
            addAction(Intent.ACTION_SCREEN_ON)
            addAction(Intent.ACTION_SCREEN_OFF)
        }
        ContextCompat.registerReceiver(context, screenReceiver, screenFilter, ContextCompat.RECEIVER_NOT_EXPORTED)
        startServer()
        _running.value = true
        applyPowerProfile(interactive)
        identityJob = scope.launch {
            repository.identity.collect {
                if (!_running.value) return@collect
                val updated = routeId()
                if (!updated.contentEquals(localRouteId)) {
                    localRouteId = updated
                    restartAdvertising()
                }
            }
        }
        pruneJob = scope.launch {
            while (isActive && _running.value) {
                delay(30_000)
                if (_peers.value.isNotEmpty()) pruneStalePeers()
            }
        }
    }

    @SuppressLint("MissingPermission")
    override suspend fun stop() {
        _running.value = false
        runCatching { context.unregisterReceiver(screenReceiver) }
        scanDutyJob?.cancel()
        scanDutyJob = null
        identityJob?.cancel()
        identityJob = null
        pruneJob?.cancel()
        pruneJob = null
        advertiseRetry?.cancel()
        advertiseRetry = null
        advertising = false
        stopScanning()
        runCatching { adapter?.bluetoothLeAdvertiser?.stopAdvertising(advertiseCallback) }
        clients.values.forEach { session ->
            session.state = ClientState.CLOSED
            runCatching { session.gatt.disconnect() }
            runCatching { session.gatt.close() }
        }
        clients.clear()
        clientWriteQueues.clear()
        connectCooldowns.clear()
        addressToRoute.clear()
        peerFirstSeen.clear()
        peerLastSeen.clear()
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
        _activeLinks.value = 0
        _peers.value = emptySet()
    }

    fun connectedPeerIds(): List<String> = buildList {
        clients.values
            .filter { it.state == ClientState.READY }
            .forEach { add("ble:${it.routeHex}") }
        subscribers.keys.forEach { address ->
            val route = addressToRoute[address] ?: address
            add("ble:$route")
        }
    }.distinct()

    override suspend fun send(frames: List<OutboundPacket>) {
        if (!_running.value || frames.isEmpty()) return
        for (frame in frames) {
            val targets = frame.targetPeers.toSet()
            for ((address, session) in clients) {
                if (session.state != ClientState.READY) continue
                val peerKey = "ble:${session.routeHex}"
                if (targets.isNotEmpty() && peerKey !in targets) continue
                val queue = clientWriteQueues.getOrPut(address) { ArrayDeque() }
                var startDrain = false
                synchronized(queue) {
                    queue.addLast(frame.bytes)
                    if (!session.writing) startDrain = true
                }
                if (startDrain) {
                    scope.launch { drainClientQueue(address) }
                }
            }
            if (subscribers.isNotEmpty()) {
                var startServerDrain = false
                synchronized(serverNotifyQueue) {
                    for ((address, device) in subscribers) {
                        val peerKey = "ble:${addressToRoute[address] ?: address}"
                        if (targets.isNotEmpty() && peerKey !in targets) continue
                        serverNotifyQueue.addLast(PendingNotification(address, device, frame.bytes))
                    }
                    if (!serverNotifying && serverNotifyQueue.isNotEmpty()) startServerDrain = true
                }
                if (startServerDrain) {
                    scope.launch { drainServerQueue() }
                }
            }
        }
    }

    @SuppressLint("MissingPermission")
    private fun restartAdvertising() {
        advertising = false
        runCatching { adapter?.bluetoothLeAdvertiser?.stopAdvertising(advertiseCallback) }
        startAdvertising()
    }

    @SuppressLint("MissingPermission")
    private fun startAdvertising() {
        if (!_running.value || advertising) return
        val advertiser = adapter?.bluetoothLeAdvertiser ?: return
        val payload = ByteArray(10)
        payload[0] = PROTOCOL_FLAG.toByte()
        localRouteId.copyInto(payload, 1, 0, 8)
        val hasBacklog = (repository.stats.value?.outboxPackets ?: 0uL) > 0uL
        payload[9] = ((if (repository.identity.value != null) 1 else 0) or
            (if (hasBacklog) 2 else 0)).toByte()
        val data = AdvertiseData.Builder()
            .setIncludeDeviceName(false)
            .addManufacturerData(COMPANY_ID, payload)
            .build()
        val response = AdvertiseData.Builder()
            .addServiceUuid(ParcelUuid(SERVICE_UUID))
            .build()
        val settings = AdvertiseSettings.Builder()
            .setAdvertiseMode(
                if (interactive) AdvertiseSettings.ADVERTISE_MODE_BALANCED
                else AdvertiseSettings.ADVERTISE_MODE_LOW_POWER,
            )
            .setTxPowerLevel(
                if (interactive) AdvertiseSettings.ADVERTISE_TX_POWER_MEDIUM
                else AdvertiseSettings.ADVERTISE_TX_POWER_LOW,
            )
            .setConnectable(true)
            .setTimeout(0)
            .build()
        runCatching { advertiser.startAdvertising(settings, data, response, advertiseCallback) }
    }

    private val advertiseCallback = object : AdvertiseCallback() {
        override fun onStartSuccess(settingsInEffect: AdvertiseSettings) {
            advertising = true
        }

        override fun onStartFailure(errorCode: Int) {
            if (errorCode == ADVERTISE_FAILED_ALREADY_STARTED) {
                advertising = true
                advertiseRetry?.cancel()
                advertiseRetry = null
                return
            }
            Log.w(TAG, "BLE advertise failed: errorCode=$errorCode")
            advertising = false
            advertiseRetry?.cancel()
            advertiseRetry = scope.launch {
                delay(20_000)
                startAdvertising()
            }
        }
    }

    @SuppressLint("MissingPermission")
    private fun startScanning() {
        if (scanning) return
        val scanner = adapter?.bluetoothLeScanner ?: return
        val settings = ScanSettings.Builder()
            .setScanMode(ScanSettings.SCAN_MODE_LOW_POWER)
            .setCallbackType(ScanSettings.CALLBACK_TYPE_ALL_MATCHES)
            .build()
        runCatching {
            scanner.startScan(null, settings, scanCallback)
            scanning = true
            Log.i(TAG, "BLE scan started")
        }.onFailure {
            Log.w(TAG, "BLE scan start failed", it)
        }
    }

    @SuppressLint("MissingPermission")
    private fun applyPowerProfile(isInteractive: Boolean) {
        interactive = isInteractive
        if (!_running.value) return
        restartAdvertising()
        scanDutyJob?.cancel()
        scanDutyJob = null
        if (isInteractive) {
            startScanning()
        } else {
            // While screen is off, duty-cycle scanning to protect battery unless
            // a peer disconnects or we periodically probe for new neighbours.
            scanDutyJob = scope.launch {
                while (isActive && _running.value && !interactive) {
                    if (_activeLinks.value == 0) {
                        startScanning()
                        delay(5_000)
                        if (!interactive) stopScanning()
                    } else {
                        stopScanning()
                    }
                    delay(35_000)
                }
            }
        }
    }

    @SuppressLint("MissingPermission")
    private fun stopScanning() {
        if (!scanning) return
        runCatching { adapter?.bluetoothLeScanner?.stopScan(scanCallback) }
        scanning = false
    }

    @SuppressLint("MissingPermission")
    private fun connect(routeHex: String, device: BluetoothDevice) {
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
                Log.w(TAG, "GATT connect/setup timeout for $routeHex (${device.address})")
                closeClientSession(device.address, recordFailure = true)
            }
        }
    }

    @SuppressLint("MissingPermission")
    private fun closeClientSession(address: String, recordFailure: Boolean) {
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
        publishMtu()
    }

    private val clientCallback = object : BluetoothGattCallback() {
        @SuppressLint("MissingPermission")
        override fun onConnectionStateChange(gatt: BluetoothGatt, status: Int, newState: Int) {
            val address = gatt.device.address
            val session = clients[address] ?: return
            if (newState == BluetoothProfile.STATE_CONNECTED && status == BluetoothGatt.GATT_SUCCESS) {
                session.discoveryAttempts = 0
                runCatching { gatt.requestMtu(MAX_ATT_MTU) }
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
                publishMtu()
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

            val service = gatt.getService(SERVICE_UUID)
            val characteristic = service?.getCharacteristic(FRAME_CHAR_UUID)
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
            val descriptor = characteristic.getDescriptor(CCCD_UUID)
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
            if (descriptor.uuid != CCCD_UUID) return
            val session = clients[gatt.device.address] ?: return
            if (session.state != ClientState.SUBSCRIBING) return
            if (status == BluetoothGatt.GATT_SUCCESS) {
                markClientReady(session)
            } else {
                Log.w(TAG, "CCCD write failed ($status) for ${session.routeHex}")
                closeClientSession(gatt.device.address, recordFailure = true)
            }
        }

        override fun onCharacteristicChanged(
            gatt: BluetoothGatt,
            characteristic: BluetoothGattCharacteristic,
            value: ByteArray,
        ) {
            if (characteristic.uuid != FRAME_CHAR_UUID) return
            deliver(gatt.device.address, value)
        }

        @Deprecated("Deprecated in Java")
        override fun onCharacteristicChanged(
            gatt: BluetoothGatt,
            characteristic: BluetoothGattCharacteristic,
        ) {
            if (characteristic.uuid != FRAME_CHAR_UUID) return
            @Suppress("DEPRECATION")
            val value = characteristic.value ?: return
            deliver(gatt.device.address, value)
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
        Log.i(TAG, "Client ready: ${session.routeHex} (${session.device.address}, mtu=${session.mtu})")
        publishMtu()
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

    @SuppressLint("MissingPermission")
    private fun startServer() {
        val gattServer = manager?.openGattServer(context, serverCallback) ?: return
        val service = BluetoothGattService(SERVICE_UUID, BluetoothGattService.SERVICE_TYPE_PRIMARY)
        val characteristic = BluetoothGattCharacteristic(
            FRAME_CHAR_UUID,
            BluetoothGattCharacteristic.PROPERTY_WRITE or BluetoothGattCharacteristic.PROPERTY_NOTIFY,
            BluetoothGattCharacteristic.PERMISSION_WRITE,
        )
        characteristic.addDescriptor(
            BluetoothGattDescriptor(
                CCCD_UUID,
                BluetoothGattDescriptor.PERMISSION_READ or BluetoothGattDescriptor.PERMISSION_WRITE,
            ),
        )
        service.addCharacteristic(characteristic)
        gattServer.addService(service)
        server = gattServer
    }

    @SuppressLint("MissingPermission")
    private fun scheduleReverseClientFallback(device: BluetoothDevice) {
        val address = device.address
        if (cccdSubscribed.contains(address)) return
        if (pendingCccdJobs.containsKey(address)) return
        pendingCccdJobs[address] = scope.launch {
            delay(2_500)
            pendingCccdJobs.remove(address)
            if (!_running.value || cccdSubscribed.contains(address)) return@launch
            val routeHex = addressToRoute[address] ?: address
            synchronized(connectLock) {
                val alreadyActive = clients.values.any {
                    (it.device.address == address || it.routeHex == routeHex) &&
                        it.state != ClientState.CLOSED
                }
                if (alreadyActive) return@synchronized
                val backoff = connectCooldowns[routeHex]
                if (backoff != null && System.currentTimeMillis() < backoff.nextAttemptAtMs) {
                    return@synchronized
                }
                Log.w(TAG, "Peer $address ($routeHex) wrote without CCCD; opening reverse GATT client")
                connect(routeHex, device)
            }
        }
    }

    private fun activateServerSubscriber(device: BluetoothDevice) {
        pendingCccdJobs.remove(device.address)?.cancel()
        cccdSubscribed.add(device.address)
        val routeHex = addressToRoute[device.address]
        if (routeHex != null) {
            clients.values
                .filter { it.routeHex == routeHex || it.device.address == device.address }
                .forEach { closeClientSession(it.device.address, recordFailure = false) }
        }
        val added = subscribers.putIfAbsent(device.address, device) == null
        if (added) {
            serverNotifyFailures.remove(device.address)
            Log.i(TAG, "Server subscriber (CCCD) added: ${device.address} (total=${subscribers.size})")
            publishMtu()
            scope.launch { repository.onLinkUp(routeHex ?: device.address) }
            if (_peers.value.none { it.kind == TransportKind.BLE }) {
                val id = routeHex ?: device.address
                upsertPeer(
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
        publishMtu()
        if (kickDrain) scope.launch { drainServerQueue() }
    }

    private val serverCallback = object : BluetoothGattServerCallback() {
        override fun onConnectionStateChange(device: BluetoothDevice, status: Int, newState: Int) {
            if (newState == BluetoothProfile.STATE_CONNECTED && status == BluetoothGatt.GATT_SUCCESS) {
                Log.i(TAG, "Server client connected: ${device.address}")
            } else if (newState == BluetoothProfile.STATE_DISCONNECTED) {
                Log.i(TAG, "Server client disconnected: ${device.address}")
                removeServerSubscriber(device.address)
            }
        }

        override fun onMtuChanged(device: BluetoothDevice, mtu: Int) {
            serverMtus[device.address] = mtu
            publishMtu()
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
            if (descriptor.uuid == CCCD_UUID) {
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
            if (characteristic.uuid == FRAME_CHAR_UUID) {
                if (!cccdSubscribed.contains(device.address)) {
                    if (value.size > 20) {
                        val inferred = (value.size + 3).coerceAtMost(MAX_ATT_MTU)
                        if (inferred > (serverMtus[device.address] ?: 0)) {
                            serverMtus[device.address] = inferred
                        }
                    }
                    scheduleReverseClientFallback(device)
                }
                deliver(device.address, value)
            }
            if (responseNeeded) {
                server?.sendResponse(device, requestId, BluetoothGatt.GATT_SUCCESS, offset, null)
            }
        }

        override fun onNotificationSent(device: BluetoothDevice, status: Int) {
            Log.i(TAG, "onNotificationSent: ${device.address} status=$status")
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
                    Log.w(TAG, "Resetting subscriber ${device.address} after $fails notify failures")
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
        while (_running.value) {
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
                Log.w(TAG, "Dropping unresponsive subscriber ${next.address} after $fails immediate notify errors")
                removeServerSubscriber(next.address)
                runCatching { server?.cancelConnection(next.device) }
            }
        }
    }

    @SuppressLint("MissingPermission")
    private fun notifyDevice(device: BluetoothDevice, value: ByteArray): Boolean {
        val gattServer = server ?: return false
        val characteristic = gattServer
            .getService(SERVICE_UUID)
            ?.getCharacteristic(FRAME_CHAR_UUID) ?: return false
        val ok = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            val rc = runCatching {
                gattServer.notifyCharacteristicChanged(device, characteristic, false, value)
            }.getOrDefault(BluetoothStatusCodes.ERROR_UNKNOWN)
            if (rc != BluetoothStatusCodes.SUCCESS) {
                Log.w(TAG, "notifyCharacteristicChanged(${device.address}, ${value.size}B) rc=$rc")
            } else {
                Log.i(TAG, "notifyCharacteristicChanged(${device.address}, ${value.size}B) queued")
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

    private fun deliver(address: String, bytes: ByteArray) {
        if (bytes.isEmpty()) return
        Log.i(TAG, "Inbound BLE frame ${bytes.size}B from $address")
        val peerId = addressToRoute[address] ?: address
        scope.launch {
            repository.onInbound(peerId, bytes)
            repository.collectEvents()
        }
    }

    private fun publishMtu() {
        val readyClients = clients.values.count { it.state == ClientState.READY }
        _activeLinks.value = readyClients + subscribers.size
        val candidates = buildList {
            clients.values.filter { it.state == ClientState.READY }.forEach { add(it.mtu) }
            addAll(serverMtus.values)
        }
        _frameMtu.value = if (candidates.isEmpty()) {
            480
        } else {
            // ATT payload limit per write/notification is ATT_MTU - 3 bytes.
            (candidates.min() - 3).coerceIn(64, 480)
        }
    }

    /**
     * Scan callbacks fire many times per second with fresh RSSI values, and BLE
     * random addresses rotate periodically. Keep one row per stable route id
     * and avoid re-emitting state for minor RSSI jitter.
     */
    private fun upsertPeer(peer: MeshPeer, replaceAddress: String? = null) {
        val current = _peers.value
        val previous = current.firstOrNull { it.id == peer.id }
        val rssiUnchanged = previous != null &&
            previous.label == peer.label &&
            kotlin.math.abs((previous.rssi ?: 0) - (peer.rssi ?: 0)) < 6
        val hasStaleAddr = replaceAddress != null && current.any { it.id == replaceAddress }
        if (rssiUnchanged && !hasStaleAddr) return
        val next = (current.filterNot { it.id == peer.id || (replaceAddress != null && it.id == replaceAddress) } + peer).toSet()
        _peers.value = next
    }

    private fun pruneStalePeers() {
        val now = System.currentTimeMillis()
        val activeRoutes = buildSet {
            clients.values.filter { it.state == ClientState.READY }.forEach { add(it.routeHex) }
            subscribers.keys.mapNotNullTo(this) { addressToRoute[it] }
        }
        val current = _peers.value
        val pruned = current.filter { peer ->
            if (peer.kind != TransportKind.BLE) return@filter true
            if (peer.id in activeRoutes) return@filter true
            if (subscribers.containsKey(peer.id)) return@filter true
            val seen = peerLastSeen[peer.id] ?: 0L
            val alive = now - seen < 45_000L
            if (!alive) peerFirstSeen.remove(peer.id)
            alive
        }.toSet()
        if (pruned.size != current.size) {
            _peers.value = pruned
        }
    }

    private fun routeId(): ByteArray {
        val identity = repository.identity.value
        val source = identity?.userId?.toByteArray() ?: "relay-uninitialized".toByteArray()
        return MessageDigest.getInstance("SHA-256").digest(source).copyOf(8)
    }

    private fun hasPermissions(): Boolean {
        val required = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
            listOf(Manifest.permission.BLUETOOTH_SCAN, Manifest.permission.BLUETOOTH_CONNECT, Manifest.permission.BLUETOOTH_ADVERTISE)
        } else {
            listOf(Manifest.permission.ACCESS_FINE_LOCATION)
        }
        return required.all {
            ContextCompat.checkSelfPermission(context, it) == PackageManager.PERMISSION_GRANTED
        }
    }

    private fun lexicographicallySmaller(a: ByteArray, b: ByteArray): Boolean {
        for (i in a.indices) {
            val x = a[i].toInt() and 0xff
            val y = b[i].toInt() and 0xff
            if (x != y) return x < y
        }
        return false
    }

    private class ClientSession(
        val routeHex: String,
        val device: BluetoothDevice,
        val gatt: BluetoothGatt,
    ) {
        @Volatile var state = ClientState.CONNECTING
        @Volatile var writing = false
        @Volatile var writeStartedAtMs = 0L
        @Volatile var mtu = 23
        @Volatile var discoveryAttempts = 0
        var characteristic: BluetoothGattCharacteristic? = null
    }
}
