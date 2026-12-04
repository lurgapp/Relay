package dev.relay.mesh.ui.components

import androidx.compose.animation.core.FastOutSlowInEasing
import androidx.compose.animation.core.animate
import androidx.compose.animation.core.spring
import androidx.compose.animation.core.tween
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.input.pointer.util.VelocityTracker
import kotlinx.coroutines.launch
import kotlin.math.abs

/**
 * Telegram-style full-screen swipe-back: dragging left-to-right anywhere on
 * the chat slides it smoothly to the right and closes it once the drag passes
 * ~28% of the screen or finishes with a quick rightward fling.
 */
@Composable
fun SwipeBackToClose(
    onBack: () -> Unit,
    modifier: Modifier = Modifier,
    enabled: Boolean = true,
    onSwipeStart: () -> Unit = {},
    content: @Composable () -> Unit,
) {
    val currentOnBack by rememberUpdatedState(onBack)
    val currentOnSwipeStart by rememberUpdatedState(onSwipeStart)

    BoxWithConstraints(modifier.fillMaxSize()) {
        val widthPx = constraints.maxWidth.toFloat().coerceAtLeast(1f)
        val scope = rememberCoroutineScope()
        var offset by remember { mutableFloatStateOf(0f) }
        var completed by remember { mutableStateOf(false) }

        val progress = (offset / widthPx).coerceIn(0f, 1f)
        if (offset > 0f) {
            Box(
                Modifier
                    .fillMaxSize()
                    .background(Color.Black.copy(alpha = 0.32f * (1f - progress))),
            )
        }

        Box(
            Modifier
                .fillMaxSize()
                .graphicsLayer { translationX = offset }
                .pointerInput(enabled, widthPx, completed) {
                    if (!enabled || completed) return@pointerInput
                    awaitEachGesture {
                        val down = awaitFirstDown(requireUnconsumed = false)
                        val touchSlop = viewConfiguration.touchSlop
                        val velocity = VelocityTracker()
                        var dragging = false
                        while (true) {
                            val event = awaitPointerEvent()
                            val change = event.changes.firstOrNull { it.id == down.id } ?: break
                            if (!change.pressed) {
                                if (dragging) change.consume()
                                break
                            }
                            val dx = change.position.x - down.position.x
                            val dy = change.position.y - down.position.y
                            if (!dragging) {
                                if (change.isConsumed) break
                                if (abs(dy) > touchSlop && abs(dy) >= abs(dx)) break
                                if (dx < -touchSlop) break
                                if (dx > touchSlop && dx > abs(dy) * 1.15f) {
                                    dragging = true
                                    currentOnSwipeStart()
                                }
                            }
                            if (dragging) {
                                velocity.addPosition(change.uptimeMillis, change.position)
                                offset = dx.coerceIn(0f, widthPx)
                                change.consume()
                            }
                        }
                        if (!dragging) return@awaitEachGesture
                        val vx = velocity.calculateVelocity().x
                        val commit = offset > widthPx * 0.28f || (vx > 750f && offset > widthPx * 0.08f)
                        if (commit) {
                            completed = true
                            scope.launch {
                                animate(
                                    initialValue = offset,
                                    targetValue = widthPx,
                                    animationSpec = tween(170, easing = FastOutSlowInEasing),
                                ) { value, _ -> offset = value }
                                currentOnBack()
                            }
                        } else {
                            scope.launch {
                                animate(
                                    initialValue = offset,
                                    targetValue = 0f,
                                    animationSpec = spring(dampingRatio = 0.78f, stiffness = 480f),
                                ) { value, _ -> offset = value }
                            }
                        }
                    }
                },
        ) {
            content()
        }
    }
}
