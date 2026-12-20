package dev.relay.mesh.ui.screens.chat

import android.media.MediaPlayer
import android.net.Uri
import android.widget.VideoView
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.rounded.VolumeOff
import androidx.compose.material.icons.automirrored.rounded.VolumeUp
import androidx.compose.material.icons.rounded.Forward5
import androidx.compose.material.icons.rounded.Pause
import androidx.compose.material.icons.rounded.PlayArrow
import androidx.compose.material.icons.rounded.Replay
import androidx.compose.material.icons.rounded.Replay5
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Slider
import androidx.compose.material3.SliderDefaults
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleEventObserver
import androidx.lifecycle.compose.LocalLifecycleOwner
import dev.relay.mesh.ui.theme.LocalRelayColors
import kotlinx.coroutines.delay
import java.io.File

@Composable
internal fun TelegramVideoPlayer(
    path: String,
    isActive: Boolean,
    controlsVisible: Boolean,
    onToggleControls: () -> Unit,
    onAutoHideControls: () -> Unit,
) {
    val colors = LocalRelayColors.current
    val lifecycleOwner = LocalLifecycleOwner.current

    var videoViewRef by remember(path) { mutableStateOf<VideoView?>(null) }
    var mediaPlayerRef by remember(path) { mutableStateOf<MediaPlayer?>(null) }
    var prepared by remember(path) { mutableStateOf(false) }
    var isPlaying by remember(path) { mutableStateOf(false) }
    var isCompleted by remember(path) { mutableStateOf(false) }
    var isMuted by remember(path) { mutableStateOf(false) }
    var durationMs by remember(path) { mutableIntStateOf(0) }
    var positionMs by remember(path) { mutableIntStateOf(0) }
    var isScrubbing by remember(path) { mutableStateOf(false) }
    var scrubFraction by remember(path) { mutableFloatStateOf(0f) }
    var errorText by remember(path) { mutableStateOf<String?>(null) }

    val seekTo: (Int) -> Unit = { target ->
        val clamped = target.coerceIn(0, durationMs.coerceAtLeast(0))
        videoViewRef?.seekTo(clamped)
        positionMs = clamped
        if (isCompleted && clamped < durationMs) {
            isCompleted = false
        }
    }

    val togglePlay: () -> Unit = {
        val vv = videoViewRef
        if (vv != null && prepared) {
            if (isPlaying) {
                vv.pause()
                isPlaying = false
            } else {
                if (isCompleted) {
                    vv.seekTo(0)
                    positionMs = 0
                    isCompleted = false
                }
                vv.start()
                isPlaying = true
            }
        }
    }

    // Apply mute state whenever player or flag changes
    LaunchedEffect(mediaPlayerRef, isMuted) {
        val vol = if (isMuted) 0f else 1f
        runCatching { mediaPlayerRef?.setVolume(vol, vol) }
    }

    // Pause when swiping away from this page
    LaunchedEffect(isActive) {
        if (!isActive && isPlaying) {
            videoViewRef?.pause()
            isPlaying = false
        }
    }

    // Pause on app background
    DisposableEffect(lifecycleOwner, videoViewRef) {
        val obs = LifecycleEventObserver { _, event ->
            if (event == Lifecycle.Event.ON_PAUSE || event == Lifecycle.Event.ON_STOP) {
                videoViewRef?.pause()
                isPlaying = false
            }
        }
        lifecycleOwner.lifecycle.addObserver(obs)
        onDispose { lifecycleOwner.lifecycle.removeObserver(obs) }
    }

    // Cleanup playback on leave
    DisposableEffect(path) {
        onDispose {
            runCatching { videoViewRef?.stopPlayback() }
        }
    }

    // Poll current playback position
    LaunchedEffect(isPlaying, isScrubbing, prepared) {
        while (isPlaying && !isScrubbing && prepared) {
            positionMs = runCatching { videoViewRef?.currentPosition ?: positionMs }.getOrDefault(positionMs)
            delay(180)
        }
    }

    // Auto-hide controls after 3s of active playback
    LaunchedEffect(isPlaying, controlsVisible, isScrubbing) {
        if (isPlaying && controlsVisible && !isScrubbing) {
            delay(3000)
            onAutoHideControls()
        }
    }

    Box(
        modifier = Modifier
            .fillMaxSize()
            .background(Color.Black)
            .clickable(
                interactionSource = remember { MutableInteractionSource() },
                indication = null,
                onClick = onToggleControls,
            ),
        contentAlignment = Alignment.Center,
    ) {
        if (errorText != null) {
            Text(
                text = errorText ?: "Ошибка воспроизведения",
                color = Color.White.copy(alpha = 0.85f),
                style = MaterialTheme.typography.bodyMedium,
            )
        } else {
            AndroidView(
                factory = { ctx ->
                    VideoView(ctx).apply {
                        setVideoURI(Uri.fromFile(File(path)))
                        setOnPreparedListener { mp ->
                            mediaPlayerRef = mp
                            durationMs = mp.duration.coerceAtLeast(0)
                            prepared = true
                            val vol = if (isMuted) 0f else 1f
                            mp.setVolume(vol, vol)
                            if (isActive) {
                                start()
                                isPlaying = true
                            } else {
                                seekTo(100)
                            }
                        }
                        setOnCompletionListener {
                            isPlaying = false
                            isCompleted = true
                            positionMs = durationMs
                        }
                        setOnErrorListener { _, _, _ ->
                            errorText = "Не удалось воспроизвести видео на этом устройстве"
                            isPlaying = false
                            true
                        }
                        videoViewRef = this
                    }
                },
                modifier = Modifier.fillMaxSize(),
            )
        }

        if (!prepared && errorText == null) {
            CircularProgressIndicator(color = colors.accent, strokeWidth = 3.dp)
        }

        // Center Play / Pause / Seek -5s / +5s controls
        AnimatedVisibility(
            visible = (controlsVisible || !isPlaying) && prepared && errorText == null,
            enter = fadeIn(),
            exit = fadeOut(),
        ) {
            Row(
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(24.dp),
            ) {
                IconButton(
                    onClick = { seekTo(positionMs - 5000) },
                    modifier = Modifier
                        .size(48.dp)
                        .clip(CircleShape)
                        .background(Color.Black.copy(alpha = 0.50f)),
                ) {
                    Icon(
                        Icons.Rounded.Replay5,
                        contentDescription = "Назад на 5 сек",
                        tint = Color.White,
                        modifier = Modifier.size(28.dp),
                    )
                }

                IconButton(
                    onClick = togglePlay,
                    modifier = Modifier
                        .size(68.dp)
                        .clip(CircleShape)
                        .background(Color.Black.copy(alpha = 0.62f)),
                ) {
                    Icon(
                        imageVector = when {
                            isCompleted -> Icons.Rounded.Replay
                            isPlaying -> Icons.Rounded.Pause
                            else -> Icons.Rounded.PlayArrow
                        },
                        contentDescription = if (isPlaying) "Пауза" else "Воспроизвести",
                        tint = Color.White,
                        modifier = Modifier.size(40.dp),
                    )
                }

                IconButton(
                    onClick = { seekTo(positionMs + 5000) },
                    modifier = Modifier
                        .size(48.dp)
                        .clip(CircleShape)
                        .background(Color.Black.copy(alpha = 0.50f)),
                ) {
                    Icon(
                        Icons.Rounded.Forward5,
                        contentDescription = "Вперёд на 5 сек",
                        tint = Color.White,
                        modifier = Modifier.size(28.dp),
                    )
                }
            }
        }

        // Bottom scrub bar
        AnimatedVisibility(
            visible = (controlsVisible || !isPlaying) && prepared && errorText == null,
            enter = fadeIn(),
            exit = fadeOut(),
            modifier = Modifier.align(Alignment.BottomCenter),
        ) {
            Column(
                modifier = Modifier
                    .fillMaxWidth()
                    .background(
                        Brush.verticalGradient(
                            listOf(Color.Transparent, Color.Black.copy(alpha = 0.72f)),
                        ),
                    )
                    .windowInsetsPadding(WindowInsets.safeDrawing)
                    .padding(horizontal = 16.dp, vertical = 10.dp),
            ) {
                val safeDuration = durationMs.coerceAtLeast(1)
                val sliderValue = if (isScrubbing) {
                    scrubFraction
                } else {
                    (positionMs.toFloat() / safeDuration).coerceIn(0f, 1f)
                }
                val displayedMs = if (isScrubbing) (scrubFraction * durationMs).toInt() else positionMs

                Slider(
                    value = sliderValue,
                    onValueChange = { value ->
                        isScrubbing = true
                        scrubFraction = value
                    },
                    onValueChangeFinished = {
                        val target = (scrubFraction * durationMs).toInt()
                        isScrubbing = false
                        seekTo(target)
                    },
                    colors = SliderDefaults.colors(
                        thumbColor = colors.accent,
                        activeTrackColor = colors.accent,
                        inactiveTrackColor = Color.White.copy(alpha = 0.30f),
                    ),
                    modifier = Modifier.fillMaxWidth(),
                )
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Text(
                        text = formatMediaDuration(displayedMs),
                        color = Color.White,
                        style = MaterialTheme.typography.labelMedium,
                        fontWeight = FontWeight.Medium,
                    )
                    Text(
                        text = " / ${formatMediaDuration(durationMs)}",
                        color = Color.White.copy(alpha = 0.65f),
                        style = MaterialTheme.typography.labelMedium,
                    )
                    Spacer(Modifier.weight(1f))
                    IconButton(
                        onClick = { isMuted = !isMuted },
                        modifier = Modifier.size(36.dp),
                    ) {
                        Icon(
                            imageVector = if (isMuted) Icons.AutoMirrored.Rounded.VolumeOff else Icons.AutoMirrored.Rounded.VolumeUp,
                            contentDescription = if (isMuted) "Включить звук" else "Выключить звук",
                            tint = Color.White,
                            modifier = Modifier.size(22.dp),
                        )
                    }
                    Spacer(Modifier.width(4.dp))
                }
            }
        }
    }
}
