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
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.stateIn
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.withTimeoutOrNull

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
            val lanHosts = peers
                .filter { it.kind == TransportKind.LAN || it.kind == TransportKind.WIFI_DIRECT }
                .map { it.id.substringBefore(':') }
                .distinct()
                .size
            maxOf(bleCount, lanHosts)
        }
        .stateIn(scope, SharingStarted.Eagerly, 0)

    val ble = BleTransport(context, repository)
    val wifi = WifiDirectTransport(context, repository)
    val lan = LanTransport(context, repository)

    private var blePump: Job? = null
    private var wifiPump: Job? = null
    private var lanPump: Job? = null
    private var aggregator: Job? = null

    suspend fun start() {
        if (_running.value) return
        _running.value = true
        if (hasBlePermission()) {
            ble.start()
        }
        if (hasWifiPermission()) {
            wifi.start()
        }
        lan.start()
        aggregator = scope.launch {
            combine(ble.peers, wifi.peers, lan.peers) { blePeers, wifiPeers, lanPeers ->
                blePeers + wifiPeers + lanPeers
            }.collect { merged -> _peers.value = merged }
        }
        blePump = scope.launch { bleLoop() }
        wifiPump = scope.launch { wifiLoop() }
        lanPump = scope.launch { lanLoop() }
    }

    suspend fun stop() {
        _running.value = false
        aggregator?.cancel()
        blePump?.cancel()
        wifiPump?.cancel()
        lanPump?.cancel()
        ble.stop()
        wifi.stop()
        lan.stop()
        _peers.value = emptySet()
    }

    private suspend fun bleLoop() {
        while (scope.isActive && _running.value) {
            if (ble.activeLinks.value == 0) {
                ble.activeLinks.first { it > 0 || !_running.value }
                continue
            }
            val mtu = ble.frameMtu.value.coerceIn(64, 480)
            val peersNow = ble.connectedPeerIds()
            val packets = repository.popOutbound(mtu.toUInt(), 8u, peersNow)
            if (packets.isEmpty()) {
                // Sleep cleanly until new outbound data/ACK arrives instead of polling SQLite at 3 Hz.
                withTimeoutOrNull(20_000) { repository.outboundSignal.first() }
            } else {
                val jitterMs = packets.firstOrNull { it.frameIndex == 0u }?.jitterDelayMs?.toLong() ?: 0L
                if (jitterMs > 0L) delay(jitterMs)
                ble.send(packets)
            }
        }
    }

    private suspend fun wifiLoop() {
        while (scope.isActive && _running.value) {
            if (wifi.activeLinks.value == 0) {
                wifi.activeLinks.first { it > 0 || !_running.value }
                continue
            }
            val peersNow = wifi.connectedPeerIds()
            val packets = repository.popOutbound(32_768u, 24u, peersNow)
            if (packets.isEmpty()) {
                withTimeoutOrNull(20_000) { repository.outboundSignal.first() }
            } else {
                val jitterMs = packets.firstOrNull { it.frameIndex == 0u }?.jitterDelayMs?.toLong() ?: 0L
                if (jitterMs > 0L) delay(jitterMs)
                wifi.send(packets)
            }
        }
    }

    private suspend fun lanLoop() {
        while (scope.isActive && _running.value) {
            if (lan.activeLinks.value == 0) {
                lan.activeLinks.first { it > 0 || !_running.value }
                continue
            }
            val peersNow = lan.connectedPeerIds()
            val packets = repository.popOutbound(32_768u, 24u, peersNow)
            if (packets.isEmpty()) {
                withTimeoutOrNull(20_000) { repository.outboundSignal.first() }
            } else {
                val jitterMs = packets.firstOrNull { it.frameIndex == 0u }?.jitterDelayMs?.toLong() ?: 0L
                if (jitterMs > 0L) delay(jitterMs)
                lan.send(packets)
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
