package ly.anoma.hex.speech

import java.text.Normalizer
import java.util.Locale
import ly.anoma.hex.words.WordsReader
import ly.anoma.hex.words.WordsText

/** One of Custom vocabulary's Word replacements: words heard, and what Hex writes instead. */
internal data class WordReplacement(val heard: String, val write: String)

/** Custom vocabulary › Word replacements: a list the person edits, kept in the `speech` preferences and applied
 * to dictations before learned fixes, by [DictationFixes.apply]'s whole-word, case-following rules with up to
 * [maxWords] heard words. Entries follow the Hex words file's limits, so every one can be exported. */
internal object WordReplacements {
    const val maxCount = WordsReader.MAX_REPLACEMENTS
    const val maxWords = WordsReader.MAX_WORDS

    enum class Problem { NoLetters, Hidden, TooLong, TooManyWords, Blank, Duplicate, Full }

    /** The entry as it is kept: the heard words cleaned to one line, the output composed with LF line ends. */
    fun cleaned(heard: String, write: String) = WordReplacement(WordsText.line(heard), WordsText.output(write))

    /** Why [entry] (already [cleaned]) can't join [list], or null. [replacing] is the index it would take the
     * place of, when it is an edit. Empty or blank outputs, which delete words, aren't allowed yet. */
    fun problem(entry: WordReplacement, list: List<WordReplacement>, replacing: Int = -1): Problem? {
        when (WordsReader.replacementProblem(entry.heard, entry.write)) {
            "hiddenCharacters" -> return Problem.Hidden
            "noLetters" -> return Problem.NoLetters
            "tooLong" -> return Problem.TooLong
            "tooManyWords" -> return Problem.TooManyWords
        }
        if (WordsText.blank(entry.write)) return Problem.Blank
        val key = WordsText.key(entry.heard)
        if (list.withIndex().any { (i, it) -> i != replacing && WordsText.key(it.heard) == key }) return Problem.Duplicate
        if (replacing < 0 && list.size >= maxCount) return Problem.Full
        return null
    }

    /** Keeps only entries that still pass [problem], in order, so a damaged preference never reaches a dictation. */
    fun valid(entries: List<WordReplacement>): List<WordReplacement> {
        val kept = ArrayList<WordReplacement>()
        for (entry in entries) {
            val clean = cleaned(entry.heard, entry.write)
            if (problem(clean, kept) == null) kept += clean
        }
        return kept
    }

    /** One entry a line, heard and output tab-separated and escaped as [DictationFixes.encode] escapes. */
    fun encode(entries: List<WordReplacement>) =
        entries.joinToString("\n") { DictationFixes.escape(it.heard) + "\t" + DictationFixes.escape(it.write) }

    fun decode(text: String): List<WordReplacement> = valid(text.split('\n').mapNotNull { line ->
        val fields = line.split('\t')
        if (fields.size != 2) null else WordReplacement(DictationFixes.unescape(fields[0]), DictationFixes.unescape(fields[1]))
    })

    private val symbolChars = setOf('-', '_', '/', '\\', '@', '#', '&', '+', '=', '~', '*', '.', '$', '%')
    private class Span(val key: String, val start: Int, val end: Int)

    private fun tokenKey(raw: String) = WordsText.key(Normalizer.normalize(raw, Normalizer.Form.NFC)).replace('’', '\'')

    /** Splits [text] into word/symbol spans so symbol-bearing heard entries ("c++", "e-mail", "next.js", "c#") keep
     * their symbols instead of collapsing "c++" to "c" and rewriting standalone "C". Trailing sentence periods and
     * outer quotes/brackets stay outside the span. */
    private fun spans(text: String): List<Span> {
        val out = ArrayList<Span>()
        var i = 0
        while (i < text.length) {
            val c = text[i]
            val starts = c.isLetterOrDigit() || c in symbolChars
            if (!starts) { i++; continue }
            val from = i
            while (i < text.length) {
                val ch = text[i]
                val innerQuote = (ch == '\'' || ch == '’') && i > from && i + 1 < text.length && text[i + 1].isLetterOrDigit()
                if (ch.isLetterOrDigit() || DictationText.isMark(ch) || ch in symbolChars || innerQuote) i++ else break
            }
            var s = from
            var e = i
            // Trim a trailing sentence period or ellipsis ("c++." -> "c++", "Plan C." -> "C") while keeping internal dots ("next.js").
            if (e - s >= 2 && text[e - 1] == '.' && text[e - 2] == '.') {
                while (e > s && text[e - 1] == '.') e--
            } else if (e > s && text[e - 1] == '.') {
                e--
            }
            if (s < e) {
                val sub = text.substring(s, e)
                if (WordsText.hasLetterOrDigit(sub)) out += Span(tokenKey(sub), s, e)
            }
        }
        return out
    }

