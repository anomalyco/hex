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

/** Türkçe: Whisper's "tr", the Turkish Q keys with both i's, and Turkish case (i/İ, ı/I) in dictated text. No typing
 * model yet. */
class TurkishLayoutTest {
    private fun page(shifted: Boolean = false) =
        KeyboardPage(Spoken.Turkish, symbols = false, more = false, shifted = shifted, locked = false, enter = EnterKey(null, 0))

    private fun format(text: String, style: Style, lowercase: Boolean = false) = SpokenText.format(text,
        SpeechOptions(style, DictationLanguage.Turkish, clean = true, translate = false, lowercase = lowercase))

    @Test fun turkishIsADictationLanguageWithItsOwnLayout() {
        assertEquals(DictationLanguage.Turkish, DictationLanguage.matching("tr"))
        assertEquals("Türkçe", DictationLanguage.Turkish.label)
        assertEquals(Spoken.Turkish, DictationLanguage.Turkish.layout)
        assertTrue(Spoken.Turkish in Spoken.available())
        assertEquals(DictationLanguage.Turkish, DictationLanguage.automatic(null, listOf("tr", "en")))
        assertEquals(DictationLanguage.Turkish, DictationLanguage.automatic(Spoken.Turkish, listOf("en")))
        assertEquals(null, typingLayout(null, DictationLanguage.Turkish))
        assertEquals("Türkçe", swipeUnreadableIn(Spoken.Turkish, DictationLanguage.English))
    }

    @Test fun turkishQWithBothIsAndTheirOwnCapitals() {
        val turkish = page()
        assertEquals("tr", turkish.letterLayout)
        assertEquals(listOf("qwertyuıopğü", "asdfghjklşi", "zxcvbnmöç"), turkish.lines)
        assertEquals(1.5f, KeyboardMetrics.sideWidth(turkish, turkish.lines))
        // The circumflex first, then the other i; shifted, ı's key holds I İ Î and i's İ Î I.
        assertEquals(listOf("ı", "i", "î"), LetterFeedback.options('ı', "tr").take(3))
        assertEquals(listOf("i", "î", "ı"), LetterFeedback.options('i', "tr").take(3))
        assertEquals(listOf("I", "İ", "Î"), LetterFeedback.options('I', "tr").take(3))
        assertEquals(listOf("İ", "Î", "I"), LetterFeedback.options('İ', "tr").take(3))
        assertEquals(listOf("a", "â"), LetterFeedback.options('a', "tr").take(2))
        // ç, ö and ü have keys, so c, o and u no longer hold them, and the Turkish letters hold nothing.
        assertTrue("ç" !in LetterFeedback.options('c', "tr"))
        assertTrue("ö" !in LetterFeedback.options('o', "tr"))
        assertTrue("ü" !in LetterFeedback.options('u', "tr"))
        for (c in "ğüşöç") assertEquals(emptyList<String>(), LetterFeedback.options(c, "tr"))
        // Other layouts keep root case: English's shifted i still holds I.
        assertEquals("I", LetterFeedback.options('I', "en").first())
    }

    @Test fun dictationFollowsTurkishCase() {
        assertEquals("İstanbul'a gidiyorum.", format("istanbul'a gidiyorum", Style.Polished))
        assertEquals("ışık yandı", format("Işık yandı.", Style.Casual))
        assertEquals("için geldim", format("İçin geldim.", Style.Casual))
        assertEquals("istanbul", format("İSTANBUL", Style.Verbatim, lowercase = true))
        assertEquals("ıspanak ve istanbul", format("ISPANAK ve İSTANBUL", Style.Verbatim, lowercase = true))
        assertEquals("İlk not", format("ilk not", Style.Notes))
        // A segment's capital on a common word goes, in Turkish case; a name keeps its own.
        assertEquals("için geldim", SpokenText.continuing("İçin geldim", "a", "tr"))
        assertEquals("İstanbul güzel", SpokenText.continuing("İstanbul güzel", "a", "tr"))
    }

    @Test fun turkishHesitationsAreTrimmedButShortWordsStay() {
        assertEquals("Geliyorum.", format("ııı geliyorum", Style.Polished))
        assertEquals("Geliyorum.", format("Eee, geliyorum", Style.Polished))
        assertEquals("Peki geliyorum.", format("hımm peki ımm geliyorum", Style.Polished))
        assertEquals("E tamam.", format("e tamam", Style.Polished))
        assertEquals("Ee tamam.", format("ee tamam", Style.Polished))
        assertEquals("Henry II geldi.", format("Henry II geldi", Style.Polished))
    }
}
