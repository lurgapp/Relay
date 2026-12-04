package dev.relay.mesh.ui.components

import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.spring
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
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
import kotlin.math.abs
import kotlin.math.roundToInt

/**
 * Telegram-style swipe-left reply. Only leftward drags are captured so vertical
 * scrolling and rightward swipe-back pass straight through to parent containers.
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
                    awaitEachGesture {
                        val down = awaitFirstDown(requireUnconsumed = false)
                        val touchSlop = viewConfiguration.touchSlop
                        var lockingLeft = false
                        while (true) {
                            val event = awaitPointerEvent()
                            val change = event.changes.firstOrNull { it.id == down.id } ?: break
                            if (!change.pressed) break
                            val totalDx = change.position.x - down.position.x
                            val totalDy = change.position.y - down.position.y
                            if (!lockingLeft) {
                                if (abs(totalDy) > touchSlop && abs(totalDy) >= abs(totalDx)) {
                                    return@awaitEachGesture
                                }
                                if (totalDx > touchSlop) {
                                    // Rightward drag belongs to SwipeBackToClose.
                                    return@awaitEachGesture
                                }
                                if (totalDx < -touchSlop && abs(totalDx) > abs(totalDy) * 1.15f) {
                                    lockingLeft = true
                                    armedFraction = 0f
                                    crossedHaptic = 0f
                                }
                            }
                            if (lockingLeft) {
                                change.consume()
                                val deltaX = change.position.x - change.previousPosition.x
                                val next = (offset.value + deltaX).coerceIn(-116f, 0f)
                                scope.launch { offset.snapTo(next) }
                                val distance = -next
                                armedFraction = (distance / 92f).coerceIn(0f, 1f)
                                if (crossedHaptic == 0f && distance >= 64f) {
                                    crossedHaptic = 1f
                                    Haptics.tick(view)
                                }
                            }
                        }
                        if (lockingLeft) {
                            val trigger = -offset.value >= 92f
                            if (trigger) {
                                Haptics.heavy(view)
                                currentOnReply()
                            }
                            armedFraction = 0f
                            crossedHaptic = 0f
                            scope.launch {
                                offset.animateTo(0f, spring(dampingRatio = 0.72f, stiffness = 420f))
                            }
                        }
                    }
                },
        ) {
            content()
        }
    }
}
