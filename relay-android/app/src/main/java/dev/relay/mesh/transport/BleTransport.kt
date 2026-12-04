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
import android.content.Context
import android.content.pm.PackageManager
import android.os.Build
import android.os.ParcelUuid
import androidx.core.content.ContextCompat
import dev.relay.mesh.core.OutboundPacket
import dev.relay.mesh.data.RelayRepository
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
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
 * Frames are written to every peer (mesh flooding) and every incoming ATT write
 * is handed to the Rust core.
 */
class BleTransport(
    private val context: Context,
    private val repository: RelayRepository,
) : MeshTransport {
    companion object {
        val SERVICE_UUID: UUID = UUID.fromString("8c6d2f10-3f7d-4f4b-9e3a-6a1f0d9b2c71")
        val FRAME_CHAR_UUID: UUID = UUID.fromString("8c6d2f10-3f7d-4f4b-9e3a-6a1f0d9b2c72")
        val CCCD_UUID: UUID = UUID.fromString("00002902-0000-1000-8000-00805f9b34fb")
        const val COMPANY_ID = 0xFFFF
        const val PROTOCOL_FLAG = 1
        const val MAX_ATT_MTU = 517
    }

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
    private var server: BluetoothGattServer? = null
    private val subscribers = ConcurrentHashMap<String, BluetoothDevice>()
    private val serverMtus = ConcurrentHashMap<String, Int>()
    private var localRouteId: ByteArray = ByteArray(8)
    private var scanning = false
    private var advertising = false
    private var advertiseRetry: Job? = null

    private val scanCallback = object : ScanCallback() {
        @SuppressLint("MissingPermission")
        override fun onScanResult(callbackType: Int, result: ScanResult) {
            val data = result.scanRecord?.getManufacturerSpecificData(COMPANY_ID) ?: return
            if (data.size < 10 || data[0].toInt() != PROTOCOL_FLAG) return
            val remoteId = data.copyOfRange(1, 9)
            val hex = remoteId.joinToString("") { "%02x".format(it) }
            if (remoteId.contentEquals(localRouteId)) return
            upsertPeer(
                MeshPeer(
                    id = result.device.address,
                    label = "BLE ${result.device.address.takeLast(5)}",
                    kind = TransportKind.BLE,
                    rssi = result.rssi,
                ),
            )
            // Deterministic central role. A smaller id dials a larger one.
            if (!lexicographicallySmaller(localRouteId, remoteId)) return
            if (clients.containsKey(result.device.address)) return
            connect(result.device)
        }

        override fun onScanFailed(errorCode: Int) {
            _running.value = false
        }
    }

    @SuppressLint("MissingPermission")
    override suspend fun start() {
        if (adapter == null || !adapter.isEnabled) return
        if (!hasPermissions()) return
        if (_running.value) return
        localRouteId = routeId()
        startServer()
        startScanning()
        _running.value = true
        // Advertise once instead of stopping/restarting every 12 s: the old
        // loop woke the CPU permanently and opened a discoverability gap each
        // cycle. A failed start is retried with a long backoff.
        startAdvertising()
    }

    @SuppressLint("MissingPermission")
    override suspend fun stop() {
        _running.value = false
        advertiseRetry?.cancel()
        advertiseRetry = null
        advertising = false
        stopScanning()
        runCatching { adapter?.bluetoothLeAdvertiser?.stopAdvertising(advertiseCallback) }
        clients.values.forEach { session ->
            runCatching { session.gatt.disconnect() }
            runCatching { session.gatt.close() }
        }
        clients.clear()
        clientWriteQueues.clear()
        runCatching { server?.clearServices() }
        runCatching { server?.close() }
        server = null
        subscribers.clear()
        serverMtus.clear()
        _activeLinks.value = 0
        _peers.value = emptySet()
    }

    override suspend fun send(frames: List<OutboundPacket>) {
        if (!_running.value) return
        for (frame in frames) {
            for ((address, session) in clients) {
                if (!session.ready) continue
                val queue = clientWriteQueues.getOrPut(address) { ArrayDeque() }
                synchronized(queue) {
                    queue.addLast(frame.bytes)
                    if (queue.size == 1) {
                        scope.launch { drainClientQueue(address) }
                    }
                }
            }
            for ((address, device) in subscribers) {
                notifyDevice(device, address, frame.bytes)
            }
        }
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
            .setAdvertiseMode(AdvertiseSettings.ADVERTISE_MODE_BALANCED)
            .setTxPowerLevel(AdvertiseSettings.ADVERTISE_TX_POWER_MEDIUM)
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
            // Another advertisement may own the radio. Scanning still works,
            // and Wi-Fi Direct remains available. Retry slowly instead of
            // hammering the radio.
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
        }
    }

    @SuppressLint("MissingPermission")
    private fun stopScanning() {
        if (!scanning) return
        runCatching { adapter?.bluetoothLeScanner?.stopScan(scanCallback) }
        scanning = false
    }

    @SuppressLint("MissingPermission")
    private fun connect(device: BluetoothDevice) {
        val gatt = runCatching {
            device.connectGatt(context, false, clientCallback, BluetoothDevice.TRANSPORT_LE)
        }.getOrNull() ?: return
        val session = ClientSession(device, gatt)
        clients[device.address] = session
    }

    private val clientCallback = object : BluetoothGattCallback() {
        @SuppressLint("MissingPermission")
        override fun onConnectionStateChange(gatt: BluetoothGatt, status: Int, newState: Int) {
            val address = gatt.device.address
            if (newState == BluetoothProfile.STATE_CONNECTED && status == BluetoothGatt.GATT_SUCCESS) {
                clients[address]?.discoveryAttempts = 0
                runCatching { gatt.requestMtu(MAX_ATT_MTU) }
                // Some controllers never deliver a successful MTU callback even
                // though the link works. Service discovery must not depend on it,
                // otherwise the peers see each other over scanning but the link
                // never becomes ready and every outbound packet stays queued.
                scope.launch {
                    delay(700)
                    val session = clients[address] ?: return@launch
                    if (!session.ready) {
                        runCatching { gatt.discoverServices() }
                    }
                }
            } else if (newState == BluetoothProfile.STATE_DISCONNECTED) {
                clients.remove(address)?.let { session ->
                    runCatching { session.gatt.close() }
                }
                clientWriteQueues.remove(address)
                _peers.value = _peers.value.filterNot { it.id == address }.toSet()
                prunePeers()
            }
        }

        @SuppressLint("MissingPermission")
        override fun onMtuChanged(gatt: BluetoothGatt, mtu: Int, status: Int) {
            val address = gatt.device.address
            if (status == BluetoothGatt.GATT_SUCCESS) {
                clients[address]?.mtu = mtu
                publishMtu()
            }
            if (clients[address]?.ready != true) {
                runCatching { gatt.discoverServices() }
            }
        }

        @SuppressLint("MissingPermission")
        override fun onServicesDiscovered(gatt: BluetoothGatt, status: Int) {
            val address = gatt.device.address
            val session = clients[address] ?: return
            val service = gatt.getService(SERVICE_UUID)
            val characteristic = service?.getCharacteristic(FRAME_CHAR_UUID)
            if (status != BluetoothGatt.GATT_SUCCESS || service == null || characteristic == null) {
                if (session.discoveryAttempts < 6 && !session.ready) {
                    session.discoveryAttempts += 1
                    scope.launch {
                        delay(500L * session.discoveryAttempts)
                        if (clients[address] === session && !session.ready) {
                            runCatching { gatt.discoverServices() }
                        }
                    }
                }
                return
            }
            session.discoveryAttempts = 0
            runCatching { gatt.setCharacteristicNotification(characteristic, true) }
            characteristic.getDescriptor(CCCD_UUID)?.let { descriptor ->
                if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
                    runCatching {
                        gatt.writeDescriptor(descriptor, BluetoothGattDescriptor.ENABLE_NOTIFICATION_VALUE)
                    }
                } else {
                    @Suppress("DEPRECATION")
                    descriptor.value = BluetoothGattDescriptor.ENABLE_NOTIFICATION_VALUE
                    @Suppress("DEPRECATION")
                    runCatching { gatt.writeDescriptor(descriptor) }
                }
            }
            session.characteristic = characteristic
            session.ready = true
            publishMtu()
            scope.launch { repository.onLinkUp(gatt.device.address) }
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
    private suspend fun drainClientQueue(address: String) {
        val session = clients[address] ?: return
        val queue = clientWriteQueues.getOrPut(address) { ArrayDeque() }
        while (true) {
            val value: ByteArray
            synchronized(queue) {
                if (session.writing) return
                value = queue.pollFirst() ?: run {
                    clientWriteQueues.remove(address)
                    return
                }
                session.writing = true
            }
            val characteristic = session.characteristic
            if (characteristic == null) {
                session.writing = false
                return
            }
            var ok = false
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
                val status = runCatching {
                    session.gatt.writeCharacteristic(
                        characteristic,
                        value,
                        BluetoothGattCharacteristic.WRITE_TYPE_DEFAULT,
                    )
                }.getOrDefault(BluetoothStatusCodes.ERROR_UNKNOWN)
                ok = status == BluetoothStatusCodes.SUCCESS
            } else {
                @Suppress("DEPRECATION")
                run {
                    characteristic.writeType = BluetoothGattCharacteristic.WRITE_TYPE_DEFAULT
                    characteristic.value = value
                    ok = runCatching { session.gatt.writeCharacteristic(characteristic) }.getOrDefault(false)
                }
            }
            if (!ok) {
                session.writing = false
                // No retry storm: drop this frame, the core will resend it.
            }
            return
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
            BluetoothGattDescriptor(CCCD_UUID, BluetoothGattDescriptor.PERMISSION_READ or BluetoothGattDescriptor.PERMISSION_WRITE),
        )
        service.addCharacteristic(characteristic)
        gattServer.addService(service)
        server = gattServer
    }

    private val serverCallback = object : BluetoothGattServerCallback() {
        override fun onConnectionStateChange(device: BluetoothDevice, status: Int, newState: Int) {
            if (newState == BluetoothProfile.STATE_DISCONNECTED) {
                subscribers.remove(device.address)
                serverMtus.remove(device.address)
                _peers.value = _peers.value.filterNot { it.id == device.address }.toSet()
                publishMtu()
                prunePeers()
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
            if (descriptor.uuid == CCCD_UUID && value.contentEquals(BluetoothGattDescriptor.ENABLE_NOTIFICATION_VALUE)) {
                subscribers[device.address] = device
                publishMtu()
                scope.launch { repository.onLinkUp(device.address) }
                upsertPeer(
                    MeshPeer(
                        id = device.address,
                        label = "BLE ${device.address.takeLast(5)}",
                        kind = TransportKind.BLE,
                    ),
                )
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
                deliver(device.address, value)
            }
            if (responseNeeded) {
                server?.sendResponse(device, requestId, BluetoothGatt.GATT_SUCCESS, offset, null)
            }
        }

        override fun onNotificationSent(device: BluetoothDevice, status: Int) = Unit
    }

    @SuppressLint("MissingPermission")
    private fun notifyDevice(device: BluetoothDevice, address: String, value: ByteArray) {
        val characteristic = server
            ?.getService(SERVICE_UUID)
            ?.getCharacteristic(FRAME_CHAR_UUID) ?: return
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            server?.notifyCharacteristicChanged(device, characteristic, false, value)
        } else {
            @Suppress("DEPRECATION")
            run {
                characteristic.value = value
                @Suppress("DEPRECATION")
                server?.notifyCharacteristicChanged(device, characteristic, false)
            }
        }
        @Suppress("UNUSED_VARIABLE")
        val ignored = address
    }

    private fun deliver(address: String, bytes: ByteArray) {
        if (bytes.isEmpty()) return
        scope.launch {
            repository.onInbound(address, bytes)
            repository.collectEvents()
        }
    }

    private fun publishMtu() {
        val readyClients = clients.values.count { it.ready }
        _activeLinks.value = readyClients + subscribers.size
        val candidates = buildList {
            clients.values.filter { it.ready }.forEach { add(it.mtu) }
            addAll(serverMtus.values)
        }
        if (candidates.isEmpty()) {
            _frameMtu.value = 480
        } else {
            _frameMtu.value = candidates.min().coerceIn(64, 480)
        }
    }

    /**
     * Scan callbacks fire many times per second with fresh RSSI values. A plain
     * Set would treat each reading as a new node because MeshPeer includes RSSI,
     * so keep one row per physical Bluetooth address and refresh it in place.
     */
    private fun upsertPeer(peer: MeshPeer) {
        val current = _peers.value
        val previous = current.firstOrNull { it.id == peer.id }
        val next = (current.filterNot { it.id == peer.id } + peer).toSet()
        if (previous != peer) _peers.value = next
    }

    private fun prunePeers() {
        // Keep the advertised peer set even if a connection drops; scanning will
        // refresh it. Subscribed BLE addresses remain valid descriptions.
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
        val device: BluetoothDevice,
        val gatt: BluetoothGatt,
    ) {
        @Volatile var ready = false
        @Volatile var writing = false
        @Volatile var mtu = 23
        @Volatile var discoveryAttempts = 0
        var characteristic: BluetoothGattCharacteristic? = null
    }
}
