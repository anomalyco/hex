package ly.anoma.hex.keyboard

/** Labs › Keyboard › Korean layout: standard two-set (두벌식) Hangul composition, as iPhone Hex's Korean keyboard
 * composes it (#2339). The jamo typed since the last commit go in ([type]) and the text the field shows comes out,
 * one precomposed syllable per initial and vowel. A run is the jamo between commit points (space, a mark, Enter, a
 * page or field change, the cursor moving); [backspace] takes the last jamo back, so a compound vowel or final
 * splits one step at a time and 한 becomes 하, then ㅎ, then nothing. The keyboard keeps the run as the editor's
 * composing text ([KeyboardEngine]). */
internal class HangulComposer {
    private val typed = ArrayList<Char>()

    /** What the run reads as now. */
    var text = ""
        private set

    val isEmpty get() = typed.isEmpty()

    /** Adds a compatibility jamo and returns the run's new text; anything else changes nothing. */
    fun type(jamo: Char): String {
        if (!isJamo(jamo)) return text
        typed += jamo
        text = compose(typed)
        return text
    }

    /** Takes the last jamo back and returns the run's new text, or null when there was nothing to take back. */
    fun backspace(): String? {
        if (typed.isEmpty()) return null
        typed.removeAt(typed.lastIndex)
        text = compose(typed)
        return text
    }

    /** The run is in the field as text: the next jamo starts a new syllable. */
    fun reset() { typed.clear(); text = "" }

    private class Syllable(var initial: Char? = null, var medial: Char? = null, var final: Char? = null)

    companion object {
        /** The nineteen initial consonants, in Unicode's order (the five doubled ones on shift). */
        private const val INITIALS = "ㄱㄲㄴㄷㄸㄹㅁㅂㅃㅅㅆㅇㅈㅉㅊㅋㅌㅍㅎ"
        /** The twenty-one vowels in Unicode's order, compound ones included. */
        private const val MEDIALS = "ㅏㅐㅑㅒㅓㅔㅕㅖㅗㅘㅙㅚㅛㅜㅝㅞㅟㅠㅡㅢㅣ"
        /** The finals in Unicode's order after "none" (index 0): ㄸ ㅃ ㅉ are initials only. */
        private const val FINALS = "ㄱㄲㄳㄴㄵㄶㄷㄹㄺㄻㄼㄽㄾㄿㅀㅁㅂㅄㅅㅆㅇㅈㅊㅋㅌㅍㅎ"

        private val compoundVowels = mapOf(
            "ㅗㅏ" to 'ㅘ', "ㅗㅐ" to 'ㅙ', "ㅗㅣ" to 'ㅚ', "ㅜㅓ" to 'ㅝ', "ㅜㅔ" to 'ㅞ', "ㅜㅣ" to 'ㅟ', "ㅡㅣ" to 'ㅢ',
        )
        private val compoundFinals = mapOf(
            "ㄱㅅ" to 'ㄳ', "ㄴㅈ" to 'ㄵ', "ㄴㅎ" to 'ㄶ', "ㄹㄱ" to 'ㄺ', "ㄹㅁ" to 'ㄻ', "ㄹㅂ" to 'ㄼ',
            "ㄹㅅ" to 'ㄽ', "ㄹㅌ" to 'ㄾ', "ㄹㅍ" to 'ㄿ', "ㄹㅎ" to 'ㅀ', "ㅂㅅ" to 'ㅄ',
        )
        /** A compound final's halves: the first stays, the second starts the next syllable before a vowel. */
        private val finalHalves = compoundFinals.entries.associate { (pair, final) -> final to (pair[0] to pair[1]) }

        /** A letter key's shifted jamo, as Apple's Korean keyboard draws it: the five doubled consonants and ㅒ ㅖ. */
        fun shifted(c: Char): Char = when (c) {
            'ㅂ' -> 'ㅃ'; 'ㅈ' -> 'ㅉ'; 'ㄷ' -> 'ㄸ'; 'ㄱ' -> 'ㄲ'; 'ㅅ' -> 'ㅆ'; 'ㅐ' -> 'ㅒ'; 'ㅔ' -> 'ㅖ'
            else -> c
        }

        /** Whether [c] is a jamo a key may type: an initial consonant or a vowel. */
        fun isJamo(c: Char) = c in INITIALS || c in MEDIALS

        /** Composes a run left to right, as 두벌식 does: a consonant after an initial and a vowel becomes its final or
         * joins a compound one (ㄹ then ㄱ is ㄺ), and otherwise starts a new syllable; a vowel after an initial makes a
         * syllable, after a vowel a compound one (ㅗ then ㅏ is ㅘ) or a vowel of its own, and after a final takes that
         * final (a compound one's second half) as its initial (한 then ㅏ is 하나, 닭 then ㅏ is 달가); a lone consonant
         * or vowel stays its compatibility jamo. */
        fun compose(jamo: List<Char>): String {
            val out = StringBuilder()
            var current: Syllable? = null
            for (c in jamo) {
                val s = current
                if (c in MEDIALS) {
                    val compound = s?.medial?.let { compoundVowels["$it$c"] }
                    when {
                        s == null -> current = Syllable(medial = c)
                        s.medial == null -> s.medial = c
                        s.final == null && compound != null -> s.medial = compound
                        s.final != null -> {
                            val final = s.final!!
                            val halves = finalHalves[final]
                            s.final = halves?.first
                            out.append(render(s))
                            current = Syllable(initial = halves?.second ?: final, medial = c)
                        }
                        else -> { out.append(render(s)); current = Syllable(medial = c) }
                    }
                } else {
                    val compound = s?.final?.let { compoundFinals["$it$c"] }
                    when {
                        s == null -> current = Syllable(initial = c)
                        // A lone initial or vowel can't take a final.
                        s.initial == null || s.medial == null -> { out.append(render(s)); current = Syllable(initial = c) }
                        s.final == null && c in FINALS -> s.final = c
                        compound != null -> s.final = compound
                        else -> { out.append(render(s)); current = Syllable(initial = c) }
                    }
                }
            }
            current?.let { out.append(render(it)) }
            return out.toString()
        }

        /** One syllable as Unicode writes it, 0xAC00 + (initial × 21 + medial) × 28 + final, or a lone jamo. */
        private fun render(s: Syllable): String {
            val initial = s.initial; val medial = s.medial
            if (initial != null && medial != null) {
                val t = s.final?.let { FINALS.indexOf(it) + 1 } ?: 0
                return (0xAC00 + (INITIALS.indexOf(initial) * 21 + MEDIALS.indexOf(medial)) * 28 + t).toChar().toString()
            }
            return (initial ?: medial ?: s.final)?.toString().orEmpty()
        }
    }
}
