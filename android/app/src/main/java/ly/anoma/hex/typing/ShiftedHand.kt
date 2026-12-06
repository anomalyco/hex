package ly.anoma.hex.typing

/** Labs › Keyboard › Whole word one key off (#3378): a word typed with the whole hand one key beside where it meant to be
 * ("ejrtr" for "where", every tap one key right), which one slip per letter can never reach. The word's taps are read
 * again with all of them moved by one key, in each of eight directions: left and right by a key's width, up and down
 * by a row, and the four diagonals of the staggered rows (a row and half a key). [SpatialDecoder.decide] reads each set
 * with no slips and offers the best word for a fixed [COST] in place of a cost per letter. */
internal object ShiftedHand {
    /** What reading a whole word one key off costs, in nats, once for the word. */
    const val COST = 2.0
    /** The fewest letters a word needs: shorter ones have too many neighbours that are words. */
    const val MIN_LETTERS = 4
    // In key widths across and rows down.
    private val directions = listOf(-1.0 to 0.0, 1.0 to 0.0, 0.0 to -1.0, 0.0 to 1.0, -.5 to -1.0, .5 to -1.0, -.5 to 1.0, .5 to 1.0)

    /** The taps at [points] on [grid], each read with its [loosening], moved in each direction; a direction that would take
     * a tap more than half a key past the outermost keys is left out. */
    fun taps(decoder: SpatialDecoder, grid: KeyGrid, points: List<KeyPoint>, loosening: List<Double>): List<List<SpatialDecoder.Tap>> {
        if (points.isEmpty() || grid.centres.isEmpty()) return emptyList()
        val keys = grid.centres.values
        val left = keys.minOf { it.x } - grid.pitchX / 2
        val right = keys.maxOf { it.x } + grid.pitchX / 2
        val top = keys.minOf { it.y } - grid.pitchY / 2
        val bottom = keys.maxOf { it.y } + grid.pitchY / 2
        val out = ArrayList<List<SpatialDecoder.Tap>>(directions.size)
        for ((dx, dy) in directions) {
            val moved = points.map { KeyPoint(it.x + dx * grid.pitchX, it.y + dy * grid.pitchY) }
            if (moved.any { it.x < left || it.x > right || it.y < top || it.y > bottom }) continue
            out.add(moved.mapIndexed { i, p -> decoder.score(grid, p.x, p.y, loosening.getOrElse(i) { 1.0 }) })
        }
        return out
    }
}
