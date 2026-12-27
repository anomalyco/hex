package ly.anoma.hex

import androidx.compose.foundation.layout.*
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.res.colorResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import ly.anoma.hex.typing.EmojiShortcuts
import ly.anoma.hex.typing.TypingPreferences

/** Labs › Keyboard › Custom emoji shortcuts (#4441), inside the Keyboard group's card: the toggle and, while it is on,
 * one row per word with its emoji in your order, then Add shortcut. Tapping a row edits it in place (the word, the
 * emoji in the order typed, Remove). The shortcuts are kept while the lab is off; off, the strip is as before. */
@Composable
internal fun EmojiShortcutsRows(typing: TypingPreferences, revision: Int) {
    val on = remember(revision) { typing.customEmoji }
    val shortcuts = remember(revision) { typing.emojiShortcuts }
    // The word being edited, "" for a new one, or null while nothing is.
    var editing by remember { mutableStateOf<String?>(null) }
    LaunchedEffect(on) { if (!on) editing = null }
    Toggle(stringResource(R.string.custom_emoji), stringResource(R.string.custom_emoji_detail), on,
        noteLines = Int.MAX_VALUE) { typing.customEmoji = it }
    if (!on) return
    for ((word, emoji) in shortcuts.all) {
        Rule()
        if (editing == word) ShortcutEditor(word, emoji.joinToString(" "), removable = true,
            save = { w, e -> shortcuts.with(w, e, replacing = word)?.also { typing.emojiShortcuts = it; editing = null } != null },
            remove = { typing.emojiShortcuts = shortcuts.without(word); editing = null },
            cancel = { editing = null })
        else Entry(word, value = emoji.joinToString(" "), action = { editing = word })
    }
    Rule()
    if (editing == "") ShortcutEditor("", "", removable = false,
        save = { w, e -> shortcuts.with(w, e)?.also { typing.emojiShortcuts = it; editing = null } != null },
        remove = {}, cancel = { editing = null })
    else if (shortcuts.all.size < EmojiShortcuts.MAX_WORDS)
        Entry(stringResource(R.string.custom_emoji_add), value = "+", action = { editing = "" })
}

/** One shortcut being written: its word, its emoji (up to three, in the order typed), Save, Cancel and, for one
 * already kept, Remove. [save] says whether the two fields made a shortcut; a hint says why not when they didn't. */
@Composable
private fun ShortcutEditor(word: String, emoji: String, removable: Boolean, save: (String, String) -> Boolean,
                           remove: () -> Unit, cancel: () -> Unit) {
    var w by remember { mutableStateOf(word) }
    var e by remember { mutableStateOf(emoji) }
    var problem by remember { mutableStateOf(false) }
    Column(Modifier.fillMaxWidth().padding(start = 16.dp, end = 4.dp, top = 12.dp),
        verticalArrangement = Arrangement.spacedBy(8.dp)) {
        ShortcutField(w, stringResource(R.string.custom_emoji_word)) { w = it; problem = false }
        ShortcutField(e, stringResource(R.string.custom_emoji_emoji)) { e = it; problem = false }
        if (problem) Label(stringResource(R.string.custom_emoji_problem), size = 13, muted = true, lines = 2)
        Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
            if (removable) Action(stringResource(R.string.custom_emoji_remove), remove)
            Spacer(Modifier.weight(1f))
            Action(stringResource(R.string.learn_fixes_cancel), cancel)
            Action(stringResource(R.string.custom_emoji_save)) { if (!save(w, e)) problem = true }
        }
    }
}

@Composable
private fun ShortcutField(value: String, hint: String, change: (String) -> Unit) {
    val ink = colorResource(R.color.ink)
    BasicTextField(value = value, onValueChange = change, singleLine = true, modifier = Modifier.fillMaxWidth().padding(end = 12.dp),
        textStyle = TextStyle(color = ink, fontFamily = inter, fontSize = 16.sp),
        cursorBrush = SolidColor(ink), decorationBox = { field ->
            Box { if (value.isEmpty()) Label(hint, muted = true); field() }
        })
}
