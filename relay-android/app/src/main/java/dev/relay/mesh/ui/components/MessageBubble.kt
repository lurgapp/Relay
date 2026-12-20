package dev.relay.mesh.ui.components

import android.graphics.BitmapFactory
import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.core.tween
import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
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
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.Description
import androidx.compose.material.icons.rounded.PlayArrow
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalClipboardManager
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import coil.compose.AsyncImage
import dev.relay.mesh.core.MediaType
import dev.relay.mesh.core.Message
import dev.relay.mesh.core.MessageKind
import dev.relay.mesh.core.MessageStatus
import dev.relay.mesh.ui.theme.LocalRelayColors
import dev.relay.mesh.util.Haptics
import dev.relay.mesh.util.formatBytes
import dev.relay.mesh.util.formatClock
import java.io.File

private val senderPalette = listOf(
    Color(0xFF2AAE9B),
    Color(0xFF7A6BFF),
    Color(0xFFE07B39),
    Color(0xFF3E8EE0),
    Color(0xFFD65CB2),
    Color(0xFF6B9E2E),
)

@OptIn(ExperimentalFoundationApi::class)
@Composable
fun MessageBubble(
    message: Message,
    status: MessageStatus,
    showSender: Boolean,
    onReply: (Message) -> Unit,
    onOpenMedia: (Message) -> Unit,
    modifier: Modifier = Modifier,
    replyPreview: Message? = null,
    highlighted: Boolean = false,
    onRevokeForEveryone: (Message) -> Unit = {},
) {
    val colors = LocalRelayColors.current
    if (message.kind == MessageKind.SYSTEM) {
        SystemMessage(message, modifier)
        return
    }

    val haptic = LocalHapticFeedback.current
    val clipboard = LocalClipboardManager.current
    var menuExpanded by remember { mutableStateOf(false) }

    val outgoing = message.isOutgoing
    val shape = if (outgoing) {
        RoundedCornerShape(topStart = 16.dp, topEnd = 16.dp, bottomEnd = 4.dp, bottomStart = 16.dp)
    } else {
        RoundedCornerShape(topStart = 16.dp, topEnd = 16.dp, bottomEnd = 16.dp, bottomStart = 4.dp)
    }
    val bubbleColor = if (outgoing) colors.outgoingBubble else colors.incomingBubble
    val highlightOverlay by animateColorAsState(
        targetValue = if (highlighted) colors.accent.copy(alpha = 0.22f) else Color.Transparent,
        animationSpec = tween(durationMillis = 360),
        label = "bubble-highlight",
    )
    val textColor = if (outgoing) {
        if (colors.background.luminance() > 0.5f) colors.text else colors.text
    } else colors.text
    val footerColor = if (outgoing) colors.outgoingSub.copy(alpha = 0.9f) else colors.muted
    val isImage = message.media?.mediaType == MediaType.IMAGE

    Row(
        modifier = modifier
            .fillMaxWidth()
            .background(highlightOverlay),
        horizontalArrangement = if (outgoing) Arrangement.End else Arrangement.Start,
    ) {
        if (outgoing) Spacer(Modifier.width(44.dp))
        SwipeToReply(
            enabled = true,
            onReply = { onReply(message) },
            modifier = Modifier.widthIn(max = 336.dp),
        ) {
            Box {
            Column(
                modifier = Modifier
                    .clip(shape)
                    .background(bubbleColor)
                    .combinedClickable(
                        onClick = {},
                        onLongClick = {
                            haptic.performHapticFeedback(HapticFeedbackType.LongPress)
                            menuExpanded = true
                        },
                    )
                    .then(
                        if (highlighted) {
                            Modifier.border(1.5.dp, colors.accent, shape)
                        } else if (!outgoing && colors.background.luminance() > 0.5f) {
                            Modifier.border(0.5.dp, colors.line, shape)
                        } else {
                            Modifier
                        },
                    )
                    .padding(
                        horizontal = if (isImage) 4.dp else 11.dp,
                        vertical = if (isImage) 4.dp else 7.dp,
                    ),
            ) {
                if (showSender && !outgoing) {
                    val senderColor = senderPalette[(message.senderId.hashCode() and Int.MAX_VALUE) % senderPalette.size]
                    Text(
                        text = message.senderName,
                        color = senderColor,
                        style = MaterialTheme.typography.labelSmall,
                        fontWeight = androidx.compose.ui.text.font.FontWeight.Bold,
                        modifier = Modifier.padding(
                            horizontal = if (isImage) 7.dp else 1.dp,
                            vertical = 2.dp,
                        ),
                    )
                }
                message.replyToId?.let { ReplyQuote(replyPreview) }
                when (message.kind) {
                    MessageKind.IMAGE -> {
                        ImageContent(
                            message = message,
                            status = status,
                            onOpenMedia = onOpenMedia,
                            onLongClick = {
                                haptic.performHapticFeedback(HapticFeedbackType.LongPress)
                                menuExpanded = true
                            },
                        )
                        if (message.text.isNotBlank()) {
                            FormattedText(
                                text = message.text,
                                color = textColor,
                                style = MaterialTheme.typography.bodyMedium,
                                modifier = Modifier.padding(horizontal = 7.dp, vertical = 5.dp),
                            )
                        }
                    }
                    MessageKind.VOICE -> {
                        message.media?.let { media ->
                            VoicePlayer(media = media, isOutgoing = outgoing, modifier = Modifier.padding(top = 2.dp))
                        }
                        FooterRow(
                            message.timestampMs,
                            outgoing,
                            status,
                            footerColor,
                            modifier = Modifier.align(Alignment.End),
                            ttlAfterReadSec = message.ttlAfterReadSec,
                            deleteAtMs = message.deleteAtMs,
                        )
                    }
                    MessageKind.FILE -> {
                        FileContent(
                            message = message,
                            onOpenMedia = onOpenMedia,
                            onLongClick = {
                                haptic.performHapticFeedback(HapticFeedbackType.LongPress)
                                menuExpanded = true
                            },
                        )
                        FooterRow(
                            message.timestampMs,
                            outgoing,
                            status,
                            footerColor,
                            modifier = Modifier.align(Alignment.End),
                            ttlAfterReadSec = message.ttlAfterReadSec,
                            deleteAtMs = message.deleteAtMs,
                        )
                    }
                    else -> if (message.text.isNotEmpty()) {
                        SmartTextWithMeta(
                            text = message.text,
                            textColor = textColor,
                            footerColor = footerColor,
                            timestampMs = message.timestampMs,
                            outgoing = outgoing,
                            status = status,
                            ttlAfterReadSec = message.ttlAfterReadSec,
                            deleteAtMs = message.deleteAtMs,
                        )
                    } else {
                        FooterRow(
                            message.timestampMs,
                            outgoing,
                            status,
                            footerColor,
                            modifier = Modifier.align(Alignment.End),
                            ttlAfterReadSec = message.ttlAfterReadSec,
                            deleteAtMs = message.deleteAtMs,
                        )
                    }
                }
            }
            DropdownMenu(
                expanded = menuExpanded,
                onDismissRequest = { menuExpanded = false },
                containerColor = colors.surface,
            ) {
                DropdownMenuItem(
                    text = { Text("Ответить", color = colors.text) },
                    onClick = {
                        menuExpanded = false
                        onReply(message)
                    },
                )
                if (message.text.isNotBlank()) {
                    DropdownMenuItem(
                        text = { Text("Копировать", color = colors.text) },
                        onClick = {
                            menuExpanded = false
                            clipboard.setText(AnnotatedString(message.text))
                        },
                    )
                }
                if (outgoing) {
                    DropdownMenuItem(
                        text = { Text("Удалить у всех", color = colors.danger) },
                        onClick = {
                            menuExpanded = false
                            onRevokeForEveryone(message)
                        },
                    )
                }
            }
            }
        }
        if (!outgoing) Spacer(Modifier.width(44.dp))
    }
}

