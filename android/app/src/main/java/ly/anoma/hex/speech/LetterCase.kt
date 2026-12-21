package ly.anoma.hex.speech

import java.util.Locale
import ly.anoma.hex.keyboard.HangulComposer

/** Letter case for a language: Turkish's own for "tr", else the root locale's. Turkish has two i's, each with its
 * own capital (i and İ, ı and I), where root rules capitalize i as I, lowercase I as i and İ as i plus U+0307. */
internal object LetterCase {
    private val turkishLocale: Locale = Locale.forLanguageTag("tr")

    fun turkish(language: String?) =
        language?.substringBefore('-')?.substringBefore('_')?.lowercase(Locale.ROOT) == "tr"

    /** The locale whole words are cased in. */
    fun locale(language: String?): Locale = if (turkish(language)) turkishLocale else Locale.ROOT

    /** [c]'s capital: Turkish i takes İ (ı already takes I), and on Korean's keys (Labs › Keyboard › Korean layout)
     * shift gives the doubled consonants and ㅒ ㅖ. */
    fun upper(c: Char, language: String?): Char = when {
        c == 'i' && turkish(language) -> 'İ'
        language == "ko" -> HangulComposer.shifted(c)
        else -> c.uppercaseChar()
    }

    /** [c]'s small letter: Turkish I takes ı (İ already takes i). */
    fun lower(c: Char, language: String?): Char = if (c == 'I' && turkish(language)) 'ı' else c.lowercaseChar()
}
