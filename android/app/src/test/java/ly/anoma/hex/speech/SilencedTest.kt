package ly.anoma.hex.speech

import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class SilencedTest {
    private val block = 640

    /** Feeds [blocks] 40 ms blocks of [pcm]'s pattern; true once the watch says the capture is muted. */
    private fun feed(watch: Silenced, blocks: Int, sample: (Int) -> Short): Boolean {
        val pcm = ShortArray(block) { sample(it) }
        var muted = false
        repeat(blocks) { if (watch.block(pcm, 0, block)) muted = true }
        return muted
    }

    @Test fun onlyZerosForASecondIsMuted() {
        val watch = Silenced()
        assertFalse(feed(watch, 24) { 0 })
        assertTrue(feed(watch, 1) { 0 })
    }

    @Test fun aQuietRoomsNoiseIsNeverMuted() {
        // −80 dBFS noise: far under the voiced test, still not a muted microphone.
        val watch = Silenced()
        assertFalse(feed(watch, 100) { if (it % 7 == 0) 3 else -2 })
    }

    @Test fun zerosAfterLiveAudioAreSilenceNotMuting() {
        val watch = Silenced()
        assertFalse(feed(watch, 2) { if (it == 5) 1 else 0 })
        assertFalse(feed(watch, 100) { 0 })
    }
}
