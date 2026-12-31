package ly.anoma.hex.keyboard

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

/** Labs › Keyboard › Offer links, emails and codes (CopiedParts.kt, #4980): the part a copy offers by itself, and the
 * numbers that are never taken for a code. */
class CopiedPartsTest {
    private fun finds(part: String?, text: String) = assertEquals(text, part, CopiedParts.find(text))

    @Test fun aCodeIsFoundInAVerificationMessage() {
        finds("482913", "Your Acme verification code is 482913. Don't share this code with anyone.")
        finds("482913", "482913 is your Acme verification code")
        finds("4829", "Your code:\n4829\nIt expires in 10 minutes")
        finds("482913", "G-482913 is your Google verification code.")
        finds("482913", "Use 482-913 to verify your account")
        finds("482913", "Your code is 482 913")
        finds("2024", "PIN: 2024")
    }

    @Test fun aCodeIsFoundInOtherLanguages() {
        finds("482913", "Dein Bestätigungscode lautet 482913")
        finds("482913", "Tu código de verificación es 482913")
        finds("482913", "Ваш код: 482913")
        finds("482913", "Doğrulama kodunuz 482913")
        finds("482913", "【Acme】验证码482913，5分钟内有效。")
    }

    @Test fun anAmountOrACardBesideTheCodeIsNotTheCode() {
        finds("482913", "OTP for payment of INR 4500 on card ending 4321 is 482913")
        finds("482913", "Code for your $1200 transfer: 482913. Call 5551234 for help")
    }

    @Test fun aNumberThatIsNotACodeIsNotOffered() {
        finds(null, "Lunch is at 1230, table 48291")
        finds(null, "Zip code 90210")
        finds(null, "Your discount code 482913")
        finds(null, "Verify by phone: +1 (555) 123-4567")
        finds(null, "Verify your email by 5 March 2027")
        finds(null, "The code changed on 2027-01-05")
        finds(null, "Your order 48213377 has shipped. Use code SAVE20 next time")
        finds(null, "code 482913 " + "x".repeat(1_000))
    }

    @Test fun aLinkIsFoundWithoutTheSentencesMarks() {
        finds("https://example.com/a?b=1", "See https://example.com/a?b=1.")
        finds("https://example.com/a", "It's there (https://example.com/a), have a look")
        finds("https://example.com/a_(b)", "See https://example.com/a_(b)")
        finds("www.example.com", "Go to www.example.com!")
        finds(null, "Links start with https:// or www.")
    }

    @Test fun aSchemeOrWwwAloneIsNotALink() {
        finds(null, "Does it start with www.? No")
        finds(null, "It has a prefix (www.)")
        finds(null, "Either www., or nothing")
        finds(null, "It starts with www...")
        finds(null, "It starts with https://www. always")
        finds(null, "Try www.example, maybe")
        finds("https://example.com", "Not www., but https://example.com")
    }

    @Test fun anIpv6LinkNeedsItsClosingBracket() {
        finds("http://[::1]:8080/a", "Open http://[::1]:8080/a.")
        finds(null, "Open http://[::1 now")
        finds(null, "Open https://[link] now")
    }

    @Test fun deCodeAndEnCodeAreCodesButDecodeIsNot() {
        finds("482913", "De code is 482913")
        finds("482913", "Vul de code 482913 in")
        finds("482913", "Numéro de code : 482913")
        finds("482913", "Entrez en code 482913")
        finds(null, "Decode 482913 first")
        finds(null, "Encode 482913 first")
        finds(null, "Unicode 482913 is unassigned")
    }

    @Test fun aNumberInsideALinkIsNotACode() =
        finds("https://example.com/verify?code=482913", "Verify here: https://example.com/verify?code=482913")

    @Test fun anEmailAddressIsFound() {
        finds("ana.b+x@mail.example.com", "Write to ana.b+x@mail.example.com.")
        finds("ana@www.example.com", "Write to ana@www.example.com")
        finds(null, "Ask @ana about it")
    }

    @Test fun aCodeComesBeforeALinkAndALinkBeforeAnEmail() {
        finds("482913", "Your code is 482913. Help: https://example.com")
        finds("https://example.com", "ana@example.com, https://example.com")
    }

    @Test fun aCopyThatIsOnlyThePartHasNoPart() {
        assertNull(CopiedParts.find(" https://example.com/a\n"))
        assertNull(CopiedParts.find("ana@example.com"))
        assertNull(CopiedParts.find("482913"))
    }
}
