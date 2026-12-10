package ly.anoma.hex.keyboard

import ly.anoma.hex.speech.DictationLanguage
import ly.anoma.hex.speech.SpeechOptions
import ly.anoma.hex.speech.Spoken
import ly.anoma.hex.speech.SpokenText
import ly.anoma.hex.speech.Style
import ly.anoma.hex.speech.swipeUnreadableIn
import ly.anoma.hex.speech.typingLayout
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/** Magyar as iPhone Hex has it: the standard Hungarian QWERTZ with its nine accented vowels held, QWERTY with Labs ›
 * Keyboard › Hungarian QWERTY layout, dictated as Whisper's "hu", and no typing model yet. */
class HungarianLayoutTest {
    private fun page(language: Spoken, qwerty: Boolean) =
        KeyboardPage(language, symbols = false, more = false, shifted = false, locked = false, enter = EnterKey(null, 0),
            hungarianQwerty = qwerty)

    @Test fun hungarianIsADictationLanguageWithItsOwnLayout() {
        assertEquals(DictationLanguage.Hungarian, DictationLanguage.matching("hu"))
        assertEquals("Magyar", DictationLanguage.Hungarian.label)
        assertEquals(Spoken.Hungarian, DictationLanguage.Hungarian.layout)
        assertEquals(Spoken.Hungarian, Spoken.matching("hu"))
        // A Hungarian phone dictates Magyar, and a pinned Magyar layout does too.
        assertEquals(DictationLanguage.Hungarian, DictationLanguage.automatic(null, listOf("hu", "en")))
        assertEquals(DictationLanguage.Hungarian, DictationLanguage.automatic(Spoken.Hungarian, listOf("en")))
        // No typing model yet, dictated or pinned: its letters type as tapped, and swipes say so.
        assertEquals(null, typingLayout(null, DictationLanguage.Hungarian))
        assertEquals(null, typingLayout(Spoken.Hungarian, DictationLanguage.English))
        assertEquals("Magyar", swipeUnreadableIn(null, DictationLanguage.Hungarian))
        assertEquals("Magyar", swipeUnreadableIn(Spoken.Hungarian, DictationLanguage.English))
    }

    @Test fun qwertzByDefaultWithEveryAccentedVowelHeld() {
        val off = page(Spoken.Hungarian, qwerty = false)
        assertEquals("hu", off.letterLayout)
        assertEquals(listOf("qwertzuiop", "asdfghjkl", "yxcvbnm"), off.lines)
        assertEquals(listOf("o", "ó", "ö", "ő"), LetterFeedback.options('o', off.letterLayout).take(4))
        assertEquals(listOf("u", "ú", "ü", "ű"), LetterFeedback.options('u', off.letterLayout).take(4))
        assertEquals(listOf("U", "Ú", "Ü", "Ű"), LetterFeedback.options('U', off.letterLayout).take(4))
        assertEquals(listOf("a", "á"), LetterFeedback.options('a', off.letterLayout).take(2))
        assertEquals(listOf("e", "é"), LetterFeedback.options('e', off.letterLayout).take(2))
        assertEquals(listOf("i", "í"), LetterFeedback.options('i', off.letterLayout).take(2))
        // ő and ű are the double-acute letters, not õ or û.
        assertTrue("\u0151" in LetterFeedback.options('o', off.letterLayout))
        assertTrue("\u0171" in LetterFeedback.options('u', off.letterLayout))
        // Row 1's digit stays first under the finger.
        assertEquals(listOf("9", "o", "ó"), LetterFeedback.holds('o', off.letterLayout, '9').take(3))
        // Its consonants hold nothing.
        for (c in "qwrtzpsdfghjklyxcvbnm") assertEquals(emptyList<String>(), LetterFeedback.options(c, off.letterLayout))
    }

    @Test fun qwertyLabSwapsZAndYAndKeepsTheHolds() {
        val on = page(Spoken.Hungarian, qwerty = true)
        assertEquals(listOf("qwertyuiop", "asdfghjkl", "zxcvbnm"), on.lines)
        for (c in "aeiou") assertEquals(LetterFeedback.options(c, "hu"), LetterFeedback.options(c, on.letterLayout))
        // Other layouts ignore it.
        for (language in Spoken.entries.filter { it != Spoken.Hungarian })
            assertEquals(page(language, qwerty = false).lines, page(language, qwerty = true).lines)
    }

    @Test fun dictationKeepsHungarianWords() {
        fun format(text: String, style: Style) = SpokenText.format(text, SpeechOptions(style, DictationLanguage.Hungarian,
            clean = true, translate = false, formatLists = true, spokenPunctuation = true))
        assertEquals("Köszönöm szépen, holnap találkozunk.", format("köszönöm szépen, holnap találkozunk", Style.Polished))
        assertEquals("köszönöm szépen", format("Köszönöm szépen.", Style.Casual))
        // A segment's capital on a common word goes; a name keeps its own.
        assertEquals("és holnap", SpokenText.continuing("És holnap", "a", "hu"))
        assertEquals("Budapest szép", SpokenText.continuing("Budapest szép", "a", "hu"))
    }
}
