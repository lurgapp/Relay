package dev.relay.mesh.ui.screens.chats

import android.graphics.Bitmap
import android.widget.Toast
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsPressedAsState
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.ChevronRight
import androidx.compose.material.icons.rounded.GraphicEq
import androidx.compose.material.icons.rounded.QrCode2
import androidx.compose.material.icons.rounded.QrCodeScanner
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.Text
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.platform.LocalClipboardManager
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import dev.relay.mesh.RelayRuntime
import dev.relay.mesh.core.ChatSummary
import dev.relay.mesh.ui.components.LocalPulseDot
import dev.relay.mesh.ui.theme.LocalRelayColors
import dev.relay.mesh.util.Haptics
import dev.relay.mesh.util.formatChatTime
import dev.relay.mesh.util.generateQrBitmap
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

@Composable
internal fun NearbyCard(
    chat: ChatSummary?,
    nodeCount: Int,
    modifier: Modifier = Modifier,
    onClick: () -> Unit,
) {
    val colors = LocalRelayColors.current
    val interaction = remember { MutableInteractionSource() }
    val pressed by interaction.collectIsPressedAsState()
    val shape = RoundedCornerShape(18.dp)
    Column(
        modifier
            .fillMaxWidth()
            .clip(shape)
            .background(if (pressed) colors.surfaceAlt else colors.card)
            .border(1.dp, colors.cardLine, shape)
            .clickable(interactionSource = interaction, indication = null, onClick = onClick)
            .padding(15.dp),
    ) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Box(
                Modifier
                    .size(46.dp)
                    .clip(RoundedCornerShape(14.dp))
                    .background(colors.accentSoft),
                contentAlignment = Alignment.Center,
            ) {
                Icon(
                    Icons.Rounded.GraphicEq,
                    contentDescription = null,
                    tint = colors.accent,
                    modifier = Modifier.size(23.dp),
                )
            }
            Spacer(Modifier.width(12.dp))
            Column(Modifier.weight(1f)) {
                Text(
                    "Локальный эфир (Рядом)",
                    style = MaterialTheme.typography.titleMedium,
                    color = colors.text,
                    fontWeight = FontWeight.SemiBold,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
                Row(
                    Modifier.padding(top = 4.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    LocalPulseDot(active = nodeCount > 0, color = if (nodeCount > 0) colors.online else colors.muted)
                    Spacer(Modifier.width(6.dp))
                    Text(
                        "${radiusLabel(nodeCount)}",
                        style = MaterialTheme.typography.labelSmall,
                        color = if (nodeCount > 0) colors.accent else colors.muted,
                    )
                }
            }
            Icon(
                Icons.Rounded.ChevronRight,
                contentDescription = "Открыть канал",
                tint = colors.muted,
                modifier = Modifier.size(20.dp),
            )
        }
        Spacer(Modifier.height(12.dp))
        Box(Modifier.fillMaxWidth().height(1.dp).background(colors.cardLine))
        Spacer(Modifier.height(10.dp))
        Row(verticalAlignment = Alignment.CenterVertically) {
            Text(
                text = chat?.lastMessagePreview?.takeIf { it.isNotBlank() }
                    ?: "Пока тихо. Отправьте первую передачу в эфир.",
                style = MaterialTheme.typography.bodyMedium,
                color = if (chat?.lastMessagePreview.isNullOrBlank()) colors.muted.copy(alpha = 0.85f) else colors.text.copy(alpha = 0.82f),
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
                modifier = Modifier.weight(1f),
            )
            val stamp = chat?.lastMessageAtMs ?: 0L
            if (stamp > 0) {
                Spacer(Modifier.width(10.dp))
                Text(
                    formatChatTime(stamp),
                    style = MaterialTheme.typography.labelSmall,
                    color = colors.muted,
                )
            }
            val unread = chat?.unreadCount ?: 0u
            if (unread > 0u) {
                Spacer(Modifier.width(8.dp))
                Box(
                    Modifier
                        .clip(RoundedCornerShape(999.dp))
                        .background(colors.accent)
                        .padding(horizontal = 7.dp, vertical = 2.dp),
                ) {
                    Text(
                        if (unread > 99u) "99+" else unread.toString(),
                        color = Color.White,
                        style = MaterialTheme.typography.labelSmall,
                        fontWeight = FontWeight.Bold,
                    )
                }
            }
        }
    }
}

