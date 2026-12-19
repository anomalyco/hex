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

    @Test fun openCodePairingLinkDecodesAllFourFormsAndRejectsHttpOnlyAndGarbage() {
        val payload = """{"code":"abc-123","urls":["http://192.168.1.5:4096","https://a.b.opentunnel.xyz/"],"name":"Studio"}"""
        val b64Url = java.util.Base64.getUrlEncoder().withoutPadding().encodeToString(payload.toByteArray(Charsets.UTF_8))

        // (a) https://opencode.ai/pair#<base64url>
        val formA = OpenCodeProtocol.parsePairingLink("https://opencode.ai/pair#$b64Url") as PairingParseResult.Valid
        assertEquals("abc-123", formA.link.code)
        assertEquals(listOf("https://a.b.opentunnel.xyz"), formA.link.urls)
        assertEquals("Studio", formA.link.name)

        // (b) raw JSON
        val formB = OpenCodeProtocol.parsePairingLink(payload) as PairingParseResult.Valid
        assertEquals(formA.link, formB.link)

        // (c) opencode://pair?code=...&url=...&url=...&name=...
        val formC = OpenCodeProtocol.parsePairingLink(
            "opencode://pair?code=xyz_9&url=http%3A%2F%2F10.0.0.2%3A4096&url=https%3A%2F%2Fone.opentunnel.xyz&url=https%3A%2F%2Ftwo.example.com%3A8443&name=My+Mac"
        ) as PairingParseResult.Valid
        assertEquals("xyz_9", formC.link.code)
        assertEquals(listOf("https://one.opentunnel.xyz", "https://two.example.com:8443"), formC.link.urls)
        assertEquals("My Mac", formC.link.name)

        // (d) https://host[:port]/auth/connect/<code>
        val formD = OpenCodeProtocol.parsePairingLink("https://box.example.com:8443/auth/connect/tok42") as PairingParseResult.Valid
        assertEquals("tok42", formD.link.code)
        assertEquals(listOf("https://box.example.com:8443"), formD.link.urls)
        assertNull(formD.link.name)

        // Plain HTTP-only links are rejected with NoHttpsAddress.
        assertEquals(
            PairingParseResult.NoHttpsAddress,
            OpenCodeProtocol.parsePairingLink("""{"code":"abc","urls":["http://192.168.1.5:4096"]}""")
        )
        assertEquals(
            PairingParseResult.NoHttpsAddress,
            OpenCodeProtocol.parsePairingLink("http://192.168.1.5:4096/auth/connect/abc")
        )
        assertEquals(
            PairingParseResult.NoHttpsAddress,
            OpenCodeProtocol.parsePairingLink("opencode://pair?code=abc&url=http%3A%2F%2F127.0.0.1%3A4096")
        )

        // Garbage / missing code / path-traversal code are Invalid.
        for (bad in listOf("", "hello world", "https://opencode.ai/pair", "https://opencode.ai/pair#!!!",
            """{"urls":["https://a.example.com"]}""", """{"code":"../x","urls":["https://a.example.com"]}""")) {
            assertEquals("expected Invalid for '$bad'", PairingParseResult.Invalid, OpenCodeProtocol.parsePairingLink(bad))
        }
    }

    @Test fun openCodeProtocolRequestBodyAndResponses() {
        val pcm = shortArrayOf(0, 1000, -1000, 32767)
        val wav = OpenCodeProtocol.encodeWav16kMono(pcm, pcm.size)
        assertEquals(44 + 8, wav.size)
        assertEquals("RIFF", wav.copyOfRange(0, 4).toString(Charsets.US_ASCII))
        assertEquals("WAVE", wav.copyOfRange(8, 12).toString(Charsets.US_ASCII))

        val model = OpenCodeModel("opencode", "whisper-large-v3-turbo", "Whisper Large v3 Turbo")
        val withLang = OpenCodeProtocol.transcriptionRequestJson(model, wav, "en")
        val parsedWithLang = ly.anoma.hex.words.StrictJson.parse(withLang) as ly.anoma.hex.words.Json.Obj
        assertEquals("en", (parsedWithLang.members["language"] as ly.anoma.hex.words.Json.Str).value)
        val modelObj = parsedWithLang.members["model"] as ly.anoma.hex.words.Json.Obj
        assertEquals("opencode", (modelObj.members["providerID"] as ly.anoma.hex.words.Json.Str).value)
        assertEquals("whisper-large-v3-turbo", (modelObj.members["id"] as ly.anoma.hex.words.Json.Str).value)
        val audioObj = parsedWithLang.members["audio"] as ly.anoma.hex.words.Json.Obj
        assertEquals("audio/wav", (audioObj.members["mime"] as ly.anoma.hex.words.Json.Str).value)
        assertTrue((audioObj.members["data"] as ly.anoma.hex.words.Json.Str).value.isNotEmpty())

        val autoLang = OpenCodeProtocol.transcriptionRequestJson(model, wav, null)
        val parsedAuto = ly.anoma.hex.words.StrictJson.parse(autoLang) as ly.anoma.hex.words.Json.Obj
        assertFalse(parsedAuto.members.containsKey("language"))

        // Model list parsing: wrapped {"data":[...]} and bare array, skipping enabled: false.
        val wrapped = OpenCodeProtocol.parseModelsResponse(
            """{"data":[{"providerID":"opencode","id":"m1","name":"One","enabled":true},{"providerID":"opencode","id":"m2","name":"Off","enabled":false}]}"""
        )
        assertEquals(listOf(OpenCodeModel("opencode", "m1", "One")), wrapped)
        val bare = OpenCodeProtocol.parseModelsResponse(
            """[{"providerID":"opencode","id":"m1","name":"One"}]"""
        )
        assertEquals(listOf(OpenCodeModel("opencode", "m1", "One")), bare)

        // Timeout: 20 s + clip length, capped at 90 s.
        assertEquals(20_000, OpenCodeProtocol.transcriptionTimeoutMs(0))
        assertEquals(25_000, OpenCodeProtocol.transcriptionTimeoutMs(5 * 16_000))
        assertEquals(90_000, OpenCodeProtocol.transcriptionTimeoutMs(120 * 16_000))
    }

    @Test fun routedSpeechRespectsLabSwitchAndFallsBackOnErrorEmptyAndOverLength() {
        val options = SpeechOptions(Style.Polished, DictationLanguage.English, clean = true, translate = false, automaticLanguage = false)
        val autoOptions = options.copy(automaticLanguage = true)
        val clip = ShortArray(16_000) { if (it % 2 == 0) 2000 else -2000 }

        var localCalls = 0
        val fakeLocal = object : Recognizer {
            override fun decode(pcm: ShortArray, count: Int, options: SpeechOptions, job: Long): Heard {
                localCalls++
                return Heard("local text")
            }
        }

        // Lab off: remote is never called.
        var remoteCalls = 0
        val offRemote = object : RemoteSpeech {
            override fun active() = false
            override fun transcribe(pcm: ShortArray, count: Int, language: String?, vocabulary: List<String>, job: Long): String? {
                remoteCalls++; return "should not run"
            }
            override val fallbackNote = OPENCODE_FALLBACK_NOTE
        }
        val routedOff = RoutedSpeech(fakeLocal, offRemote)
        assertEquals("local text", routedOff.decode(clip, clip.size, options, 1L).text)
        assertEquals(0, remoteCalls)
        assertEquals(1, localCalls)

        // Lab on, remote succeeds: explicit language sent; automatic sends null; local not called.
        val seenLangs = ArrayList<String?>()
        val okRemote = object : RemoteSpeech {
            override fun active() = true
            override fun transcribe(pcm: ShortArray, count: Int, language: String?, vocabulary: List<String>, job: Long): String {
                seenLangs += language; return "  remote text  "
            }
            override val fallbackNote = OPENCODE_FALLBACK_NOTE
        }
        val routedOk = RoutedSpeech(fakeLocal, okRemote)
        val ok1 = routedOk.decode(clip, clip.size, options, 2L)
        assertEquals("remote text", ok1.text)
        assertNull(ok1.note)
        routedOk.decode(clip, clip.size, autoOptions, 3L)
        assertEquals(listOf("en", null), seenLangs)
        assertEquals(1, localCalls)

        // Failure (null / exception) and empty text fall back to local with fallbackNote.
        for (response in listOf<() -> String?>({ null }, { "   " }, { throw RuntimeException("boom") })) {
            val failRemote = object : RemoteSpeech {
                override fun active() = true
                override fun transcribe(pcm: ShortArray, count: Int, language: String?, vocabulary: List<String>, job: Long): String? = response()
                override val fallbackNote = OPENCODE_FALLBACK_NOTE
            }
            val heard = RoutedSpeech(fakeLocal, failRemote).decode(clip, clip.size, options, 4L)
            assertEquals("local text", heard.text)
            assertEquals(OPENCODE_FALLBACK_NOTE, heard.note)
        }

        // Over 5 minutes (> MAX_REMOTE_SAMPLES) skips remote and falls back to local with fallbackNote.
        var calledOnLong = false
        val longRemote = object : RemoteSpeech {
            override fun active() = true
            override fun transcribe(pcm: ShortArray, count: Int, language: String?, vocabulary: List<String>, job: Long): String {
                calledOnLong = true; return "too long"
            }
            override val fallbackNote = OPENCODE_FALLBACK_NOTE
        }
        val longHeard = RoutedSpeech(fakeLocal, longRemote).decode(ShortArray(1), MAX_REMOTE_SAMPLES + 1, options, 5L)
        assertFalse(calledOnLong)
        assertEquals("local text", longHeard.text)
        assertEquals(OPENCODE_FALLBACK_NOTE, longHeard.note)

        // Silent, sub-threshold (−48 dBFS), and too-short (< 250 ms) clips make zero remote requests
        // and fall through to on-device with no "OpenCode didn't answer" note.
        var silentRemoteCalls = 0
        val guardRemote = object : RemoteSpeech {
            override fun active() = true
            override fun transcribe(pcm: ShortArray, count: Int, language: String?, vocabulary: List<String>, job: Long): String {
                silentRemoteCalls++; return "Thank you."
            }
            override val fallbackNote = OPENCODE_FALLBACK_NOTE
        }
        val routedGuard = RoutedSpeech(fakeLocal, guardRemote)
        for (quietClip in listOf(
            ShortArray(16_000),                      // all zeros
            ShortArray(16_000) { 30 },               // below −48 dBFS
            ShortArray(3_000) { 2000 },              // shorter than 250 ms
        )) {
            val heard = routedGuard.decode(quietClip, quietClip.size, options, 6L)
            assertEquals("local text", heard.text)
            assertNull("silent clip must not show OpenCode fallback note", heard.note)
        }
        assertEquals(0, silentRemoteCalls)
    }
}