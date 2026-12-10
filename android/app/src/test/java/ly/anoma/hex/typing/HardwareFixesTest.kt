package ly.anoma.hex.typing

import java.io.File
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertNull
import org.junit.Test

/** Labs › Keyboard › Hardware keyboard: what space does to a word typed on a physical keyboard, where no tap says which
 * key was meant. Only a spelling no dictionary knows is corrected, and only to a word one edit away that the word list
 * and the word before make clearly likelier; everything any list has stays exactly as typed. */
class HardwareFixesTest {
    private val model by lazy { TypingModel.file(File("src/main/assets/typing/en.hextm"), "en") }

    private fun fix(typed: String, before: String = "", personal: PersonalWords? = null, blocked: (String) -> Boolean = { false }) =
        HardwareFixes.fix(model, personal, typed, before, false, blocked)

    @Test fun aLetterSwappedWithItsNeighbourIsPutBack() {
        assertEquals("would", fix("woudl"))
        assertEquals("their", fix("thier"))
        assertEquals("what", fix("hwat"))
        assertEquals("and", fix("adn"))
        assertEquals("from", fix("frmo"))
        assertEquals("just", fix("jsut"))
    }

    @Test fun aLetterLeftOutTypedForAnotherOrDoubledIsPutBack() {
        // One typed for another ("hwllo", "nyce"), one left out ("gnna"), one doubled ("helllo").
        assertEquals("hello", fix("hwllo"))
        assertEquals("hello", fix("helllo"))
        assertEquals("nice", fix("nyce"))
        assertEquals("gonna", fix("gnna"))
        assertEquals("because", fix("becuase"))
        assertEquals("receive", fix("recieve"))
        assertEquals("definitely", fix("definately"))
        assertEquals("tomorrow", fix("tomorow"))
        assertEquals("keyboard", fix("keboard"))
    }

    @Test fun aSpellingAnyListHasStaysExactlyAsTyped() {
        for (word in listOf("hello", "keyboard", "tomorrow", "because", "the", "typing", "i", "ok", "chatgpt"))
            assertNull(word, fix(word))
        // Even where a likelier word is one letter away: "form" is a word, never "from".
        assertNull(fix("form"))
        assertNull(fix("from"))
    }

    @Test fun theFirstLetterIsNeverAnotherWords() {
        // The first letter is typed as deliberately as the rest: a word starting with another letter is a different
        // word, not this one misspelled ("nello" is no "hello", "alot" no "lot" or "plot").
        assertNotEquals("hello", fix("nello"))
        assertNotEquals("lot", fix("alot"))
        assertNotEquals("plot", fix("alot"))
    }

    @Test fun shortWordsAndSpellingsWithNoNearWordAreLeftAlone() {
        // Under three letters a shorthand, a pair of initials or a name's leftover is likelier than any fix.
        assertNull(fix("ok"))
        assertNull(fix("te"))
        // No word is one edit away: a product, a name or a typo the list has no word for stays.
        assertNull(fix("zzzzq"))
        assertNull(fix("qwxz"))
        // Apostrophes, digits and capitals are not a spelling the model reads: TypingWord asks with none of them.
        assertNull(fix("don't"))
        assertNull(fix("teh1"))
    }

    @Test fun aCorrectionTurnedDownBeforeIsNeverMadeAgain() {
        assertEquals("hello", fix("hwllo"))
        assertNull(fix("hwllo", blocked = { true }))
    }

    @Test fun yourOwnWordsAreCandidatesToo() {
        val mine = PersonalWords(model, listOf("Zorbex"), emptyMap())
        assertEquals("zorbex", fix("zorbax", personal = mine))
        // A word you added is never corrected away.
        assertNull(fix("zorbex", personal = mine))
    }
}
