package ly.anoma.hex.speech

import ly.anoma.hex.words.Json
import ly.anoma.hex.words.StrictJson
import java.io.ByteArrayOutputStream
import java.io.IOException
import java.net.HttpURLConnection
import java.net.URI
import java.net.URL
import java.net.URLDecoder
import java.net.URLEncoder
import java.util.Base64
import java.util.Collections
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicReference

internal data class OpenCodeModel(val providerID: String, val id: String, val name: String) {
    fun sameAs(other: OpenCodeModel?): Boolean = other != null && providerID == other.providerID && id == other.id
}

internal data class OpenCodePairingLink(val code: String, val urls: List<String>, val name: String?)

internal sealed interface PairingParseResult {
    data class Valid(val link: OpenCodePairingLink) : PairingParseResult
    /** The link decoded, had a code, and listed only plain-http addresses (HTTPS is required). */
    data object NoHttpsAddress : PairingParseResult
    data object Invalid : PairingParseResult
}

internal sealed interface RedeemResult {
    data class Paired(val token: String, val name: String, val urls: List<String>) : RedeemResult
    data object ExpiredOrUsed : RedeemResult
    data object ServerTooOld : RedeemResult
    data object Unreachable : RedeemResult
}

internal sealed interface ModelsResult {
    data class Loaded(val models: List<OpenCodeModel>) : ModelsResult
    data object Unreachable : ModelsResult
}

/** Pure parsing and encoding for OpenCode pairing and speech-to-text over HTTPS. Never logs links, URLs, tokens
 * or transcripts. */
internal object OpenCodeProtocol {
    private const val CONNECT_TIMEOUT_MS = 15_000
    private const val MIN_TRANSCRIBE_TIMEOUT_MS = 20_000L
    private const val MAX_TRANSCRIBE_TIMEOUT_MS = 90_000L

    /** Decodes any of OpenCode's four pairing link forms, keeping only usable https:// addresses. */
    fun parsePairingLink(raw: String): PairingParseResult {
        val trimmed = raw.trim()
        if (trimmed.isEmpty()) return PairingParseResult.Invalid
        if (trimmed.startsWith("{")) return parsePairingJson(trimmed)
        val uri = try { URI(trimmed) } catch (_: Exception) { return PairingParseResult.Invalid }
        val scheme = uri.scheme?.lowercase() ?: return PairingParseResult.Invalid
        return when {
            scheme == "https" && uri.host.equals("opencode.ai", ignoreCase = true) &&
                (uri.rawPath == "/pair" || uri.rawPath == "/pair/") -> {
                val fragment = uri.rawFragment?.trim().orEmpty()
                if (fragment.isEmpty()) return PairingParseResult.Invalid
                val json = decodeBase64Url(fragment) ?: return PairingParseResult.Invalid
                parsePairingJson(json)
            }
            scheme == "opencode" && uri.host.equals("pair", ignoreCase = true) -> {
                parseOpencodeUri(uri.rawQuery.orEmpty())
            }
            (scheme == "https" || scheme == "http") && uri.rawPath?.startsWith("/auth/connect/") == true -> {
                val tail = uri.rawPath.removePrefix("/auth/connect/").trimEnd('/')
                if (tail.isEmpty() || '/' in tail) return PairingParseResult.Invalid
                val code = decodeUrlComponent(tail) ?: return PairingParseResult.Invalid
                val origin = normalizedOrigin(uri) ?: return PairingParseResult.Invalid
                val name = parseQuery(uri.rawQuery.orEmpty()).firstOrNull { it.first == "name" }?.second
                buildPairingLink(code, listOf(origin), name)
            }
            else -> PairingParseResult.Invalid
        }
    }

    private fun parsePairingJson(text: String): PairingParseResult {
        val obj = try { StrictJson.parse(text, maxDepth = 8) as? Json.Obj } catch (_: Exception) { null }
            ?: return PairingParseResult.Invalid
        val code = (obj.members["code"] as? Json.Str)?.value
        val urls = (obj.members["urls"] as? Json.Arr)?.items?.mapNotNull { (it as? Json.Str)?.value }
            ?: return PairingParseResult.Invalid
        val name = (obj.members["name"] as? Json.Str)?.value
        return buildPairingLink(code, urls, name)
    }

