package dev.relay.mesh.ui.screens.chat

import android.Manifest
import android.content.pm.PackageManager
import android.widget.Toast
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.unit.dp
import androidx.core.content.ContextCompat
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import dev.relay.mesh.core.ChatKind
import dev.relay.mesh.media.VoiceRecorder
import dev.relay.mesh.util.Haptics
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import kotlin.math.abs

internal class ChatVoiceRecorderState(
    val recording: Boolean,
    val locked: Boolean,
    val elapsedMs: Long,
    val amplitudes: FloatArray,
    val cancelHint: Float,
    val lockHint: Float,
    val voiceLevel: Float,
    val micModifier: Modifier,
    val onCancel: () -> Unit,
    val onSend: () -> Unit,
)

@Composable
internal fun rememberChatVoiceRecorderState(
    chatId: String,
    chatKind: ChatKind?,
    onVoiceRecorded: (String) -> Unit,
): ChatVoiceRecorderState {
    val context = LocalContext.current
    val view = LocalView.current
    val scope = rememberCoroutineScope()
    val recorder = remember { VoiceRecorder(context) }
    var recording by remember { mutableStateOf(false) }
    var locked by remember { mutableStateOf(false) }
    var cancelHint by remember { mutableFloatStateOf(0f) }
    var lockHint by remember { mutableFloatStateOf(0f) }
    var voiceLevel by remember { mutableFloatStateOf(0f) }
    var amplitudes by remember { mutableStateOf(FloatArray(28) { 0.14f }) }
    val elapsedMs by recorder.elapsedMs.collectAsStateWithLifecycle()

    DisposableEffect(chatId) {
        onDispose { recorder.cancel() }
    }
    LaunchedEffect(recording) {
        while (recording) {
            recorder.tick()
            delay(80)
        }
    }
    LaunchedEffect(recording) {
        recorder.waveform.collect { wave ->
            val stride = (wave.size / 28).coerceAtLeast(1)
            val next = FloatArray(28) { index ->
                val sample = wave.getOrElse(index * stride) { 0f }
                (abs(sample) * 1.6f + 0.1f).coerceIn(0.08f, 1f)
            }
            amplitudes = next
            voiceLevel = next.average().toFloat().coerceIn(0f, 1f)
        }
    }

    val permissionLauncher = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) {
        if (!it) Haptics.heavy(view)
    }

    val currentOnVoiceRecorded by rememberUpdatedState(onVoiceRecorded)
    fun startRecording() {
        if (chatKind == ChatKind.BROADCAST) {
            Haptics.recordCancel(view)
            Toast.makeText(context, "Голосовые доступны только в личных и групповых чатах", Toast.LENGTH_SHORT).show()
            return
        }
        if (ContextCompat.checkSelfPermission(context, Manifest.permission.RECORD_AUDIO) != PackageManager.PERMISSION_GRANTED) {
            permissionLauncher.launch(Manifest.permission.RECORD_AUDIO)
            return
        }
        if (recorder.start()) {
            recording = true
            locked = false
            cancelHint = 0f
            lockHint = 0f
            voiceLevel = 0f
            Haptics.recordStart(view)
        }
    }

    fun finishRecording(cancelled: Boolean) {
        if (!recording) return
        recording = false
        locked = false
        cancelHint = 0f
        lockHint = 0f
        voiceLevel = 0f
        scope.launch {
            if (cancelled) {
                withContext(Dispatchers.IO) { recorder.cancel() }
                Haptics.recordCancel(view)
            } else {
                val file = withContext(Dispatchers.IO) { recorder.stop() }
                if (file != null) {
                    Haptics.confirm(view)
                    currentOnVoiceRecorded(file.absolutePath)
                } else {
                    Haptics.recordCancel(view)
                    Toast.makeText(context, "Удерживайте микрофон для записи ГС", Toast.LENGTH_SHORT).show()
                }
            }
        }
    }

    val currentStart by rememberUpdatedState(::startRecording)
    val currentFinish by rememberUpdatedState(::finishRecording)
    val micGesture = remember(view, recorder) {
        Modifier.pointerInput(Unit) {
            val cancelThresholdPx = 92.dp.toPx()
            val lockThresholdPx = 76.dp.toPx()
            awaitEachGesture {
                val down = awaitFirstDown(requireUnconsumed = false)
                currentStart()
                if (!recorder.active.value) return@awaitEachGesture
                var dx = 0f
                var dy = 0f
                var lockedInGesture = false
                var cancelVibrated = false
                while (true) {
                    val event = awaitPointerEvent()
                    val change = event.changes.firstOrNull { it.id == down.id } ?: break
                    dx = change.position.x - down.position.x
                    dy = change.position.y - down.position.y
                    val nextCancel = (-dx / cancelThresholdPx).coerceIn(0f, 1f)
                    cancelHint = nextCancel
                    lockHint = if (dx > -cancelThresholdPx * 0.55f) {
                        (-dy / lockThresholdPx).coerceIn(0f, 1f)
                    } else 0f
                    if (nextCancel >= 0.85f && !cancelVibrated) {
                        cancelVibrated = true
                        Haptics.scrubTick(view)
                    } else if (nextCancel < 0.7f) {
                        cancelVibrated = false
                    }
                    if (change.pressed) {
                        change.consume()
                        if (!lockedInGesture && dy < -lockThresholdPx && dx > -cancelThresholdPx * 0.55f) {
                            lockedInGesture = true
                            locked = true
                            Haptics.recordLock(view)
                            cancelHint = 0f
                            lockHint = 0f
                        }
                    } else {
                        change.consume()
                        break
                    }
                }
                if (!lockedInGesture) currentFinish(dx < -cancelThresholdPx * 0.85f)
            }
        }
    }

    return ChatVoiceRecorderState(
        recording = recording,
        locked = locked,
        elapsedMs = elapsedMs,
        amplitudes = amplitudes,
        cancelHint = cancelHint,
        lockHint = lockHint,
        voiceLevel = voiceLevel,
        micModifier = micGesture,
        onCancel = { finishRecording(true) },
        onSend = { finishRecording(false) },
    )
}
