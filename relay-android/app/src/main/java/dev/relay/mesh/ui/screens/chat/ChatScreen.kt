package dev.relay.mesh.ui.screens.chat

import android.Manifest
import android.content.pm.PackageManager
import android.net.Uri
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.PickVisualMediaRequest
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.animateContentSize
import androidx.compose.animation.core.Spring
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.spring
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.scaleIn
import androidx.compose.animation.scaleOut
import androidx.compose.animation.slideInVertically
import androidx.compose.animation.slideOutVertically
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.Add
import androidx.compose.material.icons.rounded.ArrowBack
import androidx.compose.material.icons.rounded.Campaign
import androidx.compose.material.icons.rounded.Close
import androidx.compose.material.icons.rounded.Description
import androidx.compose.material.icons.rounded.Image
import androidx.compose.material.icons.rounded.Lock
import androidx.compose.material.icons.rounded.Mic
import androidx.compose.material.icons.rounded.Send
import androidx.compose.material.icons.rounded.Stop
import androidx.compose.material.icons.rounded.Verified
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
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
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import androidx.core.content.ContextCompat
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.viewmodel.compose.viewModel
import coil.compose.AsyncImage
import dev.relay.mesh.RelayRuntime
import dev.relay.mesh.core.ChatKind
import dev.relay.mesh.core.MediaType
import dev.relay.mesh.core.Message
import dev.relay.mesh.core.MessageKind
import dev.relay.mesh.media.MediaPipeline
import dev.relay.mesh.media.VoiceRecorder
import dev.relay.mesh.ui.components.MeshAvatar
import dev.relay.mesh.ui.components.MessageBubble
import dev.relay.mesh.ui.components.NearbyPulse
import dev.relay.mesh.ui.components.clickableNoRipple
import dev.relay.mesh.ui.components.glassSurface
import dev.relay.mesh.ui.theme.LocalRelayColors
import dev.relay.mesh.ui.viewmodel.ChatViewModel
import dev.relay.mesh.ui.viewmodel.RelayViewModelFactory
import dev.relay.mesh.util.Haptics
import dev.relay.mesh.util.formatDuration
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import java.io.File
import kotlin.math.abs
import kotlin.math.roundToInt

