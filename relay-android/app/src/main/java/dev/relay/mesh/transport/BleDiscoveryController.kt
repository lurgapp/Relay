package dev.relay.mesh.transport

import android.Manifest
import android.annotation.SuppressLint
import android.bluetooth.BluetoothAdapter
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
import dev.relay.mesh.data.RelayRepository
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import java.security.MessageDigest

/**
 * Manages BLE advertising, scanning, screen-state power profiling,
 * permissions, and deterministic route-id initiator selection.
 */
internal class BleDiscoveryController(
    private val context: Context,
    private val repository: RelayRepository,
    private val adapter: BluetoothAdapter?,
    private val scope: CoroutineScope,
    private val peerRegistry: BlePeerRegistry,
    private val clientManager: BleGattClientManager,
    private val serverManager: BleGattServerManager,
    private val isRunning: () -> Boolean,
    private val activeLinksCount: () -> Int,
) {
    private var localRouteId: ByteArray = ByteArray(8)
    private var scanning = false
    private var advertising = false
    @Volatile var interactive = true
        private set
    private var advertiseRetry: Job? = null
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
            val data = result.scanRecord?.getManufacturerSpecificData(BleTransport.COMPANY_ID) ?: return
            if (data.size < 10 || data[0].toInt() != BleTransport.PROTOCOL_FLAG) return
            val remoteId = data.copyOfRange(1, 9)
            if (remoteId.contentEquals(localRouteId)) return

            val routeHex = remoteId.joinToString("") { "%02x".format(it) }
            val address = result.device.address
            val now = System.currentTimeMillis()
            peerRegistry.recordSeen(address, routeHex, now)
            peerRegistry.upsertPeer(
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
            val hasConfirmedServer = serverManager.hasConfirmedSubscriberForRoute(routeHex)
            val fallbackAllowed = !hasConfirmedServer &&
                now - (peerRegistry.firstSeen(routeHex) ?: now) >= 6_000L
            if (!isInitiator && !fallbackAllowed) return
            clientManager.connectIfAllowed(routeHex, result.device)
        }

        override fun onScanFailed(errorCode: Int) {
            Log.w(BleTransport.TAG, "BLE scan failed: $errorCode")
            scanning = false
        }
    }

    fun prepareStart() {
        localRouteId = routeId()
        interactive = (context.getSystemService(Context.POWER_SERVICE) as? PowerManager)?.isInteractive ?: true
        val screenFilter = IntentFilter().apply {
            addAction(Intent.ACTION_SCREEN_ON)
            addAction(Intent.ACTION_SCREEN_OFF)
        }
        ContextCompat.registerReceiver(context, screenReceiver, screenFilter, ContextCompat.RECEIVER_NOT_EXPORTED)
    }

    fun refreshLocalRouteId(): Boolean {
        val updated = routeId()
        if (updated.contentEquals(localRouteId)) return false
        localRouteId = updated
        return true
    }

    fun unregisterScreenReceiver() {
        runCatching { context.unregisterReceiver(screenReceiver) }
    }

    @SuppressLint("MissingPermission")
    fun stopDiscovery() {
        scanDutyJob?.cancel()
        scanDutyJob = null
        advertiseRetry?.cancel()
        advertiseRetry = null
        advertising = false
        stopScanning()
        runCatching { adapter?.bluetoothLeAdvertiser?.stopAdvertising(advertiseCallback) }
    }

    @SuppressLint("MissingPermission")
    fun restartAdvertising() {
        advertising = false
        runCatching { adapter?.bluetoothLeAdvertiser?.stopAdvertising(advertiseCallback) }
        startAdvertising()
    }

    @SuppressLint("MissingPermission")
    fun startAdvertising() {
        if (!isRunning() || advertising) return
        val advertiser = adapter?.bluetoothLeAdvertiser ?: return
        val payload = ByteArray(10)
        payload[0] = BleTransport.PROTOCOL_FLAG.toByte()
        localRouteId.copyInto(payload, 1, 0, 8)
        val hasBacklog = (repository.stats.value?.outboxPackets ?: 0uL) > 0uL
        payload[9] = ((if (repository.identity.value != null) 1 else 0) or
            (if (hasBacklog) 2 else 0)).toByte()
        val data = AdvertiseData.Builder()
            .setIncludeDeviceName(false)
            .addManufacturerData(BleTransport.COMPANY_ID, payload)
            .build()
        val response = AdvertiseData.Builder()
            .addServiceUuid(ParcelUuid(BleTransport.SERVICE_UUID))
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
            Log.w(BleTransport.TAG, "BLE advertise failed: errorCode=$errorCode")
            advertising = false
            advertiseRetry?.cancel()
            advertiseRetry = scope.launch {
                delay(20_000)
                startAdvertising()
            }
        }
    }

    @SuppressLint("MissingPermission")
    fun startScanning() {
        if (scanning) return
        val scanner = adapter?.bluetoothLeScanner ?: return
        val settings = ScanSettings.Builder()
            .setScanMode(ScanSettings.SCAN_MODE_LOW_POWER)
            .setCallbackType(ScanSettings.CALLBACK_TYPE_ALL_MATCHES)
            .build()
        runCatching {
            scanner.startScan(null, settings, scanCallback)
            scanning = true
            Log.i(BleTransport.TAG, "BLE scan started")
        }.onFailure {
            Log.w(BleTransport.TAG, "BLE scan start failed", it)
        }
    }

    @SuppressLint("MissingPermission")
    fun applyPowerProfile(isInteractive: Boolean) {
        interactive = isInteractive
        if (!isRunning()) return
        restartAdvertising()
        scanDutyJob?.cancel()
        scanDutyJob = null
        if (isInteractive) {
            startScanning()
        } else {
            // While screen is off, duty-cycle scanning to protect battery unless
            // a peer disconnects or we periodically probe for new neighbours.
            scanDutyJob = scope.launch {
                while (isActive && isRunning() && !interactive) {
                    if (activeLinksCount() == 0) {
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
    fun stopScanning() {
        if (!scanning) return
        runCatching { adapter?.bluetoothLeScanner?.stopScan(scanCallback) }
        scanning = false
    }

    fun routeId(): ByteArray {
        val identity = repository.identity.value
        val source = identity?.userId?.toByteArray() ?: "relay-uninitialized".toByteArray()
        return MessageDigest.getInstance("SHA-256").digest(source).copyOf(8)
    }

    fun hasPermissions(): Boolean {
        val required = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
            listOf(Manifest.permission.BLUETOOTH_SCAN, Manifest.permission.BLUETOOTH_CONNECT, Manifest.permission.BLUETOOTH_ADVERTISE)
        } else {
            listOf(Manifest.permission.ACCESS_FINE_LOCATION)
        }
        return required.all {
            ContextCompat.checkSelfPermission(context, it) == PackageManager.PERMISSION_GRANTED
        }
    }

    fun lexicographicallySmaller(a: ByteArray, b: ByteArray): Boolean {
        for (i in a.indices) {
            val x = a[i].toInt() and 0xff
            val y = b[i].toInt() and 0xff
            if (x != y) return x < y
        }
        return false
    }
}
