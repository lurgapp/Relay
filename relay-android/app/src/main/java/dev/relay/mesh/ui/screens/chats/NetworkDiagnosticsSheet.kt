package dev.relay.mesh.ui.screens.chats

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.Text
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import dev.relay.mesh.RelayRuntime
import dev.relay.mesh.transport.TransportKind
import dev.relay.mesh.ui.theme.LocalRelayColors
import dev.relay.mesh.util.formatBytes

@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun NetworkDiagnosticsSheet(
    nodeCount: Int,
    onDismiss: () -> Unit,
) {
    val colors = LocalRelayColors.current
    val coordinator = RelayRuntime.coordinator
    val repository = RelayRuntime.repository
    val sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true)
    val running by coordinator.running.collectAsStateWithLifecycle()
    val bleRunning by coordinator.ble.running.collectAsStateWithLifecycle()
    val bleLinks by coordinator.ble.activeLinks.collectAsStateWithLifecycle()
    val bleMtu by coordinator.ble.frameMtu.collectAsStateWithLifecycle()
    val wifiRunning by coordinator.wifi.running.collectAsStateWithLifecycle()
    val wifiConnected by coordinator.wifi.connected.collectAsStateWithLifecycle()
    val wifiLinks by coordinator.wifi.activeLinks.collectAsStateWithLifecycle()
    val lanRunning by coordinator.lan.running.collectAsStateWithLifecycle()
    val lanLinks by coordinator.lan.activeLinks.collectAsStateWithLifecycle()
    val peers by coordinator.peers.collectAsStateWithLifecycle()
    val stats by repository.stats.collectAsStateWithLifecycle()
    val blePeers = peers.count { it.kind == TransportKind.BLE }
    val wifiPeers = peers.count { it.kind == TransportKind.WIFI_DIRECT }
    val lanPeers = peers.count { it.kind == TransportKind.LAN }

    ModalBottomSheet(
        onDismissRequest = onDismiss,
        sheetState = sheetState,
        containerColor = colors.card,
        dragHandle = {
            Box(
                Modifier
                    .padding(top = 10.dp, bottom = 6.dp)
                    .size(width = 36.dp, height = 4.dp)
                    .clip(RoundedCornerShape(2.dp))
                    .background(colors.cardLine),
            )
        },
    ) {
        Column(
            Modifier
                .fillMaxWidth()
                .padding(start = 20.dp, end = 20.dp, bottom = 28.dp),
        ) {
            Text(
                "Диагностика эфира",
                style = MaterialTheme.typography.titleLarge,
                color = colors.text,
            )
            Text(
                "Состояние радиоканалов и транзитного буфера",
                style = MaterialTheme.typography.bodyMedium,
                color = colors.muted,
                modifier = Modifier.padding(top = 3.dp, bottom = 14.dp),
            )

            Column(
                Modifier
                    .fillMaxWidth()
                    .clip(RoundedCornerShape(16.dp))
                    .background(colors.surfaceAlt.copy(alpha = 0.55f))
                    .border(1.dp, colors.cardLine, RoundedCornerShape(16.dp)),
            ) {
                DiagRow(
                    label = "Mesh",
                    value = if (running) "активен" else "остановлен",
                    accent = running,
                )
                DiagDivider()
                DiagRow(
                    label = "Узлов в радиусе",
                    value = "$nodeCount • BLE $blePeers / Wi-Fi $wifiPeers / LAN $lanPeers",
                )
                DiagDivider()
                DiagRow(
                    label = "Локальная сеть (LAN)",
                    value = if (lanRunning) "${linkLabel(lanLinks)} • порт ${dev.relay.mesh.transport.LanTransport.TCP_PORT}" else "выключена",
                    accent = lanRunning,
                )
                DiagDivider()
                DiagRow(
                    label = "Bluetooth LE",
                    value = if (bleRunning) "${linkLabel(bleLinks)} • MTU $bleMtu Б" else "выключен",
                    accent = bleRunning,
                )
                DiagDivider()
                DiagRow(
                    label = "Wi-Fi Direct",
                    value = when {
                        !wifiRunning -> "выключен"
                        wifiConnected -> "подключено • ${linkLabel(wifiLinks)}"
                        else -> "ожидание • ${linkLabel(wifiLinks)}"
                    },
                    accent = wifiRunning,
                )
                DiagDivider()
                DiagRow(
                    label = "Транзитный буфер",
                    value = "${formatBytes(stats?.relayPoolBytes?.toLong() ?: 0L)} из ${
                        formatBytes(stats?.relayPoolQuotaBytes?.toLong() ?: 0L)
                    }",
                )
                DiagDivider()
                DiagRow(
                    label = "Очередь исходящих",
                    value = "${packetLabel(stats?.outboxPackets?.toInt() ?: 0)} • ${
                        stats?.relayPoolPackets ?: 0u
                    } в буфере",
                )
                DiagDivider()
                DiagRow(
                    label = "Активные сессии",
                    value = (stats?.activeSessions ?: 0u).toString(),
                )
                DiagDivider()
                DiagRow(
                    label = "Адаптивный PoW",
                    value = "${stats?.powDifficultyBits ?: 14u} бит • транзит ${stats?.transitPowDifficultyBits ?: 14u} бит",
                    accent = (stats?.transitPowDifficultyBits ?: 14u) > (stats?.powDifficultyBits ?: 14u),
                )
                DiagDivider()
                DiagRow(
                    label = "Хранилище ключей",
                    value = repository.hardwareSecurityBackend(),
                    accent = true,
                )
            }

            Text(
                "Данные обновляются в реальном времени. Транзитный буфер хранит только чужие зашифрованные пакеты.",
                style = MaterialTheme.typography.labelSmall,
                color = colors.muted,
                modifier = Modifier.padding(top = 12.dp, bottom = 16.dp),
            )
            Button(
                onClick = onDismiss,
                shape = RoundedCornerShape(13.dp),
                colors = ButtonDefaults.buttonColors(containerColor = colors.accent, contentColor = Color.White),
                modifier = Modifier.fillMaxWidth().height(48.dp),
            ) {
                Text("Понятно", fontWeight = FontWeight.SemiBold)
            }
        }
    }
}

