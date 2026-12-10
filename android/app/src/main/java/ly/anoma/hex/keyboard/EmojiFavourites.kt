package ly.anoma.hex.keyboard

/** Labs › Keyboard › Emoji favourites: the emoji you pin, offered in a row above the picker's grid, before the ones you
 * use most. The pins are kept in Hex's typing preferences, beside the picker's own recents, and nothing else is read. */
internal object EmojiFavourites {
    /** The most emoji a phone pins; pinning one more lets the oldest pin go. */
    const val CAPACITY = 24
    /** How many of the most used emoji the row offers after the pinned ones. */
    const val MOST_USED = 12
    /** The row's height in dp: one line of emoji above the grid. */
    const val HEIGHT = 44f

    /** [pinned] with [emoji] pinned at its end, or without it when it was already pinned: pinning twice never keeps it
     * twice, and past [CAPACITY] the oldest pin goes. */
    fun toggle(pinned: List<String>, emoji: String): List<String> = when {
        emoji.isEmpty() -> pinned
        emoji in pinned -> pinned.filter { it != emoji }
        else -> (pinned + emoji).takeLast(CAPACITY)
    }

    /** The row's emoji: [pinned] in the order they were pinned, then the most used ([recent], newest first) that aren't
     * pinned, up to [MOST_USED] of them. [Chips.pinnedCount] rules the two groups apart, so a pinned emoji is never
     * offered twice. */
    fun chips(pinned: List<String>, recent: List<String>): Chips {
        val favourites = pinned.distinct()
        val others = recent.distinct().filter { it !in favourites }.take(MOST_USED)
        return Chips(favourites + others, favourites.size)
    }

    /** The row's emoji, the pinned ones first, and how many of them are pinned. */
    class Chips(val emoji: List<String>, val pinnedCount: Int) {
        val isEmpty get() = emoji.isEmpty()
        /** Whether [emoji] is one of the pinned chips, the ones a hold unpins. */
        fun pinned(emoji: String) = emoji in this.emoji.subList(0, pinnedCount)
    }
}
