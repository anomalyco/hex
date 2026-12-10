package ly.anoma.hex.keyboard

import android.content.res.Configuration
import android.view.KeyEvent

/**
 * Labs › Keyboard › Hardware keyboard, off by default: with a Bluetooth or USB keyboard attached Android hides the
 * whole input view, the mic and the strip with it, and every key goes straight to the app, so Hex never sees what is
 * typed ([android.inputmethodservice.InputMethodService.onEvaluateInputViewShown] answers false while a physical
 * keyboard is connected and the on-screen keyboard is not asked for).
 *
 * On, Hex answers with its strip instead, without the keys: the mic, the recording bar and the suggestions, at the
 * strip's height. Ctrl+Space starts or stops a dictation, and [action] sorts a physical keyboard's keys: which are
 * Hex's own, and which stay the app's.
 *
 * Android's own "Show on-screen keyboard with a hardware keyboard" setting wins: with it on the full keyboard already
 * stays up, so Hex only reads the physical keys and never takes the keys away. Some makers (Samsung's keyboards,
 * some foldable docks) report `hardKeyboardHidden` differently or keep their own on-screen keyboard switch, so the
 * strip can arrive late or not at all; nothing is read while the lab is off.
 */
internal object HardwareKeyboard {
    /** What a key press on a physical keyboard is: Hex's own, or the app's. */
    enum class Action { Dictate, Type, Delete, Finish, Pass }

    /** Whether a physical keyboard is attached: Android lists keys that are not the soft keyboard's own. */
    fun attached(keyboard: Int) = keyboard != Configuration.KEYBOARD_NOKEYS

    /**
     * Whether Hex shows its strip in place of the input view Android would hide: the lab is on, a keyboard is
     * attached and not folded away, and the person has not asked Android to keep the on-screen keyboard up with it
     * (that setting is theirs, and the keys stay exactly as they were).
     */
    fun strip(lab: Boolean, keyboard: Int, hardKeyboardHidden: Int, showImeWithHardKeyboard: Boolean) =
        lab && attached(keyboard) && hardKeyboardHidden == Configuration.HARDKEYBOARDHIDDEN_NO && !showImeWithHardKeyboard

    /** Whether a key starts or stops a dictation: Ctrl+Space, the chord a physical keyboard has to spare (Hex's
     * desktop shortcut too). */
    fun dictates(keyCode: Int, metaState: Int) =
        keyCode == KeyEvent.KEYCODE_SPACE && ctrl(metaState) && metaState and (KeyEvent.META_ALT_ON or KeyEvent.META_META_ON) == 0

    /** [keyCode] with [metaState] and [unicodeChar] as Android reports it: what Hex does with it. */
    fun action(keyCode: Int, metaState: Int, unicodeChar: Int): Action = when {
        dictates(keyCode, metaState) -> Action.Dictate
        keyCode == KeyEvent.KEYCODE_DEL -> if (chords(metaState)) Action.Pass else Action.Delete
        keyCode in finishing -> Action.Finish
        chords(metaState) -> Action.Pass
        // A character on its own: letters, digits, Space and the marks, as the layout gave them. A lone surrogate
        // is half an emoji, which only a few keyboards' emoji pickers send, and goes to the app as it is.
        unicodeChar >= 0x20 && unicodeChar != 0x7f && unicodeChar !in 0xd800..0xdfff -> Action.Type
        else -> Action.Pass
    }

    /** Ctrl, Alt or Meta (the Windows or Command key) with a key: a shortcut for the app, never a character Hex types
     * itself. AltGr arrives as the character it makes, so the Sym modifier alone is no shortcut. */
    private fun chords(metaState: Int) = metaState and (KeyEvent.META_CTRL_ON or KeyEvent.META_ALT_ON or
        KeyEvent.META_META_ON) != 0

    private fun ctrl(metaState: Int) = metaState and (KeyEvent.META_CTRL_ON or KeyEvent.META_CTRL_LEFT_ON or
        KeyEvent.META_CTRL_RIGHT_ON) != 0

    // Keys that end the word in progress: the composing text is finished, then the app takes the key as its own.
    private val finishing = setOf(KeyEvent.KEYCODE_ENTER, KeyEvent.KEYCODE_NUMPAD_ENTER, KeyEvent.KEYCODE_TAB,
        KeyEvent.KEYCODE_ESCAPE, KeyEvent.KEYCODE_DPAD_LEFT, KeyEvent.KEYCODE_DPAD_RIGHT, KeyEvent.KEYCODE_DPAD_UP,
        KeyEvent.KEYCODE_DPAD_DOWN, KeyEvent.KEYCODE_MOVE_HOME, KeyEvent.KEYCODE_MOVE_END, KeyEvent.KEYCODE_PAGE_UP,
        KeyEvent.KEYCODE_PAGE_DOWN, KeyEvent.KEYCODE_FORWARD_DEL)
}