@Composable
internal fun EmptyPersonalChats(onScan: () -> Unit, modifier: Modifier = Modifier) {
    val colors = LocalRelayColors.current
    Box(modifier, contentAlignment = Alignment.Center) {
        Column(
            Modifier
                .padding(horizontal = 28.dp, vertical = 16.dp)
                .fillMaxWidth()
                .clip(RoundedCornerShape(22.dp))
                .background(colors.card)
                .border(1.dp, colors.cardLine, RoundedCornerShape(22.dp))
                .padding(horizontal = 24.dp, vertical = 26.dp),
            horizontalAlignment = Alignment.CenterHorizontally,
        ) {
            Box(
                Modifier
                    .size(78.dp)
                    .clip(CircleShape)
                    .background(colors.accentSoft),
                contentAlignment = Alignment.Center,
            ) {
                Canvas(Modifier.matchParentSize()) {
                    val centerPoint = center
                    val base = size.minDimension / 2f
                    repeat(3) { ring ->
                        drawCircle(
                            color = colors.accent.copy(alpha = 0.22f),
                            radius = base * (0.36f + ring * 0.19f),
                            center = centerPoint,
                            style = Stroke(width = 1.dp.toPx()),
                        )
                    }
                }
                Icon(
                    Icons.Rounded.QrCode2,
                    contentDescription = null,
                    tint = colors.accent,
                    modifier = Modifier.size(30.dp),
                )
            }
            Spacer(Modifier.height(16.dp))
            Text(
                "Нет личных чатов",
                style = MaterialTheme.typography.titleMedium,
                color = colors.text,
                fontWeight = FontWeight.SemiBold,
            )
            Text(
                "Добавьте собеседника по QR-коду, чтобы общаться с E2EE-шифрованием без интернета.",
                style = MaterialTheme.typography.bodyMedium,
                color = colors.muted,
                textAlign = TextAlign.Center,
                modifier = Modifier.padding(top = 7.dp, bottom = 18.dp),
            )
            Button(
                onClick = onScan,
                shape = RoundedCornerShape(13.dp),
                colors = ButtonDefaults.buttonColors(
                    containerColor = colors.accent,
                    contentColor = Color.White,
                ),
                contentPadding = PaddingValues(horizontal = 18.dp, vertical = 11.dp),
            ) {
                Icon(
                    Icons.Rounded.QrCodeScanner,
                    contentDescription = null,
                    modifier = Modifier.size(18.dp),
                )
                Spacer(Modifier.width(8.dp))
                Text("Сканировать QR", fontWeight = FontWeight.SemiBold)
            }
        }
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun MyQrSheet(
    nickname: String?,
    userId: String?,
    onDismiss: () -> Unit,
) {
    val repository = RelayRuntime.repository
    val context = LocalContext.current
    val view = LocalView.current
    val colors = LocalRelayColors.current
    val sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true)
    val scope = rememberCoroutineScope()
    val clipboard = LocalClipboardManager.current
    var qr by remember { mutableStateOf<Bitmap?>(null) }
    var fingerprint by remember { mutableStateOf("") }
    var payload by remember { mutableStateOf("") }
    LaunchedEffect(userId) {
        runCatching {
            payload = withContext(Dispatchers.IO) { repository.qrPayload() }
            fingerprint = withContext(Dispatchers.IO) { repository.fingerprint() }
            qr = withContext(Dispatchers.IO) { generateQrBitmap(payload, 720) }
        }
    }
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
                .padding(start = 24.dp, end = 24.dp, bottom = 28.dp),
            horizontalAlignment = Alignment.CenterHorizontally,
        ) {
            Text(
                text = nickname ?: "Мой QR-код",
                style = MaterialTheme.typography.titleLarge,
                color = colors.text,
                modifier = Modifier.padding(top = 4.dp),
            )
            Text(
                text = "Покажите этот код собеседнику для обмена ключами",
                style = MaterialTheme.typography.bodyMedium,
                color = colors.muted,
                textAlign = TextAlign.Center,
                modifier = Modifier.padding(top = 3.dp, bottom = 14.dp),
            )
            QRPlate(qr = qr)
            Spacer(Modifier.height(14.dp))
            val cleanFp = fingerprint.filter { it.isLetterOrDigit() }.lowercase()
            val shortFp = if (cleanFp.length >= 12) {
                "ed25519: ${cleanFp.take(8)}...${cleanFp.takeLast(6)}"
            } else "ed25519: …"
            Text(
                text = shortFp,
                style = MaterialTheme.typography.labelSmall.copy(fontFamily = FontFamily.Monospace),
                color = colors.muted,
                modifier = Modifier
                    .clip(RoundedCornerShape(9.dp))
                    .background(colors.surfaceAlt)
                    .clickable {
                        clipboard.setText(AnnotatedString(cleanFp))
                        Haptics.tick(view)
                        Toast.makeText(context, "Отпечаток скопирован", Toast.LENGTH_SHORT).show()
                    }
                    .padding(horizontal = 12.dp, vertical = 7.dp),
            )
            Spacer(Modifier.height(18.dp))
            Button(
                onClick = { scope.launch { sheetState.hide() }.invokeOnCompletion { onDismiss() } },
                shape = RoundedCornerShape(13.dp),
                colors = ButtonDefaults.buttonColors(
                    containerColor = colors.accent,
                    contentColor = Color.White,
                ),
                modifier = Modifier.fillMaxWidth().height(48.dp),
            ) {
                Text("Закрыть", fontWeight = FontWeight.SemiBold)
            }
        }
    }
}

@Composable
internal fun QRPlate(qr: Bitmap?) {
    val colors = LocalRelayColors.current
    Box(
        Modifier
            .size(198.dp)
            .clip(RoundedCornerShape(20.dp))
            .background(Color.White)
            .border(1.dp, colors.cardLine, RoundedCornerShape(20.dp))
            .padding(14.dp),
        contentAlignment = Alignment.Center,
    ) {
        qr?.let {
            Image(
                bitmap = it.asImageBitmap(),
                contentDescription = "QR идентичности Relay",
                modifier = Modifier.fillMaxSize(),
            )
        }
    }
}
