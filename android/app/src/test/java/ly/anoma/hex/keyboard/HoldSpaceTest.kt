package ly.anoma.hex.keyboard

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotEquals
import org.junit.Test

/** Labs › Keyboard › Hold space (HoldSpace.kt): the choice a still hold reads, what each choice does,
 * and that no choice is the language list a hold has always opened — including for someone who still has the older
 * Hold space to move the cursor switch on. */
class HoldSpaceTest {
    @Test fun noChoiceIsTodaysLanguageList() {
        assertEquals(HoldSpace.Languages, HoldSpace.of(null))
        assertEquals(HoldSpace.Languages, HoldSpace.of(""))
        // A choice a later Hex made, or one this version doesn't know, is never a surprise: today's list.
        assertEquals(HoldSpace.Languages, HoldSpace.of("shortcuts"))
        assertEquals(HoldSpace.Languages, HoldSpace.of(null, legacyCursor = false))
    }

    @Test fun everyChoiceIsReadBackByItsKey() {
        HoldSpace.entries.forEach { assertEquals(it, HoldSpace.of(it.key)) }
        assertEquals(HoldSpace.Cursor, HoldSpace.of("cursor"))
        assertEquals(HoldSpace.Dictation, HoldSpace.of("dictation"))
        assertEquals(HoldSpace.Languages, HoldSpace.of("languages"))
    }

    @Test fun theOlderHoldSpaceToMoveTheCursorSwitchStillHoldsTheCursor() {
        // Someone who turned that switch on keeps the trackpad the choice gives them; the row is the choice's now.
        assertEquals(HoldSpace.Cursor, HoldSpace.of(null, legacyCursor = true))
        // A choice they make after it wins over the switch, the language list included.
        assertEquals(HoldSpace.Languages, HoldSpace.of("languages", legacyCursor = true))
        assertEquals(HoldSpace.Dictation, HoldSpace.of("dictation", legacyCursor = true))
    }

    @Test fun aHoldOpensTheListMovesTheCursorOrDictatesAndNeverTwoOfThem() {
        assertEquals(HoldSpace.Hold.LanguageList, HoldSpace.Languages.hold)
        assertEquals(HoldSpace.Hold.Trackpad, HoldSpace.Cursor.hold)
        assertEquals(HoldSpace.Hold.Dictation, HoldSpace.Dictation.hold)
        // Three choices, three different holds: the row can never be two of them at once.
        assertEquals(3, HoldSpace.entries.map { it.hold }.toSet().size)
        // Only Dictate starts a dictation, and only Change language opens the list.
        assertEquals(listOf(HoldSpace.Dictation), HoldSpace.entries.filter { it.hold == HoldSpace.Hold.Dictation })
        assertEquals(listOf(HoldSpace.Languages), HoldSpace.entries.filter { it.hold == HoldSpace.Hold.LanguageList })
        assertNotEquals(HoldSpace.Cursor.hold, HoldSpace.Dictation.hold)
    }
}
