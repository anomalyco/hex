package ly.anoma.hex

import android.speech.SpeechRecognizer
import ly.anoma.hex.speech.MIC_MUTED_NOTE
import org.junit.Assert.assertEquals
import org.junit.Test

class SpeechRecognizerLabTest {
    @Test fun quietFollowsTheAppWithinLimits() {
        assertEquals(SpeechRecognizerLab.QUIET_MS, SpeechRecognizerLab.quietMs(0))
        assertEquals(800, SpeechRecognizerLab.quietMs(800))
        assertEquals(300, SpeechRecognizerLab.quietMs(10))
        assertEquals(10_000, SpeechRecognizerLab.quietMs(60_000))
    }

    @Test fun notesBecomeAndroidsErrors() {
        assertEquals(SpeechRecognizer.ERROR_SPEECH_TIMEOUT, SpeechRecognizerLab.error("No speech heard"))
        assertEquals(SpeechRecognizer.ERROR_INSUFFICIENT_PERMISSIONS, SpeechRecognizerLab.error("Allow the microphone in Hex"))
        assertEquals(SpeechRecognizer.ERROR_AUDIO, SpeechRecognizerLab.error(MIC_MUTED_NOTE))
        assertEquals(SpeechRecognizer.ERROR_CLIENT, SpeechRecognizerLab.error("Couldn’t transcribe. Try again."))
    }

    @Test fun levelsReadOnAndroidsScale() {
        assertEquals(10f, SpeechRecognizerLab.rmsDb(1f), 0.01f)
        assertEquals(0.4f, SpeechRecognizerLab.rmsDb(0.004f), 0.05f)
        assertEquals(-2f, SpeechRecognizerLab.rmsDb(0f), 0.01f)
    }
}
