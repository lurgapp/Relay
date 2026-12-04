package dev.relay.mesh.ui.screens.chat

import android.Manifest
import android.content.pm.PackageManager
import android.widget.Toast
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.PickVisualMediaRequest
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.core.tween
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.scaleIn
import androidx.compose.animation.scaleOut
import androidx.compose.animation.slideInVertically
import androidx.compose.animation.slideOutVertically
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.border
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
import androidx.compose.foundation.layout.ime
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.size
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
import androidx.compose.material.icons.rounded.ArrowBack
import androidx.compose.material.icons.rounded.AttachFile
import androidx.compose.material.icons.rounded.Campaign
import androidx.compose.material.icons.rounded.Close
import androidx.compose.material.icons.rounded.Groups
import androidx.compose.material.icons.rounded.Lock
import androidx.compose.material.icons.rounded.Mic
import androidx.compose.material.icons.rounded.Send
import androidx.compose.material.icons.rounded.Stop
import androidx.compose.material.icons.rounded.Verified
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.platform.LocalSoftwareKeyboardController
import androidx.compose.ui.platform.LocalTextToolbar
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import androidx.core.content.ContextCompat
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.viewmodel.compose.viewModel
import dev.relay.mesh.RelayRuntime
import dev.relay.mesh.core.ChatKind
import dev.relay.mesh.core.ChatSummary
import dev.relay.mesh.core.MediaType
import dev.relay.mesh.core.Message
import dev.relay.mesh.core.MessageStatus
import dev.relay.mesh.media.MediaPipeline
import dev.relay.mesh.media.VoiceRecorder
import dev.relay.mesh.ui.components.ChatBackdrop
import dev.relay.mesh.ui.components.LocalPulseDot
import dev.relay.mesh.ui.components.MeshAvatar
import dev.relay.mesh.ui.components.MessageBubble
import dev.relay.mesh.ui.components.SwipeBackToClose
import dev.relay.mesh.ui.text.RelayTextToolbar
import dev.relay.mesh.ui.text.applyInlineFormat
import dev.relay.mesh.ui.theme.LocalRelayColors
import dev.relay.mesh.ui.viewmodel.ChatViewModel
import dev.relay.mesh.ui.viewmodel.RelayViewModelFactory
import dev.relay.mesh.util.Haptics
import dev.relay.mesh.util.formatDuration
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import kotlin.math.abs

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
    val keyboard = LocalSoftwareKeyboardController.current
    val density = LocalDensity.current
    val imeVisible = WindowInsets.ime.getBottom(density) > 0
    val messages by vm.messages.collectAsStateWithLifecycle()
    val chat by vm.chat.collectAsStateWithLifecycle()
    val replyTo by vm.replyTo.collectAsStateWithLifecycle()
    val sending by vm.sending.collectAsStateWithLifecycle()
    val nodeCount by RelayRuntime.coordinator.nodeCount.collectAsStateWithLifecycle()
    var input by remember { mutableStateOf(TextFieldValue("")) }
    var inputGeneration by remember { mutableIntStateOf(0) }
    val scope = rememberCoroutineScope()
    var showInfo by remember { mutableStateOf(false) }
    var preview by remember { mutableStateOf<Message?>(null) }
    val recorder = remember { VoiceRecorder(context) }
    var recording by remember { mutableStateOf(false) }
    var locked by remember { mutableStateOf(false) }
    var cancelHint by remember { mutableFloatStateOf(0f) }
    var amplitudes by remember { mutableStateOf(FloatArray(24) { 0.18f }) }

    DisposableEffect(Unit) { onDispose { recorder.cancel() } }
    LaunchedEffect(recording) {
        while (recording) { recorder.tick(); delay(80) }
    }
    LaunchedEffect(recording) {
        recorder.waveform.collect { wave ->
            val stride = (wave.size / 24).coerceAtLeast(1)
            amplitudes = FloatArray(24) { index ->
                val sample = wave.getOrElse(index * stride) { 0f }
                (abs(sample) * 1.5f + 0.12f).coerceIn(0.08f, 1f)
            }
        }
    }
    LaunchedEffect(Unit) {
        repository.events.collect { events ->
            if (events.messages.any { it.chatId == chatId && !it.isOutgoing && it.kind != dev.relay.mesh.core.MessageKind.SYSTEM }) {
                Haptics.tick(view)
            }
        }
    }

    val permissionLauncher = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) {
        if (!it) Haptics.heavy(view)
    }

    val photoPicker = rememberLauncherForActivityResult(ActivityResultContracts.PickVisualMedia()) { uri ->
        if (uri != null) {
            Haptics.tick(view)
            scope.launch {
                val file = withContext(Dispatchers.IO) {
                    runCatching { MediaPipeline.compressImage(context, uri) }.getOrNull()
                }
                if (file != null) {
                    vm.sendMedia(file.absolutePath, MediaType.IMAGE)
                } else {
                    Haptics.heavy(view)
                    Toast.makeText(context, "Не удалось подготовить фото", Toast.LENGTH_SHORT).show()
                }
            }
        }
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
            Haptics.tick(view)
        }
    }

    fun finishRecording(cancelled: Boolean) {
        if (!recording) return
        recording = false
        locked = false
        val file = if (cancelled) { recorder.cancel(); null } else recorder.stop()
        if (file != null) {
            Haptics.confirm(view)
            vm.sendMedia(file.absolutePath, MediaType.VOICE)
        }
    }

    val currentStart by rememberUpdatedState(::startRecording)
    val currentFinish by rememberUpdatedState(::finishRecording)
    val micGesture = remember(view) {
        Modifier.pointerInput(Unit) {
            awaitEachGesture {
                val down = awaitFirstDown(requireUnconsumed = false)
                currentStart()
                if (!recording) return@awaitEachGesture
                var dx = 0f
                var dy = 0f
                while (true) {
                    val event = awaitPointerEvent()
                    val change = event.changes.firstOrNull { it.id == down.id } ?: break
                    dx = change.position.x - down.position.x
                    dy = change.position.y - down.position.y
                    cancelHint = (-dx / 360f).coerceIn(0f, 1f)
                    if (change.pressed) {
                        change.consume()
                        if (!locked && dy < -190f && dx > -240f) {
                            locked = true
                            Haptics.heavy(view)
                            cancelHint = 0f
                        }
                    } else {
                        change.consume()
                        break
                    }
                }
                if (!locked) currentFinish(dx < -240f)
            }
        }
    }

    val hideKeyboard = {
        keyboard?.hide()
        focus.clearFocus(force = true)
    }

    SwipeBackToClose(
        onBack = {
            hideKeyboard()
            onBack()
        },
        onSwipeStart = hideKeyboard,
    ) {
    Column(
        Modifier
            .fillMaxSize()
            .background(colors.chatBackground)
            .windowInsetsPadding(WindowInsets.safeDrawing),
    ) {
        ChatHeader(
            chat = chat,
            peerCount = nodeCount,
            onBack = {
                hideKeyboard()
                onBack()
            },
            onInfo = { showInfo = true },
        )
        val listState = rememberLazyListState()
        LaunchedEffect(messages.size) {
            if (messages.isNotEmpty()) listState.animateScrollToItem(messages.lastIndex)
        }
        Box(
            Modifier
                .weight(1f)
                .fillMaxWidth()
                .hideKeyboardOnSwipeDown(imeVisible, hideKeyboard),
        ) {
            ChatBackdrop(Modifier.matchParentSize())
            if (messages.isEmpty()) {
                EmptyChat(chat?.kind ?: ChatKind.DIRECT)
            } else {
                LazyColumn(
                    state = listState,
                    modifier = Modifier.fillMaxSize(),
                    contentPadding = androidx.compose.foundation.layout.PaddingValues(
                        start = 12.dp, end = 12.dp, top = 10.dp, bottom = 10.dp,
                    ),
                    verticalArrangement = Arrangement.spacedBy(5.dp),
                ) {
                    item { DatePill() }
                    items(messages, key = { it.id }) { message ->
                        LiveMessageBubble(
                            message = message,
                            showSender = chat?.kind != ChatKind.DIRECT && !message.isOutgoing,
                            onReply = { vm.setReply(it); Haptics.tick(view) },
                            onOpenMedia = { preview = it },
                        )
                    }
                }
            }
            if (sending) {
                Row(
                    Modifier
                        .align(Alignment.BottomCenter)
                        .padding(bottom = 6.dp)
                        .clip(RoundedCornerShape(999.dp))
                        .background(colors.surface.copy(alpha = 0.94f))
                        .padding(horizontal = 12.dp, vertical = 6.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Text("Шифруем и нарезаем…", color = colors.muted, style = MaterialTheme.typography.labelSmall)
                }
            }
        }

        AnimatedVisibility(
            visible = recording,
            enter = fadeIn() + slideInVertically { it / 2 },
            exit = fadeOut() + slideOutVertically { it / 2 },
        ) {
            RecordingPanel(
                elapsed = recorder.elapsedMs.collectAsStateWithLifecycle().value,
                amplitudes = amplitudes,
                locked = locked,
                cancelProgress = cancelHint,
                onStop = { finishRecording(false) },
            )
        }
        AnimatedVisibility(visible = replyTo != null && !recording) {
            replyTo?.let { ReplyBar(message = it, onCancel = { vm.setReply(null) }) }
        }
        Composer(
            value = input,
            generation = inputGeneration,
            onValueChange = { input = it },
            onPickPhoto = {
                photoPicker.launch(PickVisualMediaRequest(ActivityResultContracts.PickVisualMedia.ImageOnly))
            },
            recording = recording,
            locked = locked,
            onSend = {
                val body = input.text
                if (body.isNotBlank()) {
                    Haptics.click(view)
                    vm.sendText(body)
                    // Flush the IME composition with the field, otherwise some
                    // keyboards restore the sent fragment one frame later.
                    input = TextFieldValue("")
                    focus.clearFocus(force = true)
                    inputGeneration += 1
                }
            },
            onStopRecording = { finishRecording(false) },
            micModifier = micGesture,
            modifier = Modifier.hideKeyboardOnSwipeDown(imeVisible, hideKeyboard),
        )
    }
    }

    if (showInfo) {
        AlertDialog(
            onDismissRequest = { showInfo = false },
            containerColor = colors.surface,
            title = { Text(chat?.title ?: "Чат", color = colors.text) },
            text = {
                Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    InfoRow("Тип", when (chat?.kind) {
                        ChatKind.BROADCAST -> "Локальный эфир"
                        ChatKind.GROUP -> "Группа"
                        else -> "Личный чат"
                    })
                    InfoRow("Узлов в радиусе", nodeCount.toString())
                    InfoRow("Участников", (chat?.memberCount ?: 0).toString())
                    InfoRow("TTL", if (chat?.kind == ChatKind.BROADCAST) "2 прыжка" else "7 прыжков")
                    InfoRow("Шифрование", when (chat?.kind) {
                        ChatKind.BROADCAST -> "Ed25519 подпись"
                        ChatKind.GROUP -> "Sender Key + ChaCha20"
                        else -> "Noise XX + ChaCha20"
                    })
                }
            },
            confirmButton = { TextButton(onClick = { showInfo = false }) { Text("Понятно") } },
        )
    }

    preview?.let { message ->
        val path = message.media?.filePath
        if (path != null) {
            Dialog(onDismissRequest = { preview = null }, properties = DialogProperties(usePlatformDefaultWidth = false)) {
                Box(Modifier.fillMaxSize().background(Color.Black.copy(alpha = 0.97f)).clickable { preview = null }, contentAlignment = Alignment.Center) {
                    coil.compose.AsyncImage(
                        model = java.io.File(path),
                        contentDescription = "Фото",
                        contentScale = androidx.compose.ui.layout.ContentScale.Fit,
                        modifier = Modifier.fillMaxSize().padding(12.dp),
                    )
                    IconButton(onClick = { preview = null }, modifier = Modifier.align(Alignment.TopEnd).padding(20.dp)) {
                        Icon(Icons.Rounded.Close, contentDescription = "Закрыть", tint = Color.White)
                    }
                }
            }
        }
    }
}

