package ly.anoma.hex.keyboard

/** Each layout's letter rows, lowercase, keyed by the layout's BCP 47 code. A new layout is a new
 * entry here (and its accents in LetterFeedback); anything unknown types on English's rows. */
internal object KeyboardLetters {
    private val rows = mapOf(
        "en" to listOf("qwertyuiop", "asdfghjkl", "zxcvbnm"),
        "es" to listOf("qwertyuiop", "asdfghjklñ", "zxcvbnm"),
        "nb" to listOf("qwertyuiopå", "asdfghjkløæ", "zxcvbnm"),
        "de" to listOf("qwertzuiopü", "asdfghjklöä", "yxcvbnm"),
        // Labs › Keyboard › Compact German layout: Gboard's compact QWERTZ, ten keys on rows 1 and 2 and no
        // umlaut keys; ä, ö and ü are held first on a, o and u (LetterFeedback).
        COMPACT_GERMAN to listOf("qwertzuiop", "asdfghjkl", "yxcvbnm"),
        // Gboard's French AZERTY (Pixel 8 emulator): ten keys edge to edge on rows 1 and 2, and an
        // apostrophe key after n on row 3, between shift and delete.
        "fr" to listOf("azertyuiop", "qsdfghjklm", "wxcvbn'"),
        "it" to listOf("qwertyuiop", "asdfghjkl", "zxcvbnm"),
        "pt" to listOf("qwertyuiop", "asdfghjkl", "zxcvbnm"),
        // ЙЦУКЕН, as iPhone Hex and Gboard draw it: 11, 11 and 9 letters, so shift and delete are one
        // letter wide. ё is held on е and ъ on ь.
        "ru" to listOf("йцукенгшщзх", "фывапролджэ", "ячсмитьбю"),
        // The standard Hungarian QWERTZ as iPhone Hex draws it: ten keys on rows 1 and 2 and no keys for the
        // accented vowels, all nine held on a, e, i, o and u (LetterFeedback).
        "hu" to listOf("qwertzuiop", "asdfghjkl", "yxcvbnm"),
        // Svenska as iPhone Hex draws Apple's "QWERTY-Swedish-Finnish": 11, 11 and 7 letters (Bokmål's shape), å
        // ending row 1 and ö ä row 2, so shift and delete are one letter wide on row 3.
        "sv" to listOf("qwertyuiopå", "asdfghjklöä", "zxcvbnm"),
        // Türkçe's Q, as iPhone Hex draws it: 12, 11 and 9 letters, so shift and delete are a key and a half wide.
        // Dotless ı stands where QWERTY's i is and dotted i ends row 2; shift gives them I and İ (LetterCase).
        "tr" to listOf("qwertyuıopğü", "asdfghjklşi", "zxcvbnmöç"),
        // Ελληνικά, the standard Greek layout: ; and ς where QWERTY has q and w, then the Greek
        // letters in QWERTY's places, 10, 9 and 7 keys (English's shape). The tonos vowels are held (LetterFeedback).
        "el" to listOf(";ςερτυθιοπ", "ασδφγηξκλ", "ζχψωβνμ"),
        // Labs › Keyboard › Hungarian QWERTY layout: iPhone Hex's "QWERTY – Magyar", Z and Y swapped back.
        HUNGARIAN_QWERTY to listOf("qwertyuiop", "asdfghjkl", "zxcvbnm"),
        // Labs › Keyboard › Arabic layout: Apple's Arabic keyboard on iPhone, as iPhone Hex draws it (#2433),
        // 11, 11 and 9 letters. The hamza seats and the forms a letter takes are its held options
        // (LetterFeedback), and ، ؛ ؟ are its punctuation (KeyboardLayout).
        "ar" to listOf("ضصثقفغعهخحج", "شسيبلاتنمكة", "ءظطذدزروى"),
        // Labs › Keyboard › Korean layout: the standard 두벌식 rows of Apple's Korean keyboard, as iPhone Hex draws them
        // (#2339), 10, 9 and 7 jamo. Shift doubles ㅂㅈㄷㄱㅅ and gives ㅒ ㅖ (LetterCase), and HangulComposer joins the
        // jamo into syllables as they are typed.
        "ko" to listOf("ㅂㅈㄷㄱㅅㅛㅕㅑㅐㅔ", "ㅁㄴㅇㄹㅎㅗㅓㅏㅣ", "ㅋㅌㅊㅍㅠㅜㅡ"),
    )

