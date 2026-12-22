package ly.anoma.hex.keyboard

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

/** Labs › Keyboard › Clipboard keys (ClipboardKeys.kt, #4353): when the keys show and what Copy copies. */
class ClipboardKeysTest {
    private fun keys(enabled: Boolean = true, free: Boolean = true, secure: Boolean = false, history: Boolean = true) =
        ClipboardKeys.keys(enabled = enabled, free = free, secure = { secure }, history = { history })

    @Test fun allThreeWithClipboardHistoryOn() {
        assertEquals(listOf(ClipKey.Copy, ClipKey.Paste, ClipKey.Clipboard), keys())
    }

    @Test fun clipboardNeedsClipboardHistory() {
        assertEquals(listOf(ClipKey.Copy, ClipKey.Paste), keys(history = false))
    }

    @Test fun noneWithTheLabOffABusyStripOrAPasswordField() {
        assertEquals(emptyList<ClipKey>(), keys(enabled = false))
        assertEquals(emptyList<ClipKey>(), keys(free = false))
        assertEquals(emptyList<ClipKey>(), keys(secure = true))
    }

    @Test fun offReadsNeitherTheFieldNorTheHistorySetting() {
        var asked = 0
        ClipboardKeys.keys(enabled = false, free = true, secure = { asked++; false }, history = { asked++; true })
        ClipboardKeys.keys(enabled = true, free = false, secure = { asked++; false }, history = { asked++; true })
        assertEquals(0, asked)
    }

    @Test fun copyTakesTheSelectionFirst() {
        var asked = 0
        assertEquals("word", ClipboardKeys.copied("word") { asked++; "the whole field" })
        assertEquals(0, asked)
    }

    @Test fun copyTakesTheWholeFieldWithNothingSelected() {
        assertEquals("the whole field", ClipboardKeys.copied(null) { "the whole field" })
        assertEquals("the whole field", ClipboardKeys.copied("") { "the whole field" })
    }

    @Test fun anEmptyFieldCopiesNothing() {
        assertNull(ClipboardKeys.copied(null) { "" })
        assertNull(ClipboardKeys.copied(null) { null })
    }
}