private fun Modifier.hideKeyboardOnSwipeDown(
    imeVisible: Boolean,
    onHide: () -> Unit,
): Modifier = if (!imeVisible) {
    this
} else {
    pointerInput(imeVisible) {
        awaitEachGesture {
            val down = awaitFirstDown(requireUnconsumed = false, pass = PointerEventPass.Initial)
            val threshold = viewConfiguration.touchSlop * 2.5f
            while (true) {
                val event = awaitPointerEvent(pass = PointerEventPass.Initial)
                val change = event.changes.firstOrNull { it.id == down.id } ?: break
                val dx = change.position.x - down.position.x
                val dy = change.position.y - down.position.y
                if (dy > threshold && dy > abs(dx) * 1.25f) {
                    onHide()
                    break
                }
                if (!change.pressed) break
            }
        }
    }
}

@Composable
private fun LiveMessageBubble(
    message: Message,
    showSender: Boolean,
    onReply: (Message) -> Unit,
    onOpenMedia: (Message) -> Unit,
) {
    val statuses by RelayRuntime.repository.statuses.collectAsStateWithLifecycle()
    val status = statuses[message.id] ?: message.status
    MessageBubble(
        message = message,
        status = status,
        showSender = showSender,
        onReply = onReply,
        onOpenMedia = onOpenMedia,
    )
}