    /** Arabic's Eastern Arabic digits, in the same order as [DIGITS], as Apple's Arabic keyboard types them. */
    const val ARABIC_DIGITS = "١٢٣٤٥٦٧٨٩٠"

    /** The digits a layout's ?123 page and number row draw and type: Arabic's own for العربية, else 1 to 0. */
    fun digits(layoutCode: String) = if (layoutCode == "ar") ARABIC_DIGITS else DIGITS

    /** The letters' key for Labs › Keyboard › Compact German layout. Only the keys and their holds use it; the
     * typing model, suggestions and autocorrect stay German's ("de"). */
    const val COMPACT_GERMAN = "de-compact"

    /** The letters' key for Labs › Keyboard › Hungarian QWERTY layout. Only the keys and their holds use it. */
    const val HUNGARIAN_QWERTY = "hu-qwerty"

    /** The number row's digits, in the order Gboard's row 1 holds them. */
    const val DIGITS = "1234567890"

    fun rows(layoutCode: String) = rows[layoutCode] ?: rows.getValue("en")

    /** Row 1's digits, 1 to 0 on its first ten keys, as Gboard draws and holds them. [digits] is the layout's
     * own set ([digits]), so Arabic's keys hold ٧ where English's hold 7. */
    fun digit(row: Int, index: Int, digits: String = DIGITS): Char? = if (row == 0 && index < digits.length) digits[index] else null

    /** Gboard's ?123 page (Pixel 8 emulator, API 36), top to bottom: its ten digits, ten marks, and the
     * seven keys between the page switch and delete. [currency] is Labs › Keyboard › Local currency's
     * symbol, in $'s place, or null for $. [digits] is the layout's own set; [arabic] writes ، ؛ ؟ where
     * English writes , ; ?. */
    fun numbers(currency: Char? = null, digits: String = DIGITS, arabic: Boolean = false) =
        if (arabic) listOf(digits, "@#${currency ?: '$'}_&-+()/", "*\"':؛!؟")
        else listOf(digits, "@#${currency ?: '$'}_&-+()/", "*\"':;!?")

    /** Gboard's =< page: the marks the ?123 page has no room for, on the same seven-key last row. A
     * local currency that page took $'s place with gives up its own slot here for $; one Hex has no slot
     * for takes only ¥'s, so £, ¢ and € stay drawn and nothing is duplicated. $ is always on one of the
     * two pages. */
    fun symbols(currency: Char? = null): List<String> {
        val money = when {
            currency == null -> "£¢€¥"
            currency in "£¢€¥" -> "£¢€¥".replace(currency, '$')
            else -> "£¢€$"
        }
        return listOf("~`|•√π÷×§Δ", "${money}^°={}\\", "%©®™✓[]")
    }

    /** Labs › Keyboard › SwiftKey layout's 123 page (Microsoft SwiftKey, English QWERTY, Android): its digits, ten
     * marks, then the eight between its {&= switch and delete. A local currency takes $'s place, as on ?123. */
    fun swiftKeyNumbers(currency: Char? = null) =
        listOf(DIGITS, "@#${currency ?: '$'}&_-()=%", "\"*':/!?+")

    /** The tab key's place on SwiftKey's {&= page: it types a tab and is drawn as Tab. */
    const val TAB = '\t'

    /** SwiftKey's {&= page: money and marks, Tab and brackets, then seven between its 123 switch and delete; its
     * bottom row's four marks are [SWIFTKEY_BOTTOM]. A local currency on the 123 page gives $ its slot here if it
     * has one, else ¥'s, so $ is always drawn and nothing twice. */
    fun swiftKeySymbols(currency: Char? = null): List<String> {
        val money = when {
            currency == null -> "£€¥¢"
            currency in "£€¥¢" -> "£€¥¢".replace(currency, '$')
            else -> "£€\$¢"
        }
        return listOf("${money}©®™~¿", "${TAB}[]{}<>^¡", "`;÷\\|¦¬")
    }
    const val SWIFTKEY_BOTTOM = "×§¶°"
}
