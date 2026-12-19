package dev.relay.mesh.transport

import android.content.Context
import android.net.wifi.WifiManager
import android.util.Log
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
import kotlinx.coroutines.withContext
import org.json.JSONObject
import java.io.DataInputStream
import java.io.DataOutputStream
import java.net.DatagramPacket
import java.net.DatagramSocket
import java.net.Inet4Address
import java.net.InetAddress
import java.net.InetSocketAddress
import java.net.NetworkInterface
import java.net.ServerSocket
import java.net.Socket
import java.util.concurrent.ConcurrentHashMap

/**
 * Zero-config local Wi-Fi / LAN mesh transport compatible with Relay Linux desktop.
 * Discovery: UDP beacon on port 47472 (`RLY_LAN1:{node_id,nickname,tcp_port}`).
 * Data: TCP framed stream on port 47471 (`[u32 BE len][RF/RLY1 bytes]`).
 */
class LanTransport(
    private val context: Context,
    private val repository: RelayRepository,
) : MeshTransport {
    companion object {
        private const val TAG = "RelayLan"
        const val TCP_PORT = 47471
        const val DISCOVERY_PORT = 47472
        const val MAX_WIRE_FRAME = 512 * 1024
        private const val BEACON_PREFIX = "RLY_LAN1:"
    }

    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
    private val _peers = MutableStateFlow<Set<MeshPeer>>(emptySet())
    override val peers: StateFlow<Set<MeshPeer>> = _peers.asStateFlow()
    private val _running = MutableStateFlow(false)
    override val running: StateFlow<Boolean> = _running.asStateFlow()
    private val _activeLinks = MutableStateFlow(0)
    val activeLinks: StateFlow<Int> = _activeLinks.asStateFlow()

    private val sockets = ConcurrentHashMap<String, Socket>()
    private val outgoing = ConcurrentHashMap<String, DataOutputStream>()
    private val seenAt = ConcurrentHashMap<String, Long>()
    private val outputsLock = Any()
    private val connecting = ConcurrentHashMap.newKeySet<String>()

    private var serverSocket: ServerSocket? = null
    private var udpSocket: DatagramSocket? = null
    private var multicastLock: WifiManager.MulticastLock? = null
    private var acceptJob: Job? = null
    private var recvJob: Job? = null
    private var beaconJob: Job? = null
    private var pruneJob: Job? = null

    override suspend fun start() {
        if (_running.value) return
        _running.value = true
        acquireMulticastLock()
        acceptJob = scope.launch { runTcpServer() }
        recvJob = scope.launch { runUdpReceiver() }
        beaconJob = scope.launch { runUdpBeacon() }
        pruneJob = scope.launch { pruneLoop() }
        Log.i(TAG, "LAN mesh transport started (TCP $TCP_PORT, UDP $DISCOVERY_PORT)")
    }

    override suspend fun stop() {
        _running.value = false
        acceptJob?.cancel(); acceptJob = null
        recvJob?.cancel(); recvJob = null
        beaconJob?.cancel(); beaconJob = null
        pruneJob?.cancel(); pruneJob = null
        runCatching { serverSocket?.close() }; serverSocket = null
        runCatching { udpSocket?.close() }; udpSocket = null
        synchronized(outputsLock) {
            outgoing.clear()
        }
        sockets.values.forEach { runCatching { it.close() } }
        sockets.clear()
        seenAt.clear()
        connecting.clear()
        _activeLinks.value = 0
        _peers.value = emptySet()
        releaseMulticastLock()
    }

    fun connectedPeerIds(): List<String> = sockets.keys.map { "lan:$it" }

    override suspend fun send(frames: List<OutboundPacket>) {
        if (frames.isEmpty() || sockets.isEmpty()) return
        withContext(Dispatchers.IO) {
            synchronized(outputsLock) {
                for (frame in frames) {
                    val bytes = frame.bytes
                    if (bytes.size > MAX_WIRE_FRAME) continue
                    val targets = frame.targetPeers.toSet()
                    val stale = mutableListOf<String>()
                    for ((key, output) in outgoing) {
                        if (targets.isNotEmpty() && "lan:$key" !in targets) continue
                        try {
                            output.writeInt(bytes.size)
                            output.write(bytes)
                            output.flush()
                        } catch (_: Exception) {
                            stale += key
                        }
                    }
                    stale.forEach { closePeer(it) }
                }
            }
        }
    }

    private suspend fun runTcpServer() {
        val server = runCatching {
            ServerSocket().apply {
                reuseAddress = true
                bind(InetSocketAddress(TCP_PORT))
            }
        }.getOrElse {
            Log.w(TAG, "TCP port $TCP_PORT unavailable (may be used by Wi-Fi Direct): ${it.message}")
            return
        }
        serverSocket = server
        while (scope.isActive && _running.value) {
            val socket = runCatching { server.accept() }.getOrNull() ?: break
            attachSocket(socket)
        }
    }

    private suspend fun runUdpReceiver() {
        val sock = runCatching {
            DatagramSocket(null).apply {
                reuseAddress = true
                broadcast = true
                bind(InetSocketAddress(DISCOVERY_PORT))
            }
        }.getOrElse {
            Log.w(TAG, "UDP discovery bind failed on $DISCOVERY_PORT: ${it.message}")
            return
        }
        udpSocket = sock
        val buf = ByteArray(1024)
        while (scope.isActive && _running.value) {
            val pkt = DatagramPacket(buf, buf.size)
            val ok = runCatching { sock.receive(pkt); true }.getOrDefault(false)
            if (!ok) {
                if (!_running.value) break
                delay(200)
                continue
            }
            val text = String(pkt.data, pkt.offset, pkt.length, Charsets.UTF_8)
            if (!text.startsWith(BEACON_PREFIX)) continue
            val json = runCatching { JSONObject(text.removePrefix(BEACON_PREFIX)) }.getOrNull() ?: continue
            val remoteId = json.optString("node_id")
            val nickname = json.optString("nickname").ifBlank { "Relay LAN" }
            val tcpPort = json.optInt("tcp_port", TCP_PORT)
            if (remoteId.isBlank() || tcpPort !in 1..65535) continue
            val localId = repository.identity.value?.userId ?: continue
            if (remoteId == localId) continue

            val host = pkt.address?.hostAddress ?: continue
            val key = "$host:$tcpPort"
            seenAt[key] = System.currentTimeMillis()
            upsertPeer(MeshPeer(id = key, label = "$nickname ($host)", kind = TransportKind.LAN))

            val alreadyConnected = sockets.keys.any { it.startsWith("$host:") }
            if (!alreadyConnected && localId < remoteId && connecting.add(key)) {
                scope.launch {
                    try {
                        connectPeer(host, tcpPort)
                    } finally {
                        delay(3_000)
                        connecting.remove(key)
                    }
                }
            }
        }
    }

    private suspend fun runUdpBeacon() {
        val sock = runCatching {
            DatagramSocket().apply { broadcast = true }
        }.getOrNull() ?: return
        try {
            while (scope.isActive && _running.value) {
                val id = repository.identity.value
                if (id != null) {
                    val body = JSONObject()
                        .put("node_id", id.userId)
                        .put("nickname", id.nickname)
                        .put("tcp_port", TCP_PORT)
                        .toString()
                    val payload = (BEACON_PREFIX + body).toByteArray(Charsets.UTF_8)
                    for (target in broadcastTargets()) {
                        runCatching {
                            sock.send(DatagramPacket(payload, payload.size, target, DISCOVERY_PORT))
                        }
                    }
                }
                delay(3_000)
            }
        } finally {
            runCatching { sock.close() }
        }
    }

    private fun connectPeer(host: String, port: Int) {
        val socket = runCatching {
            Socket().apply {
                connect(InetSocketAddress(host, port), 3_500)
            }
        }.getOrElse {
            Log.d(TAG, "LAN connect to $host:$port failed: ${it.message}")
            return
        }
        Log.i(TAG, "Connected to LAN peer $host:$port")
        attachSocket(socket)
    }

    private fun attachSocket(socket: Socket) {
        val host = socket.inetAddress?.hostAddress ?: return
        val key = "$host:${socket.port}"
        if (sockets.containsKey(key)) {
            runCatching { socket.close() }
            return
        }
        sockets[key] = socket
        seenAt[key] = System.currentTimeMillis()
        _activeLinks.value = sockets.size
        runCatching {
            socket.tcpNoDelay = true
            synchronized(outputsLock) {
                outgoing[key] = DataOutputStream(socket.getOutputStream())
            }
        }
        upsertPeer(MeshPeer(id = key, label = "LAN $host", kind = TransportKind.LAN))
        scope.launch { readLoop(key, socket) }
        scope.launch { repository.onLinkUp("lan:$key") }
    }

    private suspend fun readLoop(key: String, socket: Socket) {
        val input = runCatching { DataInputStream(socket.getInputStream()) }.getOrNull() ?: return
        try {
            while (scope.isActive && _running.value && !socket.isClosed) {
                val len = runCatching { input.readInt() }.getOrNull() ?: break
                if (len <= 0 || len > MAX_WIRE_FRAME) break
                val bytes = ByteArray(len)
                input.readFully(bytes)
                repository.onInbound("lan:$key", bytes)
                repository.collectEvents()
            }
        } catch (_: Exception) {
            // Peer disconnected cleanly or timed out.
        } finally {
            closePeer(key)
        }
    }

    private fun closePeer(key: String) {
        synchronized(outputsLock) { outgoing.remove(key) }
        sockets.remove(key)?.let { runCatching { it.close() } }
        _activeLinks.value = sockets.size
    }

    private fun upsertPeer(peer: MeshPeer) {
        val next = (_peers.value.filterNot { it.id == peer.id } + peer).toSet()
        _peers.value = next
    }

    private suspend fun pruneLoop() {
        while (scope.isActive && _running.value) {
            delay(15_000)
            val cutoff = System.currentTimeMillis() - 35_000
            _peers.value = _peers.value.filter { peer ->
                sockets.containsKey(peer.id) || (seenAt[peer.id] ?: 0L) >= cutoff
            }.toSet()
        }
    }

    private fun broadcastTargets(): List<InetAddress> {
        val targets = LinkedHashSet<InetAddress>()
        runCatching { targets.add(InetAddress.getByName("255.255.255.255")) }
        runCatching {
            val ifaces = NetworkInterface.getNetworkInterfaces() ?: return@runCatching
            while (ifaces.hasMoreElements()) {
                val nif = ifaces.nextElement()
                if (!nif.isUp || nif.isLoopback) continue
                for (ia in nif.interfaceAddresses) {
                    val bcast = ia.broadcast
                    if (bcast is Inet4Address) targets.add(bcast)
                }
            }
        }
        return targets.toList()
    }

    private fun acquireMulticastLock() {
        runCatching {
            val wifi = context.applicationContext.getSystemService(Context.WIFI_SERVICE) as? WifiManager
            multicastLock = wifi?.createMulticastLock("relay-lan-discovery")?.apply {
                setReferenceCounted(false)
                acquire()
            }
        }
    }

    private fun releaseMulticastLock() {
        runCatching {
            if (multicastLock?.isHeld == true) multicastLock?.release()
        }
        multicastLock = null
    }
}
