package dev.relay.mesh.ui.components

import androidx.compose.foundation.Canvas
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.unit.dp
import dev.relay.mesh.ui.theme.LocalRelayAmoled
import dev.relay.mesh.ui.theme.LocalRelayColors
import kotlin.math.ceil

/**
 * Barely-there radio mesh wall for the pure-black chat theme. Nodes, link
 * lines and concentric waves repeat on a staggered grid at 3.5% opacity so the
 * OLED surface reads as texture instead of a flat black rectangle.
 */
@Composable
fun ChatBackdrop(modifier: Modifier = Modifier) {
    if (!LocalRelayAmoled.current) return
    val colors = LocalRelayColors.current
    Canvas(modifier) {
        val spacing = 76.dp.toPx()
        val rowHeight = spacing * 0.82f
        val rows = ceil(size.height / rowHeight).toInt() + 1
        val cols = ceil(size.width / spacing).toInt() + 2
        val line = Color.White.copy(alpha = 0.035f)
        val wave = colors.accent.copy(alpha = 0.035f)
        val nodeRadius = 1.15.dp.toPx()
        val stroke = 0.7.dp.toPx()

        for (row in 0..rows) {
            val y = row * rowHeight
            val shift = if (row % 2 == 0) 0f else spacing / 2f
            for (col in 0..cols) {
                val x = col * spacing + shift
                val center = Offset(x, y)
                drawCircle(color = line, radius = nodeRadius, center = center)

                if (col < cols) {
                    drawLine(
                        color = line,
                        start = center,
                        end = Offset(x + spacing / 2f, y + rowHeight / 2f),
                        strokeWidth = stroke,
                    )
                    drawLine(
                        color = line,
                        start = center,
                        end = Offset(x + spacing / 2f, y - rowHeight / 2f),
                        strokeWidth = stroke,
                    )
                }
                if ((row + col) % 3 == 0) {
                    repeat(3) { ring ->
                        val radius = (9 + ring * 8).dp.toPx()
                        drawCircle(
                            color = wave,
                            radius = radius,
                            center = center,
                            style = Stroke(width = stroke),
                        )
                    }
                }
            }
        }
    }
}
