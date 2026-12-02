package ly.anoma.hex.typing

import java.text.Normalizer

/** Labs › Keyboard › Looser fast taps (#3232): a tap that comes quickly after the last key lands further from its key's
 * centre, so the decoder reads it with a wider spread. How fast a tap came is [fast], 0 at [SLOW_MS] or more since the
 * last key and 1 at [FAST_MS] or less; its spread is the drawn one times 1 + [gain] · fast ([loosening]), so its
 * spatial cost is divided by the square of that. [gain] tunes itself on this phone: an autocorrection undone on a
 * fast word lowers it ([undone]), a correction picked from the strip for a fast word raises it ([picked]), each step
 * weighted by how fast the word was typed, so slow typing never moves it. [save] keeps it after every change. A new one
 * is made for each field, so the first key in a field has no gap. */
internal class FastTaps(gain: Double, private val save: (Double) -> Unit = {}) {
    var gain = gain.coerceIn(0.0, MAX_GAIN)
        private set
    private var lastKey = -1L

    /** A key went in at [now] (ms): how fast it came after the last one, 0…1. The first key knows no gap: 0. */
    fun key(now: Long): Double {
        val gap = if (lastKey < 0 || now < lastKey) Double.POSITIVE_INFINITY else (now - lastKey).toDouble()
        lastKey = now
        return fast(gap)
    }
    /** The saved gain changed elsewhere (Delete what Hex learned, or the lab turned off reset it): use [saved]. */
    fun retune(saved: Double) {
        val next = saved.coerceIn(0.0, MAX_GAIN)
        if (kotlin.math.abs(next - gain) > 1e-6) gain = next
    }
    /** How much wider than the drawn spread a tap [fast] fast is read. */
    fun loosening(fast: Double) = 1 + gain * fast.coerceIn(0.0, 1.0)
    /** The autocorrection of [original] to [replacement], typed [speed] fast (its taps' mean [fast]), was undone: read
     * fast taps tighter, when the fix changed the letters ([corrects]); a capital, accent or apostrophe fix says
     * nothing of where the taps landed. */
    fun undone(original: String, replacement: String, speed: Double) {
        if (corrects(original, replacement)) step(-STEP * speed)
    }
    /** [picked] was chosen over [typed], typed [speed] fast: read fast taps looser, when it is a correction ([corrects]). */
    fun picked(typed: String, picked: String, speed: Double) {
        if (corrects(typed, picked)) step(STEP * speed)
    }
    private fun step(by: Double) {
        if (by == 0.0) return
        val next = (gain + by).coerceIn(0.0, MAX_GAIN)
        if (next != gain) { gain = next; save(next) }
    }

    companion object {
        const val SLOW_MS = 350.0
        const val FAST_MS = 110.0
        const val MAX_GAIN = .8
        /** Where [gain] starts before anything has tuned it: fast taps read with 1.2× the spread. */
        const val START_GAIN = .2
        const val STEP = .04
        fun fast(gapMs: Double): Double = ((SLOW_MS - gapMs) / (SLOW_MS - FAST_MS)).coerceIn(0.0, 1.0)

        /** Whether picking [picked] over what was typed, [typed], corrects its letters: not the same letters with
         * other capitals, accents or apostrophes ("mary" → "Mary", "diro" → "dirò", "ill" → "I'll"), not a
         * completion that starts with them ("keyb" → "keyboard"), and not an emoji. */
        fun corrects(typed: String, picked: String): Boolean {
            val a = letters(typed); val b = letters(picked)
            return a.isNotEmpty() && b.isNotEmpty() && !b.startsWith(a)
        }
        private fun letters(s: String) =
            Normalizer.normalize(s.lowercase(), Normalizer.Form.NFD).filter { it.isLetter() }
    }
}
