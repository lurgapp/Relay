package dev.relay.mesh.ui.components

import android.widget.Toast
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.layout.Box
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.clipPath
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalClipboardManager
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.TextLayoutResult
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import dev.relay.mesh.ui.text.RichTextParser
import dev.relay.mesh.ui.theme.LocalRelayColors
import dev.relay.mesh.util.Haptics

/**
 * Renders Relay's compact inline markup. Mono spans copy on tap and spoilers
 * stay behind a subtle animated noise plate until tapped, then reveal in place.
 */
@Composable
fun FormattedText(
    text: String,
    color: Color,
    style: TextStyle = MaterialTheme.typography.bodyLarge,
    modifier: Modifier = Modifier,
    maxLines: Int = Int.MAX_VALUE,
    overflow: TextOverflow = TextOverflow.Clip,
) {
    val colors = LocalRelayColors.current
    val context = LocalContext.current
    val clipboard = LocalClipboardManager.current
    val view = LocalView.current

    val rich = remember(text, colors.accent) {
        RichTextParser.parse(
            input = text,
            monoColor = colors.accent,
            monoBackground = colors.accent.copy(alpha = 0.11f),
        )
    }
    var revealed by remember(text) { mutableStateOf<Set<Int>>(emptySet()) }
    var layoutResult by remember(text) { mutableStateOf<TextLayoutResult?>(null) }
    val hiddenSpoilers = remember(rich, revealed) {
        rich.spoilerRanges.indices.filter { it !in revealed }.toSet()
    }
    val annotated = remember(rich, hiddenSpoilers) { rich.withHiddenSpoilers(hiddenSpoilers) }
    val hasInteractiveSpans = rich.spoilerRanges.isNotEmpty() || rich.monoRanges.isNotEmpty()

    Box(
        modifier = modifier.then(
            if (hasInteractiveSpans) {
                Modifier.pointerInput(rich, revealed, layoutResult) {
                    awaitEachGesture {
                        val down = awaitFirstDown(requireUnconsumed = false)
                        var isTap = true
                        while (true) {
                            val event = awaitPointerEvent()
                            val change = event.changes.firstOrNull { it.id == down.id } ?: break
                            if ((change.position - down.position).getDistance() > viewConfiguration.touchSlop) {
                                isTap = false
                            }
                            if (!change.pressed) {
                                if (isTap) {
                                    handleTap(
                                        offset = change.position,
                                        text = text,
                                        rich = rich,
                                        revealed = revealed,
                                        layout = layoutResult,
                                        onReveal = { index -> revealed = revealed + index },
                                        onHide = { index -> revealed = revealed - index },
                                        onCopy = { value ->
                                            clipboard.setText(AnnotatedString(value))
                                            Haptics.click(view)
                                            Toast.makeText(context, "Моно-текст скопирован", Toast.LENGTH_SHORT).show()
                                        },
                                        onRevealHaptic = { Haptics.tick(view) },
                                    )
                                }
                                break
                            }
                        }
                    }
                }
            } else Modifier,
        ),
    ) {
        Text(
            text = annotated,
            color = color,
            style = style,
            maxLines = maxLines,
            overflow = overflow,
            onTextLayout = { layoutResult = it },
        )
        val hidden = rich.spoilerRanges.filterIndexed { index, _ -> index !in revealed }
        if (hidden.isNotEmpty()) {
            Canvas(Modifier.matchParentSize()) {
                val layout = layoutResult ?: return@Canvas
                hidden.forEach { range ->
                    if (range.isEmpty()) return@forEach
                    val path = runCatching {
                        layout.getPathForRange(range.first, range.last + 1)
                    }.getOrNull() ?: return@forEach
                    drawSpoilerNoise(
                        path = path,
                        fill = colors.muted.copy(alpha = 0.26f),
                        grain = colors.text.copy(alpha = 0.20f),
                    )
                }
            }
        }
    }
}

private fun handleTap(
    offset: Offset,
    text: String,
    rich: RichTextParser.RichText,
    revealed: Set<Int>,
    layout: TextLayoutResult?,
    onReveal: (Int) -> Unit,
    onHide: (Int) -> Unit,
    onCopy: (String) -> Unit,
    onRevealHaptic: () -> Unit,
) {
    val current = layout ?: return
    val index = current.getOffsetForPosition(offset)
    if (index !in 0..text.length) return

    rich.spoilerRanges.forEachIndexed { spoilerIndex, range ->
        if (spoilerIndex !in revealed && index in range) {
            onReveal(spoilerIndex)
            onRevealHaptic()
            return
        }
    }
    rich.monoRanges.firstOrNull { index in it }?.let { range ->
        onCopy(text.substring(range.first, range.last + 1))
        return
    }
    rich.spoilerRanges.forEachIndexed { spoilerIndex, range ->
        if (spoilerIndex in revealed && index in range) {
            onHide(spoilerIndex)
            onRevealHaptic()
            return
        }
    }
}

private fun DrawScope.drawSpoilerNoise(path: Path, fill: Color, grain: Color) {
    val bounds = path.getBounds()
    if (bounds.width <= 0f || bounds.height <= 0f) return
    clipPath(path) {
        drawRect(color = fill)
        val step = 4.dp.toPx().coerceAtLeast(1f)
        val slant = bounds.height * 0.55f
        var x = bounds.left - slant
        var line = 0
        while (x < bounds.right + slant) {
            drawLine(
                color = grain.copy(alpha = grain.alpha * if (line % 3 == 0) 1.4f else 0.7f),
                start = Offset(x, bounds.top),
                end = Offset(x + slant, bounds.bottom),
                strokeWidth = 1.dp.toPx(),
            )
            x += step
            line += 1
        }
    }
}