private fun Color.luminance(): Float = 0.299f * red + 0.587f * green + 0.114f * blue

@Composable
private fun ReplyQuote(replyPreview: Message?) {
    val colors = LocalRelayColors.current
    Row(
        modifier = Modifier
            .padding(horizontal = 1.dp, vertical = 2.dp)
            .clip(RoundedCornerShape(6.dp))
            .background(colors.accent.copy(alpha = 0.10f))
            .padding(horizontal = 7.dp, vertical = 5.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(7.dp),
    ) {
        Box(
            Modifier
                .width(2.5.dp)
                .height(if (replyPreview != null) 28.dp else 22.dp)
                .clip(RoundedCornerShape(2.dp))
                .background(colors.accent),
        )
        if (replyPreview != null) {
            Column {
                Text(
                    text = replyPreview.senderName,
                    color = colors.accent,
                    style = MaterialTheme.typography.labelSmall,
                    fontWeight = androidx.compose.ui.text.font.FontWeight.SemiBold,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
                Text(
                    text = replyPreview.text.ifBlank {
                        when (replyPreview.kind) {
                            MessageKind.VOICE -> "🎤 Голосовое сообщение"
                            MessageKind.IMAGE -> "🖼 Фотография"
                            MessageKind.FILE -> "📎 Файл"
                            else -> "Сообщение"
                        }
                    },
                    color = colors.muted,
                    style = MaterialTheme.typography.labelSmall,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
            }
        } else {
            Text(
                text = "Ответ на сообщение",
                color = colors.accent,
                style = MaterialTheme.typography.labelSmall,
            )
        }
    }
}

@OptIn(ExperimentalFoundationApi::class)
@Composable
private fun ImageContent(
    message: Message,
    status: MessageStatus,
    onOpenMedia: (Message) -> Unit,
    onLongClick: () -> Unit,
) {
    val media = message.media ?: return
    val view = LocalView.current
    val shape = RoundedCornerShape(14.dp)
    val path = media.filePath
    val totalChunks = media.totalChunks.toInt().coerceAtLeast(1)
    val receivedChunks = media.receivedChunks.toInt().coerceAtMost(totalChunks)
    val exists = media.complete && path != null && File(path).exists()
    val dimensions = remember(path, exists) {
        if (exists && path != null) {
            val opts = BitmapFactory.Options().apply { inJustDecodeBounds = true }
            BitmapFactory.decodeFile(path, opts)
            if (opts.outWidth > 0 && opts.outHeight > 0) opts.outWidth to opts.outHeight else null
        } else null
    }
    val width = dimensions?.first ?: (media.width?.toInt() ?: 0)
    val height = dimensions?.second ?: (media.height?.toInt() ?: 0)
    val targetHeight = if (width > 0 && height > 0) {
        (280f * height / width).dp.coerceIn(140.dp, 360.dp)
    } else {
        220.dp
    }

    Box(
        modifier = Modifier
            .widthIn(min = 180.dp, max = 280.dp)
            .fillMaxWidth()
            .height(targetHeight)
            .clip(shape)
            .combinedClickable(
                onClick = {
                    if (exists) {
                        Haptics.click(view)
                        onOpenMedia(message)
                    }
                },
                onLongClick = onLongClick,
            ),
        contentAlignment = Alignment.Center,
    ) {
        if (exists && path != null) {
            AsyncImage(
                model = File(path),
                contentDescription = "Фото",
                contentScale = ContentScale.Crop,
                modifier = Modifier.fillMaxSize(),
            )
        } else {
            Box(
                Modifier.fillMaxSize().background(
                    Brush.linearGradient(listOf(Color(0xFF1A2B28), Color(0xFF0D1715))),
                ),
                contentAlignment = Alignment.Center,
            ) {
                CircularProgressIndicator(
                    progress = { receivedChunks.toFloat() / totalChunks },
                    color = LocalRelayColors.current.accent,
                    trackColor = Color.White.copy(alpha = 0.12f),
                    strokeWidth = 3.dp,
                    modifier = Modifier.size(54.dp),
                )
                Text(
                    "$receivedChunks/$totalChunks",
                    color = Color.White,
                    style = MaterialTheme.typography.labelSmall,
                )
            }
        }
        Row(
            modifier = Modifier
                .align(Alignment.BottomEnd)
                .background(Brush.horizontalGradient(listOf(Color.Transparent, Color.Black.copy(alpha = 0.55f))))
                .padding(horizontal = 10.dp, vertical = 5.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(4.dp),
        ) {
            EphemeralCountdown(
                ttlAfterReadSec = message.ttlAfterReadSec,
                deleteAtMs = message.deleteAtMs,
                tint = Color.White.copy(alpha = 0.9f),
            )
            Text(formatClock(message.timestampMs), color = Color.White.copy(alpha = 0.9f), style = MaterialTheme.typography.labelSmall)
            if (message.isOutgoing) {
                DeliveryTicks(
                    status = status,
                    tint = Color.White.copy(alpha = 0.75f),
                    deliveredTint = LocalRelayColors.current.accent,
                )
            }
        }
    }
}

@OptIn(ExperimentalFoundationApi::class)
@Composable
private fun FileContent(
    message: Message,
    onOpenMedia: (Message) -> Unit,
    onLongClick: () -> Unit,
) {
    val media = message.media
    val colors = LocalRelayColors.current
    val view = LocalView.current
    val path = media?.filePath
    val exists = media?.complete == true && path != null && File(path).exists()
    val name = media?.fileName.orEmpty()
    val mime = media?.mimeType.orEmpty()
    val ext = name.substringAfterLast('.', "").lowercase()
    val isVideo = mime.startsWith("video/", ignoreCase = true) ||
        ext in setOf("mp4", "mkv", "mov", "webm", "avi", "3gp", "m4v")
    val totalChunks = (media?.totalChunks?.toInt() ?: 1).coerceAtLeast(1)
    val recvChunks = (media?.receivedChunks?.toInt() ?: 0).coerceAtMost(totalChunks)
    val subtitle = when {
        media == null -> "Готовится"
        !media.complete -> "${formatBytes(media.sizeBytes.toLong())} • $recvChunks/$totalChunks"
        isVideo -> "Видео • ${formatBytes(media.sizeBytes.toLong())}"
        else -> formatBytes(media.sizeBytes.toLong())
    }

    Row(
        modifier = Modifier
            .padding(vertical = 3.dp)
            .clip(RoundedCornerShape(12.dp))
            .background(colors.accent.copy(alpha = 0.08f))
            .combinedClickable(
                onClick = {
                    if (exists) {
                        Haptics.click(view)
                        onOpenMedia(message)
                    }
                },
                onLongClick = onLongClick,
            )
            .padding(9.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(9.dp),
    ) {
        Box(
            Modifier.size(38.dp).clip(RoundedCornerShape(11.dp)).background(colors.accent.copy(alpha = 0.16f)),
            contentAlignment = Alignment.Center,
        ) {
            if (media != null && !media.complete) {
                CircularProgressIndicator(
                    progress = { recvChunks.toFloat() / totalChunks },
                    color = colors.accent,
                    trackColor = colors.accent.copy(alpha = 0.18f),
                    strokeWidth = 2.5.dp,
                    modifier = Modifier.size(24.dp),
                )
            } else {
                Icon(
                    imageVector = if (isVideo) Icons.Rounded.PlayArrow else Icons.Rounded.Description,
                    contentDescription = if (isVideo) "Воспроизвести видео" else null,
                    tint = colors.accent,
                )
            }
        }
        Column {
            Text(
                media?.fileName ?: if (isVideo) "Видео" else "Файл",
                style = MaterialTheme.typography.bodyMedium,
                color = colors.text,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
                modifier = Modifier.widthIn(max = 210.dp),
            )
            Text(subtitle, style = MaterialTheme.typography.labelSmall, color = colors.muted)
        }
    }
}

@Composable
private fun SystemMessage(message: Message, modifier: Modifier) {
    val colors = LocalRelayColors.current
    Box(modifier.fillMaxWidth(), contentAlignment = Alignment.Center) {
        Text(
            text = message.text,
            color = colors.muted,
            style = MaterialTheme.typography.labelSmall,
            modifier = Modifier
                .padding(vertical = 4.dp)
                .clip(RoundedCornerShape(999.dp))
                .background(colors.surfaceAlt)
                .padding(horizontal = 12.dp, vertical = 5.dp),
        )
    }
}