    private fun parseOpencodeUri(rawQuery: String): PairingParseResult {
        if (rawQuery.isEmpty()) return PairingParseResult.Invalid
        val pairs = parseQuery(rawQuery)
        var code: String? = null
        var name: String? = null
        val urls = ArrayList<String>()
        for ((k, v) in pairs) {
            when (k) {
                "code" -> if (code == null) code = v
                "url" -> urls += v
                "name" -> if (name == null) name = v
            }
        }
        return buildPairingLink(code, urls, name)
    }

    private fun buildPairingLink(rawCode: String?, rawUrls: List<String>, rawName: String?): PairingParseResult {
        val code = rawCode?.trim().orEmpty()
        if (!isValidCode(code)) return PairingParseResult.Invalid
        val https = LinkedHashSet<String>()
        var sawHttp = false
        for (rawUrl in rawUrls) {
            val normalized = normalizeUrl(rawUrl) ?: continue
            when {
                normalized.startsWith("https://") -> https += normalized
                normalized.startsWith("http://") -> sawHttp = true
            }
        }
        if (https.isEmpty()) return if (sawHttp) PairingParseResult.NoHttpsAddress else PairingParseResult.Invalid
        val name = rawName?.trim()?.takeIf { it.isNotEmpty() }
        return PairingParseResult.Valid(OpenCodePairingLink(code, https.toList(), name))
    }

    private fun isValidCode(code: String): Boolean {
        if (code.isEmpty() || code.length > 512) return false
        for (c in code) {
            if (c <= ' ' || c == '\u007F' || c == '/' || c == '\\' || c == '?' || c == '#') return false
        }
        return true
    }

    /** Normalizes an http(s) base URL (scheme + host + optional port + optional path without trailing slash).
     * Rejects userinfo, query strings and fragments. */
    internal fun normalizeUrl(raw: String): String? {
        val trimmed = raw.trim()
        if (trimmed.isEmpty()) return null
        val uri = try { URI(trimmed) } catch (_: Exception) { return null }
        val origin = normalizedOrigin(uri) ?: return null
        if (uri.rawQuery != null || uri.rawFragment != null) return null
        val path = uri.rawPath.orEmpty().trimEnd('/')
        if (path.any { it <= ' ' }) return null
        return origin + path
    }

    private fun normalizedOrigin(uri: URI): String? {
        val scheme = uri.scheme?.lowercase() ?: return null
        if (scheme != "https" && scheme != "http") return null
        if (uri.rawUserInfo != null) return null
        val host = uri.host?.lowercase()?.takeIf { it.isNotEmpty() } ?: return null
        val port = uri.port
        if (port < -1 || port == 0 || port > 65535) return null
        val defaultPort = if (scheme == "https") 443 else 80
        val portSuffix = if (port > 0 && port != defaultPort) ":$port" else ""
        return "$scheme://$host$portSuffix"
    }

    private fun decodeBase64Url(encoded: String): String? = try {
        val compact = encoded.replace("-", "+").replace("_", "/").filterNot { it.isWhitespace() }
        val padded = when (compact.length % 4) {
            0 -> compact
            2 -> "$compact=="
            3 -> "$compact="
            else -> return null
        }
        Base64.getDecoder().decode(padded).toString(Charsets.UTF_8)
    } catch (_: Exception) {
        null
    }

    private fun parseQuery(rawQuery: String): List<Pair<String, String>> {
        if (rawQuery.isEmpty()) return emptyList()
        return rawQuery.split('&').mapNotNull { part ->
            if (part.isEmpty()) return@mapNotNull null
            val eq = part.indexOf('=')
            val key = decodeUrlComponent(if (eq < 0) part else part.substring(0, eq)) ?: return@mapNotNull null
            val value = decodeUrlComponent(if (eq < 0) "" else part.substring(eq + 1)) ?: return@mapNotNull null
            key to value
        }
    }

    private fun decodeUrlComponent(value: String): String? = try {
        URLDecoder.decode(value, "UTF-8")
    } catch (_: Exception) {
        null
    }

