package dev.relay.mesh.transport

import android.bluetooth.BluetoothDevice
import android.bluetooth.BluetoothGatt
import android.bluetooth.BluetoothGattCharacteristic
import android.util.Log
import dev.relay.mesh.data.RelayRepository
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.launch
import java.util.concurrent.ConcurrentHashMap

internal enum class ClientState {
    CONNECTING,
    DISCOVERING,
    SUBSCRIBING,
    READY,
    CLOSED,
}

internal data class ConnectBackoff(
    val failures: Int,
    val nextAttemptAtMs: Long,
)

internal data class PendingNotification(
    val address: String,
    val device: BluetoothDevice,
    val bytes: ByteArray,
)

internal class ClientSession(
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

/**
 * Tracks discovered BLE peers, address-to-route mappings, published link
 * metrics (MTU and active link count), and inbound frame delivery.
 */
internal class BlePeerRegistry(
    private val repository: RelayRepository,
    private val scope: CoroutineScope,
) {
    private val _peers = MutableStateFlow<Set<MeshPeer>>(emptySet())
    val peers: StateFlow<Set<MeshPeer>> = _peers.asStateFlow()

    private val _frameMtu = MutableStateFlow(480)
    val frameMtu: StateFlow<Int> = _frameMtu.asStateFlow()

    private val _activeLinks = MutableStateFlow(0)
    val activeLinks: StateFlow<Int> = _activeLinks.asStateFlow()

    val addressToRoute = ConcurrentHashMap<String, String>()
    val peerFirstSeen = ConcurrentHashMap<String, Long>()
    val peerLastSeen = ConcurrentHashMap<String, Long>()

    fun routeFor(address: String): String? = addressToRoute[address]

    fun hasBlePeers(): Boolean = _peers.value.any { it.kind == TransportKind.BLE }

    fun recordSeen(address: String, routeHex: String, now: Long) {
        addressToRoute[address] = routeHex
        peerFirstSeen.putIfAbsent(routeHex, now)
        peerLastSeen[routeHex] = now
    }

    fun firstSeen(routeHex: String): Long? = peerFirstSeen[routeHex]

    fun deliver(address: String, bytes: ByteArray) {
        if (bytes.isEmpty()) return
        Log.i(BleTransport.TAG, "Inbound BLE frame ${bytes.size}B from $address")
        val peerId = addressToRoute[address] ?: address
        scope.launch {
            repository.onInbound(peerId, bytes)
            repository.collectEvents()
        }
    }

    fun publishMetrics(
        readyClientMtus: List<Int>,
        serverSubscriberCount: Int,
        serverMtus: Collection<Int>,
    ) {
        _activeLinks.value = readyClientMtus.size + serverSubscriberCount
        val candidates = buildList {
            addAll(readyClientMtus)
            addAll(serverMtus)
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
    fun upsertPeer(peer: MeshPeer, replaceAddress: String? = null) {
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

    fun pruneStalePeers(readyClientRoutes: Set<String>, subscriberAddresses: Set<String>) {
        val now = System.currentTimeMillis()
        val activeRoutes = buildSet {
            addAll(readyClientRoutes)
            subscriberAddresses.mapNotNullTo(this) { addressToRoute[it] }
        }
        val current = _peers.value
        val pruned = current.filter { peer ->
            if (peer.kind != TransportKind.BLE) return@filter true
            if (peer.id in activeRoutes) return@filter true
            if (peer.id in subscriberAddresses) return@filter true
            val seen = peerLastSeen[peer.id] ?: 0L
            val alive = now - seen < 45_000L
            if (!alive) peerFirstSeen.remove(peer.id)
            alive
        }.toSet()
        if (pruned.size != current.size) {
            _peers.value = pruned
        }
    }

    fun clearTracking() {
        addressToRoute.clear()
        peerFirstSeen.clear()
        peerLastSeen.clear()
    }

    fun resetPublishedState() {
        _activeLinks.value = 0
        _peers.value = emptySet()
    }
}
