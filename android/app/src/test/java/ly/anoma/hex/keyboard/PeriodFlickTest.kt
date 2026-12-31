package ly.anoma.hex.keyboard

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Test

/** Labs › Keyboard › Flick the period key (#4996): a slide opens the held marks only past the key's edge, and there it
 * is on ! (left) or ? (right), never the comma between them, however wide the key is. */
class PeriodFlickTest {
    /** The mark a finger [fromMiddle] of the key is on as its flick opens them, or null while it opens nothing. */
    private fun picked(fromMiddle: Float, keyWidth: Int, cell: Int): String? {
        val shift = LetterFeedback.flickShift(fromMiddle, keyWidth, cell) ?: return null
        val nearest = LetterFeedback.periodHolds.first()
        val left = LetterFeedback.listLeft(0, LetterFeedback.PERIOD_DEFAULT, cell, shift)
        return nearest[((fromMiddle - left) / cell).toInt().coerceIn(0, nearest.lastIndex)]
    }

    @Test fun aSlipOnAWideKeyOpensNothing() {
        for (side in listOf(-1f, 1f)) {
            assertNull(LetterFeedback.flickShift(side * 20f, keyWidth = 72, cell = 38))
            assertNull(LetterFeedback.flickShift(side * 36f, keyWidth = 72, cell = 38))
            assertNotNull(LetterFeedback.flickShift(side * 37f, keyWidth = 72, cell = 38))
        }
    }

    @Test fun pastTheEdgeTheFingerIsOnExclamationOrQuestion() {
        // Narrower than its options, a phone's, an odd width, a phone turned, and a tablet turned.
        for ((width, cell) in listOf(26 to 28, 34 to 34, 35 to 35, 72 to 38, 128 to 38)) {
            val edge = maxOf(width - width / 2, cell - cell / 2)
            assertNull(picked(-edge.toFloat(), width, cell))
            assertNull(picked(edge.toFloat(), width, cell))
            for (past in listOf(0.5f, 10f, cell - 2f)) {
                assertEquals("$width wide, $past past", "!", picked(-edge - past, width, cell))
                assertEquals("$width wide, $past past", "?", picked(edge + past, width, cell))
            }
        }
    }

    @Test fun onAKeyAsWideAsItsOptionsTheListOpensWhereAHoldOpensIt() {
        assertEquals(0, LetterFeedback.flickShift(-20f, keyWidth = 34, cell = 34))
        assertEquals(0, LetterFeedback.flickShift(20f, keyWidth = 34, cell = 34))
    }
}
