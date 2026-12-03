package dev.relay.mesh.ui.components

import androidx.compose.animation.core.RepeatMode
import androidx.compose.animation.core.animateFloat
import androidx.compose.animation.core.infiniteRepeatable
import androidx.compose.animation.core.rememberInfiniteTransition
import androidx.compose.animation.core.tween
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.size
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp

@Composable
fun NearbyPulse(
    active: Boolean,
    color: Color,
    modifier: Modifier = Modifier,
    size: Dp = 20.dp,
) {
    val transition = rememberInfiniteTransition(label = "nearby-pulse")
    val progress by transition.animateFloat(
        initialValue = 0f,
        targetValue = 1f,
        animationSpec = infiniteRepeatable(
            animation = tween(durationMillis = 2200),
            repeatMode = RepeatMode.Restart,
        ),
        label = "pulse",
    )
    Box(modifier = modifier.size(size)) {
        Canvas(Modifier.matchParentSize()) {
            val radius = this.size.minDimension / 2f
            if (active) {
                drawCircle(
                    color = color.copy(alpha = (1f - progress) * 0.35f),
                    radius = radius * (0.55f + progress * 0.9f),
                    center = Offset(this.size.width / 2f, this.size.height / 2f),
                )
            }
            drawCircle(color = color.copy(alpha = if (active) 1f else 0.35f), radius = radius * 0.34f)
        }
    }
}
