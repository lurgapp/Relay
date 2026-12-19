package dev.relay.mesh.transport

import dev.relay.mesh.core.OutboundPacket
import kotlinx.coroutines.flow.StateFlow

enum class TransportKind { BLE, WIFI_DIRECT, LAN }

data class MeshPeer(
    val id: String,
    val label: String,
    val kind: TransportKind,
    val rssi: Int = 0,
)

interface MeshTransport {
    val peers: StateFlow<Set<MeshPeer>>
    val running: StateFlow<Boolean>

    suspend fun start()
    suspend fun stop()

    /** Called by the coordinator with frames already sized for this link. */
    suspend fun send(frames: List<OutboundPacket>)
}
