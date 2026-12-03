package ly.anoma.hex.typing

import java.io.File
import org.junit.Assert.assertEquals
import org.junit.Test

/** Labs › Keyboard › Whole word one key off (#3378): a word whose every tap is the same one key beside the meant one is
 * read as the meant word; off, or for a word typed right, nothing changes. */
class ShiftedHandTest {
    // The replay's keys (Replay.originalGeometry), as in LetterSpacesTest.
    private fun grid(language: String): KeyGrid {
        val rows = if (language == "de") listOf("qwertzuiopü", "asdfghjklöä", "yxcvbnm") else listOf("qwertyuiop", "asdfghjkl", "zxcvbnm")
        val pitch = if (language == "de") 36.0 else 39.5
        val centres = LinkedHashMap<Char, KeyPoint>()
        for ((r, letters) in rows.withIndex()) for ((i, c) in letters.withIndex())
            centres[c] = KeyPoint(201 + (i - (letters.length - 1) / 2.0) * pitch, 66.5 + 56 * r)
        return KeyGrid(centres, pitch, 56.0, KeyRect(64.76, 212.0, 303.1, 257.0))
    }
    private val models = HashMap<String, TypingModel>()

    // [typed] tapped on its keys' centres, then a space after [before]: what space puts in place of the word, or the word.
    private fun type(language: String, typed: String, on: Boolean, before: String = ""): String {
        val grid = grid(language)
        val model = models.getOrPut(language) { TypingModel.file(File("src/main/assets/typing/$language.hextm"), language) }
        val word = TypingWord(SpatialDecoder(model), spatial = true)
        word.shiftedWords = on
        word.reset(before)
        for (c in typed) grid.centres.getValue(c).let { word.letter(c.toString(), it.x, it.y, grid) }
        return word.finish(' ', KeyPoint(184.0, 234.5), grid)?.replacement ?: typed
    }

    @Test fun aWholeWordOneKeyOffReadsAsTheWordMeant() {
        assertEquals("where", type("en", "ejrtr", on = true))      // one key right
        assertEquals("about", type("en", "snpiy", on = true))      // one key right
        assertEquals("nicht", type("de", "movjz", on = true))      // one key right
        assertEquals("jetzt", type("de", "hwrtr", on = true))      // one key left
    }

    @Test fun offItStaysAsTyped() {
        assertEquals("ejrtr", type("en", "ejrtr", on = false))
        assertEquals("movjz", type("de", "movjz", on = false))
    }

    @Test fun wordsTypedRightNeverChange() {
        for (w in listOf("where", "about", "people", "there")) assertEquals(w, type("en", w, on = true))
        for (w in listOf("nicht", "jetzt", "glaube", "noch")) assertEquals(w, type("de", w, on = true))
    }
}
