package ly.anoma.hex.keyboard

import android.annotation.SuppressLint
import android.content.Context
import android.content.res.Configuration
import android.view.View

/** Labs › Keyboard › Split keyboard when unfolded (#4636), as iPhone Hex's on the unfolded Duo (#2105): on a screen
 * whose smallest width is a tablet's (an unfolded foldable, a tablet) the rows split into two halves at the sides with
 * nothing in the middle. Every row splits at its middle: a key wholly on one side stays there, and a key across the
 * middle (row 2's g and row 3's v in QWERTY, the space bar) is drawn on both halves. Folded, the cover screen is
 * narrower than [MIN_WIDTH_DP] and the keys are joined as before. */
internal object SplitKeys {
    /** Android's own tablet width: an unfolded foldable's inner screen is wider, its cover screen narrower. */
    const val MIN_WIDTH_DP = 600
    /** About the key pitch the halves get, wider than a phone's 41 dp as iPhone Hex's split is wider than its keys. */
    const val CELL_DP = 50f
    /** The least the right half moves right, in cells: a key on both halves still leaves 1.5 cells empty between them. */
    const val MIN_SHIFT = 2.5f
    /** How far past the middle a key on both halves reaches on each, in cells: a whole key for g and v. */
    const val REACH = 0.5f
    private const val EPS = 1e-3f

    fun applies(config: Configuration) = config.smallestScreenWidthDp >= MIN_WIDTH_DP

    /** The cells across every split row of a keyboard [widthDp] wide whose rows have at most [columns] cells. */
    fun total(widthDp: Float, columns: Float): Float = maxOf(maxOf(columns, 10f) + MIN_SHIFT, widthDp / CELL_DP)

    /** Where a key on a joined row of [columns] cells, at [start] for [width] cells, goes on a split row of [total]
     * cells: one span on its side, or one on each half for a key across the middle. With [twin] false such a key goes
     * on the side its centre is on instead. A right-half span starts [total] - [columns] cells further right. */
    fun spans(start: Float, width: Float, columns: Float, total: Float, twin: Boolean = true): List<Span> {
        val mid = columns / 2; val end = start + width; val shift = total - columns
        return when {
            end <= mid + EPS -> listOf(Span(start, width, 0f))
            start >= mid - EPS -> listOf(Span(start + shift, width, shift))
            !twin -> if (start + width / 2 <= mid + EPS) listOf(Span(start, width, 0f)) else listOf(Span(start + shift, width, shift))
            else -> {
                val left = minOf(end, mid + REACH); val right = maxOf(start, mid - REACH)
                listOf(Span(start, left - start, 0f), Span(right + shift, end - right, shift))
            }
        }
    }

    /** The empty middle of a split row whose keys are [spans]: from the left half's end to the right half's start. */
    fun middle(spans: List<Span>): Span? {
        val leftEnd = spans.filter { it.shift == 0f }.maxOfOrNull { it.start + it.width } ?: return null
        val rightStart = spans.filter { it.shift != 0f }.minOfOrNull { it.start } ?: return null
        return if (rightStart > leftEnd + EPS) Span(leftEnd, rightStart - leftEnd, 0f) else null
    }

    /** A point [cells] from a split row's start, in the joined row's cells the typing model and swipes read: the left
     * half as drawn, the right half moved back by the split, and the empty middle at the row's middle. A key on both
     * halves then reads as the one key, and a swipe across the middle goes straight on. */
    fun joined(cells: Double, columns: Float, total: Float): Double {
        val mid = columns / 2.0; val shift = (total - columns).toDouble()
        return when {
            cells <= mid -> cells
            cells >= mid + shift -> cells - shift
            else -> mid
        }
    }

    /** The empty middle: it takes the touches there, so they type nothing, as iPhone Hex's split does. */
    @SuppressLint("ClickableViewAccessibility")
    fun middleView(context: Context) = View(context).apply {
        importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_NO
        setOnTouchListener { _, _ -> true }
    }

    /** A key's place on a split row, in cells, and how far right of the joined row it was moved. */
    data class Span(val start: Float, val width: Float, val shift: Float)
}
