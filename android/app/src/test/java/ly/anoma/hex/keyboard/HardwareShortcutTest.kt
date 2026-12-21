package ly.anoma.hex.keyboard

import android.view.KeyEvent
import ly.anoma.hex.keyboard.HardwareKeyboard.Action
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/** Labs › Keyboard › Hardware keyboard › Dictation shortcut (#4262): the chord picked dictates, and every other chord,
 * Android's Ctrl+Space keyboard switch included, stays the system's or the app's. */
class HardwareShortcutTest {
    private val space = KeyEvent.KEYCODE_SPACE
    private val ctrl = KeyEvent.META_CTRL_ON or KeyEvent.META_CTRL_LEFT_ON
    private val shift = KeyEvent.META_SHIFT_ON or KeyEvent.META_SHIFT_LEFT_ON

    @Test fun noChoiceOrAnUnknownOneIsCtrlSpace() {
        assertEquals(HardwareShortcut.CtrlSpace, HardwareShortcut.of(null))
        assertEquals(HardwareShortcut.CtrlSpace, HardwareShortcut.of("hyperSpace"))
        HardwareShortcut.entries.forEach { assertEquals(it, HardwareShortcut.of(it.key)) }
    }

    @Test fun ctrlShiftSpaceLeavesCtrlSpaceToAndroid() {
        val pick = HardwareShortcut.CtrlShiftSpace
        assertEquals(Action.Dictate, HardwareKeyboard.action(space, ctrl or shift, ' '.code, pick))
        assertEquals(Action.Pass, HardwareKeyboard.action(space, ctrl, ' '.code, pick))
        assertEquals(Action.Type, HardwareKeyboard.action(space, shift, ' '.code, pick))
    }

    @Test fun shiftSpaceDictatesAndCtrlSpacePasses() {
        val pick = HardwareShortcut.ShiftSpace
        assertEquals(Action.Dictate, HardwareKeyboard.action(space, shift, ' '.code, pick))
        assertEquals(Action.Pass, HardwareKeyboard.action(space, ctrl, ' '.code, pick))
        assertEquals(Action.Pass, HardwareKeyboard.action(space, ctrl or shift, ' '.code, pick))
        assertEquals(Action.Type, HardwareKeyboard.action(space, 0, ' '.code, pick))
        assertFalse(pick.matches(space, shift or KeyEvent.META_ALT_ON))
        assertFalse(pick.matches(space, shift or KeyEvent.META_META_ON))
        assertFalse(pick.matches(KeyEvent.KEYCODE_A, shift))
    }

    @Test fun offTakesNoChord() {
        val pick = HardwareShortcut.Off
        assertEquals(Action.Pass, HardwareKeyboard.action(space, ctrl, ' '.code, pick))
        assertEquals(Action.Type, HardwareKeyboard.action(space, shift, ' '.code, pick))
        assertFalse(pick.matches(space, ctrl or shift))
    }

    @Test fun aHoldIsAPressAsLongAsTheHoldDelay() {
        assertFalse(HardwareShortcut.held(150, 400))
        assertTrue(HardwareShortcut.held(400, 400))
        assertTrue(HardwareShortcut.held(2_000, 400))
    }
}
