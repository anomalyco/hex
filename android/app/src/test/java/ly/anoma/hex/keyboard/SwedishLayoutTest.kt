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

/** Svenska as iPhone Hex has it: Apple's "QWERTY-Swedish-Finnish" rows, å ending row 1 and ö ä row 2, Apple's
 * Swedish long-press options held on the letters, dictated as Whisper's "sv", and no typing model yet. */
class SwedishLayoutTest {
    private fun page(language: Spoken) =
        KeyboardPage(language, symbols = false, more = false, shifted = false, locked = false, enter = EnterKey(null, 0))

    @Test fun swedishIsADictationLanguageWithItsOwnLayout() {
        assertEquals(DictationLanguage.Swedish, DictationLanguage.matching("sv"))
        assertEquals("Svenska", DictationLanguage.Swedish.label)
        assertEquals(Spoken.Swedish, DictationLanguage.Swedish.layout)
        assertEquals(Spoken.Swedish, Spoken.matching("sv"))
        // A Swedish phone dictates Svenska, and a pinned Svenska layout does too.
        assertEquals(DictationLanguage.Swedish, DictationLanguage.automatic(null, listOf("sv", "en")))
        assertEquals(DictationLanguage.Swedish, DictationLanguage.automatic(Spoken.Swedish, listOf("en")))
        // Labs › Automatic listens for the language can now choose it, where Danish still can't.
        assertEquals(listOf(DictationLanguage.English, DictationLanguage.Swedish),
            DictationLanguage.candidates(DictationLanguage.English, listOf("sv", "da"), null))
        // No typing model yet, dictated or pinned: its letters type as tapped, and swipes say so.
        assertEquals(null, typingLayout(null, DictationLanguage.Swedish))
        assertEquals(null, typingLayout(Spoken.Swedish, DictationLanguage.English))
        assertEquals("Svenska", swipeUnreadableIn(null, DictationLanguage.Swedish))
        assertEquals("Svenska", swipeUnreadableIn(Spoken.Swedish, DictationLanguage.English))
    }

    @Test fun qwertyWithAringAndTheTwoDottedVowelsOnKeysOfTheirOwn() {
        val svenska = page(Spoken.Swedish)
        assertEquals("sv", svenska.letterLayout)
        assertEquals(listOf("qwertyuiopå", "asdfghjklöä", "zxcvbnm"), svenska.lines)
        // å, ö and ä have keys, so the vowels beside them hold neither.
        assertEquals(listOf("a", "á"), LetterFeedback.options('a', svenska.letterLayout).take(2))
        assertTrue("å" !in LetterFeedback.options('a', svenska.letterLayout))
        assertTrue("ä" !in LetterFeedback.options('a', svenska.letterLayout))
        assertEquals(listOf("o", "ő", "ọ", "ȯ"), LetterFeedback.options('o', svenska.letterLayout).take(4))
        assertTrue("ö" !in LetterFeedback.options('o', svenska.letterLayout))
        // Ö holds Ø and Ä holds Æ, as Apple's Swedish does, in capitals too.
        assertEquals(listOf("ö", "ø"), LetterFeedback.options('ö', svenska.letterLayout))
        assertEquals(listOf("ä", "æ"), LetterFeedback.options('ä', svenska.letterLayout))
        assertEquals(listOf("Ö", "Ø"), LetterFeedback.options('Ö', svenska.letterLayout))
        // Apple's Swedish consonants hold nothing, and neither does a key it leaves out.
        for (c in "qwrfphjxvm") assertEquals(emptyList<String>(), LetterFeedback.options(c, svenska.letterLayout))
        // Row 1's digit stays first under the finger; å, the eleventh key, has no digit to offer.
        assertEquals(listOf("1", "a", "á"), LetterFeedback.holds('a', svenska.letterLayout, '1').take(3))
        assertEquals(emptyList<String>(), LetterFeedback.holds('å', svenska.letterLayout, null))
    }

    @Test fun dictationKeepsSwedishWords() {
        fun format(text: String, style: Style) = SpokenText.format(text, SpeechOptions(style, DictationLanguage.Swedish,
            clean = true, translate = false, formatLists = true, spokenPunctuation = true))
        assertEquals("Tack så mycket, vi ses i morgon.", format("tack så mycket, vi ses i morgon", Style.Polished))
        assertEquals("tack så mycket", format("Tack så mycket.", Style.Casual))
        // Its hesitations are trimmed, as Bokmål's are.
        assertEquals("vi ses", format("Eh, vi ses.", Style.Casual))
        // A segment's capital on a common word goes; a name keeps its own.
        assertEquals("och sedan", SpokenText.continuing("Och sedan", "a", "sv"))
        assertEquals("Stockholm är vackert", SpokenText.continuing("Stockholm är vackert", "a", "sv"))
        assertEquals("där är den", SpokenText.continuing("Där är den", "a", "sv"))
    }
}
