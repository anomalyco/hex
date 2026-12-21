package ly.anoma.hex

import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.res.stringResource
import ly.anoma.hex.keyboard.HardwareShortcut
import ly.anoma.hex.typing.TypingPreferences

/** Labs › Keyboard › Hardware keyboard, inside the Keyboard group's card: the toggle and, while it is on, its
 * Dictation shortcut (Ctrl+Space until another is picked) and Hold the shortcut to talk (off) rows (#4262). Both are
 * kept while the lab is off. [shortcuts] opens the shortcut's page. */
@Composable
internal fun HardwareKeyboardRows(typing: TypingPreferences, revision: Int, shortcuts: () -> Unit) {
    val on = remember(revision) { typing.hardwareKeyboard }
    val shortcut = remember(revision) { typing.hardwareShortcut }
    val hold = remember(revision) { typing.hardwareShortcutHold }
    // Off, Android hides the input view with a physical keyboard attached and no key of it is read.
    Toggle(stringResource(R.string.hardware_keyboard), stringResource(R.string.hardware_keyboard_detail),
        on, noteLines = Int.MAX_VALUE) { typing.hardwareKeyboard = it }
    if (!on) return
    Rule()
    Entry(stringResource(R.string.hardware_shortcut), stringResource(R.string.hardware_shortcut_detail),
        value = stringResource(shortcut.label), action = shortcuts, noteLines = Int.MAX_VALUE)
    if (shortcut == HardwareShortcut.Off) return
    Rule()
    Toggle(stringResource(R.string.hardware_shortcut_hold), stringResource(R.string.hardware_shortcut_hold_detail),
        hold, noteLines = Int.MAX_VALUE) { typing.hardwareShortcutHold = it }
}

/** Labs › Keyboard › Hardware keyboard › Dictation shortcut's page: each chord, the chosen one ticked. [done] goes
 * back to Labs once one is picked. */
@Composable
internal fun HardwareShortcutPage(typing: TypingPreferences, revision: Int, done: () -> Unit) {
    val chosen = remember(revision) { typing.hardwareShortcut }
    Card {
        HardwareShortcut.entries.forEachIndexed { i, it ->
            if (i != 0) Rule()
            Entry(stringResource(it.label), value = if (it == chosen) "✓" else "",
                action = { typing.hardwareShortcut = it; done() })
        }
    }
}
