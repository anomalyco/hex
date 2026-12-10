package ly.anoma.hex.typing

import java.io.File
import org.junit.Assert.assertEquals
import org.junit.Test
import ly.anoma.hex.keyboard.KeyboardLetters

/** A Portuguese verb its accent would make a noun ("pratica", "prática") stays the verb after a word
 * that says a verb follows, and still becomes the noun after an article, with the model the keyboard ships. */
class PortugueseVerbsTest {
    private val word = TypingWord(SpatialDecoder(TypingModel.file(File("src/main/assets/typing/pt.hextm"), "pt")), spatial = true)
    private val keys = KeyboardLetters.rows("pt").let { rows ->
        val columns = rows.maxOf { it.length }
        KeyGrid(buildMap {
            for ((row, letters) in rows.withIndex()) for ((i, c) in letters.withIndex())
                if (c.isLetter()) put(c, KeyPoint(((columns - letters.length) / 2.0 + i + 0.5) * 40.0, (row + 0.5) * 56.0))
        }, 40.0, 56.0, KeyRect(64.76, 212.0, 303.1, 257.0))
    }

    // Taps each word's letters on their key centres (an accented letter held on its base key) and a space
    // after it, applying each fix as the keyboard does.
    private fun typed(sentence: String): String {
        var text = ""
        for (w in sentence.split(' ')) {
            word.reset(text)
            for (c in w) {
                val base = java.text.Normalizer.normalize(c.lowercase(), java.text.Normalizer.Form.NFD).first()
                val p = keys.centres.getValue(base)
                word.letter(c.toString(), p.x, p.y, keys)
            }
            text += w
            word.finish(' ')?.let { text = text.dropLast(it.original.length) + it.replacement }
            text += " "
        }
        return text.trimEnd()
    }

    @Test fun aVerbAfterAPronounOrNaoStaysTheVerb() {
        for (sentence in listOf("ela pratica piano", "isso me magoa", "ele não duvida", "você publica fotos", "eu pratico"))
            assertEquals(sentence, typed(sentence))
    }

    @Test fun theNounAfterAnArticleStillTakesItsAccent() {
        assertEquals("uma dúvida", typed("uma duvida"))
        assertEquals("a prática", typed("a pratica"))
    }
}