    /** Basic auth header for OpenCode (`opencode:<token>`). */
    fun basicAuthHeader(token: String): String =
        "Basic " + Base64.getEncoder().encodeToString("opencode:$token".toByteArray(Charsets.UTF_8))

    /** Timeout of 20 s plus the clip's length, capped at 90 s. */
    fun transcriptionTimeoutMs(sampleCount: Int, sampleRate: Int = 16_000): Int {
        val clipMs = sampleCount.coerceAtLeast(0).toLong() * 1000L / sampleRate
        return (MIN_TRANSCRIBE_TIMEOUT_MS + clipMs).coerceAtMost(MAX_TRANSCRIBE_TIMEOUT_MS).toInt()
    }

    /** Encodes [pcm][0 until count] as a 16 kHz mono 16-bit PCM WAV in memory. */
    fun encodeWav16kMono(pcm: ShortArray, count: Int): ByteArray {
        val samples = count.coerceIn(0, pcm.size)
        val dataBytes = samples * 2
        val out = ByteArray(44 + dataBytes)
        fun writeAscii(at: Int, s: String) { for (i in s.indices) out[at + i] = s[i].code.toByte() }
        fun writeLe32(at: Int, v: Int) {
            out[at] = (v and 0xFF).toByte()
            out[at + 1] = ((v ushr 8) and 0xFF).toByte()
            out[at + 2] = ((v ushr 16) and 0xFF).toByte()
            out[at + 3] = ((v ushr 24) and 0xFF).toByte()
        }
        fun writeLe16(at: Int, v: Int) {
            out[at] = (v and 0xFF).toByte()
            out[at + 1] = ((v ushr 8) and 0xFF).toByte()
        }
        writeAscii(0, "RIFF")
        writeLe32(4, 36 + dataBytes)
        writeAscii(8, "WAVE")
        writeAscii(12, "fmt ")
        writeLe32(16, 16)       // PCM chunk size
        writeLe16(20, 1)        // PCM format
        writeLe16(22, 1)        // mono
        writeLe32(24, 16_000)   // sample rate
        writeLe32(28, 32_000)   // byte rate (16000 * 1 * 2)
        writeLe16(32, 2)        // block align
        writeLe16(34, 16)       // bits per sample
        writeAscii(36, "data")
        writeLe32(40, dataBytes)
        var pos = 44
        for (i in 0 until samples) {
            val s = pcm[i].toInt()
            out[pos++] = (s and 0xFF).toByte()
            out[pos++] = ((s ushr 8) and 0xFF).toByte()
        }
        return out
    }

    /** Builds the JSON request body for `POST /api/experimental/generate/transcription`. */
    fun transcriptionRequestJson(model: OpenCodeModel, wav: ByteArray, language: String?): String {
        val base64 = Base64.getEncoder().encodeToString(wav)
        val sb = StringBuilder(base64.length + 160)
        sb.append("{\"model\":{\"providerID\":")
        appendJsonString(sb, model.providerID)
        sb.append(",\"id\":")
        appendJsonString(sb, model.id)
        sb.append("},\"audio\":{\"data\":")
        appendJsonString(sb, base64)
        sb.append(",\"mime\":\"audio/wav\"}")
        if (!language.isNullOrBlank()) {
            sb.append(",\"language\":")
            appendJsonString(sb, language)
        }
        sb.append('}')
        return sb.toString()
    }

    private fun appendJsonString(sb: StringBuilder, value: String) {
        sb.append('"')
        for (c in value) {
            when (c) {
                '"' -> sb.append("\\\"")
                '\\' -> sb.append("\\\\")
                '\b' -> sb.append("\\b")
                '\u000C' -> sb.append("\\f")
                '\n' -> sb.append("\\n")
                '\r' -> sb.append("\\r")
                '\t' -> sb.append("\\t")
                else -> if (c < ' ') sb.append("\\u%04x".format(c.code)) else sb.append(c)
            }
        }
        sb.append('"')
    }

    /** Parses `{"token":"...","deviceName":"optional"}` from `/auth/connect/<code>`. */
    fun parseRedeemResponse(body: String): Pair<String, String?>? {
        val obj = try { StrictJson.parse(body, maxDepth = 16) as? Json.Obj } catch (_: Exception) { null }
            ?: return null
        val token = (obj.members["token"] as? Json.Str)?.value?.takeIf { it.isNotBlank() } ?: return null
        val deviceName = (obj.members["deviceName"] as? Json.Str)?.value?.trim()?.takeIf { it.isNotEmpty() }
        return token to deviceName
    }

