package ly.anoma.hex.typing

import java.io.File
import org.junit.Assert.assertEquals
import org.junit.Test

/** Labs › Keyboard › Letters over the space bar as spaces (#3233): bottom-row taps low over the space bar read as the
 * spaces a thumb missed, several in one word and one ending it; nothing changes with it off, for a tap on the key's
 * centre or for a word typed right. */
class LetterSpacesTest {
    // The replay's keys (Replay.originalGeometry): German's eleven-key rows at 36 pt, English's at 39.5.
    private fun grid(language: String): KeyGrid {
        val rows = if (language == "de") listOf("qwertzuiopü", "asdfghjklöä", "yxcvbnm") else listOf("qwertyuiop", "asdfghjkl", "zxcvbnm")
        val pitch = if (language == "de") 36.0 else 39.5
        val centres = LinkedHashMap<Char, KeyPoint>()
        for ((r, letters) in rows.withIndex()) for ((i, c) in letters.withIndex())
            centres[c] = KeyPoint(201 + (i - (letters.length - 1) / 2.0) * pitch, 66.5 + 56 * r)
        return KeyGrid(centres, pitch, 56.0, KeyRect(64.76, 212.0, 303.1, 257.0))
    }
    private val words = HashMap<String, TypingModel>()

    // [typed] tapped on the key centres, each `_` a tap on b landing [low] pt below its centre and, with [rowLow], every
    // other bottom-row letter landing that low too; then a space after [before]: what space puts in place of the word,
    // or the word as typed.
    private fun type(language: String, typed: String, low: Double, on: Boolean, before: String = "", rowLow: Boolean = false): String {
        val grid = grid(language)
        val model = words.getOrPut(language) { TypingModel.file(File("src/main/assets/typing/$language.hextm"), language) }
        val word = TypingWord(SpatialDecoder(model), spatial = true)
        word.letterSpaces = on
        word.reset(before)
        val bottom = grid.centres.getValue('b').y
        for (c in typed) {
            val key = if (c == '_') 'b' else c
            val p = grid.centres.getValue(key)
            val lower = c == '_' || (rowLow && p.y == bottom)
            word.letter(key.toString(), p.x, p.y + if (lower) low else 0.0, grid)
        }
        val fix = word.finish(' ', KeyPoint(184.0, 234.5), grid)
        return fix?.replacement ?: typed.replace('_', 'b')
    }

    @Test fun severalMissedSpacesInOneWordAndOneEndingIt() {
        // A b at its key's lower edge, over the bar.
        assertEquals("ich manchmal", type("de", "ich_manchmal_", 22.0, on = true))
        assertEquals("die Kinder spielen", type("de", "die_kinder_spielen", 20.0, on = true))
        assertEquals("ich habe Zeit", type("de", "ich_habe_zeit", 20.0, on = true))
        assertEquals("wie geht es dir", type("de", "wie_geht_es_dir", 20.0, on = true))
        assertEquals("hallo", type("de", "hallo_", 20.0, on = true))
        assertEquals("the cat sat", type("en", "the_cat_sat", 20.0, on = true))
        assertEquals("talk to you later", type("en", "talk_to_you_later", 20.0, on = true))
    }

    @Test fun offOrOnTheKeysCentreTheyStayAsTyped() {
        assertEquals("ichbmanchmalb", type("de", "ich_manchmal_", 22.0, on = false))
        assertEquals("thebcatbsat", type("en", "the_cat_sat", 20.0, on = false))
        assertEquals("ichbmanchmalb", type("de", "ich_manchmal_", 0.0, on = true))
        assertEquals("thebcatbsat", type("en", "the_cat_sat", 0.0, on = true))
    }

    @Test fun spellingsTheModelDoesNotKnowStayAsTyped() {
        // Every bottom-row letter 12 pt below its centre: still the letter, not a missed space ("sub et", "we hook",
        // "nebenbei al" and "hand bildschirm" before).
        for (w in listOf("subnet", "nonbinary", "webhook", "kubernetes", "benji", "noobmaster"))
            assertEquals(w, type("en", w, 12.0, on = true, rowLow = true))
        for (w in listOf("nebenbeimal", "handybildschirm", "vibecoding", "zombiemodus"))
            assertEquals(w, type("de", w, 12.0, on = true, rowLow = true))
    }
}
