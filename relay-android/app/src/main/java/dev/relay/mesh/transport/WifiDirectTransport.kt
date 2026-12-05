package dev.relay.mesh.transport

import android.Manifest
import android.annotation.SuppressLint
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.content.pm.PackageManager
import android.net.wifi.p2p.WifiP2pConfig
import android.net.wifi.p2p.WifiP2pDevice
import android.net.wifi.p2p.WifiP2pInfo
import android.net.wifi.p2p.WifiP2pManager
import android.os.Build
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
import java.io.DataInputStream
import java.io.DataOutputStream
import java.net.ServerSocket
import java.net.Socket
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.atomic.AtomicBoolean

/**
 * Bulk plane over a Wi-Fi Direct group. The group owner runs a TCP rendezvous
 * and relays frames between members through the core's store-carry-forward
 * queue; clients open one socket to the owner.
 */
class WifiDirectTransport(
    private val context: Context,
    private val repository: RelayRepository,
) : MeshTransport {
    companion object {
        const val PORT = 47471
        const val MAX_WIRE_FRAME = 512 * 1024
    }

    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
    private val manager: WifiP2pManager? =
        context.getSystemService(Context.WIFI_P2P_SERVICE) as? WifiP2pManager
    private var channel: WifiP2pManager.Channel? = null

    private val _peers = MutableStateFlow<Set<MeshPeer>>(emptySet())
    override val peers: StateFlow<Set<MeshPeer>> = _peers.asStateFlow()
    private val _running = MutableStateFlow(false)
    override val running: StateFlow<Boolean> = _running.asStateFlow()
    private val _connected = MutableStateFlow(false)
    val connected: StateFlow<Boolean> = _connected.asStateFlow()
    private val _activeLinks = MutableStateFlow(0)
    val activeLinks: StateFlow<Int> = _activeLinks.asStateFlow()

    private val sockets = ConcurrentHashMap<String, Socket>()
    private val outgoing = ConcurrentHashMap<String, DataOutputStream>()
    private val outputsLock = Any()
    private var serverSocket: ServerSocket? = null
    private var acceptJob: Job? = null
    private var upgradeTimeoutJob: Job? = null
    private var connecting = AtomicBoolean(false)
    private var groupInfo: WifiP2pInfo? = null
    private val knownDevices = ConcurrentHashMap<String, WifiP2pDevice>()
    @Volatile private var upgradePending = false

    private val receiver = object : BroadcastReceiver() {
        override fun onReceive(context: Context, intent: Intent) {
            when (intent.action) {
                WifiP2pManager.WIFI_P2P_STATE_CHANGED_ACTION -> {
                    val enabled = intent.getIntExtra(WifiP2pManager.EXTRA_WIFI_STATE, -1) ==
                        WifiP2pManager.WIFI_P2P_STATE_ENABLED
                    if (!enabled) {
                        closeAll()
                    }
                }
                WifiP2pManager.WIFI_P2P_PEERS_CHANGED_ACTION -> requestPeers()
                WifiP2pManager.WIFI_P2P_CONNECTION_CHANGED_ACTION -> {
                    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
                        manager?.requestConnectionInfo(channel) { info -> onConnectionInfo(info) }
                    } else {
                        @Suppress("DEPRECATION")
                        manager?.requestConnectionInfo(channel, { info -> onConnectionInfo(info) })
                    }
                }
                WifiP2pManager.WIFI_P2P_THIS_DEVICE_CHANGED_ACTION -> Unit
            }
        }
    }

    @SuppressLint("MissingPermission")
    override suspend fun start() {
        if (_running.value) return
        if (!hasPermissions()) return
        val wifi = manager ?: return
        channel = wifi.initialize(context, context.mainLooper) { }
        val filter = IntentFilter().apply {
            addAction(WifiP2pManager.WIFI_P2P_STATE_CHANGED_ACTION)
            addAction(WifiP2pManager.WIFI_P2P_PEERS_CHANGED_ACTION)
            addAction(WifiP2pManager.WIFI_P2P_CONNECTION_CHANGED_ACTION)
            addAction(WifiP2pManager.WIFI_P2P_THIS_DEVICE_CHANGED_ACTION)
        }
        ContextCompat.registerReceiver(context, receiver, filter, ContextCompat.RECEIVER_NOT_EXPORTED)
        _running.value = true
    }

    override suspend fun stop() {
        _running.value = false
        upgradePending = false
        upgradeTimeoutJob?.cancel()
        upgradeTimeoutJob = null
        runCatching { context.unregisterReceiver(receiver) }
        runCatching { manager?.stopPeerDiscovery(channel, null) }
        runCatching { manager?.cancelConnect(channel, null) }
        runCatching { manager?.removeGroup(channel, null) }
        closeAll()
        channel = null
        _running.value = false
    }

    fun connectedPeerIds(): List<String> = sockets.keys.map { "wifi:$it" }

    override suspend fun send(frames: List<OutboundPacket>) {
        if (frames.isEmpty() || sockets.isEmpty()) return
        withContextIo {
            synchronized(outputsLock) {
                for (frame in frames) {
                    val bytes = frame.bytes
                    if (bytes.size > MAX_WIRE_FRAME) continue
                    val targets = frame.targetPeers.toSet()
                    val stale = mutableListOf<String>()
                    for ((key, output) in outgoing) {
                        if (targets.isNotEmpty() && "wifi:$key" !in targets) continue
                        try {
                            output.writeInt(bytes.size)
                            output.write(bytes)
                            output.flush()
                        } catch (_: Exception) {
                            stale += key
                        }
                    }
                    stale.forEach { key ->
                        outgoing.remove(key)
                        sockets.remove(key)?.let { runCatching { it.close() } }
                    }
                }
            }
        }
    }

    /**
     * Initiates an explicit Wi-Fi Direct group upgrade on user request.
     * Avoid calling this unsolicited from background loops because Android
     * displays a system consent dialog on the remote device.
     */
    suspend fun upgrade() {
        if (!_running.value) return
        upgradePending = true
        upgradeTimeoutJob?.cancel()
        upgradeTimeoutJob = scope.launch {
            delay(25_000)
            upgradePending = false
        }
        if (groupInfo?.groupFormed == true) {
            if (sockets.isEmpty()) connectToFirstPeer()
        } else {
            discover()
            connectToFirstPeer()
        }
    }

    @SuppressLint("MissingPermission")
    private fun discover() {
        val wifi = manager ?: return
        val ch = channel ?: return
        if (!_running.value) return
        runCatching {
            wifi.discoverPeers(ch, object : WifiP2pManager.ActionListener {
                override fun onSuccess() = Unit
                override fun onFailure(reason: Int) = Unit
            })
        }
    }

    @SuppressLint("MissingPermission")
    private fun requestPeers() {
        val wifi = manager ?: return
        val ch = channel ?: return
        runCatching {
            wifi.requestPeers(ch) { list ->
                knownDevices.clear()
                list?.deviceList?.forEach { knownDevices[it.deviceAddress] = it }
                if (upgradePending && groupInfo?.groupFormed != true && knownDevices.isNotEmpty()) {
                    upgradePending = false
                    connectToFirstPeer()
                }
            }
        }
    }

    @SuppressLint("MissingPermission")
    private fun connectToFirstPeer() {
        val wifi = manager ?: return
        val ch = channel ?: return
        if (!connecting.compareAndSet(false, true)) return
        val device = knownDevices.values.firstOrNull() ?: run {
            connecting.set(false)
            return
        }
        val config = WifiP2pConfig().apply {
            deviceAddress = device.deviceAddress
            // WPS PBC is the only interoperable setup across Android vendors.
            wps.setup = android.net.wifi.WpsInfo.PBC
        }
        wifi.connect(ch, config, object : WifiP2pManager.ActionListener {
            override fun onSuccess() {
                connecting.set(false)
            }

            override fun onFailure(reason: Int) {
                connecting.set(false)
            }
        })
    }

    private fun onConnectionInfo(info: WifiP2pInfo?) {
        upgradePending = false
        if (info == null || !info.groupFormed) {
            _connected.value = false
            closeAll()
            return
        }
        val changed = groupInfo?.groupOwnerAddress != info.groupOwnerAddress ||
            groupInfo?.isGroupOwner != info.isGroupOwner
        groupInfo = info
        _connected.value = true
        if (changed || (info.isGroupOwner && serverSocket == null)) {
            openSockets(info)
        }
    }

    @SuppressLint("MissingPermission")
    private fun openSockets(info: WifiP2pInfo) {
        if (info.isGroupOwner) {
            startServer()
        } else {
            val address = info.groupOwnerAddress ?: return
            scope.launch {
                connectClient(address.hostAddress ?: return@launch)
            }
        }
    }

    private fun startServer() {
        if (serverSocket != null) return
        acceptJob?.cancel()
        acceptJob = scope.launch {
            val server = runCatching { ServerSocket(PORT) }.getOrNull() ?: return@launch
            serverSocket = server
            while (isActive && _running.value) {
                val socket = runCatching { server.accept() }.getOrNull() ?: break
                attachSocket(socket)
            }
        }
    }

    private suspend fun connectClient(host: String) {
        var lastError: Throwable? = null
        for (attempt in 0 until 8) {
            val socket = runCatching { Socket(host, PORT) }.getOrElse {
                lastError = it
                delay(500)
                null
            }
            if (socket != null) {
                attachSocket(socket)
                return
            }
        }
        lastError?.printStackTrace()
    }

    private fun attachSocket(socket: Socket) {
        val key = "${socket.inetAddress.hostAddress}:${socket.port}"
        sockets[key] = socket
        _activeLinks.value = sockets.size
        runCatching {
            socket.tcpNoDelay = true
            outgoing[key] = DataOutputStream(socket.getOutputStream())
        }
        upsertPeer(
            MeshPeer(
                id = key,
                label = "Wi-Fi Direct",
                kind = TransportKind.WIFI_DIRECT,
            ),
        )
        scope.launch { readLoop(key, socket) }
        scope.launch { repository.onLinkUp(key) }
    }

    private suspend fun readLoop(key: String, socket: Socket) {
        val input = runCatching { DataInputStream(socket.getInputStream()) }.getOrNull() ?: return
        try {
            while (scope.isActive && _running.value && !socket.isClosed) {
                val length = runCatching { input.readInt() }.getOrNull() ?: break
                if (length <= 0 || length > MAX_WIRE_FRAME) break
                val bytes = ByteArray(length)
                input.readFully(bytes)
                repository.onInbound(key, bytes)
                repository.collectEvents()
            }
        } catch (_: Exception) {
            // Peer vanished; the mesh queue will retry through BLE or later.
        } finally {
            synchronized(outputsLock) {
                outgoing.remove(key)
            }
            sockets.remove(key)
            _activeLinks.value = sockets.size
            runCatching { socket.close() }
            _peers.value = _peers.value.filterNot { it.id == key }.toSet()
        }
    }

    private fun upsertPeer(peer: MeshPeer) {
        val current = _peers.value
        val previous = current.firstOrNull { it.id == peer.id }
        val next = (current.filterNot { it.id == peer.id } + peer).toSet()
        if (previous != peer) _peers.value = next
    }

    private fun closeAll() {
        acceptJob?.cancel()
        acceptJob = null
        runCatching { serverSocket?.close() }
        serverSocket = null
        sockets.values.forEach { runCatching { it.close() } }
        sockets.clear()
        outgoing.clear()
        _peers.value = emptySet()
        _activeLinks.value = 0
        _connected.value = false
    }

    private suspend fun withContextIo(block: () -> Unit) = kotlinx.coroutines.withContext(Dispatchers.IO) { block() }

    private fun hasPermissions(): Boolean {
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
