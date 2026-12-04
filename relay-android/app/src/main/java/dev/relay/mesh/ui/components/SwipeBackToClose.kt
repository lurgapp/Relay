package dev.relay.mesh.ui.components

import androidx.compose.animation.core.FastOutSlowInEasing
import androidx.compose.animation.core.animate
import androidx.compose.animation.core.spring
import androidx.compose.animation.core.tween
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.width
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.launch

/**
 * Telegram-style edge swipe: dragging from the left rim slides the whole chat
 * and closes it once the drag passes ~28% of the screen. The rest of the old
 * screen stays underneath, so the motion reads as a reveal rather than a jump.
 */
@Composable
fun SwipeBackToClose(
    onBack: () -> Unit,
    modifier: Modifier = Modifier,
    enabled: Boolean = true,
    content: @Composable () -> Unit,
) {
    BoxWithConstraints(modifier.fillMaxSize()) {
        val widthPx = constraints.maxWidth.toFloat()
        val scope = rememberCoroutineScope()
        var offset by remember { mutableFloatStateOf(0f) }
        var completed by remember { mutableStateOf(false) }

        Box(
            Modifier
                .fillMaxSize()
                .graphicsLayer { translationX = offset },
        ) {
            content()
        }

        if (enabled && !completed) {
            Box(
                Modifier
                    .align(Alignment.CenterStart)
                    .width(18.dp)
                    .fillMaxHeight()
                    .pointerInput(widthPx) {
                        awaitEachGesture {
                            val down = awaitFirstDown(requireUnconsumed = false)
                            var dragging = false
                            while (true) {
                                val event = awaitPointerEvent()
                                val change = event.changes.firstOrNull { it.id == down.id } ?: break
                                val dx = change.position.x - down.position.x
                                if (!dragging && dx > viewConfiguration.touchSlop) dragging = true
                                if (dragging) {
                                    if (dx > 0f) {
                                        offset = dx.coerceIn(0f, widthPx)
                                        change.consume()
                                    }
                                }
                                if (!change.pressed) break
                            }
                            if (!dragging) return@awaitEachGesture
                            if (offset > widthPx * 0.28f) {
                                completed = true
                                scope.launch {
                                    animate(
                                        initialValue = offset,
                                        targetValue = widthPx,
                                        animationSpec = tween(180, easing = FastOutSlowInEasing),
                                    ) { value, _ -> offset = value }
                                    onBack()
                                }
                            } else {
                                scope.launch {
                                    animate(
                                        initialValue = offset,
                                        targetValue = 0f,
                                        animationSpec = spring(dampingRatio = 0.74f, stiffness = 460f),
                                    ) { value, _ -> offset = value }
                                }
                            }
                        }
                    },
            )
        }
    }
}
