package dev.relay.mesh.ui.components

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Shape
import androidx.compose.ui.unit.dp
import dev.relay.mesh.ui.theme.LocalRelayColors

@Composable
fun Modifier.glassSurface(
    shape: Shape = RoundedCornerShape(24.dp),
    alpha: Float = 1f,
): Modifier {
    val colors = LocalRelayColors.current
    return this
        .clip(shape)
        .background(
            Brush.verticalGradient(
                listOf(
                    colors.glass.copy(alpha = colors.glass.alpha * alpha),
                    colors.glass.copy(alpha = colors.glass.alpha * alpha * 0.75f),
                ),
            ),
        )
        .border(0.7.dp, colors.glassBorder, shape)
}
