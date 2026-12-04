package dev.relay.mesh.ui.components

import android.media.MediaCodec
import android.media.MediaExtractor
import android.media.MediaFormat
import android.media.MediaPlayer
import android.media.PlaybackParams
import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.core.RepeatMode
import androidx.compose.animation.core.animateFloat
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.infiniteRepeatable
import androidx.compose.animation.core.rememberInfiniteTransition
import androidx.compose.animation.core.spring
import androidx.compose.animation.core.tween
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.scaleIn
import androidx.compose.animation.scaleOut
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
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
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.GraphicEq
import androidx.compose.material.icons.rounded.Pause
import androidx.compose.material.icons.rounded.PlayArrow
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.scale
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import dev.relay.mesh.core.MediaInfo
import dev.relay.mesh.ui.theme.LocalRelayColors
import dev.relay.mesh.util.Haptics
import dev.relay.mesh.util.formatDuration
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.withContext
import java.io.File
import java.nio.ByteOrder
import java.util.concurrent.ConcurrentHashMap
import kotlin.math.abs

private object VoicePlaybackHub {
    private var activeId: String? = null
    private var onPauseActive: (() -> Unit)? = null

    fun claim(id: String, pauseCallback: () -> Unit) {
        if (activeId != null && activeId != id) {
            onPauseActive?.invoke()
        }
        activeId = id
        onPauseActive = pauseCallback
    }

    fun release(id: String) {
        if (activeId == id) {
            activeId = null
            onPauseActive = null
        }
    }
}

private object VoiceWaveformCache {
    private val cache = ConcurrentHashMap<String, Pair<Long, FloatArray>>()

    suspend fun getOrExtract(path: String, seed: String): Pair<FloatArray, Long> = withContext(Dispatchers.IO) {
        val file = File(path)
        if (!file.exists() || file.length() <= 0L) {
            return@withContext fallbackWaveform(seed) to 0L
        }
        cache[path]?.let { (dur, bars) -> return@withContext bars to dur }
        val extracted = runCatching { decodePeaks(path) }.getOrNull()
        if (extracted != null) {
            cache[path] = extracted.second to extracted.first
            return@withContext extracted
        }
        fallbackWaveform(seed) to 0L
    }

    private fun decodePeaks(path: String): Pair<FloatArray, Long>? {
        val extractor = MediaExtractor()
        try {
            extractor.setDataSource(path)
            var audioTrack = -1
            var format: MediaFormat? = null
            for (i in 0 until extractor.trackCount) {
                val trackFormat = extractor.getTrackFormat(i)
                val mime = trackFormat.getString(MediaFormat.KEY_MIME).orEmpty()
                if (mime.startsWith("audio/")) {
                    audioTrack = i
                    format = trackFormat
                    break
                }
            }
            if (audioTrack < 0 || format == null) return null
            extractor.selectTrack(audioTrack)
            val durationUs = if (format.containsKey(MediaFormat.KEY_DURATION)) {
                format.getLong(MediaFormat.KEY_DURATION)
            } else 0L
            val mime = format.getString(MediaFormat.KEY_MIME) ?: return null
            val codec = MediaCodec.createDecoderByType(mime)
            val rawSamples = ArrayList<Float>(512)
            try {
                codec.configure(format, null, null, 0)
                codec.start()
                val info = MediaCodec.BufferInfo()
                var sawInputEos = false
                var sawOutputEos = false
                var peak = 0f
                var samplesInWindow = 0
                val windowSize = 320 // ~20ms at 16kHz
                while (!sawOutputEos) {
                    if (!sawInputEos) {
                        val inIdx = codec.dequeueInputBuffer(5_000)
                        if (inIdx >= 0) {
                            val buf = codec.getInputBuffer(inIdx)
                            val sampleSize = if (buf != null) extractor.readSampleData(buf, 0) else -1
                            if (sampleSize < 0) {
                                codec.queueInputBuffer(inIdx, 0, 0, 0L, MediaCodec.BUFFER_FLAG_END_OF_STREAM)
                                sawInputEos = true
                            } else {
                                codec.queueInputBuffer(inIdx, 0, sampleSize, extractor.sampleTime, 0)
                                extractor.advance()
                            }
                        }
                    }
                    val outIdx = codec.dequeueOutputBuffer(info, 5_000)
                    if (outIdx >= 0) {
                        val outBuf = codec.getOutputBuffer(outIdx)
                        if (info.size > 0 && outBuf != null) {
                            outBuf.position(info.offset)
                            outBuf.limit(info.offset + info.size)
                            val shorts = outBuf.order(ByteOrder.LITTLE_ENDIAN).asShortBuffer()
                            while (shorts.hasRemaining()) {
                                val amp = abs(shorts.get() / 32768f)
                                if (amp > peak) peak = amp
                                samplesInWindow++
                                if (samplesInWindow >= windowSize) {
                                    rawSamples.add(peak)
                                    peak = 0f
                                    samplesInWindow = 0
                                }
                            }
                        }
                        codec.releaseOutputBuffer(outIdx, false)
                        if (info.flags and MediaCodec.BUFFER_FLAG_END_OF_STREAM != 0) {
                            sawOutputEos = true
                        }
                    }
                }
                if (samplesInWindow > 0) rawSamples.add(peak)
            } finally {
                runCatching { codec.stop() }
                runCatching { codec.release() }
            }
            if (rawSamples.isEmpty()) return null
            val targetBars = 40
            val maxPeak = (rawSamples.maxOrNull() ?: 1f).coerceAtLeast(0.08f)
            val bars = FloatArray(targetBars) { idx ->
                val start = idx * rawSamples.size / targetBars
                val end = ((idx + 1) * rawSamples.size / targetBars).coerceAtLeast(start + 1).coerceAtMost(rawSamples.size)
                var bucketMax = 0f
                for (j in start until end) {
                    if (rawSamples[j] > bucketMax) bucketMax = rawSamples[j]
                }
                ((bucketMax / maxPeak) * 0.92f + 0.08f).coerceIn(0.08f, 1f)
            }
            return bars to (durationUs / 1_000L)
        } finally {
            runCatching { extractor.release() }
        }
    }
}

