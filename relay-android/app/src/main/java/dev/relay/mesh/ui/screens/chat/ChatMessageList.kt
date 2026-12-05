package dev.relay.mesh.ui.screens.chat

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.fadeOut
import androidx.compose.animation.shrinkVertically
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import kotlinx.coroutines.launch
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import dev.relay.mesh.RelayRuntime
import dev.relay.mesh.core.ChatKind
import dev.relay.mesh.core.Message
import dev.relay.mesh.ui.components.ChatBackdrop
import dev.relay.mesh.ui.components.MessageBubble
import dev.relay.mesh.ui.theme.LocalRelayColors
import kotlinx.coroutines.delay
import kotlin.math.abs

@Composable
internal fun ChatMessageList(
    chatId: String,
    chatKind: ChatKind?,
    messages: List<Message>,
    sending: Boolean,
    targetMessageId: String?,
    targetNonce: Long,
    imeVisible: Boolean,
    onHideKeyboard: () -> Unit,
    onReply: (Message) -> Unit,
    onOpenMedia: (Message) -> Unit,
    onRevokeForEveryone: (Message) -> Unit,
    modifier: Modifier = Modifier,
) {
    val colors = LocalRelayColors.current
    val scope = rememberCoroutineScope()
    val collapsingIds = remember(chatId) { mutableStateMapOf<String, Boolean>() }
    var pendingScrollMessageId by remember(chatId, targetNonce) { mutableStateOf(targetMessageId) }
    var highlightedMessageId by remember { mutableStateOf<String?>(null) }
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
        modifier
            .fillMaxWidth()
            .hideKeyboardOnSwipeDown(imeVisible, onHideKeyboard),
    ) {
        ChatBackdrop(Modifier.matchParentSize())
        if (messages.isEmpty()) {
            EmptyChat(chatKind ?: ChatKind.DIRECT)
        } else {
            val messagesById = remember(messages) { messages.associateBy { it.id } }
            LazyColumn(
                state = listState,
                modifier = Modifier.fillMaxSize(),
                contentPadding = PaddingValues(
                    start = 12.dp,
                    end = 12.dp,
                    top = 10.dp,
                    bottom = 10.dp,
                ),
                verticalArrangement = Arrangement.spacedBy(5.dp),
            ) {
                item { DatePill() }
                items(messages, key = { it.id }) { message ->
                    val isCollapsing = collapsingIds[message.id] == true
                    AnimatedVisibility(
                        visible = !isCollapsing,
                        exit = shrinkVertically() + fadeOut(),
                    ) {
                        LiveMessageBubble(
                            message = message,
                            showSender = chatKind != ChatKind.DIRECT && !message.isOutgoing,
                            replyPreview = message.replyToId?.let { messagesById[it] },
                            highlighted = message.id == highlightedMessageId,
                            onReply = onReply,
                            onOpenMedia = onOpenMedia,
                            onRevokeForEveryone = { target ->
                                collapsingIds[target.id] = true
                                scope.launch {
                                    delay(260)
                                    onRevokeForEveryone(target)
                                }
                            },
                        )
                    }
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
}

internal fun Modifier.hideKeyboardOnSwipeDown(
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
internal fun LiveMessageBubble(
    message: Message,
    showSender: Boolean,
    replyPreview: Message?,
    highlighted: Boolean,
    onReply: (Message) -> Unit,
    onOpenMedia: (Message) -> Unit,
    onRevokeForEveryone: (Message) -> Unit,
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
        onRevokeForEveryone = onRevokeForEveryone,
    )
}
