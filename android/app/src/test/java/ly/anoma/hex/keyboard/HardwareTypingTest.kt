package ly.anoma.hex.keyboard

import android.content.SharedPreferences
import android.text.InputType
import android.view.inputmethod.EditorInfo
import java.io.File
import ly.anoma.hex.speech.Spoken
import ly.anoma.hex.typing.SpatialDecoder
import ly.anoma.hex.typing.Suggestion
import ly.anoma.hex.typing.TypingModel
import ly.anoma.hex.typing.TypingPreferences
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/** Labs › Keyboard › Hardware keyboard: a physical keyboard's letters go through the word model as composing text, so
 * the strip offers the spelling's fix and space or a mark puts it in, Backspace takes back a correction (or a letter
 * still composing), and a password, terminal, email, URL or no-suggestion field keeps its keys exactly as they were. */
class HardwareTypingTest {
    private class MemoryPrefs : SharedPreferences {
        private val map = HashMap<String, Any?>()
        override fun getAll(): MutableMap<String, *> = HashMap(map)
        override fun getString(key: String?, defValue: String?): String? = map[key] as? String ?: defValue
        @Suppress("UNCHECKED_CAST")
        override fun getStringSet(key: String?, defValues: MutableSet<String>?): MutableSet<String>? =
            (map[key] as? Set<String>)?.toMutableSet() ?: defValues
        override fun getInt(key: String?, defValue: Int): Int = map[key] as? Int ?: defValue
        override fun getLong(key: String?, defValue: Long): Long = map[key] as? Long ?: defValue
        override fun getFloat(key: String?, defValue: Float): Float = map[key] as? Float ?: defValue
        override fun getBoolean(key: String?, defValue: Boolean): Boolean = map[key] as? Boolean ?: defValue
        override fun contains(key: String?): Boolean = map.containsKey(key)
        override fun edit(): SharedPreferences.Editor = object : SharedPreferences.Editor {
            private val edits = HashMap<String, Any?>()
            private val removals = HashSet<String>()
            private var clearAll = false
            override fun putString(key: String?, value: String?) = apply { if (key != null) edits[key] = value }
            override fun putStringSet(key: String?, values: MutableSet<String>?) = apply { if (key != null) edits[key] = values?.toSet() }
            override fun putInt(key: String?, value: Int) = apply { if (key != null) edits[key] = value }
            override fun putLong(key: String?, value: Long) = apply { if (key != null) edits[key] = value }
            override fun putFloat(key: String?, value: Float) = apply { if (key != null) edits[key] = value }
            override fun putBoolean(key: String?, value: Boolean) = apply { if (key != null) edits[key] = value }
            override fun remove(key: String?) = apply { if (key != null) removals += key }
            override fun clear() = apply { clearAll = true }
            override fun commit(): Boolean { apply(); return true }
            override fun apply() {
                if (clearAll) map.clear()
                removals.forEach(map::remove)
                map.putAll(edits)
            }
        }
        override fun registerOnSharedPreferenceChangeListener(listener: SharedPreferences.OnSharedPreferenceChangeListener?) {}
        override fun unregisterOnSharedPreferenceChangeListener(listener: SharedPreferences.OnSharedPreferenceChangeListener?) {}
    }

    /** An editor with a real composing region, as Android's InputConnection keeps one: [compose] replaces it whole,
     * [commit] and [finishComposing] end it, and every delete stays inside the text. */
    private class ComposingEditor(initial: String = "", cursor: Int = initial.length) : KeyboardTextTarget {
        val text = StringBuilder(initial)
        var cursorStart = cursor
        var cursorEnd = cursor
        var composingStart = -1
        var composingEnd = -1
        /** Each composing text set, in order. */
        val composed = ArrayList<String>()
        var finishes = 0
        override val connected = true

