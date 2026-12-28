package ly.anoma.hex.speech

/** Labs › Dictation › Words in the field (#4615): the names, acronyms and technical terms in the text around the cursor
 * and the selection, as recognition hints for the one dictation that starts there. Android's take on desktop Hex's
 * Words on screen (`src/dictation/screen_vocabulary.rs`), with the same idea of a term, read only from the field being
 * dictated into. Pure, so the rules are unit tested; nothing here keeps, saves or logs the text or the terms. */
internal object FieldWords {
    /** Most terms one dictation adds, after the custom words: Whisper's prompt stays short. */
    const val MAX_TERMS = 8
    /** How much of the field is read on each side of the cursor (or the selection), in characters. */
    const val BEFORE = 1000
    const val AFTER = 1000
    private const val MIN_CHARS = 3
    private const val MAX_CHARS = 32
    private const val MIN_ACRONYM = 2
    private const val MAX_ACRONYM = 6
    /** Words capitalized as labels or greetings rather than as names, and chat's all-caps words. */
    private val STOPLIST = setOf(
        "recent", "settings", "search", "home", "file", "edit", "view", "window", "help", "new", "open", "save", "close",
        "share", "more", "today", "tomorrow", "yesterday", "reply", "send", "sent", "delivered", "read", "seen",
        "info", "debug", "error", "warn", "todo", "fixme", "note", "trace",
        "ok", "okay", "lol", "omg", "btw", "imo", "imho", "tbh", "idk", "thx", "pls", "plz", "asap", "fyi", "brb", "afk",
        "the", "and", "but", "for", "you", "not", "yes", "hey", "thanks", "sure", "this", "that", "what", "when",
        "where", "why", "how", "who", "then", "also", "just", "well", "here", "there", "our", "your", "his", "her",
        "they", "she", "its", "was", "are", "has", "had", "can", "will", "did", "does",
    )

    /** Whether a field may be read: a word field (never a password, PIN, email or number field), whose text Hex can
     * read (not a terminal's), and that hasn't asked not to be learned from (an incognito tab). */
    fun allowed(secure: Boolean, words: Boolean, keyEvents: Boolean, learns: Boolean) =
        !secure && words && !keyEvents && learns

    /** The field's text as one string: what is before the cursor, the selection and what is after it. A side read to
     * its limit can start or end in the middle of a word, which is dropped rather than hinted as a fragment. */
    fun around(before: String?, selected: String?, after: String?): String {
        val head = before.orEmpty().let { if (it.length >= BEFORE) it.dropWhile { c -> !c.isWhitespace() } else it }
        val tail = after.orEmpty().let { if (it.length >= AFTER) it.dropLastWhile { c -> !c.isWhitespace() } else it }
        return head + selected.orEmpty() + tail
    }

    /** The terms in [text] that look like names or technical terms, most frequent first and then in order of first
     * appearance, each once (whatever its case), never one already in [known], at most [MAX_TERMS]. Without [capitals]
     * (German, which capitalizes every noun) a capital alone never makes a term; inner capitals, acronyms and letters
     * with digits still do. */
    fun extract(text: String, known: List<String> = emptyList(), capitals: Boolean = true): List<String> {
        val skip = known.mapTo(HashSet()) { it.lowercase() }
        val counts = LinkedHashMap<String, Pair<String, Int>>()
        for (token in tokens(text)) {
            val key = token.text.lowercase()
            if (key in skip || !isTerm(token, capitals)) continue
            val seen = counts[key]
            counts[key] = if (seen == null) token.text to 1 else seen.first to seen.second + 1
        }
        // A stable sort keeps first appearance among equal counts.
        return counts.values.sortedByDescending { it.second }.take(MAX_TERMS).map { it.first }
    }

    private class Token(val text: String, val sentenceStart: Boolean)

    /** Runs of letters and digits, joined by an inner '.', '-' or '_' (gpt-4o, Node.js, snake_case), which are
     * trimmed from a run's ends. */
    private fun tokens(text: String): List<Token> {
        val tokens = ArrayList<Token>()
        var start = -1
        fun push(end: Int) {
            var s = start
            var e = end
            while (s < e && text[s] in JOINERS) s++
            while (e > s && text[e - 1] in JOINERS) e--
            if (s < e) tokens += Token(text.substring(s, e), sentenceStart(text, s))
            start = -1
        }
        for (i in text.indices) {
            val c = text[i]
            if (c.isLetterOrDigit() || (c in JOINERS && start >= 0)) {
                if (start < 0) start = i
            } else if (start >= 0) push(i)
        }
        if (start >= 0) push(text.length)
        return tokens
    }

    private val JOINERS = setOf('.', '-', '_')

    private fun sentenceStart(text: String, start: Int): Boolean {
        for (i in start - 1 downTo 0) {
            val c = text[i]
            if (c == '\n' || c == '\r') return true
            if (c.isWhitespace() || c in OPENERS) continue
            return c in ENDS
        }
        return true
    }

    private val OPENERS = setOf('"', '\'', '“', '‘', '(', '[', '«', '¿', '¡')
    private val ENDS = setOf('.', '!', '?', '。', '！', '？', ':')

    private fun acronym(text: String) =
        text.length in MIN_ACRONYM..MAX_ACRONYM && text.all { it.isLetter() && it.isUpperCase() }

    private fun isTerm(token: Token, capitals: Boolean): Boolean {
        val text = token.text
        val isAcronym = acronym(text)
        if (text.length !in (if (isAcronym) MIN_ACRONYM else MIN_CHARS)..MAX_CHARS) return false
        if (text.lowercase() in STOPLIST) return false
        val letters = text.count { it.isLetter() }
        if (letters == 0) return false
        // Y700, gpt4o, Qwen3, ES2015; never a measurement, ordinal or time (100ms, 2nd, 10am) or a hash.
        if (text.any { it.isDigit() }) return plausibleDigits(text)
        if (isAcronym) return true
        val upper = text.count { it.isUpperCase() }
        // WARNING, CHANGELOG: shouted, not an acronym.
        if (upper == letters) return false
        // PostgreSQL, OpenCode, iPhone.
        if (text.drop(1).any { it.isUpperCase() }) return true
        // Ghidra, away from the start of a sentence.
        return capitals && text[0].isUpperCase() && !token.sentenceStart
    }

    private val MEASURE = Regex("""\d+([.,]\d+)?[a-zA-Z]{1,3}""")

    private fun plausibleDigits(text: String): Boolean {
        if (MEASURE.matches(text)) return false
        // A long run of letters and digits mixed is an ID or a hash, not something said.
        if (text.length > 12) return false
        return text.first().isLetter()
    }
}
