package ly.anoma.hex.speech

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test
import java.util.Locale

/** 中文: Whisper's "zh", picked by Automatic on a Chinese phone instead of English. No layout or typing model. */
class ChineseDictationTest {
    private fun format(text: String, style: Style, clean: Boolean = true) = SpokenText.format(text,
        SpeechOptions(style, DictationLanguage.Chinese, clean = clean, translate = false, formatLists = true, spokenPunctuation = true))

    @Test fun chineseIsADictationLanguageWithoutALayout() {
        assertEquals(DictationLanguage.Chinese, DictationLanguage.matching("zh"))
        assertEquals("zh", DictationLanguage.Chinese.code)
        assertEquals("中文", DictationLanguage.Chinese.label)
        assertNull(DictationLanguage.Chinese.layout)
        assertNull(typingLayout(null, DictationLanguage.Chinese))
        assertEquals("中文", swipeUnreadableIn(null, DictationLanguage.Chinese))
    }

    @Test fun automaticPicksChineseOnAChinesePhone() {
        assertEquals(DictationLanguage.Chinese, DictationLanguage.automatic(null, listOf("zh", "en")))
        val phone = phoneLanguage(null, null, listOf(Locale.SIMPLIFIED_CHINESE, Locale.US))
        assertEquals(DictationLanguage.Chinese, phone.spoken)
        assertNull(phone.unsupported)
        assertEquals(listOf(DictationLanguage.English), phone.others)
        assertEquals(DictationLanguage.Chinese, phoneLanguage(null, null, listOf(Locale.TRADITIONAL_CHINESE)).spoken)
    }

    @Test fun chineseTextKeepsItsWordsAndPunctuation() {
        assertEquals("我明天去北京开会。", format("我明天去北京开会", Style.Polished))
        assertEquals("你今天来吗？", format("你今天来吗？", Style.Polished))
        assertEquals("用iPhone发邮件。", format("用iPhone发邮件", Style.Polished))
        assertEquals("好的，明天见", format("好的，明天见。", Style.Casual))
        assertEquals("我明天去北京开会", format("我明天去北京开会", Style.Verbatim))
    }
}
