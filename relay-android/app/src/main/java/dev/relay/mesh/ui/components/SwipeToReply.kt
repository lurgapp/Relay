package dev.relay.mesh.ui.components

import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.spring
import androidx.compose.foundation.gestures.detectHorizontalDragGestures
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.Reply
import androidx.compose.material3.Icon
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.dp
import dev.relay.mesh.ui.theme.LocalRelayColors
import dev.relay.mesh.util.Haptics
import kotlinx.coroutines.launch
import kotlin.math.roundToInt

/**
 * Telegram-style swipe-left reply. The row follows the finger, arms at 64 dp
 * and triggers a heavy haptic at 92 dp. Releasing while armed sends the reply.
 */
@Composable
fun SwipeToReply(
    enabled: Boolean,
    onReply: () -> Unit,
    modifier: Modifier = Modifier,
    content: @Composable () -> Unit,
) {
    val colors = LocalRelayColors.current
    val view = LocalView.current
    val offset = remember { Animatable(0f) }
    var armedFraction by remember { mutableFloatStateOf(0f) }
    var crossedHaptic by remember { mutableFloatStateOf(0f) }
    val currentOnReply by rememberUpdatedState(onReply)
    val scope = rememberCoroutineScope()

    Box(modifier = modifier) {
        Icon(
            imageVector = Icons.Rounded.Reply,
            contentDescription = null,
            tint = colors.accent.copy(alpha = armedFraction),
            modifier = Modifier
                .align(Alignment.CenterEnd)
                .padding(end = 18.dp)
                .size(22.dp)
                .graphicsLayer {
                    val scale = 0.65f + armedFraction * 0.35f
                    scaleX = scale
                    scaleY = scale
                },
        )
        Box(
            modifier = Modifier
                .offset { IntOffset(offset.value.roundToInt(), 0) }
                .pointerInput(enabled) {
                    if (!enabled) return@pointerInput
                    detectHorizontalDragGestures(
                        onDragStart = {
                            armedFraction = 0f
                            crossedHaptic = 0f
                        },
                        onHorizontalDrag = { change, dragAmount ->
                            change.consume()
                            val next = (offset.value + dragAmount).coerceIn(-116f, 0f)
                            scope.launch { offset.snapTo(next) }
                            val distance = -next
                            armedFraction = (distance / 92f).coerceIn(0f, 1f)
                            if (crossedHaptic == 0f && distance >= 64f) {
                                crossedHaptic = 1f
                                Haptics.tick(view)
                            }
                        },
                        onDragEnd = {
                            val trigger = -offset.value >= 92f
                            if (trigger) {
                                Haptics.heavy(view)
                                currentOnReply()
                            }
                            armedFraction = 0f
                            crossedHaptic = 0f
                            scope.launch { offset.animateTo(0f, spring(dampingRatio = 0.72f, stiffness = 420f)) }
                        },
                        onDragCancel = {
                            armedFraction = 0f
                            crossedHaptic = 0f
                            scope.launch { offset.animateTo(0f, spring(dampingRatio = 0.72f, stiffness = 420f)) }
                        },
                    )
                },
        ) {
            content()
        }
    }
}