@Composable
private fun DiagRow(label: String, value: String, accent: Boolean? = null) {
    val colors = LocalRelayColors.current
    Row(
        Modifier.fillMaxWidth().padding(horizontal = 14.dp, vertical = 11.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Text(
            label,
            style = MaterialTheme.typography.bodyMedium,
            color = colors.text,
            modifier = Modifier.weight(1f),
        )
        if (accent != null) {
            Box(
                Modifier
                    .padding(end = 7.dp)
                    .size(6.dp)
                    .clip(CircleShape)
                    .background(if (accent) colors.online else colors.muted),
            )
        }
        Text(
            value,
            style = MaterialTheme.typography.labelSmall,
            color = if (accent == true) colors.accent else colors.muted,
            textAlign = TextAlign.End,
            modifier = Modifier.weight(1.05f),
        )
    }
}

@Composable
private fun DiagDivider() {
    Box(Modifier.fillMaxWidth().height(1.dp).background(LocalRelayColors.current.cardLine.copy(alpha = 0.8f)))
}

internal fun nodeLabel(count: Int): String = "$count ${nodeWord(count)} рядом"

internal fun radiusLabel(count: Int): String = "$count ${nodeWord(count)} в радиусе 2 прыжков"

internal fun nodeWord(count: Int): String {
    val mod10 = count % 10
    val mod100 = count % 100
    return when {
        mod10 == 1 && mod100 != 11 -> "узел"
        mod10 in 2..4 && mod100 !in 12..14 -> "узла"
        else -> "узлов"
    }
}

internal fun linkLabel(count: Int): String = "$count ${linkWord(count)}"

internal fun linkWord(count: Int): String {
    val mod10 = count % 10
    val mod100 = count % 100
    return when {
        mod10 == 1 && mod100 != 11 -> "линк"
        mod10 in 2..4 && mod100 !in 12..14 -> "линка"
        else -> "линков"
    }
}

internal fun packetLabel(count: Int): String {
    val mod10 = count % 10
    val mod100 = count % 100
    val word = when {
        mod10 == 1 && mod100 != 11 -> "пакет"
        mod10 in 2..4 && mod100 !in 12..14 -> "пакета"
        else -> "пакетов"
    }
    return "$count $word"
}