        override fun before(length: Int) = text.substring(0, cursorStart).takeLast(length)
        override fun after(length: Int) = text.substring(cursorEnd, minOf(text.length, cursorEnd + length))
        override fun selected() = if (cursorStart == cursorEnd) ""
            else text.substring(minOf(cursorStart, cursorEnd), maxOf(cursorStart, cursorEnd))
        override fun capsMode(mask: Int) = mask

        override fun commit(value: String): Boolean {
            val lo = if (composingStart >= 0) composingStart else minOf(cursorStart, cursorEnd)
            val hi = if (composingStart >= 0) composingEnd else maxOf(cursorStart, cursorEnd)
            text.replace(lo, hi, value)
            cursorStart = lo + value.length; cursorEnd = cursorStart
            clear()
            return true
        }

        override fun compose(value: String): Boolean {
            val lo = if (composingStart >= 0) composingStart else minOf(cursorStart, cursorEnd)
            val hi = if (composingStart >= 0) composingEnd else maxOf(cursorStart, cursorEnd)
            text.replace(lo, hi, value)
            composingStart = lo; composingEnd = lo + value.length
            cursorStart = composingEnd; cursorEnd = composingEnd
            composed.add(value)
            return true
        }

        override fun finishComposing() { finishes++; clear() }

        override fun deleteBefore(length: Int): Boolean {
            val lo = (cursorStart - length).coerceAtLeast(0)
            text.delete(lo, cursorStart)
            cursorStart = lo; cursorEnd = lo
            if (composingStart >= 0) if (composingStart >= lo) clear() else composingEnd = minOf(composingEnd, lo)
            return true
        }

        override fun deleteCodePointsBefore(count: Int): Boolean {
            var idx = cursorStart
            repeat(count) { if (idx > 0) idx = Character.offsetByCodePoints(text, idx, -1) }
            text.delete(idx, cursorStart)
            cursorStart = idx; cursorEnd = idx
            if (composingStart >= 0) if (composingStart >= idx) clear() else composingEnd = minOf(composingEnd, idx)
            return true
        }

        override fun beginBatch() {}
        override fun endBatch() {}
        override fun setSelection(start: Int, end: Int): Boolean {
            cursorStart = start.coerceIn(0, text.length); cursorEnd = end.coerceIn(0, text.length)
            return true
        }
        override fun performEditorAction(id: Int) = true
        override fun defaultEditorAction() = true
        override fun sendKey(code: Int) {}

        private fun clear() { composingStart = -1; composingEnd = -1 }
    }

    private class RecordingSurface : KeyboardSurface {
        var lastShown: List<Suggestion?> = emptyList()
        override fun showPage(page: KeyboardPage) {}
        override fun shown(slots: List<Suggestion?>) { lastShown = slots }
        override fun undoDictation(shown: Boolean) {}
    }

    private companion object {
        val model: TypingModel by lazy { TypingModel.file(File("src/main/assets/typing/en.hextm"), "en") }
    }

    private class Harness(inputType: Int = InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_FLAG_CAP_SENTENCES,
                          initial: String = "", cursor: Int = initial.length) {
        val editor = ComposingEditor(initial, cursor)
        val surface = RecordingSurface()
        val engine = KeyboardEngine(
            target = editor,
            feedback = TypingPreferences(MemoryPrefs()),
            layoutLanguage = { Spoken.English },
            typingLanguage = { "en" },
            loadDecoder = { SpatialDecoder(model) },
            clock = { 1_000L },
            main = null,
        ).also {
            it.surface = surface
            val info = EditorInfo().apply {
                this.inputType = inputType
                initialSelStart = cursor
                initialSelEnd = cursor
            }
            it.startInput(info)
            it.configureTyping()
        }

        fun type(word: String) { for (c in word) assertTrue("$c", engine.hardwareLetter(c.toString())) }
    }

