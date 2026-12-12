package ly.anoma.hex.speech

import android.content.Context
import ly.anoma.hex.words.Json
import ly.anoma.hex.words.StrictJson
import java.io.ByteArrayOutputStream
import java.net.HttpURLConnection
import java.net.Inet4Address
import java.net.Inet6Address
import java.net.InetAddress
import java.net.URI
import java.net.URL
import java.net.URLDecoder
import java.nio.ByteBuffer
import java.nio.ByteOrder

/** Labs › Transcribe on my computer: a dictation's audio goes to Hex on the person's own computer (paired with
 * `hex phones pair`, Labs › Phones can dictate through this computer there), over their tailnet or home network, and its
 * text comes back. The computer answers on the model it already holds, after its own dictations. When it can't answer,
 * the phone transcribes the audio itself, or, with Use only my computer, says so. The audio is sent once and kept
 * nowhere; the phone's token is in Hex's private preferences, which backups and device transfer exclude. The wire
 * protocol is docs/phones.md in the desktop repository. */
internal data class Computer(val url: String, val token: String)

/** The address and one-time code `hex phones pair` shows, typed or from its QR code's `hex-pair://v1` link. */
internal data class PairingOffer(val url: String, val code: String) {
    companion object {
        fun fromLink(link: String): PairingOffer? {
            val uri = runCatching { URI(link.trim()) }.getOrNull() ?: return null
            if (uri.scheme != "hex-pair" || uri.host != "v1") return null
            val fields = uri.rawQuery.orEmpty().split('&').mapNotNull { pair ->
                val (name, value) = pair.split('=', limit = 2).takeIf { it.size == 2 } ?: return@mapNotNull null
                name to URLDecoder.decode(value, "UTF-8")
            }.toMap()
            val url = fields["url"] ?: return null
            val code = fields["code"] ?: return null
            return PairingOffer(url, code).takeIf { ComputerAddress.problem(url) == null && code.isNotBlank() }
        }
    }
}

internal object ComputerAddress {
    enum class Problem { NotAnAddress, Unencrypted }

    /** Null when the phone may send dictation to [url]: https to any host, or http only to a tailnet or private
     * network address written as a number, where the tailnet (or the person's own network) carries it. */
    fun problem(url: String): Problem? {
        val uri = runCatching { URI(url.trim()) }.getOrNull() ?: return Problem.NotAnAddress
        val host = uri.host?.removePrefix("[")?.removeSuffix("]") ?: return Problem.NotAnAddress
        if (uri.rawUserInfo != null || uri.rawQuery != null || uri.rawFragment != null) return Problem.NotAnAddress
        if (uri.rawPath.orEmpty().trimEnd('/').isNotEmpty()) return Problem.NotAnAddress
        return when (uri.scheme?.lowercase()) {
            "https" -> null
            "http" -> if (privateLiteral(host)) null else Problem.Unencrypted
            else -> Problem.NotAnAddress
        }
    }

    fun normalize(url: String) = url.trim().trimEnd('/')

    /** A tailnet (100.64/10, fd7a:115c:a1e0::/48) or private (10/8, 172.16/12, 192.168/16, fc00::/7) address, written
     * as numbers: never a name, which a network could resolve anywhere. */
    fun privateLiteral(host: String): Boolean {
        val numeric = host.isNotEmpty() && (host.contains(':') || host.all { it.isDigit() || it == '.' })
        if (!numeric) return false
        val address = runCatching { InetAddress.getByName(host) }.getOrNull() ?: return false
        val bytes = address.address
        return when (address) {
            is Inet4Address -> {
                val a = bytes[0].toInt() and 0xff
                val b = bytes[1].toInt() and 0xff
                a == 10 || (a == 172 && b in 16..31) || (a == 192 && b == 168) || (a == 100 && b in 64..127)
            }
            is Inet6Address -> (bytes[0].toInt() and 0xfe) == 0xfc
            else -> false
        }
    }
}

/** What the computer answered. */
internal sealed interface ComputerResult {
    data class Text(val text: String) : ComputerResult
    /** It refused this phone's token: removed with `hex phones revoke`, or paired again elsewhere. */
    data object Unpaired : ComputerResult
    /** No answer, a busy engine, or any other refusal: the phone transcribes it itself. */
    data object Unavailable : ComputerResult
}

/** One HTTP exchange. [opened] receives the connection so a discarded dictation can close it. */
internal fun interface ComputerTransport {
    fun send(method: String, url: String, headers: Map<String, String>, body: ByteArray?, readMs: Int,
             opened: (HttpURLConnection) -> Unit): Answer

    class Answer(val status: Int, val body: String)
}

internal object HttpTransport : ComputerTransport {
    /** How long to wait for the computer to accept the connection before the phone dictates itself. */
    const val CONNECT_MS = 1_500

    override fun send(method: String, url: String, headers: Map<String, String>, body: ByteArray?, readMs: Int,
                      opened: (HttpURLConnection) -> Unit): ComputerTransport.Answer {
        val connection = URL(url).openConnection() as HttpURLConnection
        try {
            opened(connection)
            connection.requestMethod = method
            connection.connectTimeout = CONNECT_MS
            connection.readTimeout = readMs
            connection.useCaches = false
            connection.instanceFollowRedirects = false
            headers.forEach { (name, value) -> connection.setRequestProperty(name, value) }
            if (body != null) {
                connection.doOutput = true
                connection.setFixedLengthStreamingMode(body.size)
                connection.outputStream.use { it.write(body) }
            }
            val status = connection.responseCode
            val stream = if (status in 200..299) connection.inputStream else connection.errorStream
            val text = stream?.use { it.readBytes().toString(Charsets.UTF_8) }.orEmpty()
            return ComputerTransport.Answer(status, text)
        } finally {
            connection.disconnect()
        }
    }
}

internal class ComputerClient(private val transport: ComputerTransport = HttpTransport) {
    @Volatile private var open: HttpURLConnection? = null
    @Volatile private var stopped = false

    sealed interface Paired {
        data class Done(val computer: Computer) : Paired
        data object WrongCode : Paired
        data object NoCode : Paired
        data object Unreachable : Paired
    }

    /** Trades [offer]'s one-time code for this phone's own token. */
    fun pair(offer: PairingOffer, phoneName: String): Paired {
        val url = ComputerAddress.normalize(offer.url)
        val body = """{"code":${quote(offer.code)},"name":${quote(phoneName)}}""".toByteArray()
        val answer = exchange("POST", "$url/pair", mapOf("Content-Type" to "application/json"), body, 10_000)
            ?: return Paired.Unreachable
        return when {
            answer.status == 200 -> field(answer.body, "token")?.let { Paired.Done(Computer(url, it)) } ?: Paired.Unreachable
            errorCode(answer.body) == "pairing-code-wrong" -> Paired.WrongCode
            errorCode(answer.body) == "pairing-not-started" -> Paired.NoCode
            else -> Paired.Unreachable
        }
    }

    /** Sends [count] samples of 16 kHz mono [pcm]: one clip up to [CLIP_SAMPLES], longer audio as a stream the computer
     * cuts at pauses. */
    fun transcribe(computer: Computer, pcm: ShortArray, count: Int): ComputerResult {
        stopped = false
        return if (count <= CLIP_SAMPLES) clip(computer, pcm, count) else stream(computer, pcm, count)
    }

    /** Closes the exchange under way: the person discarded the dictation. */
    fun stop() {
        stopped = true
        runCatching { open?.disconnect() }
    }

    private fun clip(computer: Computer, pcm: ShortArray, count: Int): ComputerResult {
        val answer = exchange("POST", "${computer.url}/transcriptions", auth(computer) + ("Content-Type" to "audio/wav"),
            wav(pcm, count), CLIP_READ_MS) ?: return ComputerResult.Unavailable
        return when (answer.status) {
            200 -> field(answer.body, "transcript")?.let { ComputerResult.Text(it) } ?: ComputerResult.Unavailable
            401 -> ComputerResult.Unpaired
            else -> ComputerResult.Unavailable
        }
    }

    private fun stream(computer: Computer, pcm: ShortArray, count: Int): ComputerResult {
        val created = exchange("POST", "${computer.url}/streams", auth(computer) + ("Content-Type" to "application/json"),
            """{"sampleFormat":"s16le","sampleRate":16000}""".toByteArray(), CLIP_READ_MS) ?: return ComputerResult.Unavailable
        if (created.status == 401) return ComputerResult.Unpaired
        if (created.status != 201) return ComputerResult.Unavailable
        val id = field(created.body, "id") ?: return ComputerResult.Unavailable
        val owner = field(created.body, "ownerToken") ?: return ComputerResult.Unavailable
        val base = "${computer.url}/streams/$id"
        val headers = auth(computer) + ("X-Hex-Stream-Token" to owner)
        var at = 0
        while (at < count) {
            val end = minOf(count, at + PUSH_SAMPLES)
            val pushed = exchange("POST", "$base/audio", headers + ("Content-Type" to "application/octet-stream"),
                le16(pcm, at, end), CLIP_READ_MS)
            if (pushed?.status != 204) {
                exchange("POST", "$base/cancel", headers, ByteArray(0), CLIP_READ_MS)
                return if (pushed?.status == 401) ComputerResult.Unpaired else ComputerResult.Unavailable
            }
            at = end
        }
        val finished = exchange("POST", "$base/finish", headers, ByteArray(0), FINISH_READ_MS) ?: return ComputerResult.Unavailable
        return if (finished.status == 200) field(finished.body, "text")?.let { ComputerResult.Text(it) } ?: ComputerResult.Unavailable
        else ComputerResult.Unavailable
    }

    private fun exchange(method: String, url: String, headers: Map<String, String>, body: ByteArray?, readMs: Int) =
        if (stopped) null else runCatching {
            transport.send(method, url, headers, body, readMs) { open = it }
        }.getOrNull().also { open = null }

    private fun auth(computer: Computer) = mapOf("Authorization" to "Bearer ${computer.token}")

    companion object {
        /** The longest clip the computer takes in one piece (30 s), less a margin. */
        const val CLIP_SAMPLES = 28 * 16_000
        /** 8 s of audio per stream push: 256 KiB, the computer's limit. */
        const val PUSH_SAMPLES = 8 * 16_000
        /** Behind the computer's own dictation, a clip waits up to 20 s for its engine. */
        const val CLIP_READ_MS = 25_000
        const val FINISH_READ_MS = 60_000

        fun wav(pcm: ShortArray, count: Int): ByteArray {
            val data = le16(pcm, 0, count)
            val header = ByteBuffer.allocate(44).order(ByteOrder.LITTLE_ENDIAN).apply {
                put("RIFF".toByteArray()); putInt(36 + data.size); put("WAVE".toByteArray())
                put("fmt ".toByteArray()); putInt(16); putShort(1); putShort(1); putInt(16_000); putInt(32_000)
                putShort(2); putShort(16)
                put("data".toByteArray()); putInt(data.size)
            }.array()
            return ByteArrayOutputStream(header.size + data.size).apply { write(header); write(data) }.toByteArray()
        }

        private fun le16(pcm: ShortArray, from: Int, to: Int): ByteArray {
            val buffer = ByteBuffer.allocate((to - from) * 2).order(ByteOrder.LITTLE_ENDIAN)
            for (i in from until to) buffer.putShort(pcm[i])
            return buffer.array()
        }

        fun quote(text: String) = buildString {
            append('"')
            for (c in text) when {
                c == '"' -> append("\\\"")
                c == '\\' -> append("\\\\")
                c < ' ' -> append("\\u%04x".format(c.code))
                else -> append(c)
            }
            append('"')
        }

        fun field(body: String, name: String): String? {
            val json = runCatching { StrictJson.parse(body) }.getOrNull() as? Json.Obj ?: return null
            return when (val value = json.members[name]) {
                is Json.Str -> value.value
                is Json.Num -> value.text
                else -> null
            }
        }

        private fun errorCode(body: String) = field(body, "code")
    }
}

/** Labs › Transcribe on my computer's switches and the paired computer, in Hex's private preferences. */
internal class ComputerStore(context: Context) {
    private val prefs = context.getSharedPreferences(FILE, Context.MODE_PRIVATE)

    var enabled: Boolean
        get() = prefs.getBoolean("enabled", false)
        set(value) = prefs.edit().putBoolean("enabled", value).apply()