    /** Parses `{"hostname":"...","urls":[...]}` from `/api/info`, keeping only https:// addresses. */
    fun parseInfoResponse(body: String): Pair<String?, List<String>> {
        val obj = try { StrictJson.parse(body, maxDepth = 16) as? Json.Obj } catch (_: Exception) { null }
            ?: return null to emptyList()
        val hostname = (obj.members["hostname"] as? Json.Str)?.value?.trim()?.takeIf { it.isNotEmpty() }
        val urls = (obj.members["urls"] as? Json.Arr)?.items
            ?.mapNotNull { (it as? Json.Str)?.value?.let(::normalizeUrl) }
            ?.filter { it.startsWith("https://") }
            ?.distinct()
            .orEmpty()
        return hostname to urls
    }

    /** Parses `/api/model?types=transcription` (`{"data":[...]}` or bare `[...]`), skipping `enabled: false`. */
    fun parseModelsResponse(body: String): List<OpenCodeModel>? {
        val root = try { StrictJson.parse(body, maxDepth = 32) } catch (_: Exception) { return null }
        val arr = when (root) {
            is Json.Arr -> root.items
            is Json.Obj -> (root.members["data"] as? Json.Arr)?.items ?: return null
            else -> return null
        }
        val seen = HashSet<Pair<String, String>>()
        val models = ArrayList<OpenCodeModel>()
        for (item in arr) {
            val obj = item as? Json.Obj ?: continue
            if ((obj.members["enabled"] as? Json.Bool)?.value == false) continue
            val providerID = (obj.members["providerID"] as? Json.Str)?.value?.trim()?.takeIf { it.isNotEmpty() } ?: continue
            val id = (obj.members["id"] as? Json.Str)?.value?.trim()?.takeIf { it.isNotEmpty() } ?: continue
            val name = (obj.members["name"] as? Json.Str)?.value?.trim()?.takeIf { it.isNotEmpty() } ?: id
            if (seen.add(providerID to id)) models += OpenCodeModel(providerID, id, name)
        }
        return models
    }

    /** Parses `{"data":{"text":"..."}}` (or `{"text":"..."}`) from `/api/experimental/generate/transcription`. */
    fun parseTranscriptionResponse(body: String): String? {
        val root = try { StrictJson.parse(body, maxDepth = 16) as? Json.Obj } catch (_: Exception) { null }
            ?: return null
        val text = ((root.members["data"] as? Json.Obj)?.members?.get("text") as? Json.Str)?.value
            ?: (root.members["text"] as? Json.Str)?.value
        return text?.trim()?.takeIf { it.isNotEmpty() }
    }

    internal const val REDEEM_TIMEOUT_MS = CONNECT_TIMEOUT_MS
}

/** HTTPS-only client for OpenCode's pairing, info, model-list and transcription endpoints.
 * Uses `HttpURLConnection`, never follows redirects, and never logs URLs, tokens or text. */
internal object OpenCodeClient {
    private val activeConnections = ConcurrentHashMap<Long, HttpURLConnection>()
    private val abortedJobs = Collections.synchronizedSet(LinkedHashSet<Long>())

    /** Cancels an in-flight transcription request for [job]. */
    fun abort(job: Long) {
        synchronized(abortedJobs) {
            abortedJobs.add(job)
            if (abortedJobs.size > 32) {
                val it = abortedJobs.iterator()
                if (it.hasNext()) { it.next(); it.remove() }
            }
        }
        activeConnections.remove(job)?.let { conn -> runCatching { conn.disconnect() } }
    }

    private fun isAborted(job: Long): Boolean = synchronized(abortedJobs) { job in abortedJobs }

