package dev.relay.mesh.ui.components

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.Description
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalView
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

@Composable
fun MessageBubble(
    message: Message,
    showSender: Boolean,
    onReply: (Message) -> Unit,
    onOpenMedia: (Message) -> Unit,
    modifier: Modifier = Modifier,
) {
    val colors = LocalRelayColors.current
    if (message.kind == MessageKind.SYSTEM) {
        SystemMessage(message, modifier)
        return
    }

    val outgoing = message.isOutgoing
    val shape = if (outgoing) {
        RoundedCornerShape(topStart = 20.dp, topEnd = 20.dp, bottomEnd = 6.dp, bottomStart = 20.dp)
    } else {
        RoundedCornerShape(topStart = 20.dp, topEnd = 20.dp, bottomEnd = 20.dp, bottomStart = 6.dp)
    }
    val bubbleColor = if (outgoing) colors.outgoingBubble else colors.incomingBubble
    val textColor = MaterialTheme.colorScheme.onSurface
    val footerColor = if (outgoing) colors.accent.copy(alpha = 0.75f) else colors.muted

    Row(
        modifier = modifier.fillMaxWidth(),
        horizontalArrangement = if (outgoing) Arrangement.End else Arrangement.Start,
    ) {
        if (outgoing) Spacer(Modifier.width(44.dp))
        SwipeToReply(
            enabled = true,
            onReply = { onReply(message) },
            modifier = Modifier.widthIn(max = 336.dp),
        ) {
            Column(
                modifier = Modifier
                    .clip(shape)
                    .background(bubbleColor)
                    .padding(
                        horizontal = if (message.media?.mediaType == MediaType.IMAGE) 4.dp else 12.dp,
                        vertical = if (message.media?.mediaType == MediaType.IMAGE) 4.dp else 8.dp,
                    ),
            ) {
                if (showSender && !outgoing) {
                    Text(
                        text = message.senderName,
                        color = colors.accent,
                        style = MaterialTheme.typography.labelSmall,
                        modifier = Modifier.padding(horizontal = 2.dp, vertical = 2.dp),
                    )
                }
                message.replyToId?.let {
                    ReplyQuote()
                }
                when (message.kind) {
                    MessageKind.IMAGE -> ImageContent(message, onOpenMedia)
                    MessageKind.VOICE -> message.media?.let { media ->
                        VoicePlayer(media = media, isOutgoing = outgoing, modifier = Modifier.padding(top = 4.dp))
                    }
                    MessageKind.FILE -> FileContent(message)
                    else -> if (message.text.isNotEmpty()) {
                        Text(
                            text = message.text,
                            color = textColor,
                            style = MaterialTheme.typography.bodyLarge,
                            modifier = Modifier.padding(horizontal = 2.dp, vertical = 2.dp),
                        )
                    }
                }
                if (message.media?.mediaType == MediaType.IMAGE && message.text.isNotBlank()) {
                    Text(
                        text = message.text,
                        color = textColor,
                        style = MaterialTheme.typography.bodyMedium,
                        modifier = Modifier.padding(horizontal = 8.dp, vertical = 6.dp),
                    )
                }
                Row(
                    modifier = Modifier
                        .align(Alignment.End)
                        .padding(start = 12.dp, top = 3.dp, end = 2.dp),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(4.dp),
                ) {
                    Text(
                        text = formatClock(message.timestampMs),
                        color = footerColor,
                        style = MaterialTheme.typography.labelSmall,
                    )
                    if (outgoing) {
                        DeliveryTicks(
                            status = message.status,
                            tint = footerColor,
                            deliveredTint = colors.accent,
                        )
                    }
                }
            }
        }
        if (!outgoing) Spacer(Modifier.width(44.dp))
    }
}

