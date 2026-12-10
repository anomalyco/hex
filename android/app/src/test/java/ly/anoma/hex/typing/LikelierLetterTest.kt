package ly.anoma.hex.typing

import java.io.File
import org.junit.Assert.assertEquals
import org.junit.Test

/** The letter a touch near a key's edge types (#2091) reads the word the keyboard is already typing, not the text of the
 * app's field, which getTextBeforeCursor only returns after waiting on the app's main thread. Both readings agree: the
 * tracked word is what the field holds before the cursor while the keyboard follows it. */
class LikelierLetterTest {
    private val pitch = 39.5
    private val grid: KeyGrid = run {
        val centres = LinkedHashMap<Char, KeyPoint>()
        for ((r, letters) in listOf("qwertyuiop", "asdfghjkl", "zxcvbnm").withIndex())
            for ((i, c) in letters.withIndex())
                centres[c] = KeyPoint(201 + (i - (letters.length - 1) / 2.0) * pitch, 66.5 + 56 * r)
        KeyGrid(centres, pitch, 56.0, KeyRect(64.76, 212.0, 303.1, 257.0))
    }
    private val keys = grid.centres.keys
    private val en by lazy { SpatialDecoder(TypingModel.file(File("src/main/assets/typing/en.hextm"), "en")) }
    private val fr by lazy { SpatialDecoder(TypingModel.file(File("src/main/assets/typing/fr.hextm"), "fr")) }

    /** A word [typed] after [prefix], as the keyboard types it. */
    private fun word(decoder: SpatialDecoder, prefix: String, typed: String): TypingWord {
        val w = TypingWord(decoder, true)
        w.reset(prefix)
        for (c in typed) w.letter(c.toString(), grid.centres[c]!!.x, grid.centres[c]!!.y, grid)
        return w
    }

    /** A touch on [hit]'s key, [distance] dp from [neighbour]'s touch area: the neighbour is that much nearer than the
     * key under the finger. */
    private fun near(neighbour: Char, distance: Double = .5) = mapOf(neighbour to distance)

    /** Every letter and neighbour of the alphabets, over a word's start, its letters, a word after a sentence's end, and
     * a French elision ("bonjour l" then "a" or "h"). */
    private fun agrees(decoder: SpatialDecoder, cases: List<Pair<String, String>>, neighbours: String) {
        for ((prefix, typed) in cases) {
            val tracked = word(decoder, prefix, typed)
            for (hit in 'a'..'z') for (neighbour in neighbours) {
                if (neighbour == hit) continue
                val near = near(neighbour)
                assertEquals("'$prefix' then '$typed', a touch on $hit near $neighbour",
                    TypingWord(decoder, true).likelierKey(prefix + typed, hit, near, keys),
                    tracked.likelierKey(hit, near, keys))
            }
        }
    }

    @Test fun theTrackedWordReadsTheSameLetterAsTheFieldInEnglish() {
        agrees(en, listOf(
            // The text before the word, and the word being typed.
            "" to "t", "" to "th", "the " to "q", "the " to "qu", "the " to "qui", "the quick " to "b",
            "the quick brown " to "f", "hello " to "wor", "I " to "a", "very " to "st", "very " to "str",
        ), "aeiounrsthlycw")
    }

    /** French, whose elisions ("l'", "qu'") are read from the text before the word. */
    @Test fun theTrackedWordReadsTheSameLetterAsTheFieldAcrossAnElision() {
        agrees(fr, listOf("bonjour " to "l", "bonjour " to "la", "bonjour " to "qu", "il " to "a", "le " to "h"),
            "aeiounrstlhq")
    }

    /** A word inside a path or handle is no word to read a neighbour from, and reads none either way. */
    @Test fun aPathIsNoWordEitherWay() {
        val w = word(en, "https://github.com/", "")
        assertEquals('e', w.likelierKey('e', near('q', .1), keys))
        assertEquals('e', TypingWord(en, true).likelierKey("https://github.com/", 'e', near('q', .1), keys))
    }
}
