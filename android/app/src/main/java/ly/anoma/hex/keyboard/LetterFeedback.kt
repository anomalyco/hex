package ly.anoma.hex.keyboard

import android.graphics.Rect
import android.graphics.drawable.GradientDrawable
import android.view.Gravity
import android.view.View
import android.view.ViewGroup
import android.widget.LinearLayout
import android.widget.TextView
import ly.anoma.hex.R
import ly.anoma.hex.speech.LetterCase
import ly.anoma.hex.useInter
import kotlin.math.roundToInt

/** Both callouts live inside the input window. No popup takes focus away from the editor. */
internal class LetterFeedback(private val host: ViewGroup, private val paints: KeyPaints) {
    private val context = host.context
    private fun dp(n: Int) = (context.resources.displayMetrics.density * n).roundToInt()
    private fun face(color: Int, radius: Int, border: Boolean = false) = GradientDrawable().apply {
        setColor(color); cornerRadius = dp(radius).toFloat()
        if (border) setStroke(dp(1), paints.popupRim)
    }
    private var panel: LinearLayout? = null
    // While a held key's list is open the keys behind it fade, as Gboard's do, so the list's edges never
    // sit against half a key.
    private val scrim = View(context).apply {
        setBackgroundColor(context.getColor(R.color.keyboard)); alpha = 0.67f
        importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_NO
    }
    private var dimmed = false
    // The options shown, nearest the key first; a held key's options are chosen by sliding.
    private var rows: List<List<String>> = emptyList()
    private var row = 0
    private var index = 0
    private var left = 0
    private var bottom = 0
    private var cell = 0
    private var holding = false
    private val pad get() = dp(3)
    private val rowHeight get() = dp(36)
    private val edge get() = dp(4)
    val choosing get() = holding
    fun selected() = rows.getOrNull(row)?.getOrNull(index)
    fun clear() {
        panel?.let { host.overlay.remove(it) }; panel = null; rows = emptyList(); holding = false
        if (dimmed) { host.overlay.remove(scrim); dimmed = false }
    }
    /** A key the keys were drawn again without, while its finger was down, has nothing to show a pop-up over. */
    private fun inHost(key: View): Boolean {
        var parent = key.parent
        while (parent != null) { if (parent === host) return true; parent = parent.parent }
        return false
    }
    /** The key's pop-up: one option shows the letter above the finger; more are a held key's list in one
     * row, the first under the finger and the rest reading away from the nearer edge. */
    fun present(key: View, options: List<String>) = show(key, listOf(options), 0, options.size > 1)
    /** A held key's options in rows, the first row nearest the key, with [default] of it under the finger;
     * held with a single option, that option still types on lifting. [shift] moves the list sideways ([flickShift]). */
    fun hold(key: View, options: List<List<String>>, default: Int = 0, ordered: Boolean = false, shift: Int = 0) =
        show(key, options, default, true, ordered, shift)
    /** How wide each of a held list's [columns] options is over [key]. */
    private fun holdCell(key: View, columns: Int) =
        minOf(key.width.coerceIn(dp(28), dp(38)), (host.width - 2 * (edge + pad)) / columns)
    /** The [flickShift] of [options] for a finger at [x] in [key]'s own coordinates, or null while it is still on the key. */
    fun flickShift(key: View, options: List<List<String>>, x: Float): Int? =
        if (options.isEmpty()) null else flickShift(x - key.width / 2, key.width, holdCell(key, options.maxOf { it.size }))
    /** [ordered]: a one-row list keeps its order left to right wherever the key is (SwiftKey layout's period, whose
     * flicks pick by direction), instead of reading away from the nearer edge. */
    private fun show(key: View, options: List<List<String>>, default: Int, hold: Boolean, ordered: Boolean = false, shift: Int = 0) {
        clear()
        if (host.width <= 0 || options.firstOrNull().isNullOrEmpty() || !inHost(key)) return
        val r = Rect(0, 0, key.width, key.height); host.offsetDescendantRectToMyCoords(key, r)
        val reverse = !ordered && hold && options.size == 1 && options[0].size > 1 && r.centerX() > host.width * .52
        rows = if (reverse) listOf(options[0].reversed()) else options
        holding = hold; row = 0
        index = (if (reverse) rows[0].lastIndex - default else default).coerceIn(0, rows[0].lastIndex)
        val columns = rows.maxOf { it.size }
        cell = if (hold) holdCell(key, columns) else key.width + dp(6)
        val w = cell * columns + 2 * pad; val h = rowHeight * rows.size + 2 * pad
        left = (listLeft(r.centerX(), index, cell, shift) - pad).coerceIn(edge, host.width - w - edge)
        val y = (r.top - h - dp(2)).coerceAtLeast(0)
        bottom = y + h
        val bar = LinearLayout(context).apply {
            orientation = LinearLayout.VERTICAL
            background = face(paints.popup, 10, true); setPadding(pad, pad, pad, pad)
            importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_NO_HIDE_DESCENDANTS
        }
        for (line in rows.asReversed()) bar.addView(LinearLayout(context).apply {
            for (s in line) addView(TextView(context).apply {
                text = s; gravity = Gravity.CENTER; setTextColor(paints.ink)
                useInter(500); textSize = if (hold) 21f else 27f; includeFontPadding = false
            }, LinearLayout.LayoutParams(cell, -1))
        }, LinearLayout.LayoutParams(-1, rowHeight))
        panel = bar; highlight()
        bar.measure(View.MeasureSpec.makeMeasureSpec(w, View.MeasureSpec.EXACTLY), View.MeasureSpec.makeMeasureSpec(h, View.MeasureSpec.EXACTLY))
        bar.layout(left, y, left + w, y + h)
        if (hold) { scrim.layout(0, 0, host.width, host.height); host.overlay.add(scrim); dimmed = true }
        host.overlay.add(bar)
    }
    /** The finger moved to ([x], [y]) in the host's coordinates: the option under it, the nearest row's below the list. */
    fun move(x: Float, y: Float) {
        if (!holding) return
        val nextRow = ((bottom - pad - y) / rowHeight).toInt().coerceIn(0, rows.lastIndex)
        val next = ((x - left - pad) / cell).toInt().coerceIn(0, rows[nextRow].lastIndex)
        if (row != nextRow || index != next) { row = nextRow; index = next; highlight() }
    }
    private fun highlight() {
        val bar = panel ?: return
        for ((r, line) in rows.withIndex()) {
            val cells = bar.getChildAt(rows.lastIndex - r) as LinearLayout
            for (i in line.indices) {
                val label = cells.getChildAt(i) as TextView
                val on = holding && r == row && i == index
                label.background = if (on) face(paints.choice, 7) else null
                label.setTextColor(if (on) paints.choiceInk else paints.ink)
            }
        }
    }
    companion object {
        private val accents = mapOf('e' to "eèéêëēėę", 'a' to "aàáâäæãåā", 'i' to "iìíîïīį",
            'o' to "oôöòóœøōõ", 'u' to "uûüùúū", 'y' to "yÿ", 'n' to "nñń", 'c' to "cçćč",
            's' to "sßśš", 'z' to "zžźż", 'l' to "lł", 'ñ' to "ñn")
        /** Apple's Arabic callouts (iOS 26.5 simulator, iPhone Hex's Arabic): ا has أ إ آ, ي and ى have ئ, و has ؤ,
         * ه has ة, ء has the four seats, and ل has لا. A letter not listed holds nothing. */
        private val arabicHolds = mapOf(
            'ا' to listOf("ا", "أ", "إ", "آ"),
            'ي' to listOf("ي", "ئ"),
            'ى' to listOf("ى", "ئ"),
            'و' to listOf("و", "ؤ"),
            'ه' to listOf("ه", "ة"),
            'ء' to listOf("ء", "أ", "إ", "ؤ", "ئ"),
            'ل' to listOf("ل", "لا"),
        )
        fun options(c: Char, language: String): List<String> {
            // Türkçe's I is ı's capital and İ is i's, so a shifted key still finds its own holds.
            val lower = LetterCase.lower(c, language)
            // Labs › Keyboard › Arabic layout: the hamza seats and the forms Arabic writes a letter in, as Apple's
            // Arabic keyboard holds them (iPhone Hex's Arabic, #2433). Arabic has no capitals, and لا is a form of
            // its own rather than two letters.
            if (language == "ar") return arabicHolds[lower].orEmpty()
            val raw = when (language) {
                "es" -> when (lower) {
                    'a' -> "aáàäâãåąæāª"; 'e' -> "eéèëêęėē"; 'i' -> "iíïìîįī"; 'o' -> "oóòöôõøœōº"; 'u' -> "uúüùûū"; else -> accents[lower]
                }
                "nb" -> when (lower) {
                    'a' -> "aàáâäãā"; 'o' -> "oôöòóœōõ"; 'æ' -> "æä"; 'ø' -> "øö"; else -> accents[lower]
                }
                // Gboard's French and Italian long-press lists (Pixel 8 emulator, black box), most used first;
                // the apostrophe key holds the typographic quotes Gboard offers there.
                "fr" -> when (lower) {
                    'a' -> "aàâæáäãåāª"; 'e' -> "eéèêëēęė"; 'i' -> "iîïìíīįĩ"; 'o' -> "oôœöòóõøōº"; 'u' -> "uùûüúūũ"
                    'y' -> "yÿ"; 'c' -> "cçćč"; 'n' -> "nñ"; 's' -> "sß"; '\'' -> "'’‘‚‹›"; else -> null
                }
                "it" -> when (lower) {
                    'a' -> "aàáâäæãåāª"; 'e' -> "eèéêëęėē"; 'i' -> "iìíîïĩīį"; 'o' -> "oòóôöõøœōº"; 'u' -> "uùúûüũū"
                    'c' -> "cçčć"; 'n' -> "nñ"; 's' -> "sß"; else -> null
                }
                "de" -> when (lower) {
                    'a' -> "aàáâæãåā"; 'o' -> "oôòóœøōõ"; 'u' -> "uûùúū"; else -> accents[lower]
                }
                // Labs › Keyboard › Compact German layout: no umlaut keys, so each umlaut is its letter's first hold.
                KeyboardLetters.COMPACT_GERMAN -> when (lower) {
                    'a' -> "aäàáâæãåā"; 'o' -> "oöôòóœøōõ"; 'u' -> "uüûùúū"; else -> accents[lower]
                }
                // iPhone Hex's Portuguese long presses (KeyboardLanguage.swift), Portugal's and Brazil's
                // letters first; other letters hold nothing.
                "pt" -> when (lower) {
                    'a' -> "aáãàâäåæª"; 'e' -> "eéêèęėēë"; 'i' -> "iíîìïįī"; 'o' -> "oôóõòöœøōº"; 'u' -> "uúüùûū"
                    'c' -> "cç"; 'n' -> "nñ"; else -> null
                }
                // ЙЦУКЕН's two letters without keys of their own, held as on iPhone Hex.
                "ru" -> when (lower) { 'е' -> "её"; 'ь' -> "ьъ"; else -> null }
                // iPhone Hex's Hungarian holds (KeyboardLanguage.swift), the same on QWERTZ and QWERTY: its own
                // accent right after the base (ó ö ő on o, ú ü ű on u), then the neighbouring Latin ones. Its
                // consonants hold nothing.
                "hu", KeyboardLetters.HUNGARIAN_QWERTY -> when (lower) {
                    'a' -> "aáàâäæãåąā"; 'e' -> "eéèêëěėęē"; 'i' -> "iíîïìįī"; 'o' -> "oóöőôòõœøō"; 'u' -> "uúüűûùū"
                    else -> null
                }
                // iPhone Hex's Svenska holds (KeyboardLanguage.swift), Apple's Swedish options: each letter's own
                // accents, Ö holding Ø and Ä holding Æ, and the other consonants nothing. No danish ä on a, since
                // Swedish has ä's own key.
                "sv" -> when (lower) {
                    'a' -> "aáàâãāạæ"; 'e' -> "eêëéèēẽėęǝẹ"; 'i' -> "iïíìîĩīị"; 'o' -> "oőọȯøōôóœòõ"
                    'u' -> "uụūûúüùũů"; 'y' -> "yẏȳŷýÿỳỹẙɏ"; 't' -> "tŧțṱṯþ"; 's' -> "sßśšŝṣș"
                    'd' -> "dđðḓď"; 'g' -> "gǥǧģ"; 'k' -> "kǩḵķ"; 'l' -> "lł"; 'ö' -> "öø"; 'ä' -> "äæ"
                    'z' -> "zžʒǯ"; 'c' -> "cçčĉ"; 'n' -> "nñňṋṉŋ"
                    else -> null
                }
                // Türkçe: the circumflex first, then the other i, then loanwords' accents. ğ, ü, ş, ö and ç have
                // keys of their own, so they hold nothing and no vowel or consonant offers them again.
                "tr" -> when (lower) {
                    'a' -> "aâäàáãåæ"; 'e' -> "eêëèéə"; 'ı' -> "ıiîïìí"; 'i' -> "iîıïìí"; 'o' -> "oôœòóõø"
                    'u' -> "uûùúū"; 'c' -> "cćč"; 's' -> "sßśš"; 'n' -> "nñń"; 'y' -> "yÿ"; 'z' -> "zžźż"; 'l' -> "lł"
                    else -> null
                }
                // Ελληνικά: each vowel's tonos form, ι and υ also with the diaeresis and with both. ΐ and ΰ have no
                // capital, so a shifted key leaves them out. The consonants hold nothing (ς has its own key).
                "el" -> when (lower) {
                    'α' -> "αά"; 'ε' -> "εέ"; 'η' -> "ηή"; 'ο' -> "οό"; 'ω' -> "ωώ"
                    'ι' -> if (c.isUpperCase()) "ιίϊ" else "ιίϊΐ"
                    'υ' -> if (c.isUpperCase()) "υύϋ" else "υύϋΰ"
                    else -> null
                }
                else -> accents[lower]
            }
            return raw.orEmpty().map { (if (c.isUpperCase()) (if (it == 'ß') 'ẞ' else LetterCase.upper(it, language)) else it).toString() }
        }

        /** What a held letter offers: on row 1 its digit first, under the finger (Gboard types the digit
         * when a held q to p lifts), then its accents with the letter itself. With [symbolsOnLetters], a
         * letter with no digit to show offers its symbol first instead: Gboard's on the second and third
         * rows. On the top row, while the number row holds its digit, Gboard's set only fills in for a
         * letter with no home- or bottom-row symbol of its own. [currency] is Labs › Keyboard › Local
         * currency's symbol, which takes $'s place on d as it does on the ?123 page. With [swiftKey] (Labs ›
         * Keyboard › SwiftKey layout) the symbol is SwiftKey's instead ([swiftKeySymbol]), the digit still first. */
        fun holds(c: Char, language: String, digit: Char?, symbolsOnLetters: Boolean = false,
                  topRow: Boolean = false, currency: Char? = null, swiftKey: Boolean = false): List<String> {
            val accents = options(c, language)
            val symbol = when {
                swiftKey -> swiftKeySymbol(c, topRow, currency)
                symbolsOnLetters -> letterSymbol(c, topRow, currency)
                else -> null
            }
            val first = digit?.toString() ?: symbol?.toString()
            return if (first == null) accents else listOf(first) + accents
        }

        // Gboard's symbols on the second and third letter rows, the same the ?123 page draws there, keyed
        // by letter so every layout keeps them wherever it draws that letter. A row-1 letter with none of
        // its own keeps the digit Hex already offers. Español's tenth home-row key, ñ, holds Gboard's /.
        private val letterSymbols = mapOf('a' to '@', 's' to '#', 'd' to '$', 'f' to '_', 'g' to '&',
            'h' to '-', 'j' to '+', 'k' to '(', 'l' to ')', 'ñ' to '/', 'z' to '*', 'x' to '"', 'c' to '\'',
            'v' to ':', 'b' to ';', 'n' to '!', 'm' to '?')
        // Gboard's top row, which the number row leaves without digits. Keyed by letter too, but offered
        // only while the letter is drawn on row 1, so AZERTY's q/w and QWERTZ's y keep none where their
        // layouts draw them lower. Türkçe Q draws dotless ı where QWERTY draws i, so it holds i's symbol; its
        // shifted I already finds it as i.
        private val topRowSymbols = mapOf('q' to '%', 'w' to '\\', 'e' to '|', 'r' to '=', 't' to '[',
            'y' to ']', 'u' to '<', 'i' to '>', 'ı' to '>', 'o' to '{', 'p' to '}')
        fun letterSymbol(c: Char, topRow: Boolean = false, currency: Char? = null): Char? {
            val lower = c.lowercaseChar()
            // A local currency replaces Gboard's $ on d, as it does on the ?123 page's own key.
            if (lower == 'd' && currency != null) return currency
            return letterSymbols[lower] ?: (if (topRow) topRowSymbols[lower] else null)
        }

        // Labs › Keyboard › SwiftKey layout: Microsoft SwiftKey's held symbols (English QWERTY, Android), keyed by
        // letter as Gboard's are. The top row's are offered only while the number row shows the digits; otherwise
        // row 1 keeps its digit, as SwiftKey's does.
        private val swiftKeySymbols = mapOf('a' to '@', 's' to '#', 'd' to '&', 'f' to '*', 'g' to '-',
            'h' to '+', 'j' to '=', 'k' to '(', 'l' to ')', 'z' to '_', 'x' to '$', 'c' to '"',
            'v' to '\'', 'b' to ':', 'n' to ';', 'm' to '/')
        private val swiftKeyTopRow = mapOf('q' to '%', 'w' to '^', 'e' to '~', 'r' to '|', 't' to '[',
            'y' to ']', 'u' to '<', 'i' to '>', 'ı' to '>', 'o' to '{', 'p' to '}')
        /** A letter's SwiftKey symbol; [topRow] while the letter is drawn on row 1 beside the number row. A local
         * currency takes $'s place on x, as it does on the 123 page. */
        fun swiftKeySymbol(c: Char, topRow: Boolean = false, currency: Char? = null): Char? {
            val lower = c.lowercaseChar()
            if (lower == 'x' && currency != null) return currency
            return swiftKeySymbols[lower] ?: (if (topRow) swiftKeyTopRow[lower] else null)
        }

        // Gboard's held symbols (Pixel 8 emulator, API 36, black box): the option Gboard selects first,
        // then the rest left to right. Digits offer themselves first. Each key here is drawn on one of the
        // two symbol pages, < and > as the =< page's keys beside space; ? and ! hold Spanish's ¿ and ¡,
        // which neither page has a key of its own for.
        private val symbols = mapOf('1' to "1½⅓¼⅕⅙⅐⅛⅑⅒", '2' to "2⅔⅖", '3' to "3⅗¾⅜", '4' to "4⅘", '5' to "5⅝⅚",
            '7' to "7⅞", '0' to "0∅ⁿ", '#' to "№", '$' to "¢€£₹¥₱₺", '-' to "_—–·", '+' to "±", '(' to "<[{",
            ')' to ">]}", '*' to "†★‡", '"' to "”„“«»", '\'' to "’‚‘‹›", '!' to "¡", '?' to "¿‽", '.' to "…",
            '%' to "‰℅", '^' to "↑←↓→", '=' to "≠∞≈", '<' to "≤«‹⟨", '>' to "≥⟩»›", '•' to "♪♣♠♥♦")
        /** A symbol key's held options. With a Labs local currency in [currency]'s place, that key offers the
         * $ it replaced first and the list has no duplicate of itself. العربية's ١ to ٠ also offer the Latin
         * digit they stand for, so a code or a number can still be typed in Hex's Arabic digits' layout. */
        fun symbolHolds(c: Char, currency: Char? = null): List<String> {
            arabicDigits[c]?.let { return listOf(c.toString(), it.toString()) }
            val held = if (currency != null && c == currency) "\$" + symbols.getValue('$') else symbols[c].orEmpty()
            return held.filter { it != currency }.map { it.toString() }
        }

        /** العربية's Eastern Arabic digits as the Latin ones they stand for, held second on the ?123 page. */
        private val arabicDigits = "١٢٣٤٥٦٧٨٩٠".withIndex().associate { (i, c) -> c to "1234567890"[i] }

        /** The period key's held punctuation on the letters page, as Gboard's three rows (nearest the key
         * first), with the comma under the finger. */
        val periodHolds = listOf(listOf("(", ")", "#", "!", ",", "?"), listOf("-", ":", "@", "'", "/", ";"),
            listOf("·", "_", "&", "%", "\"", "+"))
        const val PERIOD_DEFAULT = 4
        /** Where a held list's first option starts, with option [index] over the key's [middle], moved by [shift]. */
        fun listLeft(middle: Int, index: Int, cell: Int, shift: Int) = middle - cell * index - cell / 2 + shift
        /** A slide off a key [keyWidth] wide whose options are [cell] wide, the finger now [fromMiddle] of it: null until
         * it is past the key's edge (and the middle option's, on a key narrower than that), then how far to move the list
         * so the option beside the middle one starts at that edge. On a key no wider than its options that is nothing;
         * on a wide one (a tablet, a phone turned) the finger would otherwise already be options further along. */
        fun flickShift(fromMiddle: Float, keyWidth: Int, cell: Int): Int? {
            val half = cell - cell / 2
            val reach = maxOf(half, keyWidth - keyWidth / 2)
            return when { fromMiddle > reach -> reach - half; fromMiddle < -reach -> half - reach; else -> null }
        }

        /** SwiftKey layout's held period: one row, the period under the finger. A sideways flick picks at once. */
        val swiftKeyPeriodHolds = listOf(listOf("!", ",", ".", "?"))
        const val SWIFTKEY_PERIOD_DEFAULT = 2
    }
}
