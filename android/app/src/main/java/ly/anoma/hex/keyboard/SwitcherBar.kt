package ly.anoma.hex.keyboard

/** Labs › Keyboard › Voice bar from the keyboard switcher (#4949): Hex's own keyboard opens as the collapsed voice bar,
 * listening once per showing, and goes back to the keyboard it was switched from after a dictation.
 *
 * Android names whichever keyboard is in use as the default, so it can't say whether Hex was picked just to dictate.
 * [stays] does: Hex was already the keyboard in use when this one was made (kept in [TypingPreferences.staysOnHex]).
 * Otherwise only the first showing goes back; once the keyboard has closed with Hex still picked, Hex stays. */
internal class SwitcherBar(stays: Boolean) {
    /** Whether a dictation's end goes back to the previous keyboard. */
    var returns = !stays
        private set
    private var listens = true

    /** Whether the bar starts listening as it shows: once per showing, so the next field in it waits for a tap. */
    fun startsListening(): Boolean = listens.also { listens = false }

    /** Hex stays the keyboard: Show keyboard was tapped, or there was no keyboard to go back to. */
    fun stay() { returns = false }

    /** The bar appears without the person opening it (the lab turned on under an open keyboard, or Voice only going back
     * to Hex's own keyboard): it waits for a tap, and Hex stays. */
    fun waitForTap() { listens = false; returns = false }

    /** The keyboard closed: the next showing listens again, and Hex stays the keyboard. */
    fun closed() { listens = true; returns = false }

    companion object {
        /** Voice-only mode has to be on too. */
        fun applies(voiceOnly: Boolean, lab: Boolean) = voiceOnly && lab
    }
}
