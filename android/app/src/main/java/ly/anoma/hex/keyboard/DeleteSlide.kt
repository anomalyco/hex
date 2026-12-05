package ly.anoma.hex.keyboard

/** A slide left from delete, as on Gboard (black box, Pixel 8 emulator, API 36): past [start] the
 * word before the cursor is selected, one more every [step]; sliding back selects fewer, and lifting
 * deletes what is selected, or nothing. A press that moved more than [cancel] left types no delete. */
internal class DeleteGesture(private val start: Float, private val step: Float, private val cancel: Float, private val stillSlop: Float) {
    private var originX = 0f
    private var farthest = 0f
    private var moved = 0f
    fun down(x: Float) { originX = x; farthest = 0f; moved = 0f }
    /** How many words the finger asks for now. */
    fun move(x: Float): Int {
        val distance = originX - x
        farthest = maxOf(farthest, distance)
        moved = maxOf(moved, kotlin.math.abs(distance))
        return if (distance < start) 0 else ((distance - start) / step).toInt() + 1
    }
    /** Held still enough to repeat (Gboard stops repeating once the finger moves). */
    val still get() = moved < stillSlop
    /** Lifted without selecting: whether it still counts as a tap on delete. */
    val tap get() = farthest < cancel
}

/** Selects whole words back from the cursor while a delete slide runs. Words are what Option-Delete
 * takes on a Mac: the spaces and punctuation before the cursor go with the word in front of them. */
internal class DeleteSlide(private val target: KeyboardTextTarget, cursor: Int, before: String) {
    private val anchor = maxOf(0, cursor, before.length)
    private val lengths = wordLengths(before)
    var words = 0
        private set

    /** Selects [count] words back from the cursor; true when the number of selected words changed. */
    fun select(count: Int): Boolean {
        val next = count.coerceIn(0, lengths.size)
        if (next == words) return false
        words = next
        val from = if (next == 0) anchor else (anchor - lengths[next - 1]).coerceIn(0, anchor)
        target.setSelection(from, anchor)
        return true
    }

    companion object {
        /** The UTF-16 length of the last character of [before] as people see it (a grapheme cluster). */
        fun lastCharacter(before: String): Int {
            if (before.isEmpty()) return 0
            val it = java.text.BreakIterator.getCharacterInstance().apply { setText(before) }
            return before.length - it.preceding(before.length)
        }
        /** Cumulative UTF-16 lengths of the last words of [before], nearest first. */
        fun wordLengths(before: String): IntArray {
            val out = ArrayList<Int>()
            var i = before.length
            while (i > 0) {
                while (i > 0 && !isWordCharacter(before, i)) i = previous(before, i)
                while (i > 0 && isWordCharacter(before, i)) i = previous(before, i)
                out.add(before.length - i)
            }
            return out.toIntArray()
        }
        private fun previous(text: String, i: Int) = if (i >= 2 && Character.isLowSurrogate(text[i - 1]) && Character.isHighSurrogate(text[i - 2])) i - 2 else i - 1
        /** Letters, digits, emoji and the apostrophe inside "don't" belong to a word. */
        private fun isWordCharacter(text: String, end: Int): Boolean {
            val c = text.codePointBefore(end)
            return Character.isLetterOrDigit(c) || c == '_'.code || c == '\''.code || c == '’'.code ||
                Character.getType(c) == Character.OTHER_SYMBOL.toInt() || Character.getType(c) == Character.NON_SPACING_MARK.toInt()
        }
    }
}

/** Labs › Keyboard › Delete words when held, as SwiftKey's held delete: after the usual hold
 * ([KeyboardMetrics.DELETE_REPEAT_DELAY]) the word before the cursor goes at once, then one more word after the
 * initial delay ([FIRST_GAP] ms by default), each next gap the acceleration ([SPEEDUP]% by default) shorter than the
 * one before, never under [SHORTEST_GAP] ms: 500, 400, 320, 256… ms. Both are the lab's sliders (#3032). A word is
 * what a delete slide takes ([DeleteSlide.wordLengths]). */
internal object HeldDeleteWords {
    const val FIRST_GAP = 500
    const val DELAY_MIN = 200
    const val DELAY_MAX = 1000
    const val DELAY_STEP = 50
    const val SPEEDUP = 20
    const val SPEEDUP_MIN = 0
    const val SPEEDUP_MAX = 50
    const val SPEEDUP_STEP = 5
    const val SHORTEST_GAP = 90L

    fun clampDelay(ms: Int) = ms.coerceIn(DELAY_MIN, DELAY_MAX)
    fun clampSpeedup(percent: Int) = percent.coerceIn(SPEEDUP_MIN, SPEEDUP_MAX)
    /** The gap before the word after one that waited [gap] ms, each [speedup]% shorter. */
    fun next(gap: Long, speedup: Int = SPEEDUP): Long =
        maxOf(SHORTEST_GAP, Math.round(gap * (1 - clampSpeedup(speedup) / 100.0)))
}
