package ly.anoma.hex.keyboard

/** Add only the separators missing at the cursor (or on either side of a selection). Chinese and Japanese set their
 * characters and full-width marks (。，「」) without spaces, so none goes in between two such characters or beside a
 * full-width mark ([joinsWithoutSpace]); a Latin word or number next to Chinese keeps its space, as on desktop. */
internal fun insertion(transcript: String, before: Char?, after: Char?): String {
    val words = transcript.trim()
    if (words.isEmpty()) return ""
    val opening = "([{“‘"
    val closing = ".,!?:;)]}”’"
    val left = before != null && !before.isWhitespace() && before !in opening && words.first() !in closing &&
        !joinsWithoutSpace(before, words.first())
    val right = after != null && !after.isWhitespace() && after !in closing && words.last() !in opening &&
        !joinsWithoutSpace(words.last(), after)
    return (if (left) " " else "") + words + (if (right) " " else "")
}

/** Desktop's cjk_join_space with its default spacing on: no space when either side is CJK or full-width punctuation, or
 * both are ideographs or kana. Anything else (Han beside a Latin letter or digit included) takes the Latin rule. */
internal fun joinsWithoutSpace(previous: Char, next: Char): Boolean =
    widePunctuation(previous) || widePunctuation(next) || (spaceless(previous) && spaceless(next))

/** CJK ideographs and kana, desktop's is_han and is_kana ranges in the Basic Multilingual Plane. */
private fun spaceless(c: Char): Boolean = when (c.code) {
    in 0x3400..0x4DBF, in 0x4E00..0x9FFF, in 0xF900..0xFAFF, in 0x3040..0x30FF, in 0x31F0..0x31FF -> true
    else -> widePunctuation(c)
}

/** CJK and full-width punctuation (。，、？！：；「」（）), desktop's is_wide_punctuation ranges. */
private fun widePunctuation(c: Char): Boolean = when (c.code) {
    in 0x3000..0x303F, in 0xFF01..0xFF0F, in 0xFF1A..0xFF20, in 0xFF3B..0xFF40, in 0xFF5B..0xFF65 -> true
    else -> false
}

/** A dictation going in at the cursor: [insertion]'s spacing around [before], and, when it starts a line
 * below a signed dictation ([standalone]), the line break that puts it there. Its spacing treats that
 * line break as the previous character, so it adds no space in front; the trailing space is unchanged. */
internal fun dictationInsertion(transcript: String, before: String?, after: Char?, standalone: Boolean): String {
    val spaced = insertion(transcript, if (standalone) '\n' else before?.lastOrNull(), after)
    return if (spaced.isEmpty() || !standalone) spaced else "\n$spaced"
}

/** The field a dictation's text may go into. Every start Hex gets is a new number, a restart included: a browser, a
 * WebView or a Compose screen moves between its inputs by restarting the same view, with the same package, field ID and
 * often the same EditorInfo, so a restart can't be told from another field. The field finishing retires its number.
 * A dictation keeps the number it was spoken in, and its text goes in only while that number is current, the editor is
 * connected and the field isn't a password one, whether or not the keyboard shows: an app hiding the keyboard keeps its
 * field (no start comes), so the text lands where it was spoken, and never in another field or app. */
internal class DictationField {
    var current = 0
        private set
    private var live = false
    /** The app of each recent field number, for a dictation whose field went away (its text is offered only there). */
    private val apps = LinkedHashMap<Int, String?>()

    fun started(app: String? = null, sameField: Boolean = false) {
        if (live && sameField) {
            apps[current] = app
            return
        }
        current++; live = true
        apps[current] = app
        if (apps.size > RECENT) apps.remove(apps.keys.first())
    }

    /** The app field [number] was in, while it is recent. */
    fun appOf(number: Int) = apps[number]

    fun finished() { current++; live = false }

    /** Whether a text spoken in field [spokenIn] goes in now. */
    fun takes(spokenIn: Int, connected: Boolean, secure: Boolean) = live && spokenIn == current && connected && !secure

    companion object {
        private const val RECENT = 8

        /** Whether the strip offers a kept dictation from [keptApp] in a field of [app]: only in the same app, never in
         * a password field. */
        fun offersKept(keptApp: String?, app: String?, secure: Boolean) = keptApp != null && keptApp == app && !secure

        /** A hold on the Hex key that Android cancelled: the keyboard going away under the finger finishes the dictation,
         * as the hide itself does; a cancel with the keyboard still up discards it. */
        fun cancelledHoldFinishes(keyboardShown: Boolean) = !keyboardShown
    }
}