@Composable
private fun ReplyQuote() {
    val colors = LocalRelayColors.current
    Row(
        modifier = Modifier
            .padding(horizontal = 2.dp, vertical = 2.dp)
            .clip(RoundedCornerShape(10.dp))
            .background(colors.accent.copy(alpha = 0.08f))
            .padding(horizontal = 8.dp, vertical = 6.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        Box(
            Modifier
                .width(3.dp)
                .height(24.dp)
                .clip(RoundedCornerShape(2.dp))
                .background(colors.accent),
        )
        Text(
            text = "Ответ на сообщение",
            color = colors.accent,
            style = MaterialTheme.typography.labelSmall,
        )
    }
}

@Composable
private fun ImageContent(message: Message, onOpenMedia: (Message) -> Unit) {
    val media = message.media ?: return
    val view = LocalView.current
    val shape = RoundedCornerShape(16.dp)
    val path = media.filePath
    val width = media.width?.toInt() ?: 0
    val height = media.height?.toInt() ?: 0
    val totalChunks = media.totalChunks.toInt().coerceAtLeast(1)
    val receivedChunks = media.receivedChunks.toInt().coerceAtMost(totalChunks)
    Box(
        modifier = Modifier
            .widthIn(min = 180.dp, max = 300.dp)
            .height(if (width > 0 && height > 0) {
                (300f * height / width).dp.coerceIn(140.dp, 380.dp)
            } else {
                220.dp
            })
            .clip(shape)
            .clickable(enabled = media.complete && path != null) {
                Haptics.click(view)
                onOpenMedia(message)
            },
        contentAlignment = Alignment.Center,
    ) {
        if (media.complete && path != null && File(path).exists()) {
            AsyncImage(
                model = File(path),
                contentDescription = "Фото",
                contentScale = ContentScale.Crop,
                modifier = Modifier.fillMaxWidth().height(300.dp),
            )
        } else {
            Box(
                Modifier
                    .fillMaxWidth()
                    .height(220.dp)
                    .background(
                        Brush.linearGradient(
                            listOf(
                                Color(0xFF1A2B28),
                                Color(0xFF0D1715),
                            ),
                        ),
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
                    text = "$receivedChunks/$totalChunks",
                    color = Color.White,
                    style = MaterialTheme.typography.labelSmall,
                    modifier = Modifier.padding(top = 4.dp),
                )
            }
        }
        Row(
            modifier = Modifier
                .align(Alignment.BottomEnd)
                .background(
                    Brush.horizontalGradient(
                        listOf(Color.Transparent, Color.Black.copy(alpha = 0.55f)),
                    ),
                )
                .padding(horizontal = 10.dp, vertical = 5.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(4.dp),
        ) {
            Text(
                text = formatClock(message.timestampMs),
                color = Color.White.copy(alpha = 0.9f),
                style = MaterialTheme.typography.labelSmall,
            )
            if (message.isOutgoing) {
                DeliveryTicks(
                    status = message.status,
                    tint = Color.White.copy(alpha = 0.75f),
                    deliveredTint = LocalRelayColors.current.accent,
                )
            }
        }
    }
}

@Composable
private fun FileContent(message: Message) {
    val media = message.media
    val colors = LocalRelayColors.current
    Row(
        modifier = Modifier
            .padding(vertical = 4.dp)
            .clip(RoundedCornerShape(14.dp))
            .background(Color.White.copy(alpha = 0.04f))
            .padding(10.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        Box(
            Modifier
                .size(38.dp)
                .clip(RoundedCornerShape(12.dp))
                .background(colors.accent.copy(alpha = 0.14f)),
            contentAlignment = Alignment.Center,
        ) {
            Icon(Icons.Rounded.Description, contentDescription = null, tint = colors.accent)
        }
        Column {
            Text(
                text = media?.fileName ?: "Файл",
                color = MaterialTheme.colorScheme.onSurface,
                style = MaterialTheme.typography.bodyMedium,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
                modifier = Modifier.widthIn(max = 220.dp),
            )
            Text(
                text = media?.let { formatBytes(it.sizeBytes.toLong()) } ?: "Готовится",
                color = colors.muted,
                style = MaterialTheme.typography.labelSmall,
            )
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
                .clip(RoundedCornerShape(50))
                .background(Color.White.copy(alpha = 0.04f))
                .padding(horizontal = 12.dp, vertical = 5.dp),
        )
    }
}