@Composable
private fun ChatHeader(chat: ChatSummary?, peerCount: Int, onBack: () -> Unit, onInfo: () -> Unit) {
    val colors = LocalRelayColors.current
    val view = LocalView.current
    val kind = chat?.kind ?: ChatKind.DIRECT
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
                if (kind == ChatKind.BROADCAST) {
                    LocalPulseDot(active = peerCount > 0, color = colors.online)
                    Spacer(Modifier.width(5.dp))
                }
                Text(
                    text = when (kind) {
                        ChatKind.BROADCAST -> "$peerCount узла • радиус 2 прыжка"
                        ChatKind.GROUP -> "${chat?.memberCount ?: 0} участников"
                        ChatKind.DIRECT -> "в радиусе • 1 прыжок (BLE)"
                    },
                    style = MaterialTheme.typography.labelSmall,
                    color = colors.accent,
                )
            }
        }
        SecurityBadge(kind)
        Spacer(Modifier.width(10.dp))
    }
}

@Composable
private fun SecurityBadge(kind: ChatKind) {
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
private fun DatePill() {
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
private fun Composer(
    value: TextFieldValue,
    generation: Int,
    onValueChange: (TextFieldValue) -> Unit,
    onPickPhoto: () -> Unit,
    recording: Boolean,
    locked: Boolean,
    onSend: () -> Unit,
    onStopRecording: () -> Unit,
    micModifier: Modifier,
    modifier: Modifier = Modifier,
) {
    val colors = LocalRelayColors.current
    val view = LocalView.current
    val currentValue by rememberUpdatedState(value)
    val currentOnValueChange by rememberUpdatedState(onValueChange)
    val toolbar = remember(view) {
        RelayTextToolbar(
            view = view,
            selection = { currentValue.selection },
            onFormat = { format ->
                currentOnValueChange(applyInlineFormat(currentValue, format))
            },
        )
    }
    DisposableEffect(toolbar) { onDispose { toolbar.hide() } }

    val showSend = !recording && value.text.isNotBlank()
    val pillShape = RoundedCornerShape(24.dp)

    Row(
        modifier
            .fillMaxWidth()
            .background(colors.surface)
            .border(1.dp, colors.cardLine.copy(alpha = 0.75f))
            .padding(horizontal = 9.dp, vertical = 8.dp),
        verticalAlignment = Alignment.Bottom,
    ) {
        Row(
            Modifier
                .weight(1f)
                .clip(pillShape)
                .background(colors.surfaceAlt)
                .border(1.dp, colors.cardLine.copy(alpha = 0.55f), pillShape)
                .padding(2.dp),
            verticalAlignment = Alignment.Bottom,
        ) {
            IconButton(
                onClick = { Haptics.click(view); onPickPhoto() },
                modifier = Modifier.size(38.dp),
            ) {
                Icon(
                    Icons.Rounded.AttachFile,
                    contentDescription = "Прикрепить сжатое фото",
                    tint = colors.muted,
                    modifier = Modifier.size(20.dp),
                )
            }
            if (recording) {
                Row(
                    Modifier
                        .weight(1f)
                        .padding(horizontal = 4.dp, vertical = 11.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Box(Modifier.size(7.dp).clip(CircleShape).background(colors.danger))
                    Spacer(Modifier.width(8.dp))
                    Text(
                        if (locked) "Запись зафиксирована" else "Запись…",
                        color = if (locked) colors.accent else colors.danger,
                        style = MaterialTheme.typography.bodyMedium,
                    )
                }
            } else {
                CompositionLocalProvider(LocalTextToolbar provides toolbar) {
                    key(generation) {
                        BasicTextField(
                            value = value,
                            onValueChange = onValueChange,
                            textStyle = MaterialTheme.typography.bodyLarge.copy(color = colors.text),
                            cursorBrush = SolidColor(colors.accent),
                            maxLines = 6,
                            keyboardOptions = KeyboardOptions(imeAction = ImeAction.Send),
                            keyboardActions = KeyboardActions(onSend = { onSend() }),
                            modifier = Modifier
                                .weight(1f)
                                .padding(horizontal = 3.dp, vertical = 10.dp),
                            decorationBox = { inner ->
                                Box {
                                    if (value.text.isEmpty()) {
                                        Text(
                                            "Сообщение…",
                                            color = colors.muted,
                                            style = MaterialTheme.typography.bodyLarge,
                                        )
                                    }
                                    inner()
                                }
                            },
                        )
                    }
                }
            }

            AnimatedContent(
                targetState = showSend,
                transitionSpec = {
                    (fadeIn(tween(180)) + scaleIn(initialScale = 0.72f, animationSpec = tween(180))) togetherWith
                        (fadeOut(tween(120)) + scaleOut(targetScale = 0.72f, animationSpec = tween(120)))
                },
                contentAlignment = Alignment.Center,
                label = "composer-action",
                modifier = Modifier.padding(end = 1.dp, bottom = 1.dp).size(40.dp),
            ) { sending ->
                if (sending) {
                    Box(
                        Modifier
                            .fillMaxSize()
                            .clip(CircleShape)
                            .background(colors.accent)
                            .clickable(onClick = onSend),
                        contentAlignment = Alignment.Center,
                    ) {
                        Icon(
                            Icons.Rounded.Send,
                            contentDescription = "Отправить",
                            tint = Color.White,
                            modifier = Modifier.size(19.dp),
                        )
                    }
                } else {
                    Box(
                        Modifier
                            .fillMaxSize()
                            .clip(CircleShape)
                            .background(if (recording) colors.danger else colors.accent)
                            .then(
                                if (locked) Modifier.clickable { Haptics.heavy(view); onStopRecording() }
                                else micModifier,
                            ),
                        contentAlignment = Alignment.Center,
                    ) {
                        Icon(
                            if (locked) Icons.Rounded.Stop else Icons.Rounded.Mic,
                            contentDescription = "Голосовое сообщение",
                            tint = Color.White,
                            modifier = Modifier.size(20.dp),
                        )
                    }
                }
            }
        }
    }
}

@Composable
private fun RecordingPanel(
    elapsed: Long,
    amplitudes: FloatArray,
    locked: Boolean,
    cancelProgress: Float,
    onStop: () -> Unit,
) {
    val colors = LocalRelayColors.current
    val view = LocalView.current
    Row(
        Modifier
            .fillMaxWidth()
            .background(colors.surface)
            .padding(horizontal = 14.dp, vertical = 8.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Box(Modifier.size(9.dp).clip(CircleShape).background(colors.danger))
        Spacer(Modifier.width(8.dp))
        Text(formatDuration(elapsed), color = colors.text, style = MaterialTheme.typography.bodyMedium, fontWeight = FontWeight.SemiBold)
        Spacer(Modifier.width(10.dp))
        Canvas(Modifier.weight(1f).height(24.dp)) {
            val step = size.width / amplitudes.size
            amplitudes.forEachIndexed { index, amplitude ->
                val h = (4.dp.toPx() + amplitude * (size.height - 4.dp.toPx())).coerceAtMost(size.height)
                val x = index * step + step / 2f
                drawLine(colors.accent.copy(alpha = 0.82f), Offset(x, size.height / 2 - h / 2), Offset(x, size.height / 2 + h / 2), 2.dp.toPx(), StrokeCap.Round)
            }
        }
        Spacer(Modifier.width(8.dp))
        Text(
            text = if (locked) "Фиксация" else if (cancelProgress > 0.35f) "Отпустите — отмена" else "‹ влево · вверх ›",
            color = if (cancelProgress > 0.35f) colors.danger else colors.muted,
            style = MaterialTheme.typography.labelSmall,
            modifier = Modifier.widthIn(max = 120.dp),
        )
        if (locked) {
            IconButton(onClick = { Haptics.click(view); onStop() }, modifier = Modifier.size(30.dp)) {
                Icon(Icons.Rounded.Send, contentDescription = "Отправить", tint = colors.accent, modifier = Modifier.size(18.dp))
            }
        }
    }
}

@Composable
private fun ReplyBar(message: Message, onCancel: () -> Unit) {
    val colors = LocalRelayColors.current
    Row(
        Modifier.fillMaxWidth().background(colors.surface).padding(horizontal = 14.dp, vertical = 8.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Box(Modifier.width(2.5.dp).height(28.dp).clip(RoundedCornerShape(2.dp)).background(colors.accent))
        Spacer(Modifier.width(9.dp))
        Column(Modifier.weight(1f)) {
            Text("Ответ", color = colors.accent, style = MaterialTheme.typography.labelSmall, fontWeight = FontWeight.SemiBold)
            Text(
                message.text.ifBlank { if (message.media != null) "Вложение" else "Сообщение" },
                color = colors.muted,
                style = MaterialTheme.typography.bodyMedium,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
        }
        IconButton(onClick = onCancel, modifier = Modifier.size(28.dp)) {
            Icon(Icons.Rounded.Close, contentDescription = "Отменить ответ", tint = colors.muted, modifier = Modifier.size(18.dp))
        }
    }
}

@Composable
private fun EmptyChat(kind: ChatKind) {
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
private fun InfoRow(label: String, value: String) {
    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
        Text(label, color = LocalRelayColors.current.muted, style = MaterialTheme.typography.bodyMedium)
        Text(value, color = LocalRelayColors.current.text, style = MaterialTheme.typography.bodyMedium)
    }
}