@OptIn(ExperimentalFoundationApi::class)
@Composable
fun ChatScreen(chatId: String, onBack: () -> Unit) {
    val repository = RelayRuntime.repository
    val vm: ChatViewModel = viewModel(
        key = "chat-$chatId",
        factory = RelayViewModelFactory(repository, chatId),
    )
    val context = LocalContext.current
    val view = LocalView.current
    val colors = LocalRelayColors.current
    val focus = LocalFocusManager.current
    val scope = rememberCoroutineScope()
    val messages by vm.messages.collectAsStateWithLifecycle()
    val chat by vm.chat.collectAsStateWithLifecycle()
    val replyTo by vm.replyTo.collectAsStateWithLifecycle()
    val sending by vm.sending.collectAsStateWithLifecycle()
    val error by vm.error.collectAsStateWithLifecycle()
    val peers by RelayRuntime.coordinator.peers.collectAsStateWithLifecycle()
    var input by remember { mutableStateOf("") }
    var preview by remember { mutableStateOf<Message?>(null) }
    var attachOpen by remember { mutableStateOf(false) }
    var showInfo by remember { mutableStateOf(false) }
    val recorder = remember { VoiceRecorder(context) }
    var recording by remember { mutableStateOf(false) }
    var locked by remember { mutableStateOf(false) }
    var cancelHint by remember { mutableFloatStateOf(0f) }
    var lockHint by remember { mutableFloatStateOf(0f) }
    var amplitudes by remember { mutableStateOf(FloatArray(24) { 0.18f }) }

    DisposableEffect(Unit) {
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
            val stride = (wave.size / 24).coerceAtLeast(1)
            amplitudes = FloatArray(24) { i ->
                val sample = wave.getOrElse(i * stride) { 0f }
                (abs(sample) * 1.5f + 0.12f).coerceIn(0.08f, 1f)
            }
        }
    }
    LaunchedEffect(messages.size) {
        if (messages.isNotEmpty()) {
            delay(30)
        }
    }
    LaunchedEffect(Unit) {
        repository.events.collect { events ->
            if (events.messages.any { it.chatId == chatId && !it.isOutgoing }) {
                Haptics.tick(view)
            }
        }
    }

    val permissionLauncher = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { granted ->
        if (!granted) Haptics.heavy(view)
    }
    val photoPicker = rememberLauncherForActivityResult(ActivityResultContracts.PickVisualMedia()) { uri ->
        if (uri != null) {
            scope.launch {
                val file = withContext(Dispatchers.IO) {
                    runCatching { MediaPipeline.compressImage(context, uri) }.getOrNull()
                }
                if (file != null) vm.sendMedia(file.absolutePath, MediaType.IMAGE)
            }
        }
    }
    val filePicker = rememberLauncherForActivityResult(ActivityResultContracts.GetContent()) { uri ->
        if (uri != null) {
            scope.launch {
                val file = withContext(Dispatchers.IO) {
                    runCatching { MediaPipeline.copyToCache(context, uri) }.getOrNull()
                }
                if (file != null) vm.sendMedia(file.absolutePath, MediaType.FILE, 32_768u)
            }
        }
    }

    fun sendText() {
        if (input.isBlank()) return
        Haptics.click(view)
        vm.sendText(input)
        input = ""
        focus.clearFocus()
    }

    fun startRecording() {
        if (ContextCompat.checkSelfPermission(context, Manifest.permission.RECORD_AUDIO) != PackageManager.PERMISSION_GRANTED) {
            permissionLauncher.launch(Manifest.permission.RECORD_AUDIO)
            return
        }
        if (recorder.start()) {
            recording = true
            locked = false
            cancelHint = 0f
            lockHint = 0f
            Haptics.tick(view)
        }
    }

    fun finishRecording(cancelled: Boolean) {
        if (!recording) return
        recording = false
        locked = false
        val file = if (cancelled) {
            recorder.cancel()
            null
        } else {
            recorder.stop()
        }
        if (file != null) {
            Haptics.confirm(view)
            vm.sendMedia(file.absolutePath, MediaType.VOICE)
        } else {
            Haptics.tick(view)
        }
    }

    val currentStart by rememberUpdatedState(::startRecording)
    val currentFinish by rememberUpdatedState(::finishRecording)

    Box(
        modifier = Modifier
            .fillMaxSize()
            .background(
                Brush.verticalGradient(
                    listOf(
                        MaterialTheme.colorScheme.background,
                        MaterialTheme.colorScheme.background,
                        colors.accent.copy(alpha = 0.025f),
                    ),
                ),
            ),
    ) {
        Column(
            modifier = Modifier
                .fillMaxSize()
                .windowInsetsPadding(WindowInsets.safeDrawing)
                .imePadding(),
        ) {
            ChatHeader(
                chat = chat,
                peerCount = peers.size,
                onBack = onBack,
                onInfo = { showInfo = true },
            )
            val listState = rememberLazyListState()
            LaunchedEffect(messages.size) {
                if (messages.isNotEmpty()) listState.animateScrollToItem(messages.lastIndex)
            }
            Box(Modifier.weight(1f).fillMaxWidth()) {
                if (messages.isEmpty()) {
                    EmptyChat(chat?.kind ?: ChatKind.DIRECT)
                } else {
                    LazyColumn(
                        state = listState,
                        modifier = Modifier.fillMaxSize(),
                        contentPadding = androidx.compose.foundation.layout.PaddingValues(
                            start = 12.dp,
                            end = 12.dp,
                            top = 10.dp,
                            bottom = 12.dp,
                        ),
                        verticalArrangement = Arrangement.spacedBy(5.dp),
                    ) {
                        items(messages, key = { it.id }) { message ->
                            MessageBubble(
                                message = message,
                                showSender = chat?.kind != ChatKind.DIRECT && !message.isOutgoing,
                                onReply = { vm.setReply(it); Haptics.tick(view) },
                                onOpenMedia = { preview = it },
                                modifier = Modifier.animateItemPlacement(
                                    animationSpec = spring(
                                        dampingRatio = Spring.DampingRatioMediumBouncy,
                                        stiffness = Spring.StiffnessMediumLow,
                                    ),
                                ),
                            )
                        }
                    }
                    if (sending) {
                        Row(
                            modifier = Modifier
                                .align(Alignment.BottomCenter)
                                .padding(bottom = 8.dp)
                                .glassSurface(RoundedCornerShape(50))
                                .padding(horizontal = 14.dp, vertical = 7.dp),
                            verticalAlignment = Alignment.CenterVertically,
                        ) {
                            CircularProgressIndicator(
                                modifier = Modifier.size(14.dp),
                                strokeWidth = 2.dp,
                                color = colors.accent,
                            )
                            Spacer(Modifier.width(8.dp))
                            Text("Шифруем и нарезаем…", color = colors.muted, style = MaterialTheme.typography.labelSmall)
                        }
                    }
                }
            }

            AnimatedVisibility(
                visible = recording,
                enter = fadeIn() + slideInVertically { it },
                exit = fadeOut() + slideOutVertically { it },
            ) {
                RecordingPanel(
                    elapsed = recorder.elapsedMs.collectAsStateWithLifecycle().value,
                    amplitudes = amplitudes,
                    locked = locked,
                    cancelProgress = cancelHint,
                    lockProgress = lockHint,
                    onStop = { finishRecording(false) },
                )
            }
            AnimatedVisibility(visible = replyTo != null && !recording, enter = fadeIn() + slideInVertically { it / 2 }, exit = fadeOut()) {
                replyTo?.let { ReplyBar(message = it, onCancel = { vm.setReply(null) }) }
            }
            if (error != null) {
                Row(
                    modifier = Modifier
                        .fillMaxWidth()
                        .padding(horizontal = 12.dp, vertical = 4.dp)
                        .glassSurface(RoundedCornerShape(14.dp))
                        .clickable { vm.clearError() }
                        .padding(horizontal = 12.dp, vertical = 8.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Text(
                        text = error.orEmpty(),
                        color = colors.danger,
                        style = MaterialTheme.typography.labelSmall,
                        modifier = Modifier.weight(1f),
                    )
                    Icon(Icons.Rounded.Close, contentDescription = "Скрыть", tint = colors.muted, modifier = Modifier.size(16.dp))
                }
            }
            Composer(
                value = input,
                onValueChange = { input = it },
                recording = recording,
                locked = locked,
                onSend = ::sendText,
                onAttach = { attachOpen = true },
                micModifier = Modifier
                    .pointerInput(Unit) {
                        awaitEachGesture {
                            val down = awaitFirstDown(requireUnconsumed = false)
                            currentStart()
                            if (!recording) {
                                // Permission was requested; the gesture cannot
                                // retroactively begin recording.
                                return@awaitEachGesture
                            }
                            var dx = 0f
                            var dy = 0f
                            while (true) {
                                val event = awaitPointerEvent()
                                val change = event.changes.firstOrNull { it.id == down.id } ?: break
                                dx = change.position.x - down.position.x
                                dy = change.position.y - down.position.y
                                cancelHint = (-dx / 360f).coerceIn(0f, 1f)
                                lockHint = (-dy / 260f).coerceIn(0f, 1f)
                                if (change.pressed) {
                                    change.consume()
                                    if (!locked && dy < -190f && dx > -240f) {
                                        locked = true
                                        Haptics.heavy(view)
                                        cancelHint = 0f
                                        lockHint = 0f
                                    }
                                } else {
                                    change.consume()
                                    break
                                }
                            }
                            if (!locked) {
                                if (dx < -240f) {
                                    currentFinish(true)
                                } else {
                                    currentFinish(false)
                                }
                            }
                        }
                    },
                onStopRecording = { finishRecording(false) },
            )
            Spacer(Modifier.navigationBarsPadding())
        }

        DropdownMenu(
            expanded = attachOpen,
            onDismissRequest = { attachOpen = false },
        ) {
            DropdownMenuItem(
                text = { Text("Фото") },
                leadingIcon = { Icon(Icons.Rounded.Image, contentDescription = null) },
                onClick = {
                    attachOpen = false
                    photoPicker.launch(PickVisualMediaRequest(ActivityResultContracts.PickVisualMedia.ImageOnly))
                },
            )
            DropdownMenuItem(
                text = { Text("Файл") },
                leadingIcon = { Icon(Icons.Rounded.Description, contentDescription = null) },
                onClick = {
                    attachOpen = false
                    filePicker.launch("*/*")
                },
            )
        }

        if (showInfo) {
            AlertDialog(
                onDismissRequest = { showInfo = false },
                containerColor = MaterialTheme.colorScheme.surface,
                title = { Text(chat?.title ?: "Чат") },
                text = {
                    Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                        InfoRow("Тип", when (chat?.kind) {
                            ChatKind.BROADCAST -> "Локальный эфир"
                            ChatKind.GROUP -> "Группа"
                            else -> "Личный чат"
                        })
                        InfoRow("Узлов в радиусе", peers.size.toString())
                        InfoRow("Участников", (chat?.memberCount ?: 0).toString())
                        InfoRow("TTL", if (chat?.kind == ChatKind.BROADCAST) "2 прыжка" else "7 прыжков")
                        InfoRow("Шифрование", when (chat?.kind) {
                            ChatKind.BROADCAST -> "Ed25519 подпись"
                            ChatKind.GROUP -> "Sender Key + ChaCha20"
                            else -> "Noise XX + ChaCha20"
                        })
                        Text(
                            text = "Серверов нет. Пакеты живут в памяти соседей только пока не истёк TTL.",
                            color = colors.muted,
                            style = MaterialTheme.typography.labelSmall,
                            modifier = Modifier.padding(top = 4.dp),
                        )
                    }
                },
                confirmButton = {
                    TextButton(onClick = { showInfo = false }) { Text("Понятно") }
                },
            )
        }

        preview?.let { message ->
            val path = message.media?.filePath
            if (path != null) {
                Dialog(
                    onDismissRequest = { preview = null },
                    properties = DialogProperties(usePlatformDefaultWidth = false),
                ) {
                    Box(
                        Modifier
                            .fillMaxSize()
                            .background(Color.Black.copy(alpha = 0.97f))
                            .clickable { preview = null },
                        contentAlignment = Alignment.Center,
                    ) {
                        AsyncImage(
                            model = File(path),
                            contentDescription = "Фото",
                            contentScale = ContentScale.Fit,
                            modifier = Modifier.fillMaxSize().padding(12.dp),
                        )
                        IconButton(
                            onClick = { preview = null },
                            modifier = Modifier.align(Alignment.TopEnd).padding(20.dp),
                        ) {
                            Icon(Icons.Rounded.Close, contentDescription = "Закрыть", tint = Color.White)
                        }
                    }
                }
            }
        }
    }
}

