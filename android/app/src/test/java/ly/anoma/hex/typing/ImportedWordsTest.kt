package ly.anoma.hex.typing

import java.io.ByteArrayOutputStream
import java.io.File
import java.util.zip.ZipEntry
import java.util.zip.ZipOutputStream
import java.nio.file.Files
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotSame
import org.junit.Assert.assertNull
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Test

/** Labs › Keyboard › SwiftKey words (#2802): reading SwiftKey's exports and merging them into Hex's list. */
class ImportedWordsTest {
    private val portal = """{"terms": ["Zorbex", "hello", "https://example.com", "me@mail.com", "2024", "New York", "don’t", "x"]}"""

    private fun zip(vararg files: Pair<String, String>): ByteArray {
        val out = ByteArrayOutputStream()
        ZipOutputStream(out).use { zip ->
            for ((name, text) in files) { zip.putNextEntry(ZipEntry(name)); zip.write(text.toByteArray()); zip.closeEntry() }
        }
        return out.toByteArray()
    }

    @Test fun thePortalsJsonKeepsOnlySingleWords() {
        assertEquals(listOf("Zorbex", "hello", "don't"), ImportedWords.parse(portal.toByteArray()))
    }

    @Test fun thePortalsZipReadsItsWordList() {
        val bytes = zip("demographics.json" to """{"age": "25-34"}""", "services/sync_words.json" to portal)
        assertEquals(listOf("Zorbex", "hello", "don't"), ImportedWords.parse(bytes))
    }

    @Test fun aZipInsideTheExportGivesNoWords() {
        val inner = zip("services/sync_words.json" to portal)
        val out = ByteArrayOutputStream()
        ZipOutputStream(out).use { it.putNextEntry(ZipEntry("services/sync_words.json")); it.write(inner); it.closeEntry() }
        assertNull(ImportedWords.parse(out.toByteArray()))
    }

    @Test fun aPlainListDropsItsCounts() {
        assertEquals(listOf("Zorbex", "hello", "Wellington"), ImportedWords.parse("Zorbex\t12\nhello 3\r\nWellington\n".toByteArray()))
    }

    @Test fun aFileWithoutWordsReadsAsNone() {
        assertNull(ImportedWords.parse("""{"terms": []}""".toByteArray()))
        assertNull(ImportedWords.parse("""{"terms": [""".toByteArray()))
        assertNull(ImportedWords.parse(zip("demographics.json" to "{}")))
        assertNull(ImportedWords.parse("123 456".toByteArray()))
    }

    @Test fun mergingKeepsWhatIsThereAndAddsEachWordOnce() {
        val first = ImportedWords.merge(listOf("GitHub"), listOf("Hello", "zorbex", "hello", "github", "Zorbex"))
        assertEquals(listOf("GitHub", "hello", "zorbex"), first.words)
        assertEquals(2, first.added)
        assertEquals(1, first.already)
        val again = ImportedWords.merge(first.words, listOf("Hello", "zorbex", "hello", "github", "Zorbex"))
        assertEquals(first.words, again.words)
        assertEquals(0, again.added)
        assertEquals(3, again.already)
    }

    @Test fun aSwiftKeySizedListImportsAtOnce() {
        val words = (0 until 10_043).map { i -> "w" + Integer.toString(i, 26).map { 'a' + Character.digit(it, 26) }.joinToString("") }
        val result = ImportedWords.merge(emptyList(), words)
        assertEquals(10_043, result.added)
        assertEquals(0, result.full)
    }

    @Test fun aFullListLeavesTheRestOut() {
        val existing = (0 until ImportedWords.LIMIT - 1).map { "x$it" }
        val result = ImportedWords.merge(existing, listOf("alpha", "beta"))
        assertEquals(1, result.added)
        assertEquals(1, result.full)
    }

    @Test fun wordsTheModelHasAreLeftToIt() {
        val model = TypingModel.file(File("src/main/assets/typing/en.hextm"), "en")
        assertEquals(listOf("Zorbex"), PersonalWords.newTo(model, listOf("Zorbex", "hello", "The")))
    }

