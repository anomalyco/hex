package ly.anoma.hex.keyboard

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

/** Labs › Keyboard › Keypress vibration strength (#3319): the slider's percent as the amplitude typing taps play at. */
class KeyVibrationTest {
    @Test fun theLabOffKeepsTheUsualTap() = assertNull(KeyVibration.amplitude(Tap.Press, null, true))

    @Test fun aVibratorWithoutAmplitudeControlKeepsTheDefaultTap() =
        assertNull(KeyVibration.amplitude(Tap.Press, 80, false))

    @Test fun dictationCuesAndHeldDeleteWordsKeepTheirStrength() {
        for (tap in listOf(Tap.Start, Tap.End, Tap.Word)) assertNull(KeyVibration.amplitude(tap, 80, true))
    }

    @Test fun typingTapsFollowTheSlider() {
        assertEquals(255, KeyVibration.amplitude(Tap.Press, 100, true))
        assertEquals(128, KeyVibration.amplitude(Tap.Release, 50, true))
        assertEquals(13, KeyVibration.amplitude(Tap.Press, 5, true))
    }

    @Test fun theSliderStaysBetweenFiveAndAHundred() {
        assertEquals(5, KeyVibration.clamp(0))
        assertEquals(100, KeyVibration.clamp(140))
        assertEquals(KeyVibration.amplitude(Tap.Press, 5, true), KeyVibration.amplitude(Tap.Press, -20, true))
    }
}
