package ly.anoma.hex.keyboard

/** Labs › Keyboard › Korean layout: the two-set (두벌식) keys' jamo built into Hangul syllables, as iPhone Hex's
 * composer does (#2339). It holds the one syllable being typed; the engine keeps it as the editor's composing text.
 * A vowel after a final consonant takes that consonant into the next syllable (한 then ㅏ is 하나, 닭 then ㅗ is 달고),
 * compound vowels and finals join (ㅗ ㅏ is ㅘ, ㄹ ㄱ is ㄺ), and [pop] steps back one key at a time (한 → 하 → ㅎ). */
internal class HangulComposer {
    /** One syllable: its initial consonant, its vowel and its final consonant, each a compatibility jamo or null. */
    private data class Syllable(val initial: Char? = null, val vowel: Char? = null, val coda: Char? = null) {
        val text: String get() = when {
            initial != null && vowel != null -> {
                val code = 0xAC00 + (INITIALS.indexOf(initial) * 21 + VOWELS.indexOf(vowel)) * 28 +
                    (coda?.let { FINALS.indexOf(it) } ?: 0)
                code.toChar().toString()
            }
            else -> listOfNotNull(initial, vowel).joinToString("")
        }
    }

    /** What a key did: [done] is a syllable finished as text (empty when none), [composing] the one now being typed. */
    data class Step(val done: String, val composing: String)

    // Every state the syllable passed through, so Delete steps back one key at a time.
    private val history = ArrayList<Syllable>()
    private val current get() = history.lastOrNull() ?: Syllable()

    val isEmpty get() = history.isEmpty()
    /** The syllable being typed, or "" with none. */
    val text: String get() = if (history.isEmpty()) "" else current.text

    fun clear() = history.clear()

    /** [jamo] typed: it joins the syllable, or finishes it and starts the next. */
    fun type(jamo: Char): Step {
        val s = current
        if (jamo in VOWELS) {
            when {
                history.isEmpty() -> return start(Syllable(vowel = jamo))
                s.vowel == null -> return extend(s.copy(vowel = jamo))
                s.coda == null -> {
                    val joined = COMPOUND_VOWELS["${s.vowel}$jamo"]
                    return if (joined != null) extend(s.copy(vowel = joined)) else start(Syllable(vowel = jamo), s.text)
                }
                else -> {
                    // The final moves on: of a compound final only its second consonant does (닭 then ㅗ is 달고).
                    val split = COMPOUND_FINALS.entries.firstOrNull { it.value == s.coda }?.key
                    val kept = s.copy(coda = split?.get(0))
                    val moved = split?.get(1) ?: s.coda
                    history.clear()
                    history += Syllable(initial = moved)
                    history += Syllable(initial = moved, vowel = jamo)
                    return Step(kept.text, text)
                }
            }
        }
        when {
            history.isEmpty() -> return start(Syllable(initial = jamo))
            s.initial != null && s.vowel != null && s.coda == null && jamo in FINALS ->
                return extend(s.copy(coda = jamo))
            s.initial != null && s.vowel != null && s.coda != null -> {
                val joined = COMPOUND_FINALS["${s.coda}$jamo"]
                if (joined != null) return extend(s.copy(coda = joined))
            }
        }
        return start(Syllable(initial = jamo), s.text)
    }

    /** Delete: the last key typed into the syllable goes. Returns what is left ("" once nothing is). */
    fun pop(): String {
        if (history.isNotEmpty()) history.removeAt(history.lastIndex)
        return text
    }

    private fun start(next: Syllable, done: String = ""): Step {
        history.clear(); history += next
        return Step(done, text)
    }

    private fun extend(next: Syllable): Step {
        history += next
        return Step("", text)
    }

    companion object {
        /** The initial consonants in Unicode's syllable order. */
        private const val INITIALS = "ㄱㄲㄴㄷㄸㄹㅁㅂㅃㅅㅆㅇㅈㅉㅊㅋㅌㅍㅎ"
        /** The vowels in Unicode's syllable order (ㅏ U+314F to ㅣ U+3163). */
        private const val VOWELS = "ㅏㅐㅑㅒㅓㅔㅕㅖㅗㅘㅙㅚㅛㅜㅝㅞㅟㅠㅡㅢㅣ"
        /** The final consonants in Unicode's syllable order, after "none" at index 0. ㄸ, ㅃ and ㅉ are never finals. */
        private const val FINALS = " ㄱㄲㄳㄴㄵㄶㄷㄹㄺㄻㄼㄽㄾㄿㅀㅁㅂㅄㅅㅆㅇㅈㅊㅋㅌㅍㅎ"
        private val COMPOUND_VOWELS = mapOf(
            "ㅗㅏ" to 'ㅘ', "ㅗㅐ" to 'ㅙ', "ㅗㅣ" to 'ㅚ', "ㅜㅓ" to 'ㅝ', "ㅜㅔ" to 'ㅞ', "ㅜㅣ" to 'ㅟ', "ㅡㅣ" to 'ㅢ',
        )
        private val COMPOUND_FINALS = mapOf(
            "ㄱㅅ" to 'ㄳ', "ㄴㅈ" to 'ㄵ', "ㄴㅎ" to 'ㄶ', "ㄹㄱ" to 'ㄺ', "ㄹㅁ" to 'ㄻ', "ㄹㅂ" to 'ㄼ',
            "ㄹㅅ" to 'ㄽ', "ㄹㅌ" to 'ㄾ', "ㄹㅍ" to 'ㄿ', "ㄹㅎ" to 'ㅀ', "ㅂㅅ" to 'ㅄ',
        )

        /** Whether [text] is one jamo a two-set key types. */
        fun isJamo(text: String): Boolean = text.length == 1 && (text[0] in INITIALS || text[0] in VOWELS)
    }
}
