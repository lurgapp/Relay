package dev.relay.mesh.transport

import android.annotation.SuppressLint
import android.bluetooth.BluetoothAdapter
import android.bluetooth.BluetoothManager
import android.content.Context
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
import java.util.UUID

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
        internal const val TAG = "RelayBle"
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

    private val _running = MutableStateFlow(false)
    override val running: StateFlow<Boolean> = _running.asStateFlow()

    private val peerRegistry = BlePeerRegistry(repository, scope)
    override val peers: StateFlow<Set<MeshPeer>> = peerRegistry.peers
    val frameMtu: StateFlow<Int> = peerRegistry.frameMtu
    val activeLinks: StateFlow<Int> = peerRegistry.activeLinks

    private val clientManager = BleGattClientManager(
        context = context,
        repository = repository,
        scope = scope,
        onInbound = peerRegistry::deliver,
        onMetricsChanged = ::publishMtu,
    )

    private val serverManager = BleGattServerManager(
        context = context,
        manager = manager,
        repository = repository,
        scope = scope,
        peerRegistry = peerRegistry,
        clientManager = clientManager,
        isRunning = { _running.value },
        onMetricsChanged = ::publishMtu,
    )

    private val discoveryController = BleDiscoveryController(
        context = context,
        repository = repository,
        adapter = adapter,
        scope = scope,
        peerRegistry = peerRegistry,
        clientManager = clientManager,
        serverManager = serverManager,
        isRunning = { _running.value },
        activeLinksCount = { activeLinks.value },
    )

    private var pruneJob: Job? = null
    private var identityJob: Job? = null

    @SuppressLint("MissingPermission")
    override suspend fun start() {
        if (adapter == null || !adapter.isEnabled) return
        if (!discoveryController.hasPermissions()) return
        if (_running.value) return
        discoveryController.prepareStart()
        serverManager.startServer()
        _running.value = true
        discoveryController.applyPowerProfile(discoveryController.interactive)
        identityJob = scope.launch {
            repository.identity.collect {
                if (!_running.value) return@collect
                if (discoveryController.refreshLocalRouteId()) {
                    discoveryController.restartAdvertising()
                }
            }
        }
        pruneJob = scope.launch {
            while (isActive && _running.value) {
                delay(30_000)
                if (peers.value.isNotEmpty()) {
                    peerRegistry.pruneStalePeers(
                        readyClientRoutes = clientManager.readyRouteHexes().toSet(),
                        subscriberAddresses = serverManager.subscriberAddresses(),
                    )
                }
            }
        }
    }

    @SuppressLint("MissingPermission")
    override suspend fun stop() {
        _running.value = false
        discoveryController.unregisterScreenReceiver()
        identityJob?.cancel()
        identityJob = null
        pruneJob?.cancel()
        pruneJob = null
        discoveryController.stopDiscovery()
        clientManager.stopAll()
        peerRegistry.clearTracking()
        serverManager.stopServer()
        peerRegistry.resetPublishedState()
    }

    fun connectedPeerIds(): List<String> = buildList {
        clientManager.readyRouteHexes().forEach { add("ble:$it") }
        serverManager.subscriberAddresses().forEach { address ->
            val route = peerRegistry.routeFor(address) ?: address
            add("ble:$route")
        }
    }.distinct()

    override suspend fun send(frames: List<OutboundPacket>) {
        if (!_running.value || frames.isEmpty()) return
        for (frame in frames) {
            val targets = frame.targetPeers.toSet()
            clientManager.enqueueFrame(frame.bytes, targets)
            serverManager.enqueueFrame(frame.bytes, targets)
        }
    }

    private fun publishMtu() {
        peerRegistry.publishMetrics(
            readyClientMtus = clientManager.readyClientMtus(),
            serverSubscriberCount = serverManager.subscriberCount(),
            serverMtus = serverManager.mtuValues(),
        )
    }
}
