package ly.anoma.hex.typing

import java.io.File
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/** Labs › Keyboard › Looser fast taps (#3232): how fast a tap came, how much looser it is read, what tunes that, and
 * that slow taps and the lab off read exactly as before. */
class FastTapsTest {
    private val rows = listOf("qwertyuiop", "asdfghjkl", "zxcvbnm")
    private val pitch = 39.5
    private val grid: KeyGrid = run {
        val centres = LinkedHashMap<Char, KeyPoint>()
        for ((r, letters) in rows.withIndex()) for ((i, c) in letters.withIndex())
            centres[c] = KeyPoint(201 + (i - (letters.length - 1) / 2.0) * pitch, 66.5 + 56 * r)
        KeyGrid(centres, pitch, 56.0, KeyRect(64.76, 212.0, 303.1, 257.0))
    }
    private val decoder by lazy { SpatialDecoder(TypingModel.file(File("src/main/assets/typing/en.hextm"), "en")) }

    @Test fun aTapIsFastByTheGapSinceTheLastKey() {
        assertEquals(0.0, FastTaps.fast(350.0), 0.0)
        assertEquals(0.0, FastTaps.fast(900.0), 0.0)
        assertEquals(1.0, FastTaps.fast(110.0), 0.0)
        assertEquals(1.0, FastTaps.fast(40.0), 0.0)
        assertEquals(.5, FastTaps.fast(230.0), 1e-9)
        val taps = FastTaps(.5)
        assertEquals("the first key has no gap", 0.0, taps.key(1_000), 0.0)
        assertEquals(1.0, taps.key(1_100), 0.0)
        assertEquals(0.0, taps.key(1_600), 0.0)
        assertEquals(1.5, taps.loosening(1.0), 1e-9)
        assertEquals(1.0, taps.loosening(0.0), 0.0)
    }

    @Test fun undosLowerItPicksRaiseItAndSlowWordsNeverMoveIt() {
        val saved = ArrayList<Double>()
        val taps = FastTaps(.2) { saved.add(it) }
        taps.undone("teh", "the", 0.0); taps.picked("teh", "the", 0.0)
        assertEquals(.2, taps.gain, 0.0)
        assertTrue("nothing saved for slow words", saved.isEmpty())
        taps.picked("teh", "the", 1.0)
        assertEquals(.2 + FastTaps.STEP, taps.gain, 1e-9)
        taps.undone("teh", "the", .5)
        assertEquals(.2 + FastTaps.STEP / 2, taps.gain, 1e-9)
        assertEquals(listOf(taps.gain), saved.takeLast(1))
        repeat(100) { taps.picked("teh", "the", 1.0) }
        assertEquals(FastTaps.MAX_GAIN, taps.gain, 0.0)
        repeat(100) { taps.undone("teh", "the", 1.0) }
        assertEquals(0.0, taps.gain, 0.0)
        assertEquals("a saved gain out of range is clamped", FastTaps.MAX_GAIN, FastTaps(3.0).gain, 0.0)
        // Delete what Hex learned resets the saved gain: an open keyboard takes it at once, without saving it again.
        val before = saved.size
        taps.retune(FastTaps.START_GAIN)
        assertEquals(FastTaps.START_GAIN, taps.gain, 0.0)
        assertEquals(before, saved.size)
    }

    @Test fun undoingOrPickingAFixThatKeepsTheLettersLeavesItAlone() {
        val saved = ArrayList<Double>()
        val taps = FastTaps(.4) { saved.add(it) }
        for ((typed, fix) in listOf("ill" to "I'll", "mary" to "Mary", "diro" to "dirò", "ofthe" to "of the", "smile" to "😊")) {
            taps.undone(typed, fix, 1.0)
            taps.picked(typed, fix, 1.0)
        }
        assertEquals(.4, taps.gain, 0.0)
        assertTrue(saved.isEmpty())
        // A missed space typed as a letter changes the letters: its undo still counts.
        taps.undone("ofbthe", "of the", 1.0)
        assertEquals(.4 - FastTaps.STEP, taps.gain, 1e-9)
    }

    @Test fun onlyAPickThatChangesTheLettersIsACorrection() {
        assertTrue(FastTaps.corrects("teh", "the"))
        assertTrue(FastTaps.corrects("dpcument", "document"))
        assertFalse("a completion", FastTaps.corrects("keyb", "keyboard"))
        assertFalse("a capital", FastTaps.corrects("mary", "Mary"))
        assertFalse("an apostrophe", FastTaps.corrects("ill", "I'll"))
        assertFalse("an accent", FastTaps.corrects("diro", "dirò"))
        assertFalse("a missed space", FastTaps.corrects("ofthe", "of the"))
        assertTrue("a space typed as a letter", FastTaps.corrects("ofbthe", "of the"))
        assertFalse("the other way round too", FastTaps.corrects("I'll", "ill"))
        assertFalse("an emoji", FastTaps.corrects("smile", "😊"))
    }

    @Test fun aFastTapReadsItsNeighboursCheaper() {
        // Between f and g, nearer f.
        val f = grid.centres.getValue('f'); val g = grid.centres.getValue('g')
        val x = f.x + (g.x - f.x) * .35
        val tight = decoder.score(grid, x, f.y)
        val loose = decoder.score(grid, x, f.y, 1.5)
        val code = decoder.model.code('g')
        assertEquals(tight.cost[code] / (1.5 * 1.5), loose.cost[code], 1e-9)
        assertTrue(loose.cost[code] < tight.cost[code])
    }

    // Each word typed [dx] pitches right of its keys with the given tap speed, finished with a space.
    private fun typing(taps: FastTaps?, text: String, fast: Double, dx: Double): List<String> {
        val w = TypingWord(decoder, spatial = true).also { it.fastTaps = taps }
        val out = ArrayList<String>(); var before = ""
        for (token in text.split(' ')) {
            w.reset(before)
            for (c in token) {
                val p = grid.centres.getValue(c)
                w.letter(c.toString(), p.x + dx * pitch, p.y, grid, fast)
            }
            out.add(w.strip().joinToString("|") { it.kind.name + ":" + it.text })
            val fix = w.finish(' ', KeyPoint(184.0, 234.5), grid)
            out.add(fix?.let { it.original + ">" + it.replacement } ?: "-")
            val typed = before + token
            before = (if (fix == null) typed else typed.dropLast(fix.original.length) + fix.replacement) + " "
        }
        return out
    }
    private val sentences = listOf("i think we shoud meet tomorow at noon", "please send me the documnet when you are ready")

    @Test fun slowTapsAndAnUntunedGainReadExactlyAsWithItOff() {
        for (s in sentences) for (dx in listOf(0.0, .3)) {
            val off = typing(null, s, 1.0, dx)
            assertEquals("$s at $dx, slow", off, typing(FastTaps(FastTaps.MAX_GAIN), s, 0.0, dx))
            assertEquals("$s at $dx, no gain", off, typing(FastTaps(0.0), s, 1.0, dx))
        }
    }

    @Test fun aWordRemembersHowFastItWasTyped() {
        val w = TypingWord(decoder, spatial = true).also { it.fastTaps = FastTaps(.4) }
        w.reset("")
        for ((c, fast) in listOf('t' to 1.0, 'h' to .5, 'e' to 0.0)) {
            val p = grid.centres.getValue(c)
            w.letter(c.toString(), p.x, p.y, grid, fast)
        }
        assertEquals(.5, w.speed, 1e-9)
        w.pop()
        assertEquals(.75, w.speed, 1e-9)
        w.reset("")
        assertEquals(0.0, w.speed, 0.0)
    }
}
