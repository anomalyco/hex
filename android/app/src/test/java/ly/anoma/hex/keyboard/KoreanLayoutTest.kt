package ly.anoma.hex.keyboard

import android.content.SharedPreferences
import android.text.InputType
import android.view.inputmethod.EditorInfo
import ly.anoma.hex.speech.DictationLanguage
import ly.anoma.hex.speech.LetterCase
import ly.anoma.hex.speech.Spoken
import ly.anoma.hex.speech.typingLayout
import ly.anoma.hex.typing.KeyGrid
import ly.anoma.hex.typing.KeyPoint
import ly.anoma.hex.typing.TypingPreferences
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/** Labs › Keyboard › Korean layout (#4252): the 두벌식 keys, shift's doubled consonants, and Hangul syllables composed
 * as the jamo are typed, kept as the editor's composing text until space, a mark or the last Delete ends them. */
class KoreanLayoutTest {
    private fun composed(jamo: String): String = HangulComposer().let { h -> jamo.fold("") { _, c -> h.type(c) } }

    @Test fun koreanIsALabLayoutWithAppleDubeolsikKeys() {
        assertFalse(Spoken.Korean in Spoken.available())
        assertFalse(Spoken.Korean in Spoken.available(arabicLayout = true))
        assertEquals(Spoken.Korean, Spoken.available(koreanLayout = true).last())
        assertEquals(Spoken.Korean, Spoken.matching("ko"))
        assertFalse(Spoken.Korean.hasModel)
        assertNull(typingLayout(Spoken.Korean, DictationLanguage.English))
        val page = KeyboardPage(Spoken.Korean, symbols = false, more = false, shifted = false, locked = false,
            enter = EnterKey(null, 0), kind = FieldKind.Text)
        assertEquals(listOf("ㅂㅈㄷㄱㅅㅛㅕㅑㅐㅔ", "ㅁㄴㅇㄹㅎㅗㅓㅏㅣ", "ㅋㅌㅊㅍㅠㅜㅡ"), page.lines)
        // Shift doubles ㅂㅈㄷㄱㅅ and gives ㅒ ㅖ; every other jamo stays itself, and no other layout changes.
        assertEquals("ㅃㅉㄸㄲㅆㅛㅕㅑㅒㅖ", page.lines[0].map { LetterCase.upper(it, "ko") }.joinToString(""))
        assertEquals("ㅁㄴㅇㄹㅎㅗㅓㅏㅣ", page.lines[1].map { LetterCase.upper(it, "ko") }.joinToString(""))
        assertEquals('Q', LetterCase.upper('q', "en"))
    }

    @Test fun jamoComposeIntoSyllables() {
        assertEquals("한글", composed("ㅎㅏㄴㄱㅡㄹ"))
        assertEquals("안녕하세요", composed("ㅇㅏㄴㄴㅕㅇㅎㅏㅅㅔㅇㅛ"))
        // A final moves on to a following vowel, a compound final's second half only.
        assertEquals("하나", composed("ㅎㅏㄴㅏ"))
        assertEquals("닭", composed("ㄷㅏㄹㄱ"))
        assertEquals("달가", composed("ㄷㅏㄹㄱㅏ"))
        // Compound vowels, a lone jamo, and a doubled consonant that can't be a final.
        assertEquals("과", composed("ㄱㅗㅏ"))
        assertEquals("ㅘ", composed("ㅗㅏ"))
        assertEquals("한ㄸ", composed("ㅎㅏㄴㄸ"))
        assertEquals("ㅎㅎ", composed("ㅎㅎ"))
        val h = HangulComposer()
        for (c in "ㅎㅏㄴ") h.type(c)
        assertEquals(listOf("하", "ㅎ", "", null), List(4) { h.backspace() })
    }

    @Test fun theKeysComposeInTheFieldAndSpaceOrAMarkFinishes() {
        val h = Harness()
        h.type("ㅎㅏㄴㄱㅡㄹ")
        assertEquals("한글", h.editor.text.toString())
        assertEquals(listOf("ㅎ", "하", "한", "한ㄱ", "한그", "한글"), h.editor.composed)
        assertEquals(0 to 2, h.editor.composingStart to h.editor.composingEnd)
        // Korean has no capitals: shift never comes on by itself at a sentence's start.
        assertFalse(h.engine.uppercase)
        h.engine.space()
        assertEquals("한글 ", h.editor.text.toString())
        assertEquals(-1, h.editor.composingStart)
        // The next syllables start afresh after the space, and a mark ends them as typed.
        h.type("ㅇㅏㄴㄴㅕㅇ")
        h.engine.type(".")
        assertEquals("한글 안녕.", h.editor.text.toString())
        assertEquals(-1, h.editor.composingStart)
    }

