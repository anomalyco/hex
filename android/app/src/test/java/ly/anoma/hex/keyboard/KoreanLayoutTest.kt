package ly.anoma.hex.keyboard

import android.content.SharedPreferences
import android.text.InputType
import android.view.inputmethod.EditorInfo
import java.io.File
import ly.anoma.hex.speech.LetterCase
import ly.anoma.hex.speech.Spoken
import ly.anoma.hex.speech.DictationLanguage
import ly.anoma.hex.speech.typingLayout
import ly.anoma.hex.typing.KeyGrid
import ly.anoma.hex.typing.KeyPoint
import ly.anoma.hex.typing.SpatialDecoder
import ly.anoma.hex.typing.Suggestion
import ly.anoma.hex.typing.TypingModel
import ly.anoma.hex.typing.TypingPreferences
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/** Labs › Keyboard › Korean layout (#4253): the two-set (두벌식) keys, shift's doubled consonants, and jamo composed into
 * syllables as the editor's composing text, as iPhone Hex's Korean keyboard does (#2339). */
class KoreanLayoutTest {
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

    private class Surface : KeyboardSurface {
        override fun showPage(page: KeyboardPage) {}
        override fun shown(slots: List<Suggestion?>) {}
        override fun undoDictation(shown: Boolean) {}
    }

    private class Harness {
        val editor = ComposingEditor()
        val engine = KeyboardEngine(
            target = editor,
            feedback = TypingPreferences(MemoryPrefs()),
            layoutLanguage = { Spoken.Korean },
            typingLanguage = { null },
            loadDecoder = { SpatialDecoder(TypingModel.file(File("src/main/assets/typing/en.hextm"), "en")) },
            clock = { 1_000L },
            main = null,
        ).also {
            it.surface = Surface()
            it.startInput(EditorInfo().apply {
                inputType = InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_FLAG_CAP_SENTENCES
                initialSelStart = 0
                initialSelEnd = 0
            })
            it.configureTyping()
        }
        private val grid = KeyGrid(mapOf('ㅂ' to KeyPoint(20.0, 28.0)), 40.0, 56.0)
        fun type(jamo: String) { for (c in jamo) engine.letter(c.toString(), 0.0, 0.0, grid) }
        val text get() = editor.text.toString()
    }

    private fun composed(jamo: String): String {
        val composer = HangulComposer()
        val done = StringBuilder()
        for (c in jamo) done.append(composer.type(c).done)
        return done.toString() + composer.text
    }

    @Test fun koreanIsALabLayoutWithTheTwoSetKeys() {
        assertFalse(Spoken.Korean in Spoken.available())
        assertFalse(Spoken.Korean in Spoken.available(arabicLayout = true))
        assertTrue(Spoken.Korean in Spoken.available(koreanLayout = true))
        assertEquals(Spoken.Korean, Spoken.matching("ko"))
        assertNull(typingLayout(Spoken.Korean, DictationLanguage.English))
        val page = KeyboardPage(Spoken.Korean, symbols = false, more = false, shifted = false, locked = false,
            enter = EnterKey(null, 0))
        assertEquals(listOf("ㅂㅈㄷㄱㅅㅛㅕㅑㅐㅔ", "ㅁㄴㅇㄹㅎㅗㅓㅏㅣ", "ㅋㅌㅊㅍㅠㅜㅡ"), page.lines)
        assertTrue(page.korean)
    }

    @Test fun shiftTypesTheDoubledConsonantsAndTwoVowels() {
        assertEquals("ㅃㅉㄸㄲㅆㅛㅕㅑㅒㅖ", "ㅂㅈㄷㄱㅅㅛㅕㅑㅐㅔ".map { LetterCase.upper(it, "ko") }.joinToString(""))
        assertEquals('ㅁ', LetterCase.upper('ㅁ', "ko"))
        assertEquals('Q', LetterCase.upper('q', "en"))
    }

    @Test fun jamoComposeIntoSyllables() {
        assertEquals("한글", composed("ㅎㅏㄴㄱㅡㄹ"))
        assertEquals("하나", composed("ㅎㅏㄴㅏ"))
        assertEquals("달고", composed("ㄷㅏㄹㄱㅗ"))
        assertEquals("닭", composed("ㄷㅏㄹㄱ"))
        assertEquals("과", composed("ㄱㅗㅏ"))
        assertEquals("의사", composed("ㅇㅡㅣㅅㅏ"))
        assertEquals("값", composed("ㄱㅏㅂㅅ"))
        assertEquals("갑시", composed("ㄱㅏㅂㅅㅣ"))
        assertEquals("ㅋㅋ", composed("ㅋㅋ"))
        assertEquals("ㅏㅏ", composed("ㅏㅏ"))
        // ㄸ, ㅃ and ㅉ are never finals: they start the next syllable.
        assertEquals("아ㄸ", composed("ㅇㅏㄸ"))
        assertEquals("빵", composed("ㅃㅏㅇ"))
    }

    @Test fun popStepsBackOneKeyAtATime() {
        val composer = HangulComposer()
        for (c in "ㄱㅗㅏㄹㄱ") composer.type(c)
        assertEquals("괅", composer.text)
        assertEquals("괄", composer.pop())
        assertEquals("과", composer.pop())
        assertEquals("고", composer.pop())
        assertEquals("ㄱ", composer.pop())
        assertEquals("", composer.pop())
        assertTrue(composer.isEmpty)
    }

    @Test fun theKeysComposeInTheFieldAndSpaceFinishesTheSyllable() {
        val h = Harness()
        h.type("ㅎㅏㄴ")
        assertEquals("한", h.text)
        assertEquals(0, h.editor.composingStart)
        h.type("ㄱㅡㄹ")
        // 한 was finished as text when ㄱ started the next syllable; only 글 is still composing.
        assertEquals("한글", h.text)
        assertEquals(1, h.editor.composingStart)
        h.engine.space()
        assertEquals("한글 ", h.text)
        assertEquals(-1, h.editor.composingStart)
        h.type("ㅎㅏㄴㅏ")
        assertEquals("한글 하나", h.text)
        h.engine.type(".")
        assertEquals("한글 하나.", h.text)
    }

    @Test fun deleteStepsBackThroughTheComposingSyllable() {
        val h = Harness()
        h.type("ㅎㅏㄴㄱㅡㄹ")
        h.engine.delete()
        assertEquals("한그", h.text)
        h.engine.delete()
        assertEquals("한ㄱ", h.text)
        h.engine.delete()
        assertEquals("한", h.text)
        assertEquals(-1, h.editor.composingStart)
        // With nothing composing, Delete removes the finished syllable as usual.
        h.engine.delete()
        assertEquals("", h.text)
    }

    @Test fun aSentencesStartNeverShiftsTheKeys() {
        val h = Harness()
        assertFalse(h.engine.uppercase)
        h.type("ㅎㅏ")
        h.engine.type(".")
        h.engine.space()
        assertFalse(h.engine.uppercase)
    }
}
