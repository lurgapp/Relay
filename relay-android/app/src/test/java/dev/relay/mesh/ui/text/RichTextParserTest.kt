package dev.relay.mesh.ui.text

import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.text.TextRange
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class RichTextParserTest {

    @Test
    fun plainTextIsUntouched() {
        val parsed = RichTextParser.parse("Привет, Relay")
        assertEquals("Привет, Relay", parsed.annotated.text)
        assertTrue(parsed.monoRanges.isEmpty())
        assertTrue(parsed.spoilerRanges.isEmpty())
    }

    @Test
    fun parsesBoldItalicAndMono() {
        val parsed = RichTextParser.parse("**жирный** *курсив* `моно`")
        assertEquals("жирный курсив моно", parsed.annotated.text)
        assertEquals("моно", parsed.annotated.text.substring(parsed.monoRanges.single().first, parsed.monoRanges.single().last + 1))

        val styles = parsed.annotated.spanStyles
        assertTrue(styles.any { it.item.fontWeight == FontWeight.Bold })
        assertTrue(styles.any { it.item.fontStyle == FontStyle.Italic })
        assertTrue(styles.any { it.item.fontFamily == FontFamily.Monospace })
    }

    @Test
    fun parsesNestedFormatting() {
        val parsed = RichTextParser.parse("**жирный *и курсив* текст**")
        assertEquals("жирный и курсив текст", parsed.annotated.text)
        assertTrue(parsed.annotated.spanStyles.any { it.item.fontWeight == FontWeight.Bold })
        assertTrue(parsed.annotated.spanStyles.any { it.item.fontStyle == FontStyle.Italic })
    }

    @Test
    fun parsesSpoilerRange() {
        val parsed = RichTextParser.parse("секрет: ||скрыто||!")
        assertEquals("секрет: скрыто!", parsed.annotated.text)
        val range = parsed.spoilerRanges.single()
        assertEquals("скрыто", parsed.annotated.text.substring(range.first, range.last + 1))
    }

    @Test
    fun unclosedTagStaysLiteral() {
        val parsed = RichTextParser.parse("**не закрыт")
        assertEquals("**не закрыт", parsed.annotated.text)
        assertTrue(parsed.annotated.spanStyles.isEmpty())
    }

    @Test
    fun escapedMarkerStaysLiteral() {
        val parsed = RichTextParser.parse("\\*не курсив\\*")
        assertEquals("*не курсив*", parsed.annotated.text)
        assertTrue(parsed.annotated.spanStyles.isEmpty())
    }

    @Test
    fun markupKeepsSelectionInsideWrappedText() {
        val value = TextFieldValue(
            text = "привет мир",
            selection = TextRange(7, 10),
        )
        val bold = applyInlineFormat(value, InlineFormat.Bold)
        assertEquals("привет **мир**", bold.text)
        assertEquals(TextRange(9, 12), bold.selection)
    }

    @Test
    fun hiddenSpoilerGetsTransparentSpanOnlyWhenHidden() {
        val parsed = RichTextParser.parse("до ||секрет|| после")
        assertTrue(parsed.withHiddenSpoilers(emptySet()).spanStyles.none { it.item.color == Color.Transparent })
        assertTrue(parsed.withHiddenSpoilers(setOf(0)).spanStyles.any { it.item.color == Color.Transparent })
    }

    @Test
    fun spoilerAndMonoUseSingleCharacterMarkers() {
        val value = TextFieldValue("abc", selection = TextRange(1, 2))
        assertEquals("a||b||c", applyInlineFormat(value, InlineFormat.Spoiler).text)
        assertEquals("a`b`c", applyInlineFormat(value, InlineFormat.Mono).text)
    }

    @Test
    fun collapsedSelectionInsertsEmptyPair() {
        val value = TextFieldValue("abc", selection = TextRange(1))
        val italic = applyInlineFormat(value, InlineFormat.Italic)
        assertEquals("a**bc", italic.text)
        assertEquals(TextRange(2), italic.selection)
    }
}