@Composable
private fun ChatHeader(
    chat: dev.relay.mesh.core.ChatSummary?,
    peerCount: Int,
    onBack: () -> Unit,
    onInfo: () -> Unit,
) {
    val colors = LocalRelayColors.current
    val view = LocalView.current
    val kind = chat?.kind ?: ChatKind.DIRECT
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .glassSurface(RoundedCornerShape(bottomStart = 22.dp, bottomEnd = 22.dp))
            .padding(horizontal = 6.dp, vertical = 8.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        IconButton(onClick = { Haptics.tick(view); onBack() }) {
            Icon(Icons.Rounded.ArrowBack, contentDescription = "Назад", tint = MaterialTheme.colorScheme.onBackground)
        }
        if (kind == ChatKind.BROADCAST) {
            Box(
                Modifier.size(42.dp).clip(CircleShape).background(colors.accent.copy(alpha = 0.12f)),
                contentAlignment = Alignment.Center,
            ) {
                Icon(Icons.Rounded.Campaign, contentDescription = null, tint = colors.accent)
            }
        } else {
            MeshAvatar(name = chat?.title ?: "Relay", id = chat?.id ?: "chat", size = 42.dp)
        }
        Spacer(Modifier.width(10.dp))
        Column(Modifier.weight(1f).clickable(onClick = onInfo)) {
            Text(
                text = chat?.title ?: "Чат",
                style = MaterialTheme.typography.titleMedium,
                color = MaterialTheme.colorScheme.onBackground,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
            Row(verticalAlignment = Alignment.CenterVertically) {
                if (kind == ChatKind.BROADCAST) {
                    NearbyPulse(active = peerCount > 0, color = colors.online, size = 11.dp)
                    Spacer(Modifier.width(5.dp))
                }
                Text(
                    text = when (kind) {
                        ChatKind.BROADCAST -> "TTL 2 · все рядом · без друзей"
                        ChatKind.GROUP -> "${chat?.memberCount ?: 0} участников · Sender Keys"
                        ChatKind.DIRECT -> "офлайн · Noise XX"
                    },
                    style = MaterialTheme.typography.labelSmall,
                    color = colors.muted,
                )
            }
        }
        Icon(
            if (kind == ChatKind.BROADCAST) Icons.Rounded.Campaign else Icons.Rounded.Lock,
            contentDescription = null,
            tint = colors.accent.copy(alpha = 0.7f),
            modifier = Modifier.size(17.dp),
        )
        Spacer(Modifier.width(12.dp))
    }
}

@Composable
private fun Composer(
    value: String,
    onValueChange: (String) -> Unit,
    recording: Boolean,
    locked: Boolean,
    onSend: () -> Unit,
    onAttach: () -> Unit,
    micModifier: Modifier,
    onStopRecording: () -> Unit,
) {
    val colors = LocalRelayColors.current
    val view = LocalView.current
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .padding(horizontal = 10.dp, vertical = 7.dp)
            .glassSurface(RoundedCornerShape(26.dp))
            .padding(horizontal = 8.dp, vertical = 7.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        IconButton(onClick = { Haptics.tick(view); onAttach() }, enabled = !recording) {
            Icon(Icons.Rounded.Add, contentDescription = "Вложение", tint = colors.muted)
        }
        if (recording) {
            Row(Modifier.weight(1f), verticalAlignment = Alignment.CenterVertically) {
                Box(Modifier.size(7.dp).clip(CircleShape).background(colors.danger))
                Spacer(Modifier.width(8.dp))
                Text(
                    text = if (locked) "Запись зафиксирована" else "Запись…",
                    color = if (locked) colors.accent else colors.danger,
                    style = MaterialTheme.typography.bodyMedium,
                )
            }
        } else {
            BasicTextField(
                value = value,
                onValueChange = onValueChange,
                textStyle = MaterialTheme.typography.bodyLarge.copy(
                    color = MaterialTheme.colorScheme.onSurface,
                ),
                cursorBrush = SolidColor(colors.accent),
                maxLines = 6,
                keyboardOptions = KeyboardOptions(imeAction = ImeAction.Default),
                keyboardActions = KeyboardActions(onSend = { onSend() }),
                modifier = Modifier
                    .weight(1f)
                    .padding(horizontal = 4.dp)
                    .widthIn(max = 600.dp),
                decorationBox = { inner ->
                    Box {
                        if (value.isEmpty()) {
                            Text(
                                text = "Сообщение",
                                color = colors.muted,
                                style = MaterialTheme.typography.bodyLarge,
                            )
                        }
                        inner()
                    }
                },
            )
        }
        // Keep this button at the same composition slot for the whole gesture.
        // Replacing it with a different node while the finger is down would
        // cancel pointerInput before ACTION_UP and leave the recorder running.
        if (!recording && value.isNotBlank()) {
            IconButton(
                onClick = { Haptics.click(view); onSend() },
                modifier = Modifier.size(46.dp).clip(CircleShape).background(colors.accent),
            ) {
                Icon(Icons.Rounded.Send, contentDescription = "Отправить", tint = Color(0xFF04221C))
            }
        } else {
            Box(
                modifier = Modifier
                    .size(46.dp)
                    .clip(CircleShape)
                    .background(if (recording) colors.danger else colors.accent)
                    .then(
                        if (locked) {
                            Modifier.clickableNoRipple {
                                Haptics.heavy(view)
                                onStopRecording()
                            }
                        } else {
                            micModifier
                        },
                    ),
                contentAlignment = Alignment.Center,
            ) {
                Icon(
                    imageVector = if (locked) Icons.Rounded.Stop else Icons.Rounded.Mic,
                    contentDescription = if (locked) "Отправить голосовое" else "Удерживайте для записи",
                    tint = if (recording) Color.White else Color(0xFF04221C),
                )
            }
        }
    }
}

@Composable
private fun InfoRow(label: String, value: String) {
    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
        Text(label, color = LocalRelayColors.current.muted, style = MaterialTheme.typography.bodyMedium)
        Text(value, color = MaterialTheme.colorScheme.onSurface, style = MaterialTheme.typography.bodyMedium)
    }
}

