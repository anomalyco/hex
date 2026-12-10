package ly.anoma.hex.speech

import java.io.File
import java.util.Locale
import ly.anoma.hex.keyboard.KeyboardLetters
import ly.anoma.hex.typing.ContextWords
import ly.anoma.hex.typing.KeyGrid
import ly.anoma.hex.typing.KeyPoint
import ly.anoma.hex.typing.KeyRect
import ly.anoma.hex.typing.PersonalWords
import ly.anoma.hex.typing.SpatialDecoder
import ly.anoma.hex.typing.Suggestion
import ly.anoma.hex.typing.SwipeDecoder
import ly.anoma.hex.typing.TypingModel
import ly.anoma.hex.typing.TypingWord
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class SpeechAndTypingAuditFixesTest {
    private companion object {
        val models = HashMap<String, TypingModel>()
        fun model(lang: String): TypingModel = models.getOrPut(lang) {
            TypingModel.file(File("src/main/assets/typing/$lang.hextm"), lang)
        }
    }

    private fun grid(lang: String): KeyGrid {
        val rows = KeyboardLetters.rows(lang)
        val cols = rows.maxOf { it.length }
        return KeyGrid(buildMap {
            for ((r, line) in rows.withIndex()) for ((i, c) in line.withIndex()) {
                if (c.isLetter()) put(c, KeyPoint(((cols - line.length) / 2.0 + i + 0.5) * 40.0, (r + 0.5) * 56.0))
            }
        }, 40.0, 56.0, KeyRect(64.0, 212.0, 304.0, 257.0))
    }

    @Test fun cleanUpNamesTheLanguagesItRepairs() {
        for (code in listOf("en", "en-US", "es", "es-419", "de", "de-AT", "no", "nb", "nn", "NO"))
            assertTrue(code, SpokenCleanup.supports(code))
        for (code in listOf("fr", "it", "pt", "pt-BR", "nl", "pl", "ru", "", "eng"))
            assertFalse(code, SpokenCleanup.supports(code))
    }

    @Test fun spokenCleanupHandlesLeadingEllipsisBeforeFillerWithoutCrashing() {
        assertEquals("Hello", SpokenCleanup.clean("... um, hello", "en"))
        assertEquals("World.", SpokenCleanup.clean("… uh, world.", "en"))
        assertEquals("", SpokenCleanup.clean("... um", "en"))
        assertEquals("Hello.", SpokenText.format("... um, hello", SpeechOptions(Style.Polished, DictationLanguage.English, true, false)))
    }

    @Test fun spokenCleanupSymbolsNeverThrowsOnBackToBackAddresses() {
        val backToBack = "john at the rate gmail.com at the rate yahoo.com"
        val result = SpokenCleanup.symbols(backToBack, "en")
        assertEquals("john@gmail.com @yahoo.com", result)

        val formatted = SpokenText.format(
            "Reach john at the rate gmail dot com at the rate yahoo dot com",
            SpeechOptions(Style.Polished, DictationLanguage.English, true, false),
        )
        assertTrue(formatted.contains("john@gmail.com"))
        assertTrue(formatted.contains("@yahoo.com"))
    }

    @Test fun speechFormattingUsesRootLocaleUnderTurkishDefaultLocale() {
        val previous = Locale.getDefault()
        try {
            Locale.setDefault(Locale.forLanguageTag("tr-TR"))
            assertEquals("5 items", SpokenNumbers.digits("FIVE items", emptyList()))
            assertEquals("I think it is fine.", SpokenText.style("i think it is fine", Style.Polished, "en-US", true))
            assertEquals("i think it is fine.", SpokenText.format("I THINK IT IS FINE",
                SpeechOptions(Style.Polished, DictationLanguage.English, false, false, lowercase = true)))
            assertEquals("Hi! It is ready?", SpokenPunctuation.format("Hi exclamation point it is ready question mark", "en"))
            assertEquals("It works.", SpokenCleanup.clean("Um, it works.", "en"))
        } finally {
            Locale.setDefault(previous)
        }
    }

    @Test fun wordReplacementsPreserveSymbolsAndNeverCorruptStandaloneLetters() {
        val entries = listOf(
            WordReplacement("c++", "C++"),
            WordReplacement("c#", "C#"),
            WordReplacement("e-mail", "email"),
            WordReplacement("next.js", "Next.js"),
        )
        // "c++" must NEVER rewrite standalone "C" or "c"!
        assertEquals("Plan C and vitamin c", WordReplacements.apply(entries, "Plan C and vitamin c"))
        assertEquals("We write C++ and C#.", WordReplacements.apply(entries, "We write c++ and c#."))
        assertEquals("Send an email about Next.js.", WordReplacements.apply(entries, "Send an e-mail about next.js."))

        // WordReplacements.without must not drop a learned fix for plain "c" just because "c++" is a replacement.
        val fixes = listOf(DictationFix("c", "see", 3, 100), DictationFix("open code", "OpenCode", 3, 100))
        val filtered = WordReplacements.without(fixes, listOf(WordReplacement("c++", "C++"), WordReplacement("open code", "opencode")))
        assertEquals(listOf("c"), filtered.map { it.heard })
    }

    @Test fun swipeContractionHeadsMapIrregularContractionsCleanly() {
        assertEquals("will", SwipeDecoder.ExtraWords.head("won't"))
        assertEquals("can", SwipeDecoder.ExtraWords.head("can't"))
        assertEquals("shall", SwipeDecoder.ExtraWords.head("shan't"))
        assertEquals("you", SwipeDecoder.ExtraWords.head("y'all"))
        assertEquals("do", SwipeDecoder.ExtraWords.head("don't"))
        assertEquals("i", SwipeDecoder.ExtraWords.head("I'm"))
        assertNull(SwipeDecoder.ExtraWords.head("ain't"))
        assertNull(SwipeDecoder.ExtraWords.head("o'clock"))
        assertNull(SwipeDecoder.ExtraWords.head("ma'am"))
        assertNull(SwipeDecoder.ExtraWords.head("c'mon"))
    }

    @Test fun spatialDecoderFoldsCedillaRingTildeAndScoresEszettAndLigatures() {
        assertEquals("garcon", SpatialDecoder.foldAccents("garçon"))
        assertEquals("nao", SpatialDecoder.foldAccents("não"))
        assertEquals("poe", SpatialDecoder.foldAccents("põe"))
        assertEquals("ar", SpatialDecoder.foldAccents("år"))

        // German ß gets a finite tap cost from 's', and French œ gets a finite tap cost from 'o'.
        val deDecoder = SpatialDecoder(model("de"))
        val deGrid = grid("de")
        val sPoint = deGrid.centres.getValue('s')
        val sTap = deDecoder.score(deGrid, sPoint.x, sPoint.y)
        val eszettCode = model("de").code('ß')
        assertTrue(eszettCode > 0 && sTap.cost[eszettCode].isFinite())

        val frDecoder = SpatialDecoder(model("fr"))
        val frGrid = grid("fr")
        val oPoint = frGrid.centres.getValue('o')
        val oTap = frDecoder.score(frGrid, oPoint.x, oPoint.y)
        val oeCode = model("fr").code('œ')
        assertTrue(oeCode > 0 && oTap.cost[oeCode].isFinite())
    }

    @Test fun contextWordsAndTypingWordUnifyCasingAndBoundariesAcrossLanguages() {
        val en = model("en")
        // Revising sentence-start "I'd" -> "Id" before "number" preserves sentence-start capital!
        assertEquals("Id", ContextWords.choice(en, "I'd", null, "number", startsSentence = true))
        assertEquals("id", ContextWords.choice(en, "I'd", "the", "number", startsSentence = false))

        // Brand spellings at sentence start ("Chatgpt" -> "ChatGPT", "Iphnoe" -> "iPhone", never "IPhone").
        val enGrid = grid("en")
        val enWord = TypingWord(SpatialDecoder(en), spatial = true)
        fun TypingWord.typeOn(g: KeyGrid, s: String, before: String = "") {
            reset(before)
            for (ch in s) {
                val p = g.centres.getValue(ch.lowercaseChar())
                letter(ch.toString(), p.x, p.y, g)
            }
        }
        enWord.typeOn(enGrid, "Chatgpt")
        assertEquals("ChatGPT", enWord.replacement())
        enWord.typeOn(enGrid, "Iphnoe")
        assertEquals("iPhone", enWord.replacement())

        // Autocorrect-off nearWords still offers case-only fixes ("monday" -> "Monday", "chatgpt" -> "ChatGPT").
        enWord.typeOn(enGrid, "monday", before = "on ")
        assertTrue("Monday" in enWord.strip(autocorrect = false, nearWords = true).filter { it.kind == Suggestion.Kind.Word }.map { it.text })
        enWord.typeOn(enGrid, "chatgpt", before = "try ")
        assertTrue("ChatGPT" in enWord.strip(autocorrect = false, nearWords = true).filter { it.kind == Suggestion.Kind.Word }.map { it.text })

        // French/Spanish proper-noun capitalization on spatial fixes ("paros" -> "Paris", "madrod" -> "Madrid").
        val frWord = TypingWord(SpatialDecoder(model("fr")), spatial = true)
        frWord.typeOn(grid("fr"), "paros", before = "à ")
        assertEquals("Paris", frWord.replacement())

        val esWord = TypingWord(SpatialDecoder(model("es")), spatial = true)
        val esGrid = grid("es")
        esWord.typeOn(esGrid, "madrid", before = "en ")
        assertEquals("Madrid", esWord.replacement())
        // Accentless "maria" corrects to "maría" in es.hextm and takes its capital "María" from es.capitals!
        esWord.typeOn(esGrid, "maria", before = "con ")
        assertEquals("María", esWord.replacement())

        // Spanish ¿/¡ and opening quotes/dashes are word boundaries.
        for (mark in listOf('¿', '¡', '\'', '‘', '«', '„', '—')) {
            assertTrue("boundary $mark", TypingWord.boundary(mark))
        }
        assertTrue(esWord.startsWord("¿"))
        assertTrue(esWord.startsWord("¡"))
        assertTrue(enWord.startsWord("'"))
        assertTrue(enWord.startsWord("said '"))
        assertFalse(enWord.startsWord("don'"))

        // PersonalWords.applies accepts both '_' and '-' BCP-47 locale tags.
        assertTrue(PersonalWords.applies("en-US", "en"))
        assertTrue(PersonalWords.applies("en_US", "en"))
        assertTrue(PersonalWords.applies("pt-BR", "pt"))
        assertTrue(PersonalWords.applies("nb-NO", "nb"))
        assertTrue(PersonalWords.applies("no-NO", "nb"))
        assertFalse(PersonalWords.applies("fr-FR", "en"))
    }
}