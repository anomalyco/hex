package ly.anoma.hex.keyboard

import ly.anoma.hex.typing.EmojiShortcuts
import ly.anoma.hex.typing.TypingPreferences
import ly.anoma.hex.typing.TypingWord

/** The emoji the strip offers for the word being typed: your own first, in your order, from Labs › Keyboard ›
 * Custom emoji shortcuts, then the bundled one when Labs › Keyboard › Emoji suggestions is on and the word names
 * one (never twice), unless English's words only stand in for another language's keys. With both labs off it is always empty, and nothing is read. */
internal class StripEmoji(private val feedback: TypingPreferences, private val bundled: EmojiWords?) {
    private var saved: String? = null
    private var shortcuts = EmojiShortcuts.EMPTY

    /** [w]'s emoji. The bundled list is read off the main thread the first time it is wanted; [loaded] runs on that
     * thread once it is in memory, so the word's strip can be shown again. */
    fun of(w: TypingWord, loaded: () -> Unit): List<String> {
        val own = if (feedback.customEmoji) shortcuts().match(w.token) else emptyList()
        // Your words are yours in any language; English's list only stands in for the keys of one without a model.
        if (w.standIn) return own
        val hit = bundled(w, loaded) ?: return own
        return if (hit in own) own else own + hit
    }

    /** The saved shortcuts, decoded again only when what is saved changed. */
    private fun shortcuts(): EmojiShortcuts {
        val now = feedback.emojiShortcutsSaved
        if (now != saved) { shortcuts = EmojiShortcuts.decode(now); saved = now }
        return shortcuts
    }

    private fun bundled(w: TypingWord, loaded: () -> Unit): String? {
        if (!feedback.emojiSuggestions) return null
        val list = bundled ?: return null
        val hit = list.match(w.token, w.decoder.model.language)
        if (hit == null && !list.requested) list.load(loaded)
        return hit
    }
}