    /** Use only my computer: no model loads on the phone, and a dictation the computer can't take fails. */
    var only: Boolean
        get() = prefs.getBoolean("only", false)
        set(value) = prefs.edit().putBoolean("only", value).apply()

    val computer: Computer?
        get() {
            val url = prefs.getString("url", null) ?: return null
            val token = prefs.getString("token", null) ?: return null
            return Computer(url, token).takeIf { ComputerAddress.problem(url) == null }
        }

    /** Where a dictation goes now. */
    fun choice() = ComputerChoice(if (enabled) computer else null, only)

    fun save(computer: Computer) = prefs.edit().putString("url", computer.url).putString("token", computer.token).apply()

    fun forget() = prefs.edit().remove("url").remove("token").apply()

    /** A QR code's link opened in Hex, waiting on the pairing row for the person to confirm. */
    var offer: PairingOffer?
        get() = prefs.getString("offer", null)?.let(PairingOffer::fromLink)
        set(value) = prefs.edit().apply {
            if (value == null) remove("offer") else putString("offer", "hex-pair://v1?url=" +
                java.net.URLEncoder.encode(value.url, "UTF-8") + "&code=" + java.net.URLEncoder.encode(value.code, "UTF-8"))
        }.apply()

    companion object { const val FILE = "computer" }
}

/** Where a dictation goes: [computer] (null for the phone's own model), and whether [only] the computer may take it. */
internal data class ComputerChoice(val computer: Computer?, val only: Boolean)

/** Shown when the computer didn't answer and this phone transcribed the dictation itself. */
internal const val COMPUTER_FALLBACK_NOTE = "Your computer didn’t answer: transcribed on this phone."
/** Shown when Use only my computer is on and the computer didn't answer. */
internal const val COMPUTER_UNREACHABLE_NOTE = "Couldn’t reach your computer. Try again."
/** Shown when the computer no longer knows this phone. */
internal const val COMPUTER_UNPAIRED_NOTE = "Your computer removed this phone. Pair it again in Labs."
/** The notes a dictation that failed on the computer shows in place of "Couldn’t transcribe". */
internal val COMPUTER_FAILURE_NOTES = setOf(COMPUTER_UNREACHABLE_NOTE, COMPUTER_UNPAIRED_NOTE)

/** Dictation through Labs › Transcribe on my computer, with [local] for everything else: the lab off, no computer
 * paired, or the computer not answering. Checked as each dictation starts and as it is decoded. */
internal class ComputerSpeech(private val local: Recognizer, private val client: ComputerClient = ComputerClient(),
                              private val choice: () -> ComputerChoice) : Recognizer {
    @Volatile private var decoding = 0L

    /** With a computer to send to, nothing loads here: the phone's model loads only if it is needed after all. */
    override fun prepare(options: SpeechOptions) = if (choice().computer != null) false else local.prepare(options)

    override fun decode(pcm: ShortArray, count: Int, options: SpeechOptions, job: Long): Heard {
        val settings = choice()
        val computer = settings.computer ?: return local.decode(pcm, count, options, job)
        decoding = job
        val result = try { client.transcribe(computer, pcm, count) } finally { decoding = 0L }
        if (result is ComputerResult.Text) return Heard(result.text)
        val note = if (result is ComputerResult.Unpaired) COMPUTER_UNPAIRED_NOTE else null
        if (settings.only) return Heard(null, note ?: COMPUTER_UNREACHABLE_NOTE)
        val heard = local.decode(pcm, count, options, job)
        return Heard(heard.text, heard.text?.let { note ?: COMPUTER_FALLBACK_NOTE } ?: heard.note, heard.spoken)
    }

    override fun abort(job: Long) {
        if (decoding == job && job != 0L) client.stop()
        local.abort(job)
    }
    override fun spent(job: Long) = local.spent(job)
    override fun timed(times: DictationTimes, options: SpeechOptions) = local.timed(times, options)
}

/** The recognizer every dictation place uses. */
internal fun dictationRecognizer(app: Context): Recognizer = ComputerSpeech(LocalSpeech(app)) { ComputerStore(app).choice() }
