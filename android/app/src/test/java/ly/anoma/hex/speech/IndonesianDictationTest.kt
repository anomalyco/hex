package ly.anoma.hex.speech

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.util.Locale

/** Indonesia: Whisper's "id", picked by Automatic on an Indonesian phone instead of English. No layout or typing
 * model; its hesitations, common words and cleanup markers are its own. */
class IndonesianDictationTest {
    private fun format(text: String, style: Style = Style.Polished, clean: Boolean = true) = SpokenText.format(text,
        SpeechOptions(style, DictationLanguage.Indonesian, clean = clean, translate = false))

    @Test fun indonesianIsADictationLanguageWithoutALayout() {
        assertEquals(DictationLanguage.Indonesian, DictationLanguage.matching("id"))
        // Android's Locale names Indonesian by its legacy code.
        assertEquals(DictationLanguage.Indonesian, DictationLanguage.matching("in"))
        assertEquals("id", DictationLanguage.Indonesian.code)
        assertNull(DictationLanguage.Indonesian.layout)
        assertNull(typingLayout(null, DictationLanguage.Indonesian))
        assertEquals("Indonesia", swipeUnreadableIn(null, DictationLanguage.Indonesian))
    }

    @Test fun automaticPicksIndonesianOnAnIndonesianPhone() {
        assertEquals(DictationLanguage.Indonesian, DictationLanguage.automatic(null, listOf("in", "en")))
        assertEquals(DictationLanguage.Indonesian, DictationLanguage.automatic(null, listOf("id", "en")))
        val phone = phoneLanguage(null, null, listOf(Locale.forLanguageTag("id-ID"), Locale.US))
        assertEquals(DictationLanguage.Indonesian, phone.spoken)
        assertNull(phone.unsupported)
        assertEquals(listOf(DictationLanguage.English), phone.others)
    }

    @Test fun hesitationsAreTrimmedButInterjectionsStay() {
        assertEquals("Saya mau pesan, dua kopi.", format("Eee saya mau pesan, emm, dua kopi", clean = false))
        assertEquals("Oke.", format("Hmm, oke", clean = false))
        assertEquals("Eh, kamu di mana?", format("Eh, kamu di mana?"))
        assertEquals("E, itu dia.", format("E, itu dia"))
    }

    @Test fun aCommonWordLosesWhispersCapitalMidSentenceButANameKeepsIt() {
        assertEquals("saya pulang dulu", SpokenText.continuing("Saya pulang dulu", "Oke, ", "id"))
        assertEquals("Budi pulang dulu", SpokenText.continuing("Budi pulang dulu", "Oke, ", "id"))
        // "Anda" keeps its capital mid-sentence, as Indonesian spelling writes it.
        assertEquals("Anda bisa datang", SpokenText.continuing("Anda bisa datang", "Oke, ", "id"))
    }

    @Test fun cleanupResolvesExplicitCorrections() {
        assertTrue(SpokenCleanup.supports("id"))
        assertEquals("Rapat hari Selasa.", format("Rapat hari Senin, lebih tepatnya, Selasa."))
        assertEquals("Saya pulang bulan April.", format("Saya pulang bulan Maret, maksud saya, April."))
        assertEquals("Pesan empat kopi.", format("Pesan tiga kopi, maksud saya, empat kopi."))
        assertEquals("jam empat", SpokenCleanup.clean("jam tiga maksud saya jam empat", "id"))
        assertEquals("Jam empat bisa saja.", SpokenCleanup.clean("Jam tiga, maksud saya, jam empat bisa saja.", "id"))
    }

    @Test fun cleanupKeepsWhatANegationOrAnApologyGuards() {
        val negated = "Jam tiga tidak, maksud saya, jam empat bisa saja."
        assertEquals(negated, SpokenCleanup.clean(negated, "id"))
        val apology = "Saya datang hari Senin, maaf, saya lupa."
        assertEquals(apology, SpokenCleanup.clean(apology, "id"))
        val question = "Ya, maksud saya, saya setuju."
        assertEquals(question, SpokenCleanup.clean(question, "id"))
    }
}
