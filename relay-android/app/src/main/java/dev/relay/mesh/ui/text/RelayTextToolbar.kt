package dev.relay.mesh.ui.text

import android.view.ActionMode
import android.view.HapticFeedbackConstants
import android.view.Menu
import android.view.MenuItem
import android.view.View
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.platform.TextToolbar
import androidx.compose.ui.platform.TextToolbarStatus
import androidx.compose.ui.text.TextRange
import kotlin.math.roundToInt

enum class InlineFormat { Bold, Italic, Mono, Spoiler }

/**
 * A single, native ActionMode for the composer selection.
 *
 * It deliberately reuses Android's own floating text panel instead of drawing
 * a Compose popup over it, then appends the four Relay formatting actions to
 * the standard Copy / Cut / Paste / Select all entries.
 */
class RelayTextToolbar(
    private val view: View,
    private val selection: () -> TextRange,
    private val onFormat: (InlineFormat) -> Unit,
) : TextToolbar {

    private var actionMode: ActionMode? = null
    private var _status = TextToolbarStatus.Hidden
    private var rect = Rect.Zero
    private var onCopy: (() -> Unit)? = null
    private var onPaste: (() -> Unit)? = null
    private var onCut: (() -> Unit)? = null
    private var onSelectAll: (() -> Unit)? = null

    override val status: TextToolbarStatus get() = _status

    private val callback = object : ActionMode.Callback2() {
        override fun onCreateActionMode(mode: ActionMode, menu: Menu): Boolean {
            buildMenu(menu)
            return true
        }

        override fun onPrepareActionMode(mode: ActionMode, menu: Menu): Boolean {
            buildMenu(menu)
            return true
        }

        override fun onActionItemClicked(mode: ActionMode, item: MenuItem): Boolean {
            when (item.itemId) {
                ID_COPY -> onCopy?.invoke()
                ID_CUT -> onCut?.invoke()
                ID_PASTE -> onPaste?.invoke()
                ID_SELECT_ALL -> onSelectAll?.invoke()
                ID_BOLD -> dispatchFormat(InlineFormat.Bold)
                ID_ITALIC -> dispatchFormat(InlineFormat.Italic)
                ID_MONO -> dispatchFormat(InlineFormat.Mono)
                ID_SPOILER -> dispatchFormat(InlineFormat.Spoiler)
                else -> return false
            }
            mode.finish()
            return true
        }

        override fun onDestroyActionMode(mode: ActionMode) {
            if (actionMode === mode) actionMode = null
            _status = TextToolbarStatus.Hidden
        }

        override fun onGetContentRect(mode: ActionMode?, view: View?, outRect: android.graphics.Rect) {
            outRect.set(
                rect.left.roundToInt(),
                rect.top.roundToInt(),
                rect.right.roundToInt(),
                rect.bottom.roundToInt(),
            )
        }
    }

    override fun showMenu(
        rect: Rect,
        onCopyRequested: (() -> Unit)?,
        onPasteRequested: (() -> Unit)?,
        onCutRequested: (() -> Unit)?,
        onSelectAllRequested: (() -> Unit)?,
    ) {
        this.rect = rect
        onCopy = onCopyRequested
        onPaste = onPasteRequested
        onCut = onCutRequested
        onSelectAll = onSelectAllRequested

        val existing = actionMode
        if (existing == null) {
            actionMode = view.startActionMode(callback, ActionMode.TYPE_FLOATING)
            _status = if (actionMode != null) TextToolbarStatus.Shown else TextToolbarStatus.Hidden
        } else {
            _status = TextToolbarStatus.Shown
            runCatching { existing.invalidate() }
        }
    }

    override fun hide() {
        _status = TextToolbarStatus.Hidden
        runCatching { actionMode?.finish() }
        actionMode = null
    }

    private fun dispatchFormat(format: InlineFormat) {
        view.performHapticFeedback(HapticFeedbackConstants.CLOCK_TICK)
        onFormat(format)
    }

    private fun buildMenu(menu: Menu) {
        menu.clear()
        onCopy?.let { menu.add(Menu.NONE, ID_COPY, 0, "Копировать").showAsAction() }
        onCut?.let { menu.add(Menu.NONE, ID_CUT, 1, "Вырезать").showAsAction() }
        onPaste?.let { menu.add(Menu.NONE, ID_PASTE, 2, "Вставить").showAsAction() }

        val collapsed = selection().collapsed
        // With a caret there is nothing to format; "Select all" is the useful
        // extra. With a selection the four Relay actions take its place so the
        // native overflow stays short enough to show every item at once.
        if (collapsed) {
            onSelectAll?.let { menu.add(Menu.NONE, ID_SELECT_ALL, 3, "Выбрать всё").showAsAction() }
        } else {
            menu.add(Menu.NONE, ID_BOLD, 10, "Жирный").showAsAction()
            menu.add(Menu.NONE, ID_ITALIC, 11, "Курсив").showAsAction()
            menu.add(Menu.NONE, ID_MONO, 12, "Моно").showAsAction()
            menu.add(Menu.NONE, ID_SPOILER, 13, "Скрытый").showAsAction()
        }
    }

    private fun MenuItem.showAsAction() {
        setShowAsAction(MenuItem.SHOW_AS_ACTION_IF_ROOM)
    }

    private companion object {
        const val ID_COPY = 0x52656C01
        const val ID_CUT = 0x52656C02
        const val ID_PASTE = 0x52656C03
        const val ID_SELECT_ALL = 0x52656C04
        const val ID_BOLD = 0x52656C05
        const val ID_ITALIC = 0x52656C06
        const val ID_MONO = 0x52656C07
        const val ID_SPOILER = 0x52656C08
    }
}

/** Wraps the selected fragment in a [TextFieldState] while preserving selection. */
fun applyInlineFormat(
    state: androidx.compose.foundation.text.input.TextFieldState,
    format: InlineFormat,
) {
    val marker = when (format) {
        InlineFormat.Bold -> "**"
        InlineFormat.Italic -> "*"
        InlineFormat.Mono -> "`"
        InlineFormat.Spoiler -> "||"
    }
    state.edit {
        val sel = selection
        val start = sel.min.coerceIn(0, length)
        val end = sel.max.coerceIn(start, length)
        val selected = asCharSequence().subSequence(start, end).toString()
        replace(start, end, "$marker$selected$marker")
        val nextStart = start + marker.length
        val nextEnd = end + marker.length
        selection = if (start == end) TextRange(nextStart) else TextRange(nextStart, nextEnd)
    }
}

/** Wraps the selected fragment, keeping the caret/selection over the same text. */
fun applyInlineFormat(value: androidx.compose.ui.text.input.TextFieldValue, format: InlineFormat): androidx.compose.ui.text.input.TextFieldValue {
    val text = value.text
    val selection = value.selection
    val marker = when (format) {
        InlineFormat.Bold -> "**"
        InlineFormat.Italic -> "*"
        InlineFormat.Mono -> "`"
        InlineFormat.Spoiler -> "||"
    }
    val start = selection.min.coerceIn(0, text.length)
    val end = selection.max.coerceIn(start, text.length)
    val updated = buildString {
        append(text, 0, start)
        append(marker)
        append(text, start, end)
        append(marker)
        append(text, end, text.length)
    }
    val selectionStart = start + marker.length
    val selectionEnd = end + marker.length
    return value.copy(
        text = updated,
        selection = if (start == end) TextRange(selectionStart) else TextRange(selectionStart, selectionEnd),
        composition = null,
    )
}