    /** Redeems a single-use pairing code across all listed HTTPS URLs in parallel (never sent twice,
     * never following redirects). The first 200 wins and cancels the rest; then `GET /api/info` enriches
     * the address list and fallback name. */
    fun redeem(link: OpenCodePairingLink): RedeemResult {
        val urls = link.urls.filter { it.startsWith("https://") }.distinct().take(8)
        if (urls.isEmpty()) return RedeemResult.Unreachable
        val encodedCode = URLEncoder.encode(link.code, "UTF-8").replace("+", "%20")

        val won = AtomicBoolean(false)
        val winner = AtomicReference<Triple<String, String?, String>?>(null)
        val winnerLatch = CountDownLatch(1)
        val allDone = CountDownLatch(urls.size)
        val statuses = Collections.synchronizedList(ArrayList<Int>())
        val connections = Collections.synchronizedList(ArrayList<HttpURLConnection>())

        for (origin in urls) {
            val thread = Thread({
                var conn: HttpURLConnection? = null
                try {
                    if (won.get()) return@Thread
                    val connection = (URL("$origin/auth/connect/$encodedCode").openConnection() as HttpURLConnection).apply {
                        requestMethod = "GET"
                        connectTimeout = OpenCodeProtocol.REDEEM_TIMEOUT_MS
                        readTimeout = OpenCodeProtocol.REDEEM_TIMEOUT_MS
                        useCaches = false
                        instanceFollowRedirects = false
                        setRequestProperty("Accept", "application/json")
                    }
                    conn = connection
                    connections += connection
                    if (won.get()) { connection.disconnect(); return@Thread }
                    val status = connection.responseCode
                    statuses += status
                    if (status == 200) {
                        val body = readBody(connection, maxBytes = 64 * 1024)
                        val parsed = OpenCodeProtocol.parseRedeemResponse(body)
                        if (parsed != null && won.compareAndSet(false, true)) {
                            winner.set(Triple(parsed.first, parsed.second, origin))
                            winnerLatch.countDown()
                            synchronized(connections) {
                                for (other in connections) {
                                    if (other !== connection) runCatching { other.disconnect() }
                                }
                            }
                        }
                    }
                } catch (_: Exception) {
                    // Handled via lack of 200 winner.
                } finally {
                    conn?.let { runCatching { it.disconnect() } }
                    allDone.countDown()
                    if (allDone.count == 0L) winnerLatch.countDown()
                }
            }, "Hex OpenCode pair")
            thread.isDaemon = true
            thread.start()
        }

        winnerLatch.await((OpenCodeProtocol.REDEEM_TIMEOUT_MS + 1_000L), TimeUnit.MILLISECONDS)
        val matched = winner.get()
        if (matched == null) {
            allDone.await(500L, TimeUnit.MILLISECONDS)
            val codes = synchronized(statuses) { statuses.toList() }
            return when {
                401 in codes -> RedeemResult.ExpiredOrUsed
                404 in codes -> RedeemResult.ServerTooOld
                else -> RedeemResult.Unreachable
            }
        }

        val (token, deviceName, winningUrl) = matched
        val (infoHost, infoUrls) = fetchInfo(winningUrl, token)
        val mergedUrls = (listOf(winningUrl) + urls + infoUrls).distinct()
        val displayName = link.name ?: deviceName ?: infoHost ?: "OpenCode"
        return RedeemResult.Paired(token, displayName, mergedUrls)
    }

    private fun fetchInfo(origin: String, token: String): Pair<String?, List<String>> {
        if (!origin.startsWith("https://")) return null to emptyList()
        var conn: HttpURLConnection? = null
        return try {
            conn = (URL("$origin/api/info").openConnection() as HttpURLConnection).apply {
                requestMethod = "GET"
                connectTimeout = 10_000
                readTimeout = 10_000
                useCaches = false
                instanceFollowRedirects = false
                setRequestProperty("Accept", "application/json")
                setRequestProperty("Authorization", OpenCodeProtocol.basicAuthHeader(token))
            }
            if (conn.responseCode == 200) OpenCodeProtocol.parseInfoResponse(readBody(conn, maxBytes = 64 * 1024))
            else null to emptyList()
        } catch (_: Exception) {
            null to emptyList()
        } finally {
            conn?.let { runCatching { it.disconnect() } }
        }
    }

