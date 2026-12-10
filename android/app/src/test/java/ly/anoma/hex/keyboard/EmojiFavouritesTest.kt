package ly.anoma.hex.keyboard

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/** Labs › Keyboard › Emoji favourites (EmojiFavourites.kt): pinning, unpinning, and the row's order — a pinned emoji is
 * offered before the ones used most and never twice, and nothing is offered while there are no pins and no picks. */
class EmojiFavouritesTest {
    @Test fun aPinnedEmojiGoesToTheEndOfThePinsAndUnpinningTakesItBack() {
        val once = EmojiFavourites.toggle(emptyList(), "😊")
        assertEquals(listOf("😊"), once)
        val twice = EmojiFavourites.toggle(once, "🔥")
        assertEquals(listOf("😊", "🔥"), twice)
        assertEquals(listOf("😊"), EmojiFavourites.toggle(twice, "🔥"))
        assertEquals(emptyList<String>(), EmojiFavourites.toggle(listOf("😊"), "😊"))
        // An empty pick is no pick: the pins are as they were.
        assertEquals(twice, EmojiFavourites.toggle(twice, ""))
    }

    @Test fun theOldestPinGoesPastTheCapacity() {
        val full = (1..EmojiFavourites.CAPACITY).map { "e" + it }
        val next = EmojiFavourites.toggle(full, "new")
        assertEquals(EmojiFavourites.CAPACITY, next.size)
        assertEquals("new", next.last())
        assertFalse("e1" in next)
        assertTrue("e2" in next)
    }

    @Test fun thePinnedOnesComeFirstAndTheMostUsedFollowWithoutRepeats() {
        val chips = EmojiFavourites.chips(listOf("😊", "🔥"), listOf("🔥", "👍", "😂"))
        assertEquals(listOf("😊", "🔥", "👍", "😂"), chips.emoji)
        assertEquals(2, chips.pinnedCount)
        assertTrue(chips.pinned("😊"))
        assertTrue(chips.pinned("🔥"))
        assertFalse(chips.pinned("👍"))
        // A pinned emoji is offered once, before the most used, not again among them.
        assertEquals(1, chips.emoji.count { it == "🔥" })
    }

    @Test fun onlyTheMostUsedOnesTheRowCanHoldFollowThePins() {
        val recent = (1..EmojiFavourites.MOST_USED + 5).map { "r" + it }
        val chips = EmojiFavourites.chips(listOf("pin"), recent)
        assertEquals(1 + EmojiFavourites.MOST_USED, chips.emoji.size)
        assertEquals("pin", chips.emoji.first())
        assertEquals("r1", chips.emoji[1])
        assertFalse("r" + (EmojiFavourites.MOST_USED + 1) in chips.emoji)
        // A pin the recents don't know yet still shows; a repeated pin is kept once.
        assertEquals(listOf("😊"), EmojiFavourites.chips(listOf("😊", "😊"), emptyList()).emoji)
    }

    @Test fun nothingIsOfferedWhenNothingIsPinnedAndNothingPicked() {
        val empty = EmojiFavourites.chips(emptyList(), emptyList())
        assertTrue(empty.isEmpty)
        assertEquals(0, empty.pinnedCount)
        // With the lab off no pin was ever made, so the row the whole lab draws is empty too.
        assertEquals(emptyList<String>(), EmojiFavourites.toggle(emptyList(), ""))
    }
}
