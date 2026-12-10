package ly.anoma.hex.keyboard

import android.content.res.Configuration
import android.view.KeyEvent
import ly.anoma.hex.keyboard.HardwareKeyboard.Action
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/** Labs › Keyboard › Hardware keyboard: when Hex shows its strip instead of letting Android hide the input view while
 * a Bluetooth or USB keyboard is attached, and which of its keys are Hex's own (Ctrl+Space dictates, letters and spaces
 * are typed through the model, every other key stays the app's). */
class HardwareKeyboardTest {
    @Test fun aPhysicalKeyboardIsAnythingButTheSoftKeyboardsOwn() {
        assertFalse(HardwareKeyboard.attached(Configuration.KEYBOARD_NOKEYS))
        assertTrue(HardwareKeyboard.attached(Configuration.KEYBOARD_QWERTY))
        assertTrue(HardwareKeyboard.attached(Configuration.KEYBOARD_12KEY))
        assertTrue(HardwareKeyboard.attached(Configuration.KEYBOARD_UNDEFINED))
    }

    @Test fun theStripIsShownOnlyForAnAttachedKeyboardThePersonHasNotAskedKeysFor() {
        val attached = Configuration.KEYBOARD_QWERTY
        val shown = HardwareKeyboard.strip(true, attached, Configuration.HARDKEYBOARDHIDDEN_NO, false)
        assertTrue(shown)
        // The lab off: Android hides the input view exactly as it always did.
        assertFalse(HardwareKeyboard.strip(false, attached, Configuration.HARDKEYBOARDHIDDEN_NO, false))
        // A folded keyboard (a holster, a closed dock) is the soft keyboard's field.
        assertFalse(HardwareKeyboard.strip(true, attached, Configuration.HARDKEYBOARDHIDDEN_YES, false))
        assertFalse(HardwareKeyboard.strip(true, Configuration.KEYBOARD_NOKEYS, Configuration.HARDKEYBOARDHIDDEN_YES, false))
        // "Show on-screen keyboard" on: the person asked for the keys, so the full keyboard stays.
        assertFalse(HardwareKeyboard.strip(true, attached, Configuration.HARDKEYBOARDHIDDEN_NO, true))
    }

    @Test fun ctrlSpaceDictatesAndNoOtherChord() {
        assertTrue(HardwareKeyboard.dictates(KeyEvent.KEYCODE_SPACE, KeyEvent.META_CTRL_ON))
        assertTrue(HardwareKeyboard.dictates(KeyEvent.KEYCODE_SPACE, KeyEvent.META_CTRL_LEFT_ON))
        assertTrue(HardwareKeyboard.dictates(KeyEvent.KEYCODE_SPACE, KeyEvent.META_CTRL_RIGHT_ON))
        // Shift with it still dictates: Ctrl+Shift+Space is the same chord to a keyboard.
        assertTrue(HardwareKeyboard.dictates(KeyEvent.KEYCODE_SPACE, KeyEvent.META_CTRL_ON or KeyEvent.META_SHIFT_ON))
        assertFalse(HardwareKeyboard.dictates(KeyEvent.KEYCODE_SPACE, 0))
        assertFalse(HardwareKeyboard.dictates(KeyEvent.KEYCODE_ENTER, KeyEvent.META_CTRL_ON))
        assertFalse(HardwareKeyboard.dictates(KeyEvent.KEYCODE_SPACE, KeyEvent.META_CTRL_ON or KeyEvent.META_ALT_ON))
        assertFalse(HardwareKeyboard.dictates(KeyEvent.KEYCODE_SPACE, KeyEvent.META_CTRL_ON or KeyEvent.META_META_ON))
        assertEquals(Action.Dictate, HardwareKeyboard.action(KeyEvent.KEYCODE_SPACE, KeyEvent.META_CTRL_ON, ' '.code))
    }

