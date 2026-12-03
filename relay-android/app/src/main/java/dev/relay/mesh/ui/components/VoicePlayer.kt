package dev.relay.mesh.ui.components

import android.media.MediaPlayer
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.Pause
import androidx.compose.material.icons.rounded.PlayArrow
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.unit.dp
import dev.relay.mesh.core.MediaInfo
import dev.relay.mesh.ui.theme.LocalRelayColors
import dev.relay.mesh.util.Haptics
import dev.relay.mesh.util.formatDuration
import kotlinx.coroutines.delay
import kotlin.math.abs

@Composable
fun VoicePlayer(
    media: MediaInfo,
    isOutgoing: Boolean,
    modifier: Modifier = Modifier,
) {
    val colors = LocalRelayColors.current
    val view = LocalView.current
    val path = media.filePath
    var player by remember { mutableStateOf<MediaPlayer?>(null) }
    var playing by remember { mutableStateOf(false) }
    var progress by remember { mutableFloatStateOf(0f) }
    var durationMs by remember { mutableStateOf((media.durationMs ?: 0u).toLong()) }
    val bars = remember(media.id) { waveform(media.id) }
    val tint = if (isOutgoing) colors.accent else colors.muted
    val active = if (isOutgoing) colors.accent else Color(0xFF9CCFC3)

    DisposableEffect(Unit) {
        onDispose {
            runCatching { player?.stop() }
            runCatching { player?.release() }
            player = null
        }
    }

    LaunchedEffect(playing) {
        while (playing) {
            val current = player?.currentPosition ?: 0
            val total = (player?.duration?.takeIf { it > 0 }?.toLong() ?: durationMs).coerceAtLeast(0L)
            progress = if (total > 0) current.toFloat() / total else 0f
            delay(80)
        }
    }

    fun toggle() {
        Haptics.click(view)
        if (!path.isNullOrBlank() && player == null) {
            runCatching {
                MediaPlayer().apply {
                    setDataSource(path)
                    prepare()
                    setOnCompletionListener {
                        playing = false
                        progress = 0f
                        seekTo(0)
                    }
                    durationMs = duration.toLong()
                    player = this
                }
            }
        }
        val current = player ?: return
        if (playing) {
            current.pause()
            playing = false
        } else {
            current.start()
            playing = true
        }
    }

    Row(
        modifier = modifier
            .clip(RoundedCornerShape(18.dp))
            .background(Color.White.copy(alpha = 0.035f))
            .width(232.dp)
            .height(54.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        Box(
            modifier = Modifier
                .size(38.dp)
                .clip(CircleShape)
                .background(if (playing) tint else tint.copy(alpha = 0.16f)),
            contentAlignment = Alignment.Center,
        ) {
            Icon(
                imageVector = if (playing) Icons.Rounded.Pause else Icons.Rounded.PlayArrow,
                contentDescription = if (playing) "Пауза" else "Воспроизвести",
                tint = if (playing) Color(0xFF05251F) else tint,
                modifier = Modifier
                    .size(24.dp)
                    .clickableNoRipple { toggle() },
            )
        }
        Canvas(
            modifier = Modifier
                .weight(1f)
                .height(28.dp)
                .clickableNoRipple { toggle() },
        ) {
            val gap = 2.6.dp.toPx()
            val barWidth = 2.dp.toPx()
            val total = size.width
            val count = ((total + gap) / (barWidth + gap)).toInt().coerceAtLeast(1)
            val centerY = size.height / 2f
            for (i in 0 until count) {
                val sampleIndex = i * bars.size / count
                val amplitude = bars[sampleIndex.coerceIn(0, bars.lastIndex)]
                val h = (4.dp.toPx() + amplitude * (size.height - 4.dp.toPx())).coerceAtMost(size.height)
                val x = i * (barWidth + gap)
                val played = x / total <= progress
                drawLine(
                    color = if (played) active else tint.copy(alpha = 0.36f),
                    start = Offset(x, centerY - h / 2f),
                    end = Offset(x, centerY + h / 2f),
                    strokeWidth = barWidth,
                    cap = StrokeCap.Round,
                )
            }
        }
        Text(
            text = formatDuration(if (progress > 0f && durationMs > 0) (durationMs * (1f - progress)).toLong() else durationMs),
            color = tint,
            style = androidx.compose.material3.MaterialTheme.typography.labelSmall,
            modifier = Modifier.width(38.dp),
        )
    }
}

private fun waveform(seed: String): FloatArray {
    var state = seed.hashCode().toLong() or 1L
    return FloatArray(48) {
        state = state * 6364136223846793005L + 1442695040888963407L
        val raw = ((state ushr 33) and 0xffff).toFloat() / 65535f
        0.18f + abs(raw - 0.5f) * 1.5f
    }
}
