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
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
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

    val ble = BleTransport(context, repository)
    val wifi = WifiDirectTransport(context, repository)

    private var blePump: Job? = null
    private var wifiPump: Job? = null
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
        aggregator = scope.launch {
            while (isActive) {
                _peers.value = ble.peers.value + wifi.peers.value
                delay(500)
            }
        }
        blePump = scope.launch { bleLoop() }
        wifiPump = scope.launch { wifiLoop() }
    }

    suspend fun stop() {
        _running.value = false
        aggregator?.cancel()
        blePump?.cancel()
        wifiPump?.cancel()
        ble.stop()
        wifi.stop()
        _peers.value = emptySet()
    }

    private suspend fun bleLoop() {
        while (scope.isActive && _running.value) {
            if (ble.activeLinks.value == 0) {
                delay(600)
                continue
            }
            val mtu = ble.frameMtu.value.coerceIn(64, 480)
            val packets = repository.popOutbound(mtu.toUInt(), 8u)
            if (packets.isEmpty()) {
                delay(180)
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
                delay(900)
                continue
            }
            val packets = repository.popOutbound(32_768u, 24u)
            if (packets.isEmpty()) {
                delay(120)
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
