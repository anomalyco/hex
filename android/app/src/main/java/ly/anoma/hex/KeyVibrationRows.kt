package ly.anoma.hex

import android.os.VibratorManager
import androidx.compose.foundation.layout.*
import androidx.compose.material3.Slider
import androidx.compose.material3.SliderDefaults
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.colorResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import kotlin.math.roundToInt
import ly.anoma.hex.keyboard.KeyVibration
import ly.anoma.hex.keyboard.Tap
import ly.anoma.hex.keyboard.tap
import ly.anoma.hex.typing.TypingPreferences

/** Labs › Keyboard › Keypress vibration strength (#3319), inside the Keyboard group's card: the toggle and, while it is
 * on, a 5–100% slider that taps at the strength shown as it moves, through the keys' own gate (Hex's Haptics switch,
 * then Android's touch feedback and Do Not Disturb). A phone without amplitude control gets a note instead: its keys
 * keep the default tap. Off, typing taps are exactly as before. */
@Composable
internal fun KeyVibrationRows(typing: TypingPreferences, revision: Int) {
    val context = LocalContext.current
    val on = remember(revision) { typing.keyVibration }
    // Saved when the drag ends, so the settings listener doesn't recompose the page at every step.
    var percent by remember(revision) { mutableIntStateOf(typing.keyVibrationPercent) }
    val scales = remember {
        context.getSystemService(VibratorManager::class.java)?.defaultVibrator?.hasAmplitudeControl() == true
    }
    Toggle(stringResource(R.string.key_vibration), stringResource(R.string.key_vibration_detail), on) {
        typing.keyVibration = it
    }
    if (!on) return
    if (!scales) {
        Label(stringResource(R.string.key_vibration_unsupported), size = 14, muted = true, lines = 3,
            mod = Modifier.fillMaxWidth().padding(start = 16.dp, end = 16.dp, bottom = 8.dp))
        return
    }
    val name = stringResource(R.string.key_vibration)
    val ink = colorResource(R.color.ink)
    val track = colorResource(R.color.modifier)
    Row(Modifier.fillMaxWidth().padding(start = 16.dp, end = 16.dp, bottom = 8.dp),
        verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
        Slider(value = percent.toFloat(),
            onValueChange = { v ->
                val p = KeyVibration.clamp((v / KeyVibration.STEP).roundToInt() * KeyVibration.STEP)
                if (p != percent) { percent = p; tap(context, typing.haptics, Tap.Press, p) }
            },
            onValueChangeFinished = { typing.keyVibrationPercent = percent },
            valueRange = KeyVibration.MIN.toFloat()..KeyVibration.MAX.toFloat(),
            steps = (KeyVibration.MAX - KeyVibration.MIN) / KeyVibration.STEP - 1,
            colors = SliderDefaults.colors(thumbColor = ink, activeTrackColor = ink, inactiveTrackColor = track,
                activeTickColor = track, inactiveTickColor = ink),
            modifier = Modifier.weight(1f).semantics { contentDescription = name })
        Label(stringResource(R.string.key_vibration_percent, percent), size = 14,
            mod = Modifier.widthIn(min = 44.dp))
    }
}