@Composable
fun VoicePlayer(
    media: MediaInfo,
    isOutgoing: Boolean,
    modifier: Modifier = Modifier,
) {
    val colors = LocalRelayColors.current
    val view = LocalView.current
    val path = media.filePath
    val fileReady = media.complete && !path.isNullOrBlank() && File(path).exists()
    var player by remember { mutableStateOf<MediaPlayer?>(null) }
    var playing by remember { mutableStateOf(false) }
    var scrubbing by remember { mutableStateOf(false) }
    var progress by remember { mutableFloatStateOf(0f) }
    var speed by remember { mutableFloatStateOf(1f) }
    var durationMs by remember { mutableLongStateOf((media.durationMs ?: 0u).toLong()) }
    var bars by remember(media.id) { mutableStateOf(fallbackWaveform(media.id)) }
    val tint = if (isOutgoing) colors.accent else colors.text.copy(alpha = 0.85f)
    val playedColor = if (isOutgoing) colors.accent else colors.accent
    val unplayedColor = if (isOutgoing) colors.accent.copy(alpha = 0.32f) else colors.muted.copy(alpha = 0.38f)

    LaunchedEffect(path, fileReady) {
        if (fileReady && path != null) {
            val (extractedBars, extractedDuration) = VoiceWaveformCache.getOrExtract(path, media.id)
            bars = extractedBars
            if (durationMs <= 0L && extractedDuration > 0L) {
                durationMs = extractedDuration
            }
        }
    }

    DisposableEffect(media.id) {
        onDispose {
            VoicePlaybackHub.release(media.id)
            runCatching { player?.stop() }
            runCatching { player?.release() }
            player = null
        }
    }

    LaunchedEffect(playing, scrubbing) {
        while (playing) {
            if (!scrubbing) {
                val current = player?.currentPosition ?: 0
                val total = (player?.duration?.takeIf { it > 0 }?.toLong() ?: durationMs).coerceAtLeast(1L)
                progress = (current.toFloat() / total).coerceIn(0f, 1f)
            }
            delay(50)
        }
    }

    fun applySpeed(mp: MediaPlayer, value: Float) {
        runCatching {
            val params = PlaybackParams().setSpeed(value)
            mp.playbackParams = params
        }
    }

    fun ensurePlayer(): MediaPlayer? {
        if (!fileReady || path == null) return null
        player?.let { return it }
        return runCatching {
            MediaPlayer().apply {
                setDataSource(path)
                prepare()
                setOnCompletionListener {
                    playing = false
                    progress = 0f
                    seekTo(0)
                    VoicePlaybackHub.release(media.id)
                }
                if (duration > 0) durationMs = duration.toLong()
                if (speed != 1f) applySpeed(this, speed)
                player = this
            }
        }.getOrNull()
    }

    fun toggle() {
        val current = ensurePlayer() ?: return
        Haptics.click(view)
        if (playing) {
            current.pause()
            playing = false
            VoicePlaybackHub.release(media.id)
        } else {
            VoicePlaybackHub.claim(media.id) {
                runCatching { player?.pause() }
                playing = false
            }
            if (speed != 1f) applySpeed(current, speed)
            current.start()
            playing = true
        }
    }

    fun seekToFraction(fraction: Float, tickHaptic: Boolean = false) {
        val clamped = fraction.coerceIn(0f, 1f)
        val prevBar = (progress * 32).toInt()
        val nextBar = (clamped * 32).toInt()
        progress = clamped
        if (tickHaptic && prevBar != nextBar) {
            Haptics.scrubTick(view)
        }
        val current = ensurePlayer() ?: return
        val total = current.duration.takeIf { it > 0 } ?: durationMs.toInt()
        if (total > 0) {
            runCatching { current.seekTo((total * clamped).toInt()) }
        }
    }

    val currentPlaying by rememberUpdatedState(playing)
    val pulseTransition = rememberInfiniteTransition(label = "voice-play-pulse")
    val pulseScale by pulseTransition.animateFloat(
        initialValue = 1f,
        targetValue = 1.14f,
        animationSpec = infiniteRepeatable(tween(680), RepeatMode.Reverse),
        label = "voice-ring",
    )
    val buttonScale by animateFloatAsState(
        targetValue = if (playing) 1.04f else 1f,
        animationSpec = spring(dampingRatio = 0.65f, stiffness = 500f),
        label = "play-btn-scale",
    )

    val totalChunks = media.totalChunks.toInt().coerceAtLeast(1)
    val receivedChunks = media.receivedChunks.toInt().coerceAtMost(totalChunks)

    Row(
        modifier = modifier
            .width(248.dp)
            .padding(vertical = 2.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        Box(contentAlignment = Alignment.Center) {
            if (playing) {
                Box(
                    Modifier
                        .size(44.dp)
                        .scale(pulseScale)
                        .clip(CircleShape)
                        .background(playedColor.copy(alpha = 0.16f)),
                )
            }
            Box(
                modifier = Modifier
                    .size(40.dp)
                    .scale(buttonScale)
                    .clip(CircleShape)
                    .background(if (playing) playedColor else playedColor.copy(alpha = 0.16f))
                    .clickable(enabled = fileReady) { toggle() },
                contentAlignment = Alignment.Center,
            ) {
                if (!fileReady) {
                    CircularProgressIndicator(
                        progress = { receivedChunks.toFloat() / totalChunks },
                        color = playedColor,
                        trackColor = playedColor.copy(alpha = 0.18f),
                        strokeWidth = 2.4.dp,
                        modifier = Modifier.size(22.dp),
                    )
                } else {
                    AnimatedContent(
                        targetState = playing,
                        transitionSpec = {
                            (fadeIn(tween(120)) + scaleIn(initialScale = 0.72f)) togetherWith
                                (fadeOut(tween(100)) + scaleOut(targetScale = 0.72f))
                        },
                        label = "voice-play-pause",
                    ) { isPlaying ->
                        Icon(
                            imageVector = if (isPlaying) Icons.Rounded.Pause else Icons.Rounded.PlayArrow,
                            contentDescription = if (isPlaying) "Пауза" else "Воспроизвести",
                            tint = if (isPlaying) Color(0xFF04211B) else playedColor,
                            modifier = Modifier.size(23.dp),
                        )
                    }
                }
            }
        }

        Column(
            modifier = Modifier.weight(1f),
            verticalArrangement = Arrangement.spacedBy(4.dp),
        ) {
            Canvas(
                modifier = Modifier
                    .fillMaxWidth()
                    .height(26.dp)
                    .pointerInput(fileReady) {
                        if (!fileReady) return@pointerInput
                        awaitEachGesture {
                            val down = awaitFirstDown(requireUnconsumed = false)
                            scrubbing = true
                            val w = size.width.toFloat().coerceAtLeast(1f)
                            seekToFraction(down.position.x / w, tickHaptic = true)
                            var moved = false
                            while (true) {
                                val event = awaitPointerEvent()
                                val change = event.changes.firstOrNull { it.id == down.id } ?: break
                                if (!change.pressed) {
                                    change.consume()
                                    break
                                }
                                if (abs(change.position.x - down.position.x) > 4f) moved = true
                                seekToFraction(change.position.x / w, tickHaptic = true)
                                change.consume()
                            }
                            scrubbing = false
                            if (!moved && !currentPlaying) {
                                toggle()
                            }
                        }
                    },
            ) {
                val gap = 2.4.dp.toPx()
                val barWidth = 2.2.dp.toPx()
                val totalWidth = size.width
                val count = ((totalWidth + gap) / (barWidth + gap)).toInt().coerceAtLeast(1)
                val centerY = size.height / 2f
                val maxBarHeight = size.height - 3.dp.toPx()
                for (i in 0 until count) {
                    val sampleIndex = i * bars.size / count
                    val amplitude = bars[sampleIndex.coerceIn(0, bars.lastIndex)]
                    val h = (3.5.dp.toPx() + amplitude * maxBarHeight).coerceAtMost(size.height)
                    val x = i * (barWidth + gap) + barWidth / 2f
                    val barFrac = i.toFloat() / count.coerceAtLeast(1)
                    val played = barFrac <= progress
                    drawLine(
                        color = if (played) playedColor else unplayedColor,
                        start = Offset(x, centerY - h / 2f),
                        end = Offset(x, centerY + h / 2f),
                        strokeWidth = barWidth,
                        cap = StrokeCap.Round,
                    )
                }
                if (playing || progress > 0f) {
                    val thumbX = (progress * totalWidth).coerceIn(3.dp.toPx(), totalWidth - 3.dp.toPx())
                    drawCircle(
                        color = playedColor,
                        radius = 3.5.dp.toPx(),
                        center = Offset(thumbX, centerY),
                    )
                }
            }

            Row(
                modifier = Modifier.fillMaxWidth(),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.SpaceBetween,
            ) {
                val effectiveDuration = if (durationMs in 1L..999L) 1000L else durationMs
                val displayMs = if ((playing || progress > 0f) && effectiveDuration > 0L) {
                    (effectiveDuration * progress).toLong()
                } else {
                    effectiveDuration
                }
                Row(
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(4.dp),
                ) {
                    Icon(
                        Icons.Rounded.GraphicEq,
                        contentDescription = null,
                        tint = tint.copy(alpha = 0.65f),
                        modifier = Modifier.size(12.dp),
                    )
                    Text(
                        text = if (fileReady) formatDuration(displayMs) else "$receivedChunks/$totalChunks",
                        color = tint.copy(alpha = 0.78f),
                        style = MaterialTheme.typography.labelSmall.copy(fontSize = 11.sp),
                    )
                }

                AnimatedVisibility(
                    visible = playing || progress > 0f,
                    enter = fadeIn() + scaleIn(initialScale = 0.8f),
                    exit = fadeOut() + scaleOut(targetScale = 0.8f),
                ) {
                    val speedText = when (speed) {
                        1.5f -> "1.5×"
                        2f -> "2×"
                        else -> "1×"
                    }
                    Box(
                        modifier = Modifier
                            .clip(RoundedCornerShape(999.dp))
                            .background(playedColor.copy(alpha = 0.16f))
                            .clickable {
                                Haptics.tick(view)
                                speed = when (speed) {
                                    1f -> 1.5f
                                    1.5f -> 2f
                                    else -> 1f
                                }
                                player?.let { if (playing) applySpeed(it, speed) }
                            }
                            .padding(horizontal = 7.dp, vertical = 1.dp),
                    ) {
                        Text(
                            text = speedText,
                            color = playedColor,
                            style = MaterialTheme.typography.labelSmall.copy(fontSize = 10.sp),
                            fontWeight = FontWeight.Bold,
                        )
                    }
                }
            }
        }
    }
}

private fun fallbackWaveform(seed: String): FloatArray {
    var state = seed.hashCode().toLong() or 1L
    return FloatArray(40) {
        state = state * 6364136223846793005L + 1442695040888963407L
        val raw = ((state ushr 33) and 0xffff).toFloat() / 65535f
        (0.18f + abs(raw - 0.5f) * 1.45f).coerceIn(0.12f, 0.95f)
    }
}