    @Test fun deleteTakesBackOneJamoAtATime() {
        val h = Harness("가 ")
        h.type("ㅎㅏㄴ")
        h.engine.delete()
        assertEquals("가 하", h.editor.text.toString())
        h.engine.delete()
        assertEquals("가 ㅎ", h.editor.text.toString())
        h.engine.delete()
        assertEquals("가 ", h.editor.text.toString())
        assertEquals(-1, h.editor.composingStart)
        // With nothing composing, Delete removes the text before the cursor as on every layout.
        h.engine.delete()
        assertEquals("가", h.editor.text.toString())
        // A run started after Delete composes on its own.
        h.type("ㄴㅏ")
        assertEquals("가나", h.editor.text.toString())
    }

    @Test fun otherLayoutsTypeJamoAsTapped() {
        val h = Harness(layout = Spoken.Russian)
        h.type("ㅎㅏ")
        assertEquals("ㅎㅏ", h.editor.text.toString())
        assertTrue(h.editor.composed.isEmpty())
    }

    private class Harness(initial: String = "", val layout: Spoken = Spoken.Korean) {
        val editor = ComposingEditor(initial)
        val engine = KeyboardEngine(
            target = editor,
            feedback = TypingPreferences(MemoryPrefs()),
            layoutLanguage = { layout },
            typingLanguage = { null },
            loadDecoder = { error("Korean has no typing model") },
            clock = { 1_000L },
            main = null,
        ).also {
            it.surface = object : KeyboardSurface {
                override fun showPage(page: KeyboardPage) {}
                override fun shown(slots: List<ly.anoma.hex.typing.Suggestion?>) {}
                override fun undoDictation(shown: Boolean) {}
            }
            it.startInput(EditorInfo().apply {
                inputType = InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_FLAG_CAP_SENTENCES
                initialSelStart = initial.length
                initialSelEnd = initial.length
            })
            it.configureTyping()
        }
        private val grid = KeyGrid(mapOf('ㅎ' to KeyPoint(20.0, 28.0)), 40.0, 56.0)

        fun type(jamo: String) { for (c in jamo) engine.letter(c.toString(), 0.0, 0.0, grid) }
    }

    /** An editor with a composing region, as Android's InputConnection keeps one. */
    private class ComposingEditor(initial: String) : KeyboardTextTarget {
        val text = StringBuilder(initial)
        var cursor = initial.length
        var composingStart = -1
        var composingEnd = -1
        val composed = ArrayList<String>()
        override val connected = true
        override fun before(length: Int) = text.substring(0, cursor).takeLast(length)
        override fun after(length: Int) = text.substring(cursor, minOf(text.length, cursor + length))
        override fun selected() = ""
        override fun capsMode(mask: Int) = mask
        private fun put(value: String) {
            val lo = if (composingStart >= 0) composingStart else cursor
            val hi = if (composingStart >= 0) composingEnd else cursor
            text.replace(lo, hi, value)
            cursor = lo + value.length
        }
        override fun commit(text: String): Boolean { put(text); finishComposing(); return true }
        override fun compose(text: String): Boolean {
            val lo = if (composingStart >= 0) composingStart else cursor
            put(text); composingStart = lo; composingEnd = lo + text.length; composed += text
            return true
        }
        override fun finishComposing() { composingStart = -1; composingEnd = -1 }
        override fun deleteBefore(length: Int): Boolean {
            val lo = (cursor - length).coerceAtLeast(0)
            text.delete(lo, cursor); cursor = lo; finishComposing()
            return true
        }
        override fun deleteCodePointsBefore(count: Int): Boolean {
            var idx = cursor
            repeat(count) { if (idx > 0) idx = Character.offsetByCodePoints(text, idx, -1) }
            return deleteBefore(cursor - idx)
        }
        override fun beginBatch() {}
        override fun endBatch() {}
        override fun setSelection(start: Int, end: Int) = true
        override fun performEditorAction(id: Int) = true
        override fun defaultEditorAction() = true
        override fun sendKey(code: Int) {}
    }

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
            override fun putString(key: String?, value: String?) = apply { if (key != null) edits[key] = value }
            override fun putStringSet(key: String?, values: MutableSet<String>?) = apply { if (key != null) edits[key] = values?.toSet() }
            override fun putInt(key: String?, value: Int) = apply { if (key != null) edits[key] = value }
            override fun putLong(key: String?, value: Long) = apply { if (key != null) edits[key] = value }
            override fun putFloat(key: String?, value: Float) = apply { if (key != null) edits[key] = value }
            override fun putBoolean(key: String?, value: Boolean) = apply { if (key != null) edits[key] = value }
            override fun remove(key: String?) = apply { if (key != null) edits.remove(key) }
            override fun clear() = apply { edits.clear() }
            override fun commit(): Boolean { apply(); return true }
            override fun apply() { map.putAll(edits) }
        }
        override fun registerOnSharedPreferenceChangeListener(listener: SharedPreferences.OnSharedPreferenceChangeListener?) {}
        override fun unregisterOnSharedPreferenceChangeListener(listener: SharedPreferences.OnSharedPreferenceChangeListener?) {}
    }
}
