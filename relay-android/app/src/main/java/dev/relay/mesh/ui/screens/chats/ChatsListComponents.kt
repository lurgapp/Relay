package dev.relay.mesh.ui.screens.chats

import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.spring
import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsPressedAsState
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.Campaign
import androidx.compose.material.icons.rounded.ChevronRight
import androidx.compose.material.icons.rounded.GroupAdd
import androidx.compose.material.icons.rounded.Groups
import androidx.compose.material.icons.rounded.QrCode2
import androidx.compose.material.icons.rounded.QrCodeScanner
import androidx.compose.material.icons.rounded.Settings
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import dev.relay.mesh.core.ChatKind
import dev.relay.mesh.core.ChatSummary
import dev.relay.mesh.ui.components.LocalPulseDot
import dev.relay.mesh.ui.components.MeshAvatar
import dev.relay.mesh.ui.theme.LocalRelayColors
import dev.relay.mesh.util.formatChatTime

@Composable
internal fun ChatsHeader(
    active: Boolean,
    nodeCount: Int,
    onStatus: () -> Unit,
    onCreateGroup: () -> Unit,
    onMyQr: () -> Unit,
    onSettings: () -> Unit,
) {
    val colors = LocalRelayColors.current
    Column(
        Modifier
            .fillMaxWidth()
            .padding(start = 20.dp, end = 14.dp, top = 10.dp, bottom = 8.dp),
    ) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Text(
                "Relay",
                fontSize = 31.sp,
                fontWeight = FontWeight.Bold,
                letterSpacing = (-1).sp,
                color = colors.text,
            )
            Spacer(Modifier.weight(1f))
            HeaderAction(
                icon = Icons.Rounded.GroupAdd,
                description = "Создать группу",
                onClick = onCreateGroup,
            )
            Spacer(Modifier.width(8.dp))
            HeaderAction(
                icon = Icons.Rounded.QrCode2,
                description = "Мой QR",
                onClick = onMyQr,
            )
            Spacer(Modifier.width(8.dp))
            HeaderAction(
                icon = Icons.Rounded.Settings,
                description = "Настройки",
                onClick = onSettings,
            )
        }
        Spacer(Modifier.height(9.dp))
        Row(
            Modifier
                .clip(RoundedCornerShape(999.dp))
                .background(colors.card)
                .border(1.dp, colors.cardLine, RoundedCornerShape(999.dp))
                .clickable(onClick = onStatus)
                .padding(start = 11.dp, end = 8.dp, top = 7.dp, bottom = 7.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            LocalPulseDot(active = active, color = if (active) colors.online else colors.muted)
            Spacer(Modifier.width(7.dp))
            Text(
                text = if (active) "Mesh активен • ${nodeLabel(nodeCount)}" else "Mesh в ожидании • ${nodeLabel(nodeCount)}",
                style = MaterialTheme.typography.labelMedium,
                color = if (active) colors.accent else colors.muted,
                fontWeight = FontWeight.SemiBold,
            )
            Spacer(Modifier.width(2.dp))
            Icon(
                Icons.Rounded.ChevronRight,
                contentDescription = "Диагностика эфира",
                tint = colors.muted,
                modifier = Modifier.size(16.dp),
            )
        }
    }
}

@Composable
internal fun HeaderAction(
    icon: ImageVector,
    description: String,
    onClick: () -> Unit,
) {
    val colors = LocalRelayColors.current
    Box(
        Modifier
            .size(42.dp)
            .clip(CircleShape)
            .background(colors.card)
            .border(1.dp, colors.cardLine, CircleShape)
            .clickable(onClick = onClick),
        contentAlignment = Alignment.Center,
    ) {
        Icon(icon, contentDescription = description, tint = colors.accent, modifier = Modifier.size(20.dp))
    }
}