@Composable
private fun ReplyBar(message: Message, onCancel: () -> Unit) {
    val colors = LocalRelayColors.current
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .padding(horizontal = 12.dp)
            .glassSurface(RoundedCornerShape(topStart = 14.dp, topEnd = 14.dp, bottomStart = 6.dp, bottomEnd = 6.dp))
            .padding(horizontal = 12.dp, vertical = 8.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Box(Modifier.width(3.dp).height(28.dp).clip(RoundedCornerShape(2.dp)).background(colors.accent))
        Spacer(Modifier.width(9.dp))
        Column(Modifier.weight(1f)) {
            Text("Ответ", color = colors.accent, style = MaterialTheme.typography.labelSmall, fontWeight = FontWeight.SemiBold)
            Text(
                text = message.text.ifBlank {
                    if (message.media != null) "Вложение" else "Сообщение"
                },
                color = colors.muted,
                style = MaterialTheme.typography.bodyMedium,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
        }
        IconButton(onClick = onCancel, modifier = Modifier.size(32.dp)) {
            Icon(Icons.Rounded.Close, contentDescription = "Отменить ответ", tint = colors.muted)
        }
    }
}

@Composable
private fun RecordingPanel(
    elapsed: Long,
    amplitudes: FloatArray,
    locked: Boolean,
    cancelProgress: Float,
    lockProgress: Float,
    onStop: () -> Unit,
) {
    val colors = LocalRelayColors.current
    val view = LocalView.current
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .padding(horizontal = 12.dp, vertical = 4.dp)
            .glassSurface(RoundedCornerShape(20.dp))
            .padding(horizontal = 14.dp, vertical = 10.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Box(Modifier.size(34.dp).clip(CircleShape).background(colors.danger.copy(alpha = 0.16f)), contentAlignment = Alignment.Center) {
            Box(Modifier.size(9.dp).clip(CircleShape).background(colors.danger))
        }
        Spacer(Modifier.width(10.dp))
        Text(
            text = formatDuration(elapsed),
            color = MaterialTheme.colorScheme.onSurface,
            style = MaterialTheme.typography.bodyMedium,
            fontWeight = FontWeight.Medium,
        )
        Spacer(Modifier.width(10.dp))
        Canvas(Modifier.weight(1f).height(30.dp)) {
            val step = size.width / amplitudes.size
            amplitudes.forEachIndexed { index, amplitude ->
                val h = (4.dp.toPx() + amplitude * (size.height - 4.dp.toPx())).coerceAtMost(size.height)
                val x = index * step + step / 2f
                drawLine(
                    color = colors.accent.copy(alpha = 0.82f),
                    start = Offset(x, size.height / 2f - h / 2f),
                    end = Offset(x, size.height / 2f + h / 2f),
                    strokeWidth = 2.dp.toPx(),
                    cap = StrokeCap.Round,
                )
            }
        }
        Spacer(Modifier.width(8.dp))
        Text(
            text = if (locked) "Фиксация · отпустите кнопку" else if (cancelProgress > 0.35f) {
                "Отпустите — отмена"
            } else {
                "← отмена · ↑ фиксация"
            },
            color = when {
                cancelProgress > 0.35f -> colors.danger
                locked -> colors.accent
                else -> colors.muted
            },
            style = MaterialTheme.typography.labelSmall,
            modifier = Modifier.widthIn(max = 116.dp),
        )
        if (locked) {
            IconButton(onClick = { Haptics.click(view); onStop() }, modifier = Modifier.size(34.dp)) {
                Icon(Icons.Rounded.Send, contentDescription = "Отправить голосовое", tint = colors.accent, modifier = Modifier.size(18.dp))
            }
        }
    }
}

@Composable
private fun EmptyChat(kind: ChatKind) {
    val colors = LocalRelayColors.current
    Column(
        modifier = Modifier.fillMaxSize().padding(32.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.Center,
    ) {
        Box(
            Modifier.size(70.dp).clip(CircleShape).background(colors.accent.copy(alpha = 0.09f)),
            contentAlignment = Alignment.Center,
        ) {
            Icon(
                imageVector = when (kind) {
                    ChatKind.BROADCAST -> Icons.Rounded.Campaign
                    else -> Icons.Rounded.Lock
                },
                contentDescription = null,
                tint = colors.accent,
                modifier = Modifier.size(30.dp),
            )
        }
        Spacer(Modifier.height(14.dp))
        Text(
            text = when (kind) {
                ChatKind.BROADCAST -> "Локальный эфир"
                ChatKind.GROUP -> "Групповой канал"
                ChatKind.DIRECT -> "Сквозное шифрование"
            },
            style = MaterialTheme.typography.titleLarge,
            color = MaterialTheme.colorScheme.onBackground,
        )
        Text(
            text = when (kind) {
                ChatKind.BROADCAST -> "Сообщения идут на 2 прыжка во все стороны. Друзья не нужны, интернет не нужен."
                ChatKind.GROUP -> "Sender Keys шифруют каждое сообщение отдельно для участников группы."
                ChatKind.DIRECT -> "Noise XX поднимает сессию напрямую. Даже без сети ключи докажут, кто автор."
            },
            color = colors.muted,
            style = MaterialTheme.typography.bodyMedium,
            textAlign = androidx.compose.ui.text.style.TextAlign.Center,
            modifier = Modifier.padding(top = 7.dp),
        )
    }
}