    private fun entryKeys(heard: String): List<String> {
        val cleaned = WordsText.line(heard)
        if (cleaned.isEmpty()) return emptyList()
        val list = spans(cleaned)
        if (list.isEmpty()) return emptyList()
        return list.map { it.key }
    }

    private fun matchCase(write: String, like: String): String {
        val letters = like.filter(Char::isLetter)
        if (letters.length >= 2 && letters == letters.uppercase(Locale.ROOT) && letters != letters.lowercase(Locale.ROOT))
            return write.uppercase(Locale.ROOT)
        if (write.any(Char::isUpperCase)) return write
        val first = like.firstOrNull(Char::isLetter)
        return if (first?.isUpperCase() == true) write.replaceFirstChar { it.uppercase(Locale.ROOT) } else write
    }

    /** Writes each entry's output in place of its heard words, whole tokens only, following the original's case
     * unless the output has capitals of its own. */
    fun apply(entries: List<WordReplacement>, text: String): String {
        if (entries.isEmpty() || text.isEmpty()) return text
        val table = LinkedHashMap<List<String>, String>()
        for (entry in entries) {
            val cleaned = WordsText.line(entry.heard)
            val trailingDot = cleaned.endsWith('.') && !cleaned.endsWith("..")
            val baseKeys = entryKeys(cleaned)
            val keys = if (trailingDot && baseKeys.isNotEmpty()) baseKeys.dropLast(1) + (baseKeys.last() + ".") else baseKeys
            if (keys.isEmpty() || keys.size > maxWords || WordsText.blank(entry.write) || table.containsKey(keys)) continue
            table[keys] = entry.write
        }
        if (table.isEmpty()) return text
        val longest = table.keys.maxOf { it.size }
        val tokens = spans(text)
        if (tokens.isEmpty()) return text
        val out = StringBuilder(text.length)
        var copied = 0
        var index = 0
        while (index < tokens.size) {
            var matched = 0
            for (count in minOf(longest, tokens.size - index) downTo 1) {
                val window = tokens.subList(index, index + count)
                val joined = (1 until window.size).all { n ->
                    val gap = text.substring(window[n - 1].end, window[n].start)
                    gap.isNotEmpty() && gap.all { it == ' ' || it == '\t' }
                }
                if (!joined) continue
                val start = window.first().start
                var end = window.last().end
                if (end < text.length && DictationText.isMark(text[end])) continue
                val baseKeys = window.map { it.key }
                val hasDot = end < text.length && text[end] == '.' &&
                    (end + 1 >= text.length || (!text[end + 1].isLetterOrDigit() && text[end + 1] != '.'))
                val dottedWrite = if (hasDot) table[baseKeys.dropLast(1) + (baseKeys.last() + ".")] else null
                val write = dottedWrite ?: table[baseKeys] ?: continue
                if (dottedWrite != null) end++
                out.append(text, copied, start)
                out.append(matchCase(write, text.substring(start, end)))
                copied = end
                matched = count
                break
            }
            index += maxOf(1, matched)
        }
        return out.append(text, copied, text.length).toString()
    }

    /** Learned fixes for heard words a Word replacement already has: the person's own entry wins. */
    fun without(fixes: List<DictationFix>, entries: List<WordReplacement>): List<DictationFix> {
        if (entries.isEmpty()) return fixes
        val heard = entries.mapNotNullTo(HashSet()) { entry ->
            val keys = entryKeys(entry.heard)
            val plain = DictationText.words(entry.heard).map { DictationText.key(it.text) }
            if (keys.isNotEmpty() && keys == plain) plain.joinToString(" ") else null
        }
        return fixes.filter { DictationText.phraseKey(it.heard) !in heard }
    }
}
