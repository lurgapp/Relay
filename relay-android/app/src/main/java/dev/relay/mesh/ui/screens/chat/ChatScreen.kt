package dev.relay.mesh.ui.screens.chat

import android.Manifest
import android.content.pm.PackageManager
import android.graphics.Bitmap
import android.widget.Toast
import androidx.compose.foundation.Image
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.PickVisualMediaRequest
import androidx.activity.result.contract.ActivityResultContracts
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
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.gestures.detectTransformGestures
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
import androidx.compose.foundation.layout.offset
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
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.input.KeyboardActionHandler
import androidx.compose.foundation.text.input.TextFieldLineLimits
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.foundation.text.input.clearText
import androidx.compose.foundation.text.input.rememberTextFieldState
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.ArrowBack
import androidx.compose.material.icons.rounded.ArrowUpward
import androidx.compose.material.icons.rounded.AttachFile
import androidx.compose.material.icons.rounded.Campaign
import androidx.compose.material.icons.rounded.ChevronLeft
import androidx.compose.material.icons.rounded.Close
import androidx.compose.material.icons.rounded.DeleteOutline
import androidx.compose.material.icons.rounded.Groups
import androidx.compose.material.icons.rounded.KeyboardArrowUp
import androidx.compose.material.icons.rounded.Lock
import androidx.compose.material.icons.rounded.LockOpen
import androidx.compose.material.icons.rounded.Mic
import androidx.compose.material.icons.rounded.MoreVert
import androidx.compose.material.icons.rounded.QrCode2
import androidx.compose.material.icons.rounded.Send
import androidx.compose.material.icons.rounded.Verified
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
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
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.scale
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusProperties
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalClipboardManager
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.platform.LocalSoftwareKeyboardController
import androidx.compose.ui.platform.LocalTextToolbar
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.IntOffset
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
import dev.relay.mesh.service.ActiveChatTracker
import dev.relay.mesh.service.MessageNotifications
import dev.relay.mesh.ui.components.ChatBackdrop
import dev.relay.mesh.ui.components.DeleteChatDialog
import dev.relay.mesh.ui.components.LeaveGroupDialog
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
import dev.relay.mesh.util.generateQrBitmap
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import kotlin.math.abs

