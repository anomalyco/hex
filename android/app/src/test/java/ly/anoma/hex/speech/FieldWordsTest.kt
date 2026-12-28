package ly.anoma.hex.speech

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class FieldWordsTest {
    @Test fun namesAndTechnicalTermsAreHints() {
        assertEquals(listOf("Ghidra", "Y700"), FieldWords.extract("Have you tried Ghidra on the Y700?"))
        assertEquals(listOf("PostgreSQL", "API", "gpt-4o"),
            FieldWords.extract("we moved to PostgreSQL. the API runs gpt-4o now"))
    }

    @Test fun germanNounsAreNotNamesByTheirCapitalAlone() {
        val text = "Hast du Ghidra mit dem Auto auf dem Y700 und PostgreSQL getestet?"
        assertEquals(listOf("Y700", "PostgreSQL"), FieldWords.extract(text, capitals = false))
        assertEquals(listOf("Ghidra", "Auto", "Y700", "PostgreSQL"), FieldWords.extract(text))
    }

    @Test fun ordinaryWordsLabelsAndMeasurementsAreNot() {
        // A capital that only starts a sentence, chat's all-caps words, shouting, units, ordinals, times and hashes.
        assertEquals(emptyList<String>(), FieldWords.extract(
            "Sounds good. OK lol see you at 10am on the 2nd. WARNING it took 100ms. 9f86d081884c7d659a2feaa0c55ad015"))
    }

    @Test fun mostFrequentFirstEachOnceAndNeverAKnownTerm() {
        assertEquals(listOf("Rune", "Qdrant"), FieldWords.extract("ask about Qdrant and Rune, then rune again and RUNE"))
        assertEquals(listOf("Qdrant"), FieldWords.extract("ask about Qdrant and Rune", known = listOf("rune")))
        val many = (1..20).joinToString(" ") { "see Name${'A' + it}x" }
        assertEquals(FieldWords.MAX_TERMS, FieldWords.extract(many).size)
    }

    @Test fun theFieldIsReadAroundTheCursorWithoutCutWords() {
        assertEquals("Ask Ghidra now", FieldWords.around("Ask ", "Ghidra", " now"))
        val cut = "dra " + "x".repeat(FieldWords.BEFORE - 4)
        assertFalse(FieldWords.around(cut, null, null).startsWith("dra"))
        assertEquals(" tail", FieldWords.around(null, null, " tail"))
    }

    @Test fun onlyReadableWordFieldsThatMayBeLearnedFrom() {
        assertTrue(FieldWords.allowed(secure = false, words = true, keyEvents = false, learns = true))
        assertFalse(FieldWords.allowed(secure = true, words = false, keyEvents = false, learns = true))
        assertFalse(FieldWords.allowed(secure = false, words = false, keyEvents = false, learns = true))
        assertFalse(FieldWords.allowed(secure = false, words = true, keyEvents = true, learns = true))
        assertFalse(FieldWords.allowed(secure = false, words = true, keyEvents = false, learns = false))
    }

    @Test fun fieldHintsFollowTheCustomWordsForOneDictationOnly() {
        val options = SpeechOptions(Style.Polished, DictationLanguage.English, false, false, vocabulary = listOf("Ghidra"))
        val withField = options.withFieldHints(listOf("ghidra", "Y700"))
        assertEquals(listOf("Ghidra", "Y700"), withField.recognitionHints)
        // Hints only: formatting never forces them as spellings.
        assertEquals(listOf("Ghidra"), withField.vocabulary)
        assertEquals(listOf("Ghidra"), options.recognitionHints)
        val translated = SpeechOptions(Style.Polished, DictationLanguage.Spanish, false, true).withFieldHints(listOf("Y700"))
        assertEquals(emptyList<String>(), translated.recognitionHints)
    }
}
