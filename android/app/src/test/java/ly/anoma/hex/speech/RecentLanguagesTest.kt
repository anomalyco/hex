package ly.anoma.hex.speech

import org.junit.Assert.assertEquals
import org.junit.Test

/** Labs › Keyboard › Recent languages first (#3603). */
class RecentLanguagesTest {
    @Test fun withNothingPickedTheOrderIsTheUsualOne() {
        assertEquals(DictationLanguage.entries.toList(), DictationLanguage.recentFirst(emptyList()))
    }

    @Test fun recentLanguagesLeadAndTheRestKeepTheirOrder() {
        val order = DictationLanguage.recentFirst(listOf(DictationLanguage.Portuguese, DictationLanguage.English))
        assertEquals(listOf(DictationLanguage.Portuguese, DictationLanguage.English), order.take(2))
        assertEquals(DictationLanguage.entries - setOf(DictationLanguage.Portuguese, DictationLanguage.English), order.drop(2))
    }

    @Test fun aPickMovesToTheFrontOnceAndTheListIsCapped() {
        var recent = emptyList<DictationLanguage>()
        for (pick in listOf(DictationLanguage.English, DictationLanguage.Portuguese, DictationLanguage.English,
                DictationLanguage.German, DictationLanguage.French))
            recent = DictationLanguage.recorded(recent, pick)
        assertEquals(listOf(DictationLanguage.French, DictationLanguage.German, DictationLanguage.English), recent)
    }
}
