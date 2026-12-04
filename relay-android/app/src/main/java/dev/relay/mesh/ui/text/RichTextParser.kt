package dev.relay.mesh.ui.text

import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontStyle
import androidx.compose.ui.text.font.FontWeight

/**
 * Telegram-like inline formatting for Relay messages.
 *
 * Supported and intentionally limited to: `**bold**`, `*italic*`, `` `mono` ``
 * and `||spoiler||`. Headings, lists and tables are plain text. Tags may be
 * nested; a tag without a closing partner is rendered literally.
 */
object RichTextParser {

    enum class Kind { Bold, Italic, Mono, Spoiler }

    data class StyledRange(val range: IntRange, val kind: Kind)

    data class RichText(
        val annotated: AnnotatedString,
        val monoRanges: List<IntRange>,
        val spoilerRanges: List<IntRange>,
    ) {
        /** Hides the given spoiler spans without changing the layout. */
        fun withHiddenSpoilers(hidden: Set<Int>): AnnotatedString {
            if (hidden.isEmpty() || spoilerRanges.isEmpty()) return annotated
            val builder = AnnotatedString.Builder(annotated)
            spoilerRanges.forEachIndexed { index, range ->
                if (index in hidden && !range.isEmpty()) {
                    builder.addStyle(
                        SpanStyle(color = Color.Transparent),
                        range.first,
                        range.last + 1,
                    )
                }
            }
            return builder.toAnnotatedString()
        }
    }

    private enum class Tag(val marker: String, val kind: Kind) {
        Bold("**", Kind.Bold),
        Spoiler("||", Kind.Spoiler),
        Mono("`", Kind.Mono),
        Italic("*", Kind.Italic),
    }

    private sealed interface Token {
        data class Text(val value: String) : Token
        data class Delimiter(val tag: Tag) : Token
    }

    fun parse(
        input: String,
        monoColor: Color? = null,
        monoBackground: Color? = null,
    ): RichText {
        if (input.isEmpty()) return RichText(AnnotatedString(""), emptyList(), emptyList())

        val tokens = tokenize(input)
        val openers = ArrayDeque<Int>()
        val openerForCloser = HashMap<Int, Int>()
        val closerForOpener = HashMap<Int, Int>()

        tokens.forEachIndexed { index, token ->
            if (token !is Token.Delimiter) return@forEachIndexed
            val top = openers.lastOrNull()
            if (top != null && (tokens[top] as Token.Delimiter).tag == token.tag) {
                openers.removeLast()
                openerForCloser[index] = top
                closerForOpener[top] = index
            } else {
                openers.addLast(index)
            }
        }

        // Delimiters that never found a partner stay visible as plain text.
        val output = StringBuilder()
        val contentStart = HashMap<Int, Int>()
        val ranges = mutableListOf<StyledRange>()

        tokens.forEachIndexed { index, token ->
            when (token) {
                is Token.Text -> output.append(token.value)
                is Token.Delimiter -> {
                    when {
                        closerForOpener.containsKey(index) -> {
                            contentStart[index] = output.length
                        }
                        openerForCloser.containsKey(index) -> {
                            val opener = openerForCloser.getValue(index)
                            val start = contentStart[opener] ?: output.length
                            if (output.length > start) {
                                ranges += StyledRange(start until output.length, token.tag.kind)
                            }
                        }
                        else -> output.append(token.tag.marker)
                    }
                }
            }
        }

        val annotated = buildAnnotatedString {
            append(output)
            ranges.forEach { styled ->
                addStyle(
                    styleFor(styled.kind, monoColor, monoBackground),
                    styled.range.first,
                    styled.range.last + 1,
                )
            }
        }

        return RichText(
            annotated = annotated,
            monoRanges = ranges.filter { it.kind == Kind.Mono }.map { it.range },
            spoilerRanges = ranges.filter { it.kind == Kind.Spoiler }.map { it.range },
        )
    }

    private fun styleFor(kind: Kind, monoColor: Color?, monoBackground: Color?): SpanStyle =
        when (kind) {
            Kind.Bold -> SpanStyle(fontWeight = FontWeight.Bold)
            Kind.Italic -> SpanStyle(fontStyle = FontStyle.Italic)
            Kind.Mono -> SpanStyle(
                fontFamily = FontFamily.Monospace,
                color = monoColor ?: Color.Unspecified,
                background = monoBackground ?: Color.Unspecified,
            )
            Kind.Spoiler -> SpanStyle(background = Color.Unspecified)
        }

    private fun tokenize(input: String): List<Token> {
        val tokens = mutableListOf<Token>()
        val text = StringBuilder()
        var index = 0

        fun flushText() {
            if (text.isNotEmpty()) {
                tokens += Token.Text(text.toString())
                text.clear()
            }
        }

        while (index < input.length) {
            val char = input[index]
            if (char == '\\' && index + 1 < input.length && input[index + 1] in ESCAPABLE) {
                text.append(input[index + 1])
                index += 2
                continue
            }
            val tag = when {
                input.startsWith("**", index) -> Tag.Bold
                input.startsWith("||", index) -> Tag.Spoiler
                char == '`' -> Tag.Mono
                char == '*' -> Tag.Italic
                else -> null
            }
            if (tag == null) {
                text.append(char)
                index += 1
            } else {
                flushText()
                tokens += Token.Delimiter(tag)
                index += tag.marker.length
            }
        }
        flushText()
        return tokens
    }

    private val ESCAPABLE = setOf('*', '`', '|', '\\')
}
