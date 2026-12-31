package ly.anoma.hex.keyboard

/** Labs › Keyboard › Offer links, emails and codes (#4980): the one part of a fresh copy worth pasting by itself, beside
 * Offer what I just copied's chip. It only reads the text that chip already offers, on this phone, and keeps nothing.
 * A missed part costs nothing (the whole text is still offered), so whatever is in doubt is no part. */
internal object CopiedParts {
    /** A verification message is short: a number in a longer text is never taken for a code. */
    private const val CODE_TEXT = 1_000
    /** How far a code may be from the word that says it is one. */
    private const val CODE_GAP = 60

    private val link = Regex("""(?<![A-Za-z0-9@._-])(?:https?://|www\.)[^\s<>"“”„«»，。；：！？（）【】《》、]+""", RegexOption.IGNORE_CASE)
    /** What a link still is once trimmed: a scheme and a host (an IPv6 one closed), or www. and a name with a dot. */
    private val wholeLink = Regex("""^(?:https?://(?!www\.?$)(?:[\p{L}\p{N}]|\[[0-9a-f]*:[0-9a-f:.]*\])""" +
        """|www\.[\p{L}\p{N}][^/?#]*\.[\p{L}\p{N}])""", RegexOption.IGNORE_CASE)
    private val email = Regex("""(?<![A-Za-z0-9._%+-])[A-Za-z0-9][A-Za-z0-9._%+-]*@[A-Za-z0-9-]+(?:\.[A-Za-z0-9-]+)*\.[A-Za-z]{2,}""")

    /** Words that say a number near them is a code, in the languages Hex dictates and a few more. */
    private val codeWord = Regex(
        """(?<!\p{L})(?:\p{L}*(?:code|kode)|kod(?:u|en|unuz)?|c[óo]digo|codice|код|otp|(?-i:PIN|TAN)|passcode|""" +
            """verify|verification|one-time password|einmalpasswort|clave|şifre(?:niz)?)(?!\p{L})""" +
            """|验证码|驗證碼|校验码|动态码|認証コード|인증번호|인증 ?코드""", RegexOption.IGNORE_CASE)
    /** Codes that verify nothing: a postcode, a discount, an error. "De code" and "en code" are Dutch and French for a
     * code, so decode, encode and unicode count only as one word. */
    private val otherCode = Regex(
        """(?<!\p{L})(?:(?:zip|postal|post|area|country|promo|discount|coupon|voucher|gift|referral|error|status|exit|""" +
            """source|bar|qr|sort|product|gutschein|rabatt|fehler)[ -]?code|(?:de|en|uni)-?code""" +
            """|(?:code|c[óo]digo|codice)\s+(?:postal|promo|promocional|sconto|fiscale|barre))(?!\p{L})""", RegexOption.IGNORE_CASE)
    /** 4 to 8 digits, or two groups of three; Google's "G-" stays out, as its field shows it already. */
    private val number = Regex("""(?<![A-Za-z0-9])(?:G-)?(\d{3}[ -]\d{3}|\d{4,8})(?![A-Za-z0-9])""")
    /** What right before a number makes it an amount, a phone or card number, a date or an order. */
    private val notCodeBefore = Regex(
        """(?:[$€£¥₹₽₺+#/_@.,-]|[$€£¥₹₽₺] |\d[ :)]|\d[,)] |""" +
            """(?<![A-Za-z])(?:USD|EUR|GBP|INR|TRY|RUB|CNY|Rs\.?|card|account|acct|a/c|ending(?: in| with)?|order|ref|""" +
            """reference|invoice|number|no\.?|call|phone|tel\.?|to)[ :]{0,2})$""", RegexOption.IGNORE_CASE)
    /** The same right after it: more digits, a unit of money or a percentage. */
    private val notCodeAfter = Regex("""^(?:[.,:/-]\d| \d| ?[$€£¥₹₽₺%]| (?:USD|EUR|GBP|INR|TRY|RUB|CNY)(?![A-Za-z]))""")
    private val year = Regex("""(?:19|20)\d\d""")
    private val sentenceEnd = Regex("""[.!?]\s|[。！？]""")

    /** The code, else the first link, else the first email address in [text]; null when it has none, or is nothing else. */
    fun find(text: String): String? =
        (code(text) ?: link.findAll(text).firstNotNullOfOrNull { trimmed(it.value) } ?: email.find(text)?.value)
            ?.takeIf { it != text.trim() }

    /** The number nearest a word that says it is a code, in the same sentence, as digits alone ("123 456" is 123456). */
    private fun code(text: String): String? {
        if (text.length > CODE_TEXT) return null
        val plain = text.replace(link, " ").replace(email, " ").replace(otherCode, " ")
        val words = codeWord.findAll(plain).map { it.range }.toList()
        if (words.isEmpty()) return null
        return number.findAll(plain).mapNotNull { match ->
            val before = plain.substring(maxOf(0, match.range.first - 20), match.range.first)
            val after = plain.substring(match.range.last + 1)
            if (notCodeBefore.containsMatchIn(before) || notCodeAfter.containsMatchIn(after)) return@mapNotNull null
            val digits = match.groupValues[1].filter(Char::isDigit)
            // A year counts only right beside its word ("code: 2024").
            val reach = if (year.matches(digits)) 5 else CODE_GAP
            words.mapNotNull { word ->
                val gap = if (word.last < match.range.first) plain.substring(word.last + 1, match.range.first)
                    else plain.substring(match.range.last + 1, word.first)
                gap.length.takeIf { it <= reach && !sentenceEnd.containsMatchIn(gap) }
            }.minOrNull()?.let { digits to it }
        }.minByOrNull { it.second }?.first
    }

    /** A link without the sentence's own marks at its end; a closing bracket stays when the link opened it. Null when
     * what is left is no link: a scheme or "www." alone. */
    private fun trimmed(found: String): String? {
        var link = found
        while (link.isNotEmpty()) {
            val last = link.last()
            val open = when (last) { ')' -> '('; ']' -> '['; '}' -> '{'; else -> null }
            val extra = if (open != null) link.count { it == last } > link.count { it == open } else last in ".,;:!?'’*"
            if (!extra) break
            link = link.dropLast(1)
        }
        return link.takeIf(wholeLink::containsMatchIn)
    }
}
