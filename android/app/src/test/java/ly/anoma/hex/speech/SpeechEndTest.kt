package ly.anoma.hex.speech

import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class SpeechEndTest {
    private val block = 640

    /** Feeds [voiced] 40 ms blocks, then quiet ones, until [end] says the recording ended; the samples by then. */
    private fun endsAt(end: SpeechEnd, voiced: Int, startQuiet: Int = 0): Int {
        val edges = SpeechEdges()
        var count = 0
        repeat(10_000) { i ->
            edges.block(count, block, i >= startQuiet && i < startQuiet + voiced)
            count += block
            if (end.reached(edges, count)) return count
        }
        error("never ended")
    }

    @Test fun quietAfterTheSpeechEndsIt() {
        // 1 s of speech, then 1.5 s of quiet: the first block past it ends the recording.
        val at = endsAt(SpeechEnd(1_500, 8_000), voiced = 25)
        assertTrue(at >= 16_000 + 24_000 && at < 16_000 + 24_000 + block)
    }

    @Test fun pausesShorterThanTheQuietKeepListening() {
        val end = SpeechEnd(1_500, 8_000)
        val edges = SpeechEdges()
        var count = 0
        fun feed(blocks: Int, voiced: Boolean) = repeat(blocks) {
            edges.block(count, block, voiced); count += block
            assertFalse(end.reached(edges, count))
        }
        feed(25, true); feed(30, false); feed(25, true)
    }

    @Test fun noSpeechEndsItAtTheWait() {
        assertTrue(endsAt(SpeechEnd(1_500, 8_000), voiced = 0) == 8 * 16_000)
    }

    @Test fun aClickIsNotSpeech() {
        // Two loud blocks are under SPEECH_MIN_MS, so the wait still decides.
        assertTrue(endsAt(SpeechEnd(1_500, 8_000), voiced = 2, startQuiet = 10) == 8 * 16_000)
    }
}