    @Test fun personalWordsCompletionsMatchLinearScanAcrossPrefixesAndLimits() {
        val en = TypingModel.file(File("src/main/assets/typing/en.hextm"), "en")
        val generated = (0 until 2_500).map { i ->
            val stem = Integer.toString(i, 26).map { 'a' + Character.digit(it, 26) }.joinToString("")
            val suffix = "x".repeat((i % 7) + 1)
            if (i % 5 == 0) (stem + suffix).replaceFirstChar { it.uppercase() } else stem + suffix
        }
        val curated = listOf(
            "Zorbex", "zorb", "zorba", "zorbi", "zorbs", "zorc", "GitHub", "GitLab",
            "don't", "d'accord", "o'clock", "o'connor", "aa", "aaa", "zzz", "zzzz",
        )
        val personal = PersonalWords(en, curated + generated, emptyMap())
        val stored = personal.words
        assertEquals(stored.sortedBy { it.lowercase() }, stored)

        fun expected(prefix: String, limit: Int): List<String> {
            if (limit <= 0) return emptyList()
            val lower = prefix.lowercase()
            return stored.filter { it.lowercase().length > lower.length && it.lowercase().startsWith(lower) }
                .sortedBy { it.length }
                .take(limit)
        }

        val prefixes = listOf(
            "", "a", "aa", "aaa", "aaaa", "z", "zo", "zor", "zorb", "ZOR", "zorbex",
            "g", "gi", "git", "d'", "o'", "'", "0", "zzzz", "nonexistent",
        )
        for (limit in listOf(0, 1, 2, 4, 12, 100)) {
            for (prefix in prefixes) {
                assertEquals("prefix=$prefix limit=$limit", expected(prefix, limit), personal.completions(prefix, limit))
            }
        }

        val fr = TypingModel.file(File("src/main/assets/typing/fr.hextm"), "fr")
        val frenchWords = listOf("œuvre", "œuvres", "été", "étincelle", "d'accord", "d'abord", "ça", "çà")
        val frenchPersonal = PersonalWords(fr, frenchWords, emptyMap())
        assertEquals(listOf("œuvre", "œuvres"), frenchPersonal.completions("œ", 4))
        assertEquals(listOf("été", "étincelle"), frenchPersonal.completions("é", 4))
        assertEquals(listOf("d'abord", "d'accord"), frenchPersonal.completions("d'", 4))
    }

    @Test fun completingAcrossFiftyThousandSwiftKeyWordsStaysFast() {
        val model = TypingModel.file(File("src/main/assets/typing/en.hextm"), "en")
        val words = ArrayList<String>(ImportedWords.LIMIT)
        for (i in 0 until ImportedWords.LIMIT) {
            var n = i
            val chars = CharArray(5 + (i % 8))
            for (k in chars.indices) {
                chars[k] = 'a' + (n % 26)
                n /= 26
            }
            words.add(String(chars))
        }
        val personal = PersonalWords(model, words, emptyMap())
        assertEquals(ImportedWords.LIMIT, personal.size)

        // Warm up JIT before timing 1,000 prefix lookups across all 50,000 words.
        repeat(50) { personal.completions("s") }

        val queries = listOf("a", "s", "m", "t", "ab", "st", "qu", "z", "za", "zz")
        val startNs = System.nanoTime()
        var totalReturned = 0
        repeat(100) {
            for (q in queries) {
                val res = personal.completions(q)
                assertTrue(res.size <= 4)
                totalReturned += res.size
            }
        }
        val elapsedMs = (System.nanoTime() - startNs) / 1_000_000
        assertEquals(4_000, totalReturned)
        assertTrue("1,000 completions over 50k words took ${elapsedMs}ms", elapsedMs < 500)
    }

    @Test fun readingImportedWordsMemoizesByLastModifiedAndLength() {
        val dir = Files.createTempDirectory("hex-imported-words").toFile()
        try {
            val file = File(dir, "imported-words.txt")
            assertEquals(emptyList<String>(), ImportedWords.read(file))

            file.writeText("Zorbex\nWellington\n123\n")
            val first = ImportedWords.read(file)
            assertEquals(listOf("Zorbex", "Wellington"), first)

            val second = ImportedWords.read(file)
            assertSame("unchanged (lastModified, length) reuses cached list", first, second)

            // Changing length invalidates the memo even within the same mtime tick.
            file.writeText("Zorbex\nWellington\nAuckland\n")
            val third = ImportedWords.read(file)
            assertNotSame(first, third)
            assertEquals(listOf("Zorbex", "Wellington", "Auckland"), third)

            // Changing lastModified with identical byte length also invalidates the memo.
            val previousMtime = file.lastModified()
            file.writeText("Zorbex\nWellington\nHamilton\n")
            file.setLastModified(previousMtime + 2_000)
            val fourth = ImportedWords.read(file)
            assertEquals(listOf("Zorbex", "Wellington", "Hamilton"), fourth)

            file.delete()
            assertEquals(emptyList<String>(), ImportedWords.read(file))
        } finally {
            dir.deleteRecursively()
        }
    }
}