    @Test fun aWordTypedOnTheKeysIsComposingAndSpacePutsItsFixIn() {
        val h = Harness()
        h.type("woudl")
        // Each letter replaced the composing region whole: "w", "wo", "wou", …
        assertEquals(listOf("w", "wo", "wou", "woud", "woudl"), h.editor.composed)
        assertEquals(0, h.editor.composingStart)
        assertEquals(5, h.editor.composingEnd)
        // The strip offers what space will put in.
        assertTrue(h.surface.lastShown.any { it?.text == "would" })
        h.engine.space()
        assertEquals("would ", h.editor.text.toString())
        assertEquals(-1, h.editor.composingStart)
        // The next word starts afresh, and is corrected on its own.
        h.type("becuase")
        h.engine.space()
        assertEquals("would because ", h.editor.text.toString())
    }

    @Test fun aMarkEndsTheWordWithItsFixToo() {
        val h = Harness()
        h.type("woudl")
        h.engine.type(",")
        assertEquals("would,", h.editor.text.toString())
        assertEquals(-1, h.editor.composingStart)
    }

    @Test fun backspaceRightAfterAFixBringsBackWhatWasTyped() {
        val h = Harness()
        h.type("woudl")
        h.engine.space()
        assertEquals("would ", h.editor.text.toString())
        h.engine.hardwareBackspace()
        assertEquals("woudl", h.editor.text.toString())
        // What was typed is offered as typed, as the keys' own Delete does.
        assertTrue(h.surface.lastShown.any { it?.text == "woudl" })
    }

    @Test fun backspaceTakesBackALetterWhileTheWordIsComposing() {
        val h = Harness()
        h.type("hel")
        h.engine.hardwareBackspace()
        assertEquals("he", h.editor.text.toString())
        assertEquals("he", h.editor.composed.last())
        assertEquals(0, h.editor.composingStart)
        h.engine.hardwareBackspace()
        h.engine.hardwareBackspace()
        assertEquals("", h.editor.text.toString())
        assertEquals(-1, h.editor.composingStart)
    }

    @Test fun knownWordsAreLeftExactlyAsTyped() {
        val h = Harness()
        h.type("hello")
        h.engine.space()
        assertEquals("hello ", h.editor.text.toString())
    }

    @Test fun enterFinishesTheWordAsTypedAndTheAppTakesTheKey() {
        val h = Harness()
        h.type("woudl")
        h.engine.hardwareFinish()
        assertEquals("woudl", h.editor.text.toString())
        assertEquals(-1, h.editor.composingStart)
        // The next space belongs to the app's line, not a correction of the finished word.
        h.engine.space()
        assertEquals("woudl ", h.editor.text.toString())
    }

    @Test fun aLetterInsideAWordHexDidNotStartIsTheApps() {
        val h = Harness(initial = "hell", cursor = 4)
        assertFalse(h.engine.hardwareLetter("o"))
        assertEquals("hell", h.editor.text.toString())
        assertTrue(h.editor.composed.isEmpty())
    }

    @Test fun digitsEndTheWordAsTyped() {
        val h = Harness()
        h.type("woudl")
        h.engine.type("1")
        assertEquals("woudl1", h.editor.text.toString())
    }

    @Test fun fieldsHexMustNotCorrectKeepTheirKeys() {
        val fields = listOf(
            InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_VARIATION_PASSWORD,
            InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_VARIATION_VISIBLE_PASSWORD,
            InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_VARIATION_WEB_PASSWORD,
            InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_VARIATION_EMAIL_ADDRESS,
            InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_VARIATION_URI,
            InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_VARIATION_FILTER,
            InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS,
            InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_FLAG_AUTO_COMPLETE,
            InputType.TYPE_NULL,
            InputType.TYPE_CLASS_NUMBER,
        )
        for (inputType in fields) {
            val h = Harness(inputType)
            assertFalse("inputType $inputType", h.engine.hardwareTyping)
            assertFalse("inputType $inputType", h.engine.hardwareLetter("a"))
            assertEquals("inputType $inputType", "", h.editor.text.toString())
        }
        // The same field with no flags does read words and corrections.
        assertTrue(Harness().engine.hardwareTyping)
    }
}