@Composable
fun ChatScreen(
    chatId: String,
    closing: Boolean = false,
    targetMessageId: String? = null,
    targetNonce: Long = 0L,
    onBack: () -> Unit,
    onRequestClose: () -> Unit = onBack,
    onSwipeProgress: (Float) -> Unit = {},
) {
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
    val contacts by repository.contacts.collectAsStateWithLifecycle()
    val directContact = remember(contacts, chatId) {
        contacts.firstOrNull { it.directChatId == chatId }
    }
    var showVerifyQrDialog by remember { mutableStateOf(false) }
    val replyTo by vm.replyTo.collectAsStateWithLifecycle()
    val sending by vm.sending.collectAsStateWithLifecycle()
    val vmError by vm.error.collectAsStateWithLifecycle()
    val nodeCount by RelayRuntime.coordinator.nodeCount.collectAsStateWithLifecycle()
    val inputState = rememberTextFieldState()
    val inputFocus = remember { FocusRequester() }
    val scope = rememberCoroutineScope()
    var showInfo by remember { mutableStateOf(false) }
    var showGroupQr by remember { mutableStateOf(false) }
    var showDeleteConfirm by remember { mutableStateOf(false) }
    var showLeaveConfirm by remember { mutableStateOf(false) }
    var preview by remember { mutableStateOf<Message?>(null) }
    var pendingScrollMessageId by remember(chatId, targetNonce) { mutableStateOf(targetMessageId) }
    var highlightedMessageId by remember { mutableStateOf<String?>(null) }
    val recorder = remember { VoiceRecorder(context) }
    var recording by remember { mutableStateOf(false) }
    var locked by remember { mutableStateOf(false) }
    var cancelHint by remember { mutableFloatStateOf(0f) }
    var lockHint by remember { mutableFloatStateOf(0f) }
    var voiceLevel by remember { mutableFloatStateOf(0f) }
    var amplitudes by remember { mutableStateOf(FloatArray(28) { 0.14f }) }

    LaunchedEffect(vmError) {
        val message = vmError ?: return@LaunchedEffect
        Toast.makeText(context, message, Toast.LENGTH_SHORT).show()
        vm.clearError()
    }

    DisposableEffect(chatId) {
        ActiveChatTracker.setActiveChat(chatId)
        MessageNotifications.clearChat(context, chatId)
        onDispose {
            ActiveChatTracker.clearActiveChatIf(chatId)
            recorder.cancel()
        }
    }
    LaunchedEffect(recording) {
        while (recording) { recorder.tick(); delay(80) }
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
    LaunchedEffect(chatId) {
        repository.events.collect { events ->
            if (events.deletedChatIds.contains(chatId)) {
                Toast.makeText(context, "Чат удалён", Toast.LENGTH_SHORT).show()
                keyboard?.hide()
                focus.clearFocus(force = true)
                onBack()
                return@collect
            }
            if (events.messages.any { it.chatId == chatId && !it.isOutgoing && it.kind != dev.relay.mesh.core.MessageKind.SYSTEM }) {
                Haptics.tick(view)
                MessageNotifications.clearChat(context, chatId)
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
        if (chat?.kind == ChatKind.BROADCAST) {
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
                    vm.sendMedia(file.absolutePath, MediaType.VOICE)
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

    val hideKeyboard = {
        keyboard?.hide()
        focus.clearFocus(force = true)
    }

    val sendCurrentText = {
        val body = inputState.text.toString()
        if (body.isNotBlank()) {
            val keepImeOpen = imeVisible
            Haptics.click(view)
            vm.sendText(body)
            inputState.clearText()
            if (keepImeOpen) {
                inputFocus.requestFocus()
                keyboard?.show()
            }
        }
    }

    SwipeBackToClose(
        closing = closing,
        onBack = {
            hideKeyboard()
            onBack()
        },
        onSwipeStart = hideKeyboard,
        onProgressChanged = onSwipeProgress,
    ) {
    Box(
        Modifier
            .fillMaxSize()
            .background(colors.chatBackground),
    ) {
    Column(
        Modifier
            .fillMaxSize()
            .windowInsetsPadding(WindowInsets.safeDrawing),
    ) {
        ChatHeader(
            chat = chat,
            peerCount = nodeCount,
            onBack = {
                hideKeyboard()
                onRequestClose()
            },
            onInfo = { showInfo = true },
            onGroupQr = { showGroupQr = true },
            onLeaveGroup = { showLeaveConfirm = true },
            onDelete = { showDeleteConfirm = true },
        )
        if (directContact != null && (directContact.keyChangedWarning || directContact.revoked)) {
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
                    onClick = { showVerifyQrDialog = true },
                ) {
                    Text("Проверить", color = colors.accent, fontWeight = FontWeight.SemiBold)
                }
            }
        }
        val listState = rememberLazyListState()
        LaunchedEffect(messages, pendingScrollMessageId) {
            val targetId = pendingScrollMessageId ?: return@LaunchedEffect
            val idx = messages.indexOfFirst { it.id == targetId }
            if (idx >= 0) {
                listState.animateScrollToItem(idx + 1)
                highlightedMessageId = targetId
                pendingScrollMessageId = null
                delay(1800)
                if (highlightedMessageId == targetId) {
                    highlightedMessageId = null
                }
            }
        }
        LaunchedEffect(messages.size) {
            if (messages.isNotEmpty() && pendingScrollMessageId == null) {
                listState.animateScrollToItem(messages.lastIndex + 1)
            }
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
                val messagesById = remember(messages) { messages.associateBy { it.id } }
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
                            replyPreview = message.replyToId?.let { messagesById[it] },
                            highlighted = message.id == highlightedMessageId,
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

        AnimatedVisibility(visible = replyTo != null && !recording) {
            replyTo?.let { ReplyBar(message = it, onCancel = { vm.setReply(null) }) }
        }
        val elapsedMs by recorder.elapsedMs.collectAsStateWithLifecycle()
        Composer(
            inputState = inputState,
            inputFocus = inputFocus,
            allowMedia = chat?.kind != ChatKind.BROADCAST,
            onPickPhoto = {
                if (chat?.kind == ChatKind.BROADCAST) {
                    Haptics.recordCancel(view)
                    Toast.makeText(context, "Фото доступны только в личных и групповых чатах", Toast.LENGTH_SHORT).show()
                } else {
                    photoPicker.launch(PickVisualMediaRequest(ActivityResultContracts.PickVisualMedia.ImageOnly))
                }
            },
            recording = recording,
            locked = locked,
            elapsedMs = elapsedMs,
            amplitudes = amplitudes,
            cancelProgress = cancelHint,
            onSend = sendCurrentText,
            onCancelRecording = { finishRecording(true) },
            onSendRecording = { finishRecording(false) },
            micModifier = micGesture,
            modifier = Modifier.hideKeyboardOnSwipeDown(imeVisible, hideKeyboard),
        )
    }
    if (recording && !locked) {
        FloatingVoiceRecorderOverlay(
            voiceLevel = voiceLevel,
            lockProgress = lockHint,
            cancelProgress = cancelHint,
            modifier = Modifier
                .align(Alignment.BottomEnd)
                .windowInsetsPadding(WindowInsets.safeDrawing)
                .padding(end = 6.dp, bottom = 6.dp),
        )
    }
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
                    if (chat?.kind == ChatKind.GROUP) {
                        InfoRow("Участников рядом", (chat?.nearbyMemberCount ?: 0u).toString())
                    } else {
                        InfoRow("Участников", (chat?.memberCount ?: 0).toString())
                    }
                    InfoRow("TTL", when (chat?.kind) {
                        ChatKind.BROADCAST -> "2 прыжка"
                        ChatKind.GROUP -> "5 прыжков"
                        else -> "7 прыжков"
                    })
                    InfoRow("Шифрование", when (chat?.kind) {
                        ChatKind.BROADCAST -> "Ed25519 подпись"
                        ChatKind.GROUP -> "Hash Ratchet + Ed25519"
                        else -> "Noise XX + ChaCha20"
                    })
                    if (directContact != null) {
                        InfoRow(
                            "Верификация",
                            when {
                                directContact.revoked -> "⚠️ Ключ отозван"
                                directContact.keyChangedWarning -> "⚠️ Ключ изменён"
                                directContact.verified -> "Подтверждён по QR"
                                else -> "Не подтверждён"
                            },
                        )
                    }
                    if (chat?.kind == ChatKind.GROUP) {
                        InfoRow("Удаление группы", if (chat?.canDelete == true) "Вы создатель" else "Только создатель")
                        TextButton(
                            onClick = {
                                showInfo = false
                                vm.rotateGroupKeys {
                                    Toast.makeText(context, "Запущена новая эпоха ключей группы", Toast.LENGTH_SHORT).show()
                                }
                            },
                        ) {
                            Text("Обновить ключи эпохи (Forward Secrecy)", color = colors.accent)
                        }
                    } else if (directContact != null) {
                        TextButton(
                            onClick = {
                                showInfo = false
                                showVerifyQrDialog = true
                            },
                        ) {
                            Text("Проверить / обновить ключ по QR", color = colors.accent)
                        }
                    }
                }
            },
            confirmButton = { TextButton(onClick = { showInfo = false }) { Text("Понятно") } },
            dismissButton = when {
                chat?.canDelete == true -> {
                    {
                        TextButton(
                            onClick = {
                                showInfo = false
                                showDeleteConfirm = true
                            },
                        ) {
                            Text(
                                if (chat?.kind == ChatKind.GROUP) "Удалить группу" else "Удалить чат",
                                color = colors.danger,
                            )
                        }
                    }
                }
                chat?.kind == ChatKind.GROUP -> {
                    {
                        TextButton(
                            onClick = {
                                showInfo = false
                                showLeaveConfirm = true
                            },
                        ) {
                            Text("Покинуть группу", color = colors.danger)
                        }
                    }
                }
                else -> null
            },
        )
    }

    if (showVerifyQrDialog && directContact != null) {
        var qrInput by remember { mutableStateOf("") }
        var confirmChange by remember { mutableStateOf(false) }
        var verifyErr by remember { mutableStateOf<String?>(null) }
        val clipboard = LocalClipboardManager.current
        AlertDialog(
            onDismissRequest = { showVerifyQrDialog = false },
            containerColor = colors.surface,
            title = { Text("Проверка ключа по QR", color = colors.text) },
            text = {
                Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    Text(
                        "Вставьте актуальный QR-ключ собеседника (${directContact.nickname}) для ручной повторной верификации.",
                        style = MaterialTheme.typography.bodySmall,
                        color = colors.muted,
                    )
                    androidx.compose.material3.OutlinedTextField(
                        value = qrInput,
                        onValueChange = { qrInput = it; verifyErr = null },
                        placeholder = { Text("relay://id/v1/…") },
                        singleLine = true,
                        modifier = Modifier.fillMaxWidth(),
                    )
                    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        TextButton(onClick = { clipboard.getText()?.text?.let { qrInput = it } }) {
                            Text("Вставить", color = colors.accent)
                        }
                        TextButton(onClick = { confirmChange = !confirmChange }) {
                            Text(
                                if (confirmChange) "✓ Подтвердить смену ключа" else "Разрешить смену ключа",
                                color = if (confirmChange) colors.accent else colors.muted,
                            )
                        }
                    }
                    verifyErr?.let {
                        Text(it, color = colors.danger, style = MaterialTheme.typography.labelSmall)
                    }
                }
            },
            confirmButton = {
                TextButton(
                    enabled = qrInput.trim().startsWith("relay://id/"),
                    onClick = {
                        scope.launch {
                            runCatching {
                                withContext(Dispatchers.IO) {
                                    repository.verifyContactQr(
                                        directContact.userId,
                                        qrInput.trim(),
                                        confirmChange,
                                    )
                                }
                            }.onSuccess {
                                showVerifyQrDialog = false
                                Toast.makeText(context, "Ключ контакта подтверждён", Toast.LENGTH_SHORT).show()
                            }.onFailure {
                                verifyErr = it.message ?: "Ошибка проверки QR"
                            }
                        }
                    },
                ) { Text("Проверить", color = colors.accent) }
            },
            dismissButton = {
                TextButton(onClick = { showVerifyQrDialog = false }) { Text("Отмена", color = colors.muted) }
            },
        )
    }

    if (showDeleteConfirm) {
        chat?.takeIf { it.canDelete }?.let { target ->
            DeleteChatDialog(
                chat = target,
                onDismiss = { showDeleteConfirm = false },
                onConfirm = { forEveryone ->
                    showDeleteConfirm = false
                    hideKeyboard()
                    vm.deleteChat(forEveryone) { onBack() }
                },
                onLeaveGroup = if (target.kind == ChatKind.GROUP) {
                    {
                        showDeleteConfirm = false
                        hideKeyboard()
                        vm.leaveGroup { onBack() }
                    }
                } else {
                    null
                },
            )
        }
    }

    if (showLeaveConfirm) {
        chat?.takeIf { it.kind == ChatKind.GROUP }?.let { target ->
            LeaveGroupDialog(
                chat = target,
                onDismiss = { showLeaveConfirm = false },
                onConfirm = {
                    showLeaveConfirm = false
                    hideKeyboard()
                    vm.leaveGroup { onBack() }
                },
            )
        }
    }

    if (showGroupQr && chat?.kind == ChatKind.GROUP) {
        GroupQrSheet(
            groupId = chatId,
            groupName = chat?.title ?: "Группа",
            onDismiss = { showGroupQr = false },
        )
    }

    preview?.let { message ->
        val path = message.media?.filePath
        if (path != null) {
            PhotoViewerDialog(path = path, onDismiss = { preview = null })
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
    replyPreview: Message?,
    highlighted: Boolean,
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
        replyPreview = replyPreview,
        highlighted = highlighted,
    )
}

@Composable
private fun ChatHeader(
    chat: ChatSummary?,
    peerCount: Int,
    onBack: () -> Unit,
    onInfo: () -> Unit,
    onGroupQr: () -> Unit,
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
                        ChatKind.BROADCAST -> "$peerCount узла • радиус 2 прыжка"
                        ChatKind.GROUP -> "${participantLabel(nearbyMembers)} рядом"
                        ChatKind.DIRECT -> "в радиусе • 1 прыжок (BLE)"
                    },
                    style = MaterialTheme.typography.labelSmall,
                    color = if (kind == ChatKind.GROUP && nearbyMembers == 0) colors.muted else colors.accent,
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

private fun participantLabel(count: Int): String {
    val mod10 = count % 10
    val mod100 = count % 100
    val word = when {
        mod10 == 1 && mod100 != 11 -> "участник"
        mod10 in 2..4 && mod100 !in 12..14 -> "участника"
        else -> "участников"
    }
    return "$count $word"
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun GroupQrSheet(
    groupId: String,
    groupName: String,
    onDismiss: () -> Unit,
) {
    val context = LocalContext.current
    val view = LocalView.current
    val colors = LocalRelayColors.current
    val clipboard = LocalClipboardManager.current
    val sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true)
    val scope = rememberCoroutineScope()
    var payload by remember { mutableStateOf("") }
    var qr by remember { mutableStateOf<Bitmap?>(null) }

    LaunchedEffect(groupId) {
        runCatching {
            val uri = withContext(Dispatchers.IO) { RelayRuntime.repository.exportGroupQr(groupId) }
            payload = uri
            qr = withContext(Dispatchers.IO) { generateQrBitmap(uri, 720) }
        }
    }

    ModalBottomSheet(
        onDismissRequest = onDismiss,
        sheetState = sheetState,
        containerColor = colors.card,
        dragHandle = {
            Box(
                Modifier
                    .padding(top = 10.dp, bottom = 6.dp)
                    .size(width = 36.dp, height = 4.dp)
                    .clip(RoundedCornerShape(2.dp))
                    .background(colors.cardLine),
            )
        },
    ) {
        Column(
            Modifier
                .fillMaxWidth()
                .padding(start = 24.dp, end = 24.dp, bottom = 28.dp),
            horizontalAlignment = Alignment.CenterHorizontally,
        ) {
            Text(
                text = groupName,
                style = MaterialTheme.typography.titleLarge,
                color = colors.text,
                modifier = Modifier.padding(top = 4.dp),
            )
            Text(
                text = "Покажите этот QR-код участнику, чтобы он присоединился к группе без интернета",
                style = MaterialTheme.typography.bodyMedium,
                color = colors.muted,
                textAlign = TextAlign.Center,
                modifier = Modifier.padding(top = 4.dp, bottom = 14.dp),
            )
            Box(
                Modifier
                    .size(210.dp)
                    .clip(RoundedCornerShape(20.dp))
                    .background(Color.White)
                    .border(1.dp, colors.cardLine, RoundedCornerShape(20.dp))
                    .padding(14.dp),
                contentAlignment = Alignment.Center,
            ) {
                qr?.let {
                    Image(
                        bitmap = it.asImageBitmap(),
                        contentDescription = "QR-приглашение в группу",
                        modifier = Modifier.fillMaxSize(),
                    )
                }
            }
            Spacer(Modifier.height(18.dp))
            Button(
                onClick = {
                    if (payload.isNotEmpty()) {
                        clipboard.setText(AnnotatedString(payload))
                        Haptics.tick(view)
                        Toast.makeText(context, "Ключ приглашения скопирован", Toast.LENGTH_SHORT).show()
                    }
                },
                enabled = payload.isNotEmpty(),
                shape = RoundedCornerShape(13.dp),
                colors = ButtonDefaults.buttonColors(
                    containerColor = colors.accent,
                    contentColor = Color.White,
                ),
                modifier = Modifier.fillMaxWidth().height(48.dp),
            ) {
                Text("Скопировать ключ приглашения", fontWeight = FontWeight.SemiBold)
            }
            Spacer(Modifier.height(8.dp))
            OutlinedButton(
                onClick = {
                    scope.launch { sheetState.hide() }.invokeOnCompletion { onDismiss() }
                },
                shape = RoundedCornerShape(13.dp),
                modifier = Modifier.fillMaxWidth().height(46.dp),
            ) {
                Text("Закрыть", color = colors.text)
            }
        }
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
    inputState: TextFieldState,
    inputFocus: FocusRequester,
    allowMedia: Boolean,
    onPickPhoto: () -> Unit,
    recording: Boolean,
    locked: Boolean,
    elapsedMs: Long,
    amplitudes: FloatArray,
    cancelProgress: Float,
    onSend: () -> Unit,
    onCancelRecording: () -> Unit,
    onSendRecording: () -> Unit,
    micModifier: Modifier,
    modifier: Modifier = Modifier,
) {
    val colors = LocalRelayColors.current
    val view = LocalView.current
    val toolbar = remember(view, inputState) {
        RelayTextToolbar(
            view = view,
            selection = { inputState.selection },
            onFormat = { format -> applyInlineFormat(inputState, format) },
        )
    }
    DisposableEffect(toolbar) { onDispose { toolbar.hide() } }

    val showSend = !recording && inputState.text.isNotBlank()
    val pillShape = RoundedCornerShape(24.dp)

    val recPulse = rememberInfiniteTransition(label = "rec-dot-pulse")
    val recDotAlpha by recPulse.animateFloat(
        initialValue = 1f,
        targetValue = 0.25f,
        animationSpec = infiniteRepeatable(tween(520), RepeatMode.Reverse),
        label = "rec-dot-alpha",
    )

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
            if (recording && locked) {
                IconButton(
                    onClick = onCancelRecording,
                    modifier = Modifier.size(38.dp),
                ) {
                    Icon(
                        Icons.Rounded.DeleteOutline,
                        contentDescription = "Удалить голосовое",
                        tint = colors.danger,
                        modifier = Modifier.size(21.dp),
                    )
                }
            } else if (!recording) {
                IconButton(
                    onClick = { Haptics.click(view); onPickPhoto() },
                    modifier = Modifier
                        .size(38.dp)
                        .alpha(if (allowMedia) 1f else 0.45f)
                        .focusProperties { canFocus = false },
                ) {
                    Icon(
                        Icons.Rounded.AttachFile,
                        contentDescription = "Прикрепить сжатое фото",
                        tint = colors.muted,
                        modifier = Modifier.size(20.dp),
                    )
                }
            }

            if (recording) {
                Row(
                    Modifier
                        .weight(1f)
                        .height(40.dp)
                        .padding(horizontal = if (locked) 2.dp else 12.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Box(
                        Modifier
                            .size(9.dp)
                            .clip(CircleShape)
                            .background(colors.danger.copy(alpha = recDotAlpha)),
                    )
                    Spacer(Modifier.width(8.dp))
                    Text(
                        text = formatDuration(elapsedMs),
                        color = colors.text,
                        style = MaterialTheme.typography.bodyMedium.copy(fontFeatureSettings = "tnum"),
                        fontWeight = FontWeight.SemiBold,
                    )
                    Spacer(Modifier.width(10.dp))
                    if (locked) {
                        Canvas(Modifier.weight(1f).height(24.dp)) {
                            val step = size.width / amplitudes.size
                            amplitudes.forEachIndexed { index, amplitude ->
                                val h = (3.dp.toPx() + amplitude * (size.height - 4.dp.toPx())).coerceAtMost(size.height)
                                val x = index * step + step / 2f
                                drawLine(
                                    color = colors.accent.copy(alpha = 0.9f),
                                    start = Offset(x, size.height / 2f - h / 2f),
                                    end = Offset(x, size.height / 2f + h / 2f),
                                    strokeWidth = 2.2.dp.toPx(),
                                    cap = StrokeCap.Round,
                                )
                            }
                        }
                    } else {
                        Box(
                            Modifier
                                .weight(1f)
                                .graphicsLayer {
                                    translationX = -cancelProgress * 36.dp.toPx()
                                    alpha = (1f - cancelProgress * 0.25f).coerceIn(0.45f, 1f)
                                },
                            contentAlignment = Alignment.CenterEnd,
                        ) {
                            Row(
                                verticalAlignment = Alignment.CenterVertically,
                                horizontalArrangement = Arrangement.spacedBy(2.dp),
                            ) {
                                Icon(
                                    Icons.Rounded.ChevronLeft,
                                    contentDescription = null,
                                    tint = if (cancelProgress > 0.4f) colors.danger else colors.muted,
                                    modifier = Modifier.size(16.dp),
                                )
                                Text(
                                    text = if (cancelProgress > 0.6f) "Отпустите для отмены" else "Влево — отмена",
                                    color = if (cancelProgress > 0.4f) colors.danger else colors.muted,
                                    style = MaterialTheme.typography.labelMedium,
                                    maxLines = 1,
                                    overflow = TextOverflow.Ellipsis,
                                )
                            }
                        }
                    }
                }
            } else {
                CompositionLocalProvider(LocalTextToolbar provides toolbar) {
                    BasicTextField(
                        state = inputState,
                        textStyle = MaterialTheme.typography.bodyLarge.copy(color = colors.text),
                        cursorBrush = SolidColor(colors.accent),
                        lineLimits = TextFieldLineLimits.MultiLine(maxHeightInLines = 6),
                        keyboardOptions = KeyboardOptions(imeAction = ImeAction.Send),
                        onKeyboardAction = KeyboardActionHandler { _ -> onSend() },
                        modifier = Modifier
                            .weight(1f)
                            .focusRequester(inputFocus)
                            .padding(horizontal = 3.dp, vertical = 10.dp),
                        decorator = { inner ->
                            Box {
                                if (inputState.text.isEmpty()) {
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

            AnimatedContent(
                targetState = Pair(showSend, recording && locked),
                transitionSpec = {
                    (fadeIn(tween(160)) + scaleIn(initialScale = 0.72f, animationSpec = tween(160))) togetherWith
                        (fadeOut(tween(110)) + scaleOut(targetScale = 0.72f, animationSpec = tween(110)))
                },
                contentAlignment = Alignment.Center,
                label = "composer-action",
                modifier = Modifier.padding(end = 1.dp, bottom = 1.dp).size(40.dp),
            ) { (sendingText, isLockedRec) ->
                if (sendingText || isLockedRec) {
                    Box(
                        Modifier
                            .fillMaxSize()
                            .clip(CircleShape)
                            .background(colors.accent)
                            .focusProperties { canFocus = false }
                            .clickable(onClick = if (isLockedRec) onSendRecording else onSend),
                        contentAlignment = Alignment.Center,
                    ) {
                        Icon(
                            if (isLockedRec) Icons.Rounded.ArrowUpward else Icons.Rounded.Send,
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
                            .background(colors.accent)
                            .alpha(if (!recording && !allowMedia) 0.55f else 1f)
                            .then(micModifier),
                        contentAlignment = Alignment.Center,
                    ) {
                        Icon(
                            Icons.Rounded.Mic,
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
private fun FloatingVoiceRecorderOverlay(
    voiceLevel: Float,
    lockProgress: Float,
    cancelProgress: Float,
    modifier: Modifier = Modifier,
) {
    val colors = LocalRelayColors.current
    val animatedLevel by animateFloatAsState(
        targetValue = voiceLevel,
        animationSpec = spring(dampingRatio = 0.62f, stiffness = 420f),
        label = "voice-orb-level",
    )
    val orbScale = 1f + animatedLevel * 0.28f
    val haloScale = 1.15f + animatedLevel * 0.55f
    val orbColor = if (cancelProgress > 0.65f) colors.danger else colors.accent

    Column(
        modifier = modifier,
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        val lockOffsetY by animateFloatAsState(
            targetValue = (1f - lockProgress) * 6f,
            animationSpec = spring(stiffness = 500f),
            label = "lock-pill-y",
        )
        Column(
            modifier = Modifier
                .offset { IntOffset(0, lockOffsetY.toInt()) }
                .alpha((1f - cancelProgress * 1.4f).coerceIn(0f, 1f))
                .clip(RoundedCornerShape(999.dp))
                .background(colors.surface)
                .border(1.dp, colors.cardLine, RoundedCornerShape(999.dp))
                .padding(horizontal = 9.dp, vertical = 9.dp),
            horizontalAlignment = Alignment.CenterHorizontally,
            verticalArrangement = Arrangement.spacedBy(2.dp),
        ) {
            Icon(
                imageVector = if (lockProgress > 0.72f) Icons.Rounded.Lock else Icons.Rounded.LockOpen,
                contentDescription = "Фиксация записи",
                tint = if (lockProgress > 0.4f) colors.accent else colors.text,
                modifier = Modifier.size(18.dp),
            )
            Icon(
                imageVector = Icons.Rounded.KeyboardArrowUp,
                contentDescription = null,
                tint = colors.muted,
                modifier = Modifier.size(15.dp),
            )
        }

        Box(
            modifier = Modifier
                .size(96.dp)
                .graphicsLayer {
                    translationX = -cancelProgress * 26.dp.toPx()
                },
            contentAlignment = Alignment.Center,
        ) {
            Box(
                Modifier
                    .size(66.dp)
                    .scale(haloScale)
                    .clip(CircleShape)
                    .background(orbColor.copy(alpha = 0.24f)),
            )
            Box(
                Modifier
                    .size(66.dp)
                    .scale(orbScale)
                    .clip(CircleShape)
                    .background(
                        Brush.radialGradient(
                            listOf(orbColor, orbColor.copy(alpha = 0.88f)),
                        ),
                    ),
                contentAlignment = Alignment.Center,
            ) {
                Icon(
                    Icons.Rounded.Mic,
                    contentDescription = "Идёт запись",
                    tint = Color.White,
                    modifier = Modifier.size(28.dp),
                )
            }
        }
    }
}

@Composable
private fun PhotoViewerDialog(path: String, onDismiss: () -> Unit) {
    val view = LocalView.current
    var scale by remember { mutableFloatStateOf(1f) }
    var pan by remember { mutableStateOf(Offset.Zero) }
    var dragDismissY by remember { mutableFloatStateOf(0f) }

    Dialog(
        onDismissRequest = onDismiss,
        properties = DialogProperties(usePlatformDefaultWidth = false),
    ) {
        val backdropAlpha = (0.97f * (1f - (abs(dragDismissY) / 550f).coerceIn(0f, 0.75f)))
        Box(
            Modifier
                .fillMaxSize()
                .background(Color.Black.copy(alpha = backdropAlpha))
                .pointerInput(Unit) {
                    detectTapGestures(
                        onDoubleTap = {
                            Haptics.click(view)
                            if (scale > 1.1f) {
                                scale = 1f
                                pan = Offset.Zero
                            } else {
                                scale = 2.4f
                            }
                        },
                        onTap = {
                            if (scale <= 1.05f) onDismiss()
                        },
                    )
                }
                .pointerInput(Unit) {
                    detectTransformGestures { _, gesturePan, gestureZoom, _ ->
                        val nextScale = (scale * gestureZoom).coerceIn(1f, 4f)
                        scale = nextScale
                        if (nextScale > 1.02f) {
                            pan = Offset(
                                (pan.x + gesturePan.x).coerceIn(-600f, 600f),
                                (pan.y + gesturePan.y).coerceIn(-800f, 800f),
                            )
                            dragDismissY = 0f
                        } else {
                            pan = Offset.Zero
                            dragDismissY += gesturePan.y
                            if (abs(dragDismissY) > 220f) {
                                onDismiss()
                            }
                        }
                    }
                },
            contentAlignment = Alignment.Center,
        ) {
            coil.compose.AsyncImage(
                model = java.io.File(path),
                contentDescription = "Фото",
                contentScale = androidx.compose.ui.layout.ContentScale.Fit,
                modifier = Modifier
                    .fillMaxSize()
                    .padding(12.dp)
                    .graphicsLayer {
                        scaleX = scale
                        scaleY = scale
                        translationX = pan.x
                        translationY = pan.y + dragDismissY
                    },
            )
            IconButton(
                onClick = onDismiss,
                modifier = Modifier
                    .align(Alignment.TopEnd)
                    .windowInsetsPadding(WindowInsets.safeDrawing)
                    .padding(16.dp)
                    .clip(CircleShape)
                    .background(Color.Black.copy(alpha = 0.45f)),
            ) {
                Icon(Icons.Rounded.Close, contentDescription = "Закрыть", tint = Color.White)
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
