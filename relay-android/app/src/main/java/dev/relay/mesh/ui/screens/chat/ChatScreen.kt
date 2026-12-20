package dev.relay.mesh.ui.screens.chat

import android.widget.Toast
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.PickVisualMediaRequest
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.ime
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.text.input.clearText
import androidx.compose.foundation.text.input.rememberTextFieldState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.platform.LocalSoftwareKeyboardController
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.viewmodel.compose.viewModel
import dev.relay.mesh.RelayRuntime
import dev.relay.mesh.core.ChatKind
import dev.relay.mesh.core.MediaType
import dev.relay.mesh.core.Message
import dev.relay.mesh.core.relayCapDisappearing
import dev.relay.mesh.media.MediaPipeline
import dev.relay.mesh.service.ActiveChatTracker
import dev.relay.mesh.service.MessageNotifications
import dev.relay.mesh.ui.components.DeleteChatDialog
import dev.relay.mesh.ui.components.LeaveGroupDialog
import dev.relay.mesh.ui.components.SwipeBackToClose
import dev.relay.mesh.ui.theme.LocalRelayColors
import dev.relay.mesh.ui.viewmodel.ChatViewModel
import dev.relay.mesh.ui.viewmodel.RelayViewModelFactory
import dev.relay.mesh.util.Haptics
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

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
    val supportsDisappearing = remember(chat, directContact) {
        val currentChat = chat
        val capDisappearing = relayCapDisappearing()
        when (currentChat?.kind) {
            ChatKind.DIRECT -> ((directContact?.capabilities ?: currentChat.capabilities) and capDisappearing) != 0u
            ChatKind.GROUP -> (currentChat.capabilities and capDisappearing) != 0u
            else -> false
        }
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
    var showAutoDelete by remember { mutableStateOf(false) }
    var showDeleteConfirm by remember { mutableStateOf(false) }
    var showLeaveConfirm by remember { mutableStateOf(false) }
    var preview by remember { mutableStateOf<Message?>(null) }
    val voiceState = rememberChatVoiceRecorderState(
        chatId = chatId,
        chatKind = chat?.kind,
        onVoiceRecorded = { path -> vm.sendMedia(path, MediaType.VOICE) },
    )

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

    val photoPicker = rememberLauncherForActivityResult(ActivityResultContracts.PickVisualMedia()) { uri ->
        if (uri != null) {
            Haptics.tick(view)
            scope.launch {
                val mime = withContext(Dispatchers.IO) {
                    runCatching { context.contentResolver.getType(uri) }.getOrNull()
                }
                val isVideo = mime?.startsWith("video/", ignoreCase = true) == true
                val file = withContext(Dispatchers.IO) {
                    runCatching {
                        if (isVideo) {
                            val displayName = context.contentResolver.query(
                                uri,
                                arrayOf(android.provider.OpenableColumns.DISPLAY_NAME),
                                null, null, null,
                            )?.use { c -> if (c.moveToFirst()) c.getString(0) else null }
                            val ext = mime?.substringAfter('/')?.substringBefore('+') ?: "mp4"
                            val safeName = displayName?.takeIf { it.isNotBlank() } ?: "video.$ext"
                            MediaPipeline.copyToCache(context, uri, safeName)
                        } else {
                            MediaPipeline.compressImage(context, uri)
                        }
                    }.getOrNull()
                }
                if (file != null) {
                    vm.sendMedia(file.absolutePath, if (isVideo) MediaType.FILE else MediaType.IMAGE)
                } else {
                    Haptics.heavy(view)
                    Toast.makeText(
                        context,
                        if (isVideo) "Не удалось подготовить видео" else "Не удалось подготовить фото",
                        Toast.LENGTH_SHORT,
                    ).show()
                }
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
            vm.sendText(body) { unsent ->
                if (inputState.text.isBlank()) {
                    inputState.edit { append(unsent) }
                }
            }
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
            supportsDisappearing = supportsDisappearing,
            onBack = {
                hideKeyboard()
                onRequestClose()
            },
            onInfo = { showInfo = true },
            onGroupQr = { showGroupQr = true },
            onAutoDelete = { showAutoDelete = true },
            onLeaveGroup = { showLeaveConfirm = true },
            onDelete = { showDeleteConfirm = true },
        )
        if (directContact != null && (directContact.keyChangedWarning || directContact.revoked)) {
            ContactKeyWarningBanner(
                directContact = directContact,
                onVerifyClick = { showVerifyQrDialog = true },
            )
        }
        ChatMessageList(
            chatId = chatId,
            chatKind = chat?.kind,
            messages = messages,
            sending = sending,
            targetMessageId = targetMessageId,
            targetNonce = targetNonce,
            imeVisible = imeVisible,
            onHideKeyboard = hideKeyboard,
            onReply = { vm.setReply(it); Haptics.tick(view) },
            onOpenMedia = { preview = it },
            onRevokeForEveryone = { msg -> vm.revokeMessageForEveryone(msg.id) },
            modifier = Modifier.weight(1f),
        )

        AnimatedVisibility(visible = replyTo != null && !voiceState.recording) {
            replyTo?.let { ReplyBar(message = it, onCancel = { vm.setReply(null) }) }
        }
        Composer(
            inputState = inputState,
            inputFocus = inputFocus,
            allowMedia = chat?.kind != ChatKind.BROADCAST,
            onPickPhoto = {
                if (chat?.kind == ChatKind.BROADCAST) {
                    Haptics.recordCancel(view)
                    Toast.makeText(context, "Фото доступны только в личных и групповых чатах", Toast.LENGTH_SHORT).show()
                } else {
                    photoPicker.launch(PickVisualMediaRequest(ActivityResultContracts.PickVisualMedia.ImageAndVideo))
                }
            },
            recording = voiceState.recording,
            locked = voiceState.locked,
            elapsedMs = voiceState.elapsedMs,
            amplitudes = voiceState.amplitudes,
            cancelProgress = voiceState.cancelHint,
            onSend = sendCurrentText,
            onCancelRecording = voiceState.onCancel,
            onSendRecording = voiceState.onSend,
            micModifier = voiceState.micModifier,
            modifier = Modifier.hideKeyboardOnSwipeDown(imeVisible, hideKeyboard),
        )
    }
    if (voiceState.recording && !voiceState.locked) {
        FloatingVoiceRecorderOverlay(
            voiceLevel = voiceState.voiceLevel,
            lockProgress = voiceState.lockHint,
            cancelProgress = voiceState.cancelHint,
            modifier = Modifier
                .align(Alignment.BottomEnd)
                .windowInsetsPadding(WindowInsets.safeDrawing)
                .padding(end = 6.dp, bottom = 6.dp),
        )
    }
    }
    }

    if (showInfo) {
        ChatInfoDialog(
            chat = chat,
            nodeCount = nodeCount,
            directContact = directContact,
            onDismiss = { showInfo = false },
            onRotateGroupKeys = {
                showInfo = false
                vm.rotateGroupKeys {
                    Toast.makeText(context, "Запущена новая эпоха ключей группы", Toast.LENGTH_SHORT).show()
                }
            },
            onVerifyContactQr = {
                showInfo = false
                showVerifyQrDialog = true
            },
            onDeleteChat = {
                showInfo = false
                showDeleteConfirm = true
            },
            onLeaveGroup = {
                showInfo = false
                showLeaveConfirm = true
            },
        )
    }

    if (showVerifyQrDialog && directContact != null) {
        VerifyContactQrDialog(
            directContact = directContact,
            onDismiss = { showVerifyQrDialog = false },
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

    if (showAutoDelete && chat?.kind != ChatKind.BROADCAST) {
        AutoDeleteTimerDialog(
            currentSeconds = chat?.autoDeleteSec,
            supportsDisappearing = supportsDisappearing,
            onSelect = { sec ->
                showAutoDelete = false
                vm.setAutoDelete(sec)
            },
            onDismiss = { showAutoDelete = false },
        )
    }

    preview?.let { message ->
        val galleryItems = remember(messages, message.id) {
            val viewable = messages.filter { isViewableMedia(it) }
            if (viewable.any { it.id == message.id }) viewable else listOf(message)
        }
        val initialIdx = remember(galleryItems, message.id) {
            galleryItems.indexOfFirst { it.id == message.id }.coerceAtLeast(0)
        }
        MediaGalleryViewer(
            items = galleryItems,
            initialIndex = initialIdx,
            onDismiss = { preview = null },
        )
    }
}
