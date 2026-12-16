package ly.anoma.hex

import androidx.compose.runtime.*
import androidx.compose.ui.res.stringResource
import ly.anoma.hex.keyboard.CustomHeight
import ly.anoma.hex.typing.TypingPreferences

/** Labs › Keyboard › Custom height (#4077), inside the Keyboard group's card: the toggle and, while it is on, a
 * 75–125% slider in steps of 1% that sets the keys' height in place of Settings › Keyboard › Height's step (where it
 * starts until moved). The keyboard is built again when the drag ends. The percent is kept while the lab is off; off,
 * the keys are Height's step as before. */
@Composable
internal fun CustomHeightRows(typing: TypingPreferences, revision: Int) {
    val on = remember(revision) { typing.customHeight }
    // Saved when the drag ends, so the keyboard isn't rebuilt and the page recomposed at every step.
    var percent by remember(revision) { mutableIntStateOf(typing.customHeightPercent) }
    Toggle(stringResource(R.string.custom_height), stringResource(R.string.custom_height_detail), on) {
        typing.customHeight = it
    }
    if (!on) return
    StepSlider(stringResource(R.string.settings_keyboard_height), stringResource(R.string.custom_height_percent, percent),
        percent, CustomHeight.MIN, CustomHeight.MAX, CustomHeight.STEP,
        change = { percent = it }, done = { typing.customHeightPercent = percent })
}
