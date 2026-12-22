package ly.anoma.hex.keyboard

/** A key Labs › Keyboard › Clipboard keys adds to the strip beside the Hex key, in this order. */
internal enum class ClipKey { Copy, Paste, Clipboard }

/** Labs › Keyboard › Clipboard keys (#4353): Copy, Paste and Clipboard as icons beside the Hex key while the strip is
 * idle. None with the lab off, while the strip's line belongs to something else ([free] false: a dictation, the Hex
 * menu, a note or notice, the password manager's chips, Keyboard tools or the copy chip), or in a password field.
 * Clipboard needs Labs › Keyboard › Clipboard history, which this lab never turns on. The field and the history
 * setting are read only once the lab is on and the strip is free. */
internal object ClipboardKeys {
    fun keys(enabled: Boolean, free: Boolean, secure: () -> Boolean, history: () -> Boolean): List<ClipKey> {
        if (!enabled || !free || secure()) return emptyList()
        val kept = history()
        return ClipKey.entries.filter { it != ClipKey.Clipboard || kept }
    }

    /** What Copy puts on the clipboard: the selection, or the whole field when nothing is selected ([whole] is read
     * only then); null when there is nothing to copy. */
    fun copied(selected: CharSequence?, whole: () -> CharSequence?): String? =
        selected?.takeIf { it.isNotEmpty() }?.toString() ?: whole()?.takeIf { it.isNotEmpty() }?.toString()
}