    @Test fun aCharacterOnItsOwnIsTypedThroughHex() {
        assertEquals(Action.Type, HardwareKeyboard.action(KeyEvent.KEYCODE_A, 0, 'a'.code))
        assertEquals(Action.Type, HardwareKeyboard.action(KeyEvent.KEYCODE_A, KeyEvent.META_SHIFT_ON, 'A'.code))
        assertEquals(Action.Type, HardwareKeyboard.action(KeyEvent.KEYCODE_2, KeyEvent.META_SHIFT_ON, '@'.code))
        assertEquals(Action.Type, HardwareKeyboard.action(KeyEvent.KEYCODE_SPACE, 0, ' '.code))
        assertEquals(Action.Type, HardwareKeyboard.action(KeyEvent.KEYCODE_COMMA, 0, ','.code))
        assertEquals(Action.Type, HardwareKeyboard.action(KeyEvent.KEYCODE_APOSTROPHE, 0, '\''.code))
        assertEquals(Action.Type, HardwareKeyboard.action(KeyEvent.KEYCODE_UNKNOWN, 0, 'e'.code))
        // An accent typed with AltGr arrives as its character, with the AltGr (Sym) modifier still reported.
        assertEquals(Action.Type, HardwareKeyboard.action(KeyEvent.KEYCODE_E, KeyEvent.META_SYM_ON, 'é'.code))
    }

    @Test fun shortcutsArrowsAndMediaKeysStayTheApps() {
        assertEquals(Action.Pass, HardwareKeyboard.action(KeyEvent.KEYCODE_C, KeyEvent.META_CTRL_ON, 'c'.code))
        assertEquals(Action.Pass, HardwareKeyboard.action(KeyEvent.KEYCODE_V, KeyEvent.META_CTRL_ON, 'v'.code))
        assertEquals(Action.Pass, HardwareKeyboard.action(KeyEvent.KEYCODE_Z, KeyEvent.META_META_ON, 'z'.code))
        assertEquals(Action.Pass, HardwareKeyboard.action(KeyEvent.KEYCODE_X, KeyEvent.META_ALT_ON, 'x'.code))
        // Ctrl+Backspace deletes a word in the app, not one letter through Hex.
        assertEquals(Action.Pass, HardwareKeyboard.action(KeyEvent.KEYCODE_DEL, KeyEvent.META_CTRL_ON, 0))
        assertEquals(Action.Pass, HardwareKeyboard.action(KeyEvent.KEYCODE_VOLUME_UP, 0, 0))
        assertEquals(Action.Pass, HardwareKeyboard.action(KeyEvent.KEYCODE_F1, 0, 0))
        // A lone surrogate is half an emoji: it is the app's, never a "letter" Hex composes.
        assertEquals(Action.Pass, HardwareKeyboard.action(KeyEvent.KEYCODE_UNKNOWN, 0, 0xd83d))
    }

    @Test fun backspaceEnterAndTheCursorEndTheWordInProgress() {
        assertEquals(Action.Delete, HardwareKeyboard.action(KeyEvent.KEYCODE_DEL, 0, 0))
        assertEquals(Action.Delete, HardwareKeyboard.action(KeyEvent.KEYCODE_DEL, KeyEvent.META_SHIFT_ON, 0))
        for (key in listOf(KeyEvent.KEYCODE_ENTER, KeyEvent.KEYCODE_NUMPAD_ENTER, KeyEvent.KEYCODE_TAB,
            KeyEvent.KEYCODE_ESCAPE, KeyEvent.KEYCODE_DPAD_LEFT, KeyEvent.KEYCODE_DPAD_RIGHT, KeyEvent.KEYCODE_DPAD_UP,
            KeyEvent.KEYCODE_DPAD_DOWN, KeyEvent.KEYCODE_MOVE_HOME, KeyEvent.KEYCODE_MOVE_END, KeyEvent.KEYCODE_PAGE_UP,
            KeyEvent.KEYCODE_PAGE_DOWN, KeyEvent.KEYCODE_FORWARD_DEL)) {
            assertEquals("key $key", Action.Finish, HardwareKeyboard.action(key, 0, 0))
        }
        // A chord's arrow still ends the word, then moves by the word as the app does it.
        assertEquals(Action.Finish, HardwareKeyboard.action(KeyEvent.KEYCODE_DPAD_LEFT, KeyEvent.META_CTRL_ON, 0))
    }
}
