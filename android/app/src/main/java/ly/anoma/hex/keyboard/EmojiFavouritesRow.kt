package ly.anoma.hex.keyboard

import android.content.Context
import android.view.Gravity
import android.view.View
import android.widget.HorizontalScrollView
import android.widget.LinearLayout
import android.widget.TextView
import ly.anoma.hex.R
import kotlin.math.roundToInt

/** Labs › Keyboard › Emoji favourites' row ([EmojiFavourites]): the pinned emoji first, a rule, then the ones you use
 * most, in one line above the picker's grid. A tap types one; a hold pins it, or unpins a pinned one. */
internal class EmojiFavouritesRow(context: Context, private val quiet: Int) : HorizontalScrollView(context) {
    private val line = LinearLayout(context).apply {
        orientation = LinearLayout.HORIZONTAL
        gravity = Gravity.CENTER_VERTICAL
    }
    var onPick: (String) -> Unit = {}
    var onToggle: (String) -> Unit = {}
    /** Whether the row has anything to offer: it keeps its chips while the search hides it. */
    var shown = false
        private set
    private fun dp(value: Int) = (value * resources.displayMetrics.density).roundToInt()

    init {
        isHorizontalScrollBarEnabled = false
        isFillViewport = false
        clipToPadding = false
        setPadding(dp(4), 0, dp(4), 0)
        addView(line, LayoutParams(LayoutParams.WRAP_CONTENT, LayoutParams.MATCH_PARENT))
    }

    /** Draws [chips], or hides the row when there is nothing to offer: no pins and nothing picked yet. */
    fun show(chips: EmojiFavourites.Chips) {
        line.removeAllViews()
        shown = !chips.isEmpty
        if (chips.isEmpty) { visibility = GONE; return }
        chips.emoji.forEachIndexed { i, emoji ->
            if (i == chips.pinnedCount) line.addView(rule())
            line.addView(chip(emoji, chips.pinned(emoji)))
        }
        visibility = VISIBLE
    }

    private fun chip(emoji: String, pinned: Boolean) = TextView(context).apply {
        text = emoji
        textSize = 22f
        gravity = Gravity.CENTER
        setPadding(dp(9), 0, dp(9), 0)
        contentDescription = context.getString(
            if (pinned) R.string.emoji_favourites_hold_unpin else R.string.emoji_favourites_hold_pin, emoji)
        setOnClickListener { onPick(emoji) }
        setOnLongClickListener { onToggle(emoji); true }
    }

    /** The hairline between the pinned emoji and the most used ones. */
    private fun rule() = View(context).apply {
        setBackgroundColor(quiet)
        alpha = 0.35f
        layoutParams = LinearLayout.LayoutParams(dp(1), dp(18)).apply { marginStart = dp(4); marginEnd = dp(4) }
    }
}
