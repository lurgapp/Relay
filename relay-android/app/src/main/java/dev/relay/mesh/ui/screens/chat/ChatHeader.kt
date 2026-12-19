package dev.relay.mesh.ui.screens.chat

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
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
import androidx.compose.material.icons.rounded.ArrowBack
import androidx.compose.material.icons.rounded.Campaign
import androidx.compose.material.icons.rounded.Groups
import androidx.compose.material.icons.rounded.Lock
import androidx.compose.material.icons.rounded.Mic
import androidx.compose.material.icons.rounded.MoreVert
import androidx.compose.material.icons.rounded.QrCode2
import androidx.compose.material.icons.rounded.Timer
import androidx.compose.material.icons.rounded.Verified
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import dev.relay.mesh.core.ChatKind
import dev.relay.mesh.core.ChatSummary
import dev.relay.mesh.core.Contact
import dev.relay.mesh.ui.components.LocalPulseDot
import dev.relay.mesh.ui.components.MeshAvatar
import dev.relay.mesh.ui.components.formatAutoDeleteShort
import dev.relay.mesh.ui.screens.chats.nodeWord
import dev.relay.mesh.ui.theme.LocalRelayColors
import dev.relay.mesh.util.Haptics

@Composable
internal fun ChatHeader(
    chat: ChatSummary?,
    peerCount: Int,
    supportsDisappearing: Boolean = true,
    onBack: () -> Unit,
    onInfo: () -> Unit,
    onGroupQr: () -> Unit,
    onAutoDelete: () -> Unit,
    onLeaveGroup: () -> Unit,
    onDelete: () -> Unit,
) {
    val colors = LocalRelayColors.current
    val view = LocalView.current
    val kind = chat?.kind ?: ChatKind.DIRECT
    val nearbyMembers = (chat?.nearbyMemberCount ?: 0u).toInt()
    var menuExpanded by remember { mutableStateOf(false) }
    Row(
        Modifier
            .fillMaxWidth()
            .height(54.dp)
            .background(colors.surface)
            .border(0.5.dp, colors.line)
            .padding(horizontal = 6.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        IconButton(onClick = { Haptics.tick(view); onBack() }) {
            Icon(Icons.Rounded.ArrowBack, contentDescription = "Назад", tint = colors.accent)
        }
        if (kind == ChatKind.BROADCAST) {
            Box(Modifier.size(38.dp).clip(CircleShape).background(colors.accent), contentAlignment = Alignment.Center) {
                Icon(Icons.Rounded.Campaign, contentDescription = null, tint = Color.White, modifier = Modifier.size(20.dp))
            }
        } else {
            MeshAvatar(name = chat?.title ?: "Relay", id = chat?.id ?: "chat", size = 38.dp)
        }
        Spacer(Modifier.width(10.dp))
        Column(Modifier.weight(1f).clickable(onClick = onInfo)) {
            Text(
                text = chat?.title ?: "Чат",
                style = MaterialTheme.typography.titleMedium,
                color = colors.text,
                fontWeight = FontWeight.SemiBold,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
            Row(verticalAlignment = Alignment.CenterVertically) {
                if (kind == ChatKind.BROADCAST || kind == ChatKind.GROUP) {
                    val dotActive = if (kind == ChatKind.BROADCAST) peerCount > 0 else nearbyMembers > 0
                    LocalPulseDot(active = dotActive, color = if (dotActive) colors.online else colors.muted)
                    Spacer(Modifier.width(5.dp))
                }
                Text(
                    text = when (kind) {
                        ChatKind.BROADCAST -> "$peerCount ${nodeWord(peerCount)} • радиус 2 прыжка"
                        ChatKind.GROUP -> "${participantLabel(nearbyMembers)} рядом"
                        ChatKind.DIRECT -> if (peerCount > 0) "личный чат • $peerCount ${nodeWord(peerCount)} рядом" else "ожидание узлов рядом"
                    },
                    style = MaterialTheme.typography.labelSmall,
                    color = if ((kind == ChatKind.GROUP && nearbyMembers == 0) || (kind == ChatKind.DIRECT && peerCount == 0)) colors.muted else colors.accent,
                )
            }
        }
        if (kind == ChatKind.GROUP) {
            IconButton(onClick = { Haptics.click(view); onGroupQr() }) {
                Icon(
                    Icons.Rounded.QrCode2,
                    contentDescription = "QR-код группы",
                    tint = colors.accent,
                    modifier = Modifier.size(22.dp),
                )
            }
        } else {
            SecurityBadge(kind)
        }
        formatAutoDeleteShort(chat?.autoDeleteSec)?.let { shortTimer ->
            Row(
                Modifier
                    .padding(start = 6.dp)
                    .clip(RoundedCornerShape(999.dp))
                    .background(colors.accentSoft)
                    .clickable { Haptics.click(view); onAutoDelete() }
                    .padding(horizontal = 7.dp, vertical = 3.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(3.dp),
            ) {
                Icon(
                    Icons.Rounded.Timer,
                    contentDescription = "Автоудаление",
                    tint = colors.accent,
                    modifier = Modifier.size(12.dp),
                )
                Text(
                    shortTimer,
                    style = MaterialTheme.typography.labelSmall,
                    color = colors.accent,
                    fontWeight = FontWeight.Bold,
                )
            }
        }
        if (kind != ChatKind.BROADCAST) {
            Box {
                IconButton(onClick = { Haptics.click(view); menuExpanded = true }) {
                    Icon(
                        Icons.Rounded.MoreVert,
                        contentDescription = "Меню чата",
                        tint = colors.muted,
                        modifier = Modifier.size(20.dp),
                    )
                }
                DropdownMenu(
                    expanded = menuExpanded,
                    onDismissRequest = { menuExpanded = false },
                    containerColor = colors.surface,
                ) {
                    DropdownMenuItem(
                        text = { Text("Информация", color = colors.text) },
                        onClick = {
                            menuExpanded = false
                            onInfo()
                        },
                    )
                    DropdownMenuItem(
                        enabled = supportsDisappearing,
                        text = {
                            Column {
                                Text(
                                    "Автоудаление сообщений",
                                    color = if (supportsDisappearing) colors.text else colors.muted,
                                )
                                if (!supportsDisappearing) {
                                    Text(
                                        "Собеседник использует старую версию Relay",
                                        style = MaterialTheme.typography.labelSmall,
                                        color = colors.muted,
                                    )
                                }
                            }
                        },
                        onClick = {
                            menuExpanded = false
                            onAutoDelete()
                        },
                    )
                    if (kind == ChatKind.GROUP) {
                        DropdownMenuItem(
                            text = { Text("QR-код группы", color = colors.text) },
                            onClick = {
                                menuExpanded = false
                                onGroupQr()
                            },
                        )
                        DropdownMenuItem(
                            text = {
                                Text(
                                    "Покинуть группу",
                                    color = if (chat?.canDelete == true) colors.text else colors.danger,
                                )
                            },
                            onClick = {
                                menuExpanded = false
                                onLeaveGroup()
                            },
                        )
                    }
                    if (chat?.canDelete == true) {
                        DropdownMenuItem(
                            text = {
                                Text(
                                    if (kind == ChatKind.GROUP) "Удалить группу" else "Удалить чат",
                                    color = colors.danger,
                                )
                            },
                            onClick = {
                                menuExpanded = false
                                onDelete()
                            },
                        )
                    }
                }
            }
        } else {
            Spacer(Modifier.width(10.dp))
        }
    }
}

@Composable
internal fun ContactKeyWarningBanner(
    directContact: Contact,
    onVerifyClick: () -> Unit,
) {
    val colors = LocalRelayColors.current
    Row(
        Modifier
            .fillMaxWidth()
            .background(colors.danger.copy(alpha = 0.14f))
            .border(0.5.dp, colors.danger.copy(alpha = 0.4f))
            .padding(horizontal = 12.dp, vertical = 8.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        Text(
            text = if (directContact.revoked) {
                "⚠️ Ключ контакта отозван. Требуется повторная проверка по QR."
            } else {
                "⚠️ Ключ собеседника изменился. Проверьте QR-код."
            },
            style = MaterialTheme.typography.labelSmall,
            color = colors.danger,
            modifier = Modifier.weight(1f),
        )
        TextButton(
            onClick = onVerifyClick,
        ) {
            Text("Проверить", color = colors.accent, fontWeight = FontWeight.SemiBold)
        }
    }
}

internal fun participantLabel(count: Int): String {
    val mod10 = count % 10
    val mod100 = count % 100
    val word = when {
        mod10 == 1 && mod100 != 11 -> "участник"
        mod10 in 2..4 && mod100 !in 12..14 -> "участника"
        else -> "участников"
    }
    return "$count $word"
}

@Composable
internal fun SecurityBadge(kind: ChatKind) {
    val colors = LocalRelayColors.current
    val (label, icon) = when (kind) {
        ChatKind.BROADCAST -> "SIGNED" to Icons.Rounded.Verified
        ChatKind.GROUP -> "SENDER KEY" to Icons.Rounded.Groups
        ChatKind.DIRECT -> "E2EE" to Icons.Rounded.Lock
    }
    Row(
        Modifier
            .clip(RoundedCornerShape(999.dp))
            .background(colors.surfaceAlt)
            .border(1.dp, colors.line, RoundedCornerShape(999.dp))
            .padding(horizontal = 8.dp, vertical = 4.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(4.dp),
    ) {
        Icon(
            icon,
            contentDescription = null,
            tint = if (kind == ChatKind.DIRECT) colors.online else colors.accent,
            modifier = Modifier.size(11.dp),
        )
        Text(
            label,
            style = MaterialTheme.typography.labelSmall,
            color = if (kind == ChatKind.DIRECT) colors.online else colors.accent,
            fontWeight = FontWeight.Bold,
            letterSpacing = 0.4.sp,
        )
    }
}

@Composable
internal fun DatePill() {
    val colors = LocalRelayColors.current
    Box(Modifier.fillMaxWidth(), contentAlignment = Alignment.Center) {
        Text(
            "Сегодня • Офлайн mesh-сеть",
            style = MaterialTheme.typography.labelSmall,
            color = colors.muted,
            modifier = Modifier
                .padding(vertical = 6.dp)
                .clip(RoundedCornerShape(999.dp))
                .background(colors.surface.copy(alpha = 0.8f))
                .padding(horizontal = 11.dp, vertical = 3.dp),
        )
    }
}

@Composable
internal fun EmptyChat(kind: ChatKind) {
    val colors = LocalRelayColors.current
    Column(Modifier.fillMaxSize(), horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.Center) {
        Box(Modifier.size(64.dp).clip(CircleShape).background(colors.accent.copy(alpha = 0.12f)), contentAlignment = Alignment.Center) {
            Icon(
                if (kind == ChatKind.BROADCAST) Icons.Rounded.Campaign else Icons.Rounded.Mic,
                contentDescription = null,
                tint = colors.accent,
                modifier = Modifier.size(28.dp),
            )
        }
        Spacer(Modifier.height(12.dp))
        Text(
            when (kind) {
                ChatKind.BROADCAST -> "Локальный эфир"
                ChatKind.GROUP -> "Групповой чат"
                else -> "Сквозное шифрование"
            },
            style = MaterialTheme.typography.titleMedium,
            color = colors.text,
        )
        Text(
            when (kind) {
                ChatKind.BROADCAST -> "TTL 2 прыжка · без друзей"
                ChatKind.GROUP -> "Sender Keys"
                else -> "Noise XX · E2EE"
            },
            style = MaterialTheme.typography.labelSmall,
            color = colors.muted,
            modifier = Modifier.padding(top = 4.dp),
        )
    }
}

@Composable
internal fun InfoRow(label: String, value: String) {
    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
        Text(label, color = LocalRelayColors.current.muted, style = MaterialTheme.typography.bodyMedium)
        Text(value, color = LocalRelayColors.current.text, style = MaterialTheme.typography.bodyMedium)
    }
}