@Composable
internal fun PermissionBanner(modifier: Modifier = Modifier, onClick: () -> Unit) {
    val colors = LocalRelayColors.current
    Row(
        modifier
            .fillMaxWidth()
            .clip(RoundedCornerShape(13.dp))
            .background(colors.accentSoft)
            .clickable(onClick = onClick)
            .padding(horizontal = 14.dp, vertical = 10.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Text(
            text = "Разрешите Bluetooth и Wi-Fi, чтобы выйти в эфир",
            color = colors.accent,
            style = MaterialTheme.typography.labelSmall,
        )
    }
}

@OptIn(ExperimentalFoundationApi::class)
@Composable
internal fun ChatRow(
    chat: ChatSummary,
    onClick: () -> Unit,
    onLongClick: () -> Unit,
) {
    val colors = LocalRelayColors.current
    val interaction = remember { MutableInteractionSource() }
    val pressed by interaction.collectIsPressedAsState()
    val shape = RoundedCornerShape(16.dp)
    val unread = chat.unreadCount > 0u
    Row(
        Modifier
            .fillMaxWidth()
            .clip(shape)
            .background(if (pressed) colors.surfaceAlt else colors.card)
            .border(1.dp, colors.cardLine, shape)
            .combinedClickable(
                interactionSource = interaction,
                indication = null,
                onClick = onClick,
                onLongClick = onLongClick,
            )
            .padding(horizontal = 13.dp, vertical = 11.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        if (chat.kind == ChatKind.BROADCAST) {
            Box(
                Modifier.size(50.dp).clip(CircleShape).background(colors.accent),
                contentAlignment = Alignment.Center,
            ) {
                Icon(Icons.Rounded.Campaign, contentDescription = null, tint = Color.White, modifier = Modifier.size(25.dp))
            }
        } else {
            MeshAvatar(name = chat.title, id = chat.id, size = 50.dp)
        }
        Spacer(Modifier.width(12.dp))
        Column(Modifier.weight(1f)) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                if (chat.kind == ChatKind.GROUP) {
                    Icon(
                        Icons.Rounded.Groups,
                        contentDescription = "Группа",
                        tint = colors.accent,
                        modifier = Modifier.size(16.dp),
                    )
                    Spacer(Modifier.width(5.dp))
                }
                Text(
                    text = chat.title,
                    style = MaterialTheme.typography.titleMedium,
                    color = colors.text,
                    fontWeight = FontWeight.SemiBold,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                    modifier = Modifier.weight(1f),
                )
                if (chat.kind == ChatKind.GROUP) {
                    Spacer(Modifier.width(6.dp))
                    Box(
                        Modifier
                            .clip(RoundedCornerShape(6.dp))
                            .background(colors.accentSoft)
                            .padding(horizontal = 6.dp, vertical = 2.dp),
                    ) {
                        Text(
                            "ГРУППА",
                            style = MaterialTheme.typography.labelSmall.copy(fontSize = 9.sp),
                            color = colors.accent,
                            fontWeight = FontWeight.Bold,
                            letterSpacing = 0.4.sp,
                        )
                    }
                }
                Spacer(Modifier.width(8.dp))
                Text(
                    text = formatChatTime(chat.lastMessageAtMs),
                    style = MaterialTheme.typography.labelSmall,
                    color = if (unread) colors.accent else colors.muted,
                )
            }
            Spacer(Modifier.height(3.dp))
            Row(verticalAlignment = Alignment.CenterVertically) {
                Text(
                    text = chat.lastMessagePreview.ifBlank {
                        when (chat.kind) {
                            ChatKind.BROADCAST -> "TTL 2 прыжка"
                            ChatKind.GROUP -> "Рядом: ${chat.nearbyMemberCount} • Приватная группа"
                            ChatKind.DIRECT -> "Личный E2EE-чат"
                        }
                    },
                    style = MaterialTheme.typography.bodyMedium,
                    color = colors.muted,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                    modifier = Modifier.weight(1f),
                )
                if (unread) {
                    Spacer(Modifier.width(8.dp))
                    Box(
                        Modifier
                            .clip(RoundedCornerShape(999.dp))
                            .background(colors.accent)
                            .padding(horizontal = 7.dp, vertical = 2.dp),
                    ) {
                        Text(
                            if (chat.unreadCount > 99u) "99+" else chat.unreadCount.toString(),
                            color = Color.White,
                            style = MaterialTheme.typography.labelSmall,
                            fontWeight = FontWeight.Bold,
                        )
                    }
                }
            }
        }
    }
}

@Composable
internal fun ScanFab(onClick: () -> Unit, modifier: Modifier = Modifier) {
    val colors = LocalRelayColors.current
    val interaction = remember { MutableInteractionSource() }
    val pressed by interaction.collectIsPressedAsState()
    val scale by animateFloatAsState(if (pressed) 0.9f else 1f, spring(dampingRatio = 0.6f), label = "fab-scale")
    Box(
        modifier
            .size(56.dp)
            .graphicsLayer { scaleX = scale; scaleY = scale }
            .clip(CircleShape)
            .background(colors.accent)
            .border(1.dp, Color.White.copy(alpha = 0.16f), CircleShape)
            .clickable(interactionSource = interaction, indication = null, onClick = onClick),
        contentAlignment = Alignment.Center,
    ) {
        Icon(Icons.Rounded.QrCodeScanner, contentDescription = "Сканировать QR собеседника", tint = Color.White, modifier = Modifier.size(24.dp))
    }
}
