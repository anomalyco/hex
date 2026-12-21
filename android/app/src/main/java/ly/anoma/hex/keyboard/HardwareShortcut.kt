package ly.anoma.hex.keyboard

import android.content.Context
import android.view.KeyEvent
import ly.anoma.hex.R

/**
 * Labs › Keyboard › Hardware keyboard › Dictation shortcut (#4262): the chord on a physical keyboard that starts and
 * stops a dictation. [CtrlSpace] is what the lab has always used, and what no choice keeps; it is also Android's own
 * shortcut for switching keyboards, so the others leave Ctrl+Space to the system and [Off] takes no key at all.
 */
internal enum class HardwareShortcut(val key: String) {
    /** Ctrl+Space, with or without Shift (Hex's desktop shortcut too). */
    CtrlSpace("ctrlSpace"),
    /** Ctrl+Shift+Space: plain Ctrl+Space stays Android's keyboard switch. */
    CtrlShiftSpace("ctrlShiftSpace"),
    /** Shift+Space alone: no Ctrl, Alt or Meta. */
    ShiftSpace("shiftSpace"),
    /** No chord: dictation starts from the strip's Hex key only. */
    Off("off");

    /** The chord's name, in Labs and the strip's hint. */
    val label: Int get() = when (this) {
        CtrlSpace -> R.string.hardware_shortcut_ctrl_space
        CtrlShiftSpace -> R.string.hardware_shortcut_ctrl_shift_space
        ShiftSpace -> R.string.hardware_shortcut_shift_space
        Off -> R.string.hardware_shortcut_off
    }

    /** The compact strip's idle hint: tap Hex or press this chord, or only tap Hex with [Off]. */
    fun hint(context: Context): String =
        if (this == Off) context.getString(R.string.keyboard_hint_hardware_tap)
        else context.getString(R.string.keyboard_hint_hardware, context.getString(label))

    /** Whether [keyCode] with [metaState] is this chord. Alt and Meta (the Windows or Command key) never are. */
    fun matches(keyCode: Int, metaState: Int): Boolean {
        if (keyCode != KeyEvent.KEYCODE_SPACE || metaState and (KeyEvent.META_ALT_ON or KeyEvent.META_META_ON) != 0)
            return false
        val ctrl = metaState and (KeyEvent.META_CTRL_ON or KeyEvent.META_CTRL_LEFT_ON or KeyEvent.META_CTRL_RIGHT_ON) != 0
        val shift = metaState and (KeyEvent.META_SHIFT_ON or KeyEvent.META_SHIFT_LEFT_ON or
            KeyEvent.META_SHIFT_RIGHT_ON) != 0
        return when (this) {
            CtrlSpace -> ctrl
            CtrlShiftSpace -> ctrl && shift
            ShiftSpace -> shift && !ctrl
            Off -> false
        }
    }

    companion object {
        /** The choice [key] names; none, or one this version doesn't know, is [CtrlSpace]. */
        fun of(key: String?): HardwareShortcut = entries.firstOrNull { it.key == key } ?: CtrlSpace

        /** Labs › Keyboard › Hardware keyboard › Hold the shortcut to talk: whether a press of the chord that started
         * a dictation, lasting [pressMillis], was a hold (finished on release) rather than a tap (hands-free until
         * the chord is pressed again). [holdMillis] is the space bar's hold delay. */
        fun held(pressMillis: Long, holdMillis: Long) = pressMillis >= holdMillis
    }
}
