package ly.anoma.hex.typing

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class EmojiShortcutsTest {
    private fun emoji(text: String) = Suggestion(text, Suggestion.Kind.Emoji)

    @Test fun aWordGetsItsEmojiInYourOrder() {
        val s = EmojiShortcuts.EMPTY.with("yes", "✅")!!.with("No", "👎❌")!!
        assertEquals(listOf("✅"), s.match("yes"))
        assertEquals(listOf("👎", "❌"), s.match("NO"))
        assertEquals(emptyList<String>(), s.match("nope"))
        assertEquals(emptyList<String>(), s.match("ye"))
    }

    @Test fun onlyEmojiAreKeptEachOnceAndAtMostThree() {
        assertEquals(listOf("👍🏽", "👨‍👩‍👧", "🇳🇴"), EmojiShortcuts.emoji("a 👍🏽, 👨‍👩‍👧 👍🏽 🇳🇴 ❤️ 1️⃣"))
        assertEquals(listOf("❤️", "1️⃣"), EmojiShortcuts.emoji("❤️1️⃣ x"))
        assertEquals(emptyList<String>(), EmojiShortcuts.emoji("abc 123 !?"))
    }

    @Test fun aShortcutNeedsOneWordAndAnEmoji() {
        assertNull(EmojiShortcuts.EMPTY.with("two words", "✅"))
        assertNull(EmojiShortcuts.EMPTY.with("yes", "ok"))
        assertNull(EmojiShortcuts.EMPTY.with("", "✅"))
        assertEquals(listOf("✅"), EmojiShortcuts.EMPTY.with(" don't ", "✅")!!.match("Don't"))
    }

    @Test fun editingKeepsItsPlaceAndRemovingBringsNothingBack() {
        val s = EmojiShortcuts.EMPTY.with("yes", "👍")!!.with("no", "❌")!!
        val edited = s.with("yep", "✅", replacing = "yes")!!
        assertEquals(listOf("yep" to listOf("✅"), "no" to listOf("❌")), edited.all)
        assertTrue(edited.match("yes").isEmpty())
        assertTrue(edited.without("no").match("no").isEmpty())
    }

    @Test fun theSavedFormReadsBack() {
        val s = EmojiShortcuts.EMPTY.with("yes", "✅")!!.with("no", "👎 ❌")!!
        assertEquals(s.all, EmojiShortcuts.decode(s.encode()).all)
        assertTrue(EmojiShortcuts.decode(null).isEmpty)
        assertEquals(listOf("yes" to listOf("✅")), EmojiShortcuts.decode("junk\nyes\t✅\nYES\t❌\nbad word\t✅").all)
    }

    @Test fun twoEmojiTakeTheRightAndAWordTheLeft() {
        val typed = Suggestion("no", Suggestion.Kind.Typed)
        val word = Suggestion("not", Suggestion.Kind.Word)
        assertEquals(listOf(typed, emoji("👎"), emoji("❌")),
            Suggestion.place(Suggestion.withEmoji(listOf(typed, word), listOf("👎", "❌"))))
        assertEquals(listOf(word, emoji("👎"), emoji("❌")),
            Suggestion.place(Suggestion.withEmoji(listOf(word), listOf("👎", "❌"))))
        assertEquals(listOf(emoji("a"), emoji("b"), emoji("c")),
            Suggestion.place(Suggestion.withEmoji(listOf(typed, word), listOf("a", "b", "c"))))
    }

    @Test fun aFixAlwaysKeepsItsSlot() {
        val typed = Suggestion("teh", Suggestion.Kind.Typed)
        val fix = Suggestion("the", Suggestion.Kind.Fix)
        assertEquals(listOf(fix, emoji("a"), emoji("b")),
            Suggestion.withEmoji(listOf(typed, fix), listOf("a", "b", "c")))
    }
}