    /** Lists enabled transcription models from the first saved HTTPS URL that answers. */
    fun listModels(urls: List<String>, token: String): ModelsResult {
        val auth = OpenCodeProtocol.basicAuthHeader(token)
        for (origin in urls) {
            if (!origin.startsWith("https://")) continue
            var conn: HttpURLConnection? = null
            try {
                conn = (URL("$origin/api/model?types=transcription").openConnection() as HttpURLConnection).apply {
                    requestMethod = "GET"
                    connectTimeout = 15_000
                    readTimeout = 15_000
                    useCaches = false
                    instanceFollowRedirects = false
                    setRequestProperty("Accept", "application/json")
                    setRequestProperty("Authorization", auth)
                }
                if (conn.responseCode == 200) {
                    val models = OpenCodeProtocol.parseModelsResponse(readBody(conn, maxBytes = 2 * 1024 * 1024))
                    if (models != null) return ModelsResult.Loaded(models)
                }
            } catch (_: Exception) {
                // Try the next address.
            } finally {
                conn?.let { runCatching { it.disconnect() } }
            }
        }
        return ModelsResult.Unreachable
    }

    /** Sends one finished dictation as 16 kHz mono WAV JSON in memory. Returns non-blank text on HTTP 200,
     * or null on any error, empty text, timeout, or cancellation. */
    fun transcribe(urls: List<String>, token: String, model: OpenCodeModel,
                   pcm: ShortArray, count: Int, language: String?, job: Long): String? {
        if (urls.isEmpty() || token.isBlank() || count <= 0 || isAborted(job)) return null
        val wav = OpenCodeProtocol.encodeWav16kMono(pcm, count)
        val bodyBytes = OpenCodeProtocol.transcriptionRequestJson(model, wav, language).toByteArray(Charsets.UTF_8)
        val auth = OpenCodeProtocol.basicAuthHeader(token)
        val timeoutMs = OpenCodeProtocol.transcriptionTimeoutMs(count)
        val deadlineNanos = System.nanoTime() + timeoutMs * 1_000_000L

        for (origin in urls) {
            if (!origin.startsWith("https://")) continue
            if (isAborted(job)) return null
            val remainingMs = ((deadlineNanos - System.nanoTime()) / 1_000_000L).toInt()
            if (remainingMs <= 500) return null
            var conn: HttpURLConnection? = null
            try {
                val connection = (URL("$origin/api/experimental/generate/transcription").openConnection() as HttpURLConnection).apply {
                    requestMethod = "POST"
                    connectTimeout = minOf(15_000, remainingMs)
                    readTimeout = remainingMs
                    doOutput = true
                    useCaches = false
                    instanceFollowRedirects = false
                    setRequestProperty("Authorization", auth)
                    setRequestProperty("Content-Type", "application/json; charset=utf-8")
                    setRequestProperty("Accept", "application/json")
                    setFixedLengthStreamingMode(bodyBytes.size)
                }
                conn = connection
                activeConnections[job] = connection
                if (isAborted(job)) { connection.disconnect(); return null }
                connection.outputStream.use { it.write(bodyBytes) }
                val status = try {
                    connection.responseCode
                } catch (_: java.net.HttpRetryException) {
                    return null
                }
                if (status == 200) {
                    val response = readBody(connection, maxBytes = 1024 * 1024)
                    return OpenCodeProtocol.parseTranscriptionResponse(response)
                }
                // The server answered with a non-200 (payment/quota/bad model/auth/server error): fall back on-device.
                return null
            } catch (_: IOException) {
                // Address unreachable or timed out: try the next address if time remains.
            } catch (_: Exception) {
                return null
            } finally {
                activeConnections.remove(job, conn)
                conn?.let { runCatching { it.disconnect() } }
            }
        }
        return null
    }

    private fun readBody(connection: HttpURLConnection, maxBytes: Int): String {
        val stream = try {
            if (connection.responseCode >= 400) connection.errorStream else connection.inputStream
        } catch (_: Exception) {
            null
        } ?: return ""
        return stream.use { input ->
            val out = ByteArrayOutputStream()
            val buf = ByteArray(8192)
            var total = 0
            while (total < maxBytes) {
                val n = input.read(buf, 0, minOf(buf.size, maxBytes - total))
                if (n <= 0) break
                out.write(buf, 0, n)
                total += n
            }
            out.toString(Charsets.UTF_8.name())
        }
    }
}