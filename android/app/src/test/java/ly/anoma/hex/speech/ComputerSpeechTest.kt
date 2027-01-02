package ly.anoma.hex.speech

import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.IOException
import java.nio.ByteBuffer
import java.nio.ByteOrder

class ComputerSpeechTest {
    private val options = SpeechOptions(Style.Verbatim, DictationLanguage.English, false, false)
    private val computer = Computer("http://100.101.1.2:47831", "hexp_" + "a".repeat(64))

    private class Sent(val method: String, val url: String, val headers: Map<String, String>, val body: ByteArray?)

    /** A computer that answers each request with [answer]. */
    private class FakeComputer(val answer: (Sent) -> ComputerTransport.Answer) : ComputerTransport {
        val sent = mutableListOf<Sent>()
        override fun send(method: String, url: String, headers: Map<String, String>, body: ByteArray?, readMs: Int,
                          opened: (java.net.HttpURLConnection) -> Unit): ComputerTransport.Answer {
            val request = Sent(method, url, headers, body)
            sent += request
            return answer(request)
        }
    }

    private class FakeLocal : Recognizer {
        var decoded = 0
        var prepared = 0
        override fun prepare(options: SpeechOptions): Boolean { prepared++; return true }
        override fun decode(pcm: ShortArray, count: Int, options: SpeechOptions, job: Long): Heard {
            decoded++
            return Heard("on the phone")
        }
    }

    private fun answer(status: Int, body: String = "") = ComputerTransport.Answer(status, body)

    @Test fun httpGoesOnlyToATailnetOrPrivateAddressWrittenAsNumbers() {
        for (allowed in listOf("http://100.101.1.2:47831", "http://192.168.1.20:47831", "http://10.0.0.5:47831/",
                "http://172.16.4.4:47831", "http://[fd7a:115c:a1e0::9]:47831", "https://mac.tail1234.ts.net",
                "https://example.com")) {
            assertNull(allowed, ComputerAddress.problem(allowed))
        }
        for (unencrypted in listOf("http://8.8.8.8:47831", "http://mac.local:47831", "http://mac.tail1234.ts.net",
                "http://100.128.0.1:47831", "http://172.32.0.1:47831", "http://[2001:db8::1]:47831", "http://127.0.0.1:47831")) {
            assertEquals(unencrypted, ComputerAddress.Problem.Unencrypted, ComputerAddress.problem(unencrypted))
        }
        for (wrong in listOf("", "100.101.1.2:47831", "ftp://100.101.1.2", "https://mac.local/hex", "https://me@mac.local",
                "https://mac.local/?a=1", "not an address")) {
            assertEquals(wrong, ComputerAddress.Problem.NotAnAddress, ComputerAddress.problem(wrong))
        }
    }

    @Test fun theDesktopsPairingLinkReadsBack() {
        // Exactly what desktop Hex's `hex phones pair` QR code holds (src/phones.rs, pairing_link).
        val offer = PairingOffer.fromLink("hex-pair://v1?url=http%3A%2F%2F%5Bfd7a%3A%3A9%5D%3A47831&code=ABCDE-FGHJK")
        assertEquals(PairingOffer("http://[fd7a::9]:47831", "ABCDE-FGHJK"), offer)
        assertNull(PairingOffer.fromLink("hex-pair://v2?url=http%3A%2F%2F10.0.0.1%3A47831&code=A"))
        assertNull(PairingOffer.fromLink("https://v1?url=http%3A%2F%2F10.0.0.1%3A47831&code=A"))
        assertNull(PairingOffer.fromLink("hex-pair://v1?url=http%3A%2F%2F8.8.8.8%3A47831&code=A"))
        assertNull(PairingOffer.fromLink("hex-pair://v1?url=http%3A%2F%2F10.0.0.1%3A47831"))
    }

    @Test fun pairingTradesTheCodeForThisPhonesToken() {
        val fake = FakeComputer { answer(200, """{"token":"hexp_abc","id":"a1b2c3d4","name":"Pixel","apiVersion":"2"}""") }
        val paired = ComputerClient(fake).pair(PairingOffer("http://100.101.1.2:47831/", "ABCDE-FGHJK"), "Pixel \"8\"")
        assertEquals(ComputerClient.Paired.Done(Computer("http://100.101.1.2:47831", "hexp_abc")), paired)
        assertEquals("http://100.101.1.2:47831/pair", fake.sent.single().url)
        assertEquals("""{"code":"ABCDE-FGHJK","name":"Pixel \"8\""}""", String(fake.sent.single().body!!))
        assertEquals(ComputerClient.Paired.WrongCode,
            ComputerClient(FakeComputer { answer(403, """{"code":"pairing-code-wrong"}""") }).pair(PairingOffer(computer.url, "x"), "P"))
        assertEquals(ComputerClient.Paired.NoCode,
            ComputerClient(FakeComputer { answer(403, """{"code":"pairing-not-started"}""") }).pair(PairingOffer(computer.url, "x"), "P"))
        assertEquals(ComputerClient.Paired.Unreachable,
            ComputerClient(FakeComputer { throw IOException("refused") }).pair(PairingOffer(computer.url, "x"), "P"))
    }

    @Test fun aShortDictationIsOneWavClipWithThePhonesToken() {
        val fake = FakeComputer { answer(200, """{"transcript":"hello there","durationMs":1000}""") }
        val pcm = ShortArray(16_000) { (it % 100).toShort() }
        assertEquals(ComputerResult.Text("hello there"), ComputerClient(fake).transcribe(computer, pcm, pcm.size))
        val sent = fake.sent.single()
        assertEquals("POST", sent.method)
        assertEquals("http://100.101.1.2:47831/transcriptions", sent.url)
        assertEquals("Bearer ${computer.token}", sent.headers["Authorization"])
        assertEquals("audio/wav", sent.headers["Content-Type"])
        val wav = sent.body!!
        assertEquals(44 + pcm.size * 2, wav.size)
        val header = ByteBuffer.wrap(wav).order(ByteOrder.LITTLE_ENDIAN)
        assertEquals("RIFF", String(wav, 0, 4)); assertEquals("WAVE", String(wav, 8, 4))
        assertEquals(1, header.getShort(22).toInt()); assertEquals(16_000, header.getInt(24))
        assertEquals(16, header.getShort(34).toInt()); assertEquals(pcm.size * 2, header.getInt(40))
        assertEquals(pcm[99], header.getShort(44 + 99 * 2))
    }

    @Test fun aLongDictationStreamsInPiecesAndFinishes() {
        val fake = FakeComputer { sent ->
            when {
                sent.url.endsWith("/streams") -> answer(201, """{"id":3,"ownerToken":"hex_owner"}""")
                sent.url.endsWith("/audio") -> answer(204)
                sent.url.endsWith("/finish") -> answer(200, """{"text":"a long one","segments":[],"durationMs":40000}""")
                else -> answer(404)
            }
        }
        val pcm = ShortArray(40 * 16_000)
        assertEquals(ComputerResult.Text("a long one"), ComputerClient(fake).transcribe(computer, pcm, pcm.size))
        val pushes = fake.sent.filter { it.url.endsWith("/streams/3/audio") }
        assertEquals(5, pushes.size)
        assertTrue(pushes.all { it.headers["X-Hex-Stream-Token"] == "hex_owner" && it.body!!.size <= 256 * 1024 })
        assertEquals(pcm.size * 2, pushes.sumOf { it.body!!.size })
        assertEquals("http://100.101.1.2:47831/streams/3/finish", fake.sent.last().url)
    }

    @Test fun aRefusedPushCancelsTheStream() {
        val fake = FakeComputer { sent ->
            when {
                sent.url.endsWith("/streams") -> answer(201, """{"id":3,"ownerToken":"hex_owner"}""")
                sent.url.endsWith("/audio") -> answer(429, """{"code":"stream-backlog-full"}""")
                else -> answer(204)
            }
        }
        val pcm = ShortArray(40 * 16_000)
        assertEquals(ComputerResult.Unavailable, ComputerClient(fake).transcribe(computer, pcm, pcm.size))
        assertTrue(fake.sent.last().url.endsWith("/streams/3/cancel"))
    }

    @Test fun aComputerThatCantAnswerLeavesItToThePhone() {
        val local = FakeLocal()
        val busy = ComputerSpeech(local,
            ComputerClient(FakeComputer { answer(503, """{"code":"computer-busy"}""") })) { ComputerChoice(computer, only = false) }
        val heard = busy.decode(ShortArray(16_000), 16_000, options, 1)
        assertEquals("on the phone", heard.text)
        assertEquals(COMPUTER_FALLBACK_NOTE, heard.note)
        assertEquals(1, local.decoded)
        val unreachable = ComputerSpeech(local,
            ComputerClient(FakeComputer { throw IOException("timed out") })) { ComputerChoice(computer, only = false) }
        assertEquals("on the phone", unreachable.decode(ShortArray(16_000), 16_000, options, 2).text)
    }

    @Test fun useOnlyMyComputerNeverTouchesThePhonesModel() {
        val local = FakeLocal()
        val speech = ComputerSpeech(local,
            ComputerClient(FakeComputer { throw IOException("timed out") })) { ComputerChoice(computer, only = true) }
        assertFalse(speech.prepare(options))
        val heard = speech.decode(ShortArray(16_000), 16_000, options, 1)
        assertNull(heard.text)
        assertEquals(COMPUTER_UNREACHABLE_NOTE, heard.note)
        assertEquals(0, local.decoded)
        assertEquals(0, local.prepared)
        val revoked = ComputerSpeech(local,
            ComputerClient(FakeComputer { answer(401) })) { ComputerChoice(computer, only = true) }
        assertEquals(COMPUTER_UNPAIRED_NOTE, revoked.decode(ShortArray(16_000), 16_000, options, 2).note)
    }

    @Test fun theComputersTextNeedsNoPhoneModel() {
        val local = FakeLocal()
        val speech = ComputerSpeech(local,
            ComputerClient(FakeComputer { answer(200, """{"transcript":"from the computer"}""") })) { ComputerChoice(computer, only = false) }
        assertFalse("nothing loads on the phone ahead of a dictation", speech.prepare(options))
        assertEquals("from the computer", speech.decode(ShortArray(16_000), 16_000, options, 1).text)
        assertEquals(0, local.decoded)
    }

    @Test fun withTheLabOffEverythingIsLocal() {
        val local = FakeLocal()
        val fake = FakeComputer { answer(200, """{"transcript":"never"}""") }
        val speech = ComputerSpeech(local, ComputerClient(fake)) { ComputerChoice(null, only = true) }
        assertTrue(speech.prepare(options))
        assertEquals("on the phone", speech.decode(ShortArray(16_000), 16_000, options, 1).text)
        assertTrue("no request leaves the phone", fake.sent.isEmpty())
    }

    @Test fun quotingEscapesWhatJsonNeeds() {
        assertEquals("\"a\\\"b\\\\c\\u000a\"", ComputerClient.quote("a\"b\\c\n"))
        assertArrayEquals(byteArrayOf(1, 0, -1, -1), ComputerClient.wav(shortArrayOf(1, -1), 2).copyOfRange(44, 48))
    }
}
