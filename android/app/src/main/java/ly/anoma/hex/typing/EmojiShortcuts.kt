package ly.anoma.hex.typing

import java.util.Locale

/** Labs › Keyboard › Custom emoji shortcuts (#4441): words you gave your own emoji, in the order you chose them
 * ("yes" -> ✅, "no" -> 👎 ❌). While the word is typed whole, its emoji come first in the strip's emoji slots, ahead
 * of Emoji suggestions' own; the word stays as typed unless one is tapped. Kept in Hex's typing preferences as one
 * line per word, "word<TAB>emoji emoji", only the words and emoji you entered. */
internal class EmojiShortcuts private constructor(private val entries: LinkedHashMap<String, List<String>>) {
    /** The shortcuts in the order they were added: each word and its emoji in your order. */
    val all: List<Pair<String, List<String>>> get() = entries.map { it.key to it.value }
    val isEmpty get() = entries.isEmpty()

    /** [word]'s emoji, matched whole and case-insensitively, or an empty list. */
    fun match(word: String): List<String> = if (word.isEmpty()) emptyList() else entries[key(word)].orEmpty()

    /** These shortcuts with [word]'s set to [emoji], replacing the one at [replacing] (an edit, which may rename
     * the word) in its place; a new word goes last. Null when [word] isn't one word or [emoji] holds none. */
    fun with(word: String, emoji: String, replacing: String? = null): EmojiShortcuts? {
        val w = word(word) ?: return null
        val list = emoji(emoji).takeIf { it.isNotEmpty() } ?: return null
        val out = LinkedHashMap<String, List<String>>()
        val old = replacing?.let(::key)
        for ((k, v) in entries) when (k) {
            old -> out[w] = list
            w -> if (old == null) out[w] = list
            else -> out[k] = v
        }
        if (w !in out) out[w] = list
        return EmojiShortcuts(out)
    }

    /** These shortcuts without [word]'s. */
    fun without(word: String) = EmojiShortcuts(LinkedHashMap(entries).apply { remove(key(word)) })

    /** The saved form: one line per word, "word<TAB>emoji emoji". */
    fun encode(): String = entries.entries.joinToString("\n") { (w, e) -> w + "\t" + e.joinToString(" ") }

    companion object {
        /** The strip has three slots, so a word offers up to three emoji. */
        const val MAX_EMOJI = Suggestion.SLOTS
        const val MAX_WORD = 32
        const val MAX_WORDS = 200
        val EMPTY = EmojiShortcuts(LinkedHashMap())

        private fun key(word: String) = word.trim().lowercase(Locale.ROOT)

        /** [text] as a shortcut's word: one word of letters, digits and apostrophes, up to [MAX_WORD], lowercased;
         * else null. */
        fun word(text: String): String? {
            val w = key(text)
            return w.takeIf { it.isNotEmpty() && it.length <= MAX_WORD && it.all { c -> c.isLetterOrDigit() || c == '\'' || c == '\u2019' } }
        }

        /** The emoji in [text], in its order, each once and at most [MAX_EMOJI]; anything else (letters, spaces,
         * punctuation) is left out. */
        fun emoji(text: String): List<String> =
            clusters(text).filter(::isEmoji).distinct().take(MAX_EMOJI)

        /** Reads the saved form, skipping lines that aren't a word and emoji; the first line for a word wins. */
        fun decode(saved: String?): EmojiShortcuts {
            if (saved.isNullOrEmpty()) return EMPTY
            val out = LinkedHashMap<String, List<String>>()
            for (line in saved.lineSequence()) {
                if (out.size >= MAX_WORDS) break
                val tab = line.indexOf('\t')
                if (tab <= 0) continue
                val w = word(line.substring(0, tab)) ?: continue
                val e = emoji(line.substring(tab + 1))
                if (e.isNotEmpty()) out.putIfAbsent(w, e)
            }
            return EmojiShortcuts(out)
        }

        /** [text] cut into what draws as one character: a code point with the variation selectors, skin tones,
         * keycap mark and tags after it, joined through zero-width joiners, and flags as their two letters. */
        internal fun clusters(text: String): List<String> {
            val out = ArrayList<String>()
            val cps = text.codePoints().toArray()
            var i = 0
            while (i < cps.size) {
                val start = i
                val flag = isRegional(cps[i])
                i++
                if (flag && i < cps.size && isRegional(cps[i])) i++
                while (i < cps.size) {
                    val c = cps[i]
                    if (isExtend(c)) i++
                    else if (c == ZWJ && i + 1 < cps.size) i += 2
                    else break
                }
                out.add(String(cps, start, i - start))
            }
            return out
        }

        private const val ZWJ = 0x200D
        private fun isRegional(c: Int) = c in 0x1F1E6..0x1F1FF
        private fun isExtend(c: Int) = c == 0xFE0F || c == 0xFE0E || c == 0x20E3 || c in 0x1F3FB..0x1F3FF ||
            c in 0xE0020..0xE007F

        private fun isEmoji(cluster: String): Boolean {
            val first = cluster.codePointAt(0)
            if (isRegional(first)) return cluster.codePointCount(0, cluster.length) == 2
            if (cluster.codePoints().anyMatch { it == 0x20E3 }) return true
            if (Character.getType(first) == Character.OTHER_SYMBOL.toInt() && first >= 0x2000) return true
            return first >= 0x2000 && !Character.isLetterOrDigit(first) && cluster.codePoints().anyMatch { it == 0xFE0F }
        }
    }
}
