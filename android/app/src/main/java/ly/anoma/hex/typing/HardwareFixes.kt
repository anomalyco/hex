package ly.anoma.hex.typing

/**
 * Labs › Keyboard › Hardware keyboard: what space or a closing mark does to a word typed on a physical keyboard, where
 * no tap says which key was meant ([TypingWord.hardwareLetter]).
 *
 * A word any of the lists has is left exactly as typed: only a spelling no dictionary knows is corrected, and only to
 * a word one edit away — a letter swapped with its neighbour, typed for another, left out or doubled ("teh", "woudl"
 * and "recieve" never get here: [englishFixes] has them) — when the word list and the word before make it clearly
 * likelier than the letters as typed. Backspace puts what was typed back, as it does after any correction.
 */
internal object HardwareFixes {
    /** Shorter than this is a shorthand, a pair of initials or a name's leftover ("ok", "vr"): never changed. */
    const val SHORTEST = 3
    /** Longer than this is a code or a compound of your own, and the word the keys read stops at 32. */
    const val LONGEST = 24
    /** The word model's weight on the word before, as the tap decoder puts it. */
    private const val LM_WEIGHT = 1.5
    /** What one edit costs against the word list, in nats: a candidate must be e^3.5, about 33 times, likelier. */
    private const val EDIT_COST = 3.5
    /** How much likelier than the letters as typed a candidate must be after its edit's cost. */
    private const val MARGIN = 2.0
    /** What a spelling no list has costs, as [SpatialDecoder] reads a word nothing knows. */
    private const val UNKNOWN_COST = 22.0
    /** One of your own words scores as a moderately common one, as the decoder scores it. */
    private const val USER_WORD_COST = 11.0

    /** What [typed] should become, or null to leave it exactly as typed. [typed] is the word as typed, lowercased
     * (the model's spellings are lowercase; casing comes back in [TypingWord]); [before] is the text before it, so the
     * word before can say which of two candidates was meant; [blocked] is a correction turned down before. */
    fun fix(model: TypingModel, personal: PersonalWords?, typed: String, before: String?, swears: Boolean,
            blocked: (String) -> Boolean = { false }): String? {
        if (typed.length !in SHORTEST..LONGEST || typed.any { !it.isLetter() }) return null
        // A spelling a dictionary, a list or your own words has is what was meant: never changed.
        if (model.index(typed) >= 0 || model.known(typed) || (personal?.index(typed) ?: -1) >= 0) return null
        val previous = model.context(before.orEmpty())
        // A word that must never be suggested is never corrected into or out of.
        if (model.neverSuggest.blocks(typed, swears, previous)) return null
        val letters = (1..model.alphabet).mapNotNull { model.character(it).takeIf(Char::isLetter) }
        var best: String? = null
        var bestCost = Double.MAX_VALUE
        for (candidate in candidates(typed, letters)) {
            if (candidate.length < 2 || candidate == typed || blocked(candidate)) continue
            val index = model.index(candidate)
            val own = personal?.index(candidate) ?: -1
            if (index < 0 && own < 0 && !model.known(candidate)) continue
            if (model.neverSuggest.blocks(candidate, swears, previous) && personal?.owns(candidate) != true) continue
            val cost = when {
                own >= 0 -> USER_WORD_COST * LM_WEIGHT
                index >= 0 -> model.languageCost(previous, index) * LM_WEIGHT
                else -> (model.validCost(candidate) ?: continue) * LM_WEIGHT
            } + EDIT_COST
            if (cost < bestCost) { bestCost = cost; best = candidate }
        }
        val typedCost = UNKNOWN_COST * LM_WEIGHT
        return best?.takeIf { bestCost <= typedCost - MARGIN }
    }

    /** Every spelling one edit from [typed], the first letter kept: a letter and its neighbour swapped (the first two
     * too, "hwat" is "what"), one left out, one typed for another, and one left out between or after the others
     * ("helo" -> "hello"). The first letter is typed as deliberately as the rest, so it is never changed for another —
     * a word starting with another letter is a different word, not this one misspelled ("alot" is no "lot"). */
    private fun candidates(typed: String, letters: List<Char>): Set<String> {
        val out = LinkedHashSet<String>(letters.size * (typed.length * 2 + 1) + typed.length)
        for (i in typed.indices) {
            if (i + 1 < typed.length && typed[i] != typed[i + 1])
                out += typed.substring(0, i) + typed[i + 1] + typed[i] + typed.substring(i + 2)
            if (i == 0) continue
            out += typed.removeRange(i, i + 1)
            for (c in letters) if (c != typed[i]) {
                out += typed.substring(0, i) + c + typed.substring(i + 1)
                out += typed.substring(0, i) + c + typed.substring(i)
            }
        }
        for (c in letters) out += typed + c
        return out
    }
}
