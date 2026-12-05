package dev.relay.mesh.ui.components

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.layout.layoutId
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.dp
import dev.relay.mesh.core.MessageStatus
import dev.relay.mesh.ui.theme.LocalRelayColors
import dev.relay.mesh.util.formatClock
import kotlin.math.max

private const val TEXT_ID = "relay-text"
private const val META_ID = "relay-meta"

/**
 * Telegram-style text bubble layout: for a short message the clock and ticks
 * share the baseline row with the text instead of forcing a second line and
 * turning a single word into a tall square. Long messages fall back to a
 * right-aligned metadata row to avoid ever drawing over the last line.
 */
@Composable
fun SmartTextWithMeta(
    text: String,
    textColor: Color,
    footerColor: Color,
    timestampMs: Long,
    outgoing: Boolean,
    status: MessageStatus,
    ttlAfterReadSec: UInt? = null,
    deleteAtMs: Long? = null,
) {
    val colors = LocalRelayColors.current
    Layout(
        content = {
            Box(
                Modifier
                    .layoutId(TEXT_ID)
                    .padding(horizontal = 1.dp, vertical = 1.dp),
            ) {
                FormattedText(
                    text = text,
                    color = textColor,
                    style = MaterialTheme.typography.bodyLarge,
                )
            }
            Row(
                modifier = Modifier.layoutId(META_ID),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(4.dp),
            ) {
                EphemeralCountdown(
                    ttlAfterReadSec = ttlAfterReadSec,
                    deleteAtMs = deleteAtMs,
                    tint = footerColor,
                )
                Text(
                    text = formatClock(timestampMs),
                    color = footerColor,
                    style = MaterialTheme.typography.labelSmall,
                )
                if (outgoing) {
                    DeliveryTicks(
                        status = status,
                        tint = footerColor,
                        deliveredTint = colors.accent,
                    )
                }
            }
        },
    ) { measurables, constraints ->
        val maxWidth = constraints.maxWidth.let { if (it == Int.MAX_VALUE) 10_000 else it }
        val gap = 8.dp.roundToPx()
        val verticalGap = 2.dp.roundToPx()
        val textMeasurable = measurables.first { it.layoutId == TEXT_ID }
        val metaMeasurable = measurables.first { it.layoutId == META_ID }
        val textLayout = textMeasurable.measure(Constraints(maxWidth = maxWidth))
        val metaLayout = metaMeasurable.measure(Constraints())

        val oneLine = textLayout.height <= 24.dp.roundToPx()
        val fitsInline = oneLine &&
            textLayout.width + gap + metaLayout.width <= maxWidth

        if (fitsInline) {
            val width = textLayout.width + gap + metaLayout.width
            val height = max(textLayout.height, metaLayout.height)
            layout(width, height) {
                textLayout.placeRelative(0, (height - textLayout.height) / 2)
                metaLayout.placeRelative(
                    textLayout.width + gap,
                    (height - metaLayout.height) / 2,
                )
            }
        } else {
            val width = max(textLayout.width, metaLayout.width).coerceAtMost(maxWidth)
            val height = textLayout.height + verticalGap + metaLayout.height
            layout(width, height) {
                textLayout.placeRelative(0, 0)
                metaLayout.placeRelative(width - metaLayout.width, textLayout.height + verticalGap)
            }
        }
    }
}

@Composable
fun FooterRow(
    timestampMs: Long,
    outgoing: Boolean,
    status: MessageStatus,
    footerColor: Color,
    modifier: Modifier = Modifier,
    ttlAfterReadSec: UInt? = null,
    deleteAtMs: Long? = null,
) {
    val colors = LocalRelayColors.current
    Row(
        modifier = modifier.padding(start = 12.dp, top = 3.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(4.dp),
    ) {
        EphemeralCountdown(
            ttlAfterReadSec = ttlAfterReadSec,
            deleteAtMs = deleteAtMs,
            tint = footerColor,
        )
        Text(
            text = formatClock(timestampMs),
            color = footerColor,
            style = MaterialTheme.typography.labelSmall,
        )
        if (outgoing) {
            DeliveryTicks(
                status = status,
                tint = footerColor,
                deliveredTint = colors.accent,
            )
        }
    }
}
