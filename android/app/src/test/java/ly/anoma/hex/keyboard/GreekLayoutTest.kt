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

/** Ελληνικά (#4509): Whisper's "el", Gboard's Greek keys with the tonos vowels held, and Greek's ";" question mark in
 * dictated text. No typing model yet. */
class GreekLayoutTest {
    private fun page(shifted: Boolean = false) =
        KeyboardPage(Spoken.Greek, symbols = false, more = false, shifted = shifted, locked = false, enter = EnterKey(null, 0))

    private fun format(text: String, style: Style, lowercase: Boolean = false) = SpokenText.format(text,
        SpeechOptions(style, DictationLanguage.Greek, clean = true, translate = false, lowercase = lowercase))

    @Test fun greekIsADictationLanguageWithItsOwnLayout() {
        assertEquals(DictationLanguage.Greek, DictationLanguage.matching("el"))
        assertEquals("Ελληνικά", DictationLanguage.Greek.label)
        assertEquals(Spoken.Greek, DictationLanguage.Greek.layout)
        assertTrue(Spoken.Greek in Spoken.available())
        assertEquals(DictationLanguage.Greek, DictationLanguage.automatic(null, listOf("el", "en")))
        assertEquals(DictationLanguage.Greek, DictationLanguage.automatic(Spoken.Greek, listOf("en")))
        assertEquals(null, typingLayout(null, DictationLanguage.Greek))
        assertEquals("Ελληνικά", swipeUnreadableIn(Spoken.Greek, DictationLanguage.English))
    }

    @Test fun greekKeysHoldTheirTonos() {
        val greek = page()
        assertEquals("el", greek.letterLayout)
        assertEquals(listOf(";ςερτυθιοπ", "ασδφγηξκλ", "ζχψωβνμ"), greek.lines)
        assertEquals(1.5f, KeyboardMetrics.sideWidth(greek, greek.lines))
        assertEquals(listOf("α", "ά"), LetterFeedback.options('α', "el"))
        assertEquals(listOf("ι", "ί", "ϊ", "ΐ"), LetterFeedback.options('ι', "el"))
        // Shifted, the capitals with tonos; ΐ and ΰ have none, so they are left out.
        assertEquals(listOf("Ι", "Ί", "Ϊ"), LetterFeedback.options('Ι', "el"))
        assertEquals(listOf("Υ", "Ύ", "Ϋ"), LetterFeedback.options('Υ', "el"))
        assertEquals(listOf("Ω", "Ώ"), LetterFeedback.options('Ω', "el"))
        for (c in ";ςσκμ") assertEquals(emptyList<String>(), LetterFeedback.options(c, "el"))
    }

    @Test fun dictationReadsGreeksQuestionMark() {
        // No full stop after ";", the Greek question mark written as the key types it, and a capital after it.
        assertEquals("Τι κάνεις; Καλά είμαι.", format("τι κάνεις\u037E καλά είμαι", Style.Polished))
        assertEquals("Πού είσαι;", format("πού είσαι;", Style.Polished))
        assertEquals("για σας", format("ΓΙΑ ΣΑΣ", Style.Verbatim, lowercase = true))
        // A segment's capital on a common word goes; a name keeps its own.
        assertEquals("και μετά", SpokenText.continuing("Και μετά", "a", "el"))
        assertEquals("Αθήνα αύριο", SpokenText.continuing("Αθήνα αύριο", "a", "el"))
        // After a question, ";" or U+037E, a dictation starts a sentence and keeps its capital.
        assertEquals("Και μετά", SpokenText.continuing("Και μετά", "Τι κάνεις; ", "el"))
        assertEquals("Και μετά", SpokenText.continuing("Και μετά", "Τι κάνεις\u037E", "el"))
        assertEquals("Και μετά", SpokenText.continuing("Και μετά", "«Τι κάνεις;» ", "el"))
        // Casual drops the final full stop of up to three sentences, and a question with ";" counts as one: two
        // questions and a statement lose it, three questions and a statement keep it.
        assertEquals("τι κάνεις; πού είσαι; έλα", format("Τι κάνεις; Πού είσαι; Έλα.", Style.Casual))
        assertEquals("τι; πού; πότε; έλα.", format("Τι; Πού; Πότε; Έλα.", Style.Casual))
    }

    @Test fun greekHesitationsAreTrimmedButEStays() {
        assertEquals("Έρχομαι.", format("εεε έρχομαι", Style.Polished))
        assertEquals("Ναι έρχομαι.", format("εμ ναι μμ έρχομαι", Style.Polished))
        assertEquals("Ε, τι λες;", format("ε, τι λες;", Style.Polished))
        // A hesitation right before the question mark goes too.
        assertEquals("Τι κάνεις;", format("τι κάνεις εεε;", Style.Polished))
    }
}
