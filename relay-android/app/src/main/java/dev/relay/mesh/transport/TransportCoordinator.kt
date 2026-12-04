package dev.relay.mesh.transport

import android.Manifest
import android.content.Context
import android.content.pm.PackageManager
import android.os.Build
import androidx.core.content.ContextCompat
import dev.relay.mesh.data.RelayRepository
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharingStarted
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.stateIn
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch

/**
 * Owns the radio pumps. BLE is the discovery/control plane and Wi-Fi Direct is
 * the bulk plane. Frames are pulled from the core at each link's MTU, so a
 * 32 KiB media chunk becomes BLE-friendly fragments or one Wi-Fi frame.
 */
class TransportCoordinator(
    private val context: Context,
    private val repository: RelayRepository,
) {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
    private val _running = MutableStateFlow(false)
    val running: StateFlow<Boolean> = _running.asStateFlow()

    private val _peers = MutableStateFlow<Set<MeshPeer>>(emptySet())
    val peers: StateFlow<Set<MeshPeer>> = _peers.asStateFlow()

    /**
     * BLE and Wi-Fi Direct describe the same physical neighbours through two
     * radios. BLE is the discovery plane and has exactly one row per device, so
     * prefer it and fall back to Wi-Fi links only when BLE is unavailable.
     * Counting the union (or max) made one phone look like several nodes when
     * Wi-Fi reconnects left more than one socket.
     */
    val nodeCount: StateFlow<Int> = _peers
        .map { peers ->
            val bleCount = peers.count { it.kind == TransportKind.BLE }
            if (bleCount > 0) {
                bleCount
            } else {
                peers.filter { it.kind == TransportKind.WIFI_DIRECT }
                    .map { it.id.substringBefore(':') }
                    .distinct()
                    .size
            }
        }
        .stateIn(scope, SharingStarted.Eagerly, 0)

    val ble = BleTransport(context, repository)
    val wifi = WifiDirectTransport(context, repository)

    private var blePump: Job? = null
    private var wifiPump: Job? = null
    private var aggregator: Job? = null
    private var fallbackJob: Job? = null

    suspend fun start() {
        if (_running.value) return
        _running.value = true
        if (hasBlePermission()) {
            ble.start()
        }
        if (hasWifiPermission()) {
            wifi.start()
        }
        aggregator = scope.launch {
            combine(ble.peers, wifi.peers) { blePeers, wifiPeers -> blePeers + wifiPeers }
                .collect { merged -> _peers.value = merged }
        }
        blePump = scope.launch { bleLoop() }
        wifiPump = scope.launch { wifiLoop() }
        // If text is waiting and no radio link is ready, promote the bulk plane
        // instead of leaving the message queued behind a flaky GATT connection.
        fallbackJob = scope.launch {
            repository.stats.collectLatest { stats ->
                val pending = (stats?.outboxPackets ?: 0uL) > 0uL
                if (pending && ble.activeLinks.value == 0 && wifi.activeLinks.value == 0) {
                    delay(2_000)
                    if (ble.activeLinks.value == 0 &&
                        wifi.activeLinks.value == 0 &&
                        (repository.stats.value?.outboxPackets ?: 0uL) > 0uL
                    ) {
                        wifi.upgrade()
                    }
                }
            }
        }
    }

    suspend fun stop() {
        _running.value = false
        aggregator?.cancel()
        blePump?.cancel()
        wifiPump?.cancel()
        fallbackJob?.cancel()
        fallbackJob = null
        ble.stop()
        wifi.stop()
        _peers.value = emptySet()
    }

    private suspend fun bleLoop() {
        while (scope.isActive && _running.value) {
            if (ble.activeLinks.value == 0) {
                delay(2_500)
                continue
            }
            val mtu = ble.frameMtu.value.coerceIn(64, 480)
            val packets = repository.popOutbound(mtu.toUInt(), 8u)
            if (packets.isEmpty()) {
                delay(350)
            } else {
                if (packets.any { it.kind == "MEDIA_CHUNK" || it.kind == "MEDIA_MANIFEST" }) {
                    wifi.upgrade()
                }
                ble.send(packets)
            }
        }
    }

    private suspend fun wifiLoop() {
        while (scope.isActive && _running.value) {
            if (wifi.activeLinks.value == 0) {
                delay(3_000)
                continue
            }
            val packets = repository.popOutbound(32_768u, 24u)
            if (packets.isEmpty()) {
                delay(350)
            } else {
                wifi.send(packets)
            }
        }
    }

    fun requestWifiUpgrade() {
        scope.launch { wifi.upgrade() }
    }

    private fun hasBlePermission(): Boolean {
        val permissions = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
            listOf(Manifest.permission.BLUETOOTH_SCAN, Manifest.permission.BLUETOOTH_CONNECT)
        } else {
            listOf(Manifest.permission.ACCESS_FINE_LOCATION)
        }
        return permissions.all {
            ContextCompat.checkSelfPermission(context, it) == PackageManager.PERMISSION_GRANTED
        }
    }

    private fun hasWifiPermission(): Boolean {
        return if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            ContextCompat.checkSelfPermission(
                context,
                Manifest.permission.NEARBY_WIFI_DEVICES,
            ) == PackageManager.PERMISSION_GRANTED
        } else {
            ContextCompat.checkSelfPermission(
                context,
                Manifest.permission.ACCESS_FINE_LOCATION,
            ) == PackageManager.PERMISSION_GRANTED
        }
    }
}
