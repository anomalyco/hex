package ly.anoma.hex.keyboard

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/** Labs › Keyboard › Split keyboard when unfolded (#4636): every row splits at its middle as iPhone Hex's does on the
 * unfolded Duo, g and v and the space bar on both halves, nothing in the middle, and touches read as the joined rows. */
class SplitKeysTest {
    private val total = 14f

    @Test fun keysGoOnTheirHalfAndTheMiddleKeyOnBoth() {
        // QWERTY row 1: t ends at the middle and stays left, y moves right by the split.
        assertEquals(listOf(SplitKeys.Span(4f, 1f, 0f)), SplitKeys.spans(4f, 1f, 10f, total))
        assertEquals(listOf(SplitKeys.Span(9f, 1f, 4f)), SplitKeys.spans(5f, 1f, 10f, total))
        // Row 2's g (4.5 to 5.5) is drawn whole on both halves.
        assertEquals(listOf(SplitKeys.Span(4.5f, 1f, 0f), SplitKeys.Span(8.5f, 1f, 4f)), SplitKeys.spans(4.5f, 1f, 10f, total))
        // The space bar (3.5 to 7.5) is a bar on each half, reaching half a key past the middle.
        assertEquals(listOf(SplitKeys.Span(3.5f, 2f, 0f), SplitKeys.Span(8.5f, 3f, 4f)), SplitKeys.spans(3.5f, 4f, 10f, total))
        // A key that can't be drawn twice goes on the side of its centre.
        assertEquals(listOf(SplitKeys.Span(4.5f, 1f, 0f)), SplitKeys.spans(4.5f, 1f, 10f, total, twin = false))
    }

    @Test fun theMiddleIsEmpty() {
        val row2 = (0 until 9).flatMap { SplitKeys.spans(0.5f + it, 1f, 10f, total) }
        assertEquals(SplitKeys.Span(5.5f, 3f, 0f), SplitKeys.middle(row2))
        assertNull(SplitKeys.middle(listOf(SplitKeys.Span(0f, 10f, 0f))))
    }

    @Test fun touchesReadAsTheJoinedRow() {
        // Left half as drawn, right half moved back, the middle at the row's middle: g's centre on both halves.
        assertEquals(2.0, SplitKeys.joined(2.0, 10f, total), 1e-9)
        assertEquals(5.0, SplitKeys.joined(7.0, 10f, total), 1e-9)
        assertEquals(5.0, SplitKeys.joined(9.0, 10f, total), 1e-9)
        assertEquals(6.5, SplitKeys.joined(10.5, 10f, total), 1e-9)
        var last = -1.0
        for (i in 0..140) { val x = SplitKeys.joined(i / 10.0, 10f, total); assertTrue(x >= last); last = x }
    }

    @Test fun theHalvesKeepKeysAboutAKeyWideWithRoomBetween() {
        // A Galaxy Z Fold's inner screen upright (673 dp): about 50 dp keys and over 3 cells between the halves.
        assertEquals(673f / SplitKeys.CELL_DP, SplitKeys.total(673f, 10f), 1e-4f)
        // A narrow tablet still leaves the least split, and 11-key rows keep it too.
        assertEquals(12.5f, SplitKeys.total(600f, 10f), 1e-4f)
        assertEquals(13.5f, SplitKeys.total(600f, 11f), 1e-4f)
    }
}
