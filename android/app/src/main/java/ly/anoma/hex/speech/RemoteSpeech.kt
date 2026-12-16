package ly.anoma.hex.speech

import android.content.Context
import kotlin.math.sqrt

/** Five minutes at 16 kHz mono: longer clips stay on the phone rather than uploading. */
internal const val MAX_REMOTE_SAMPLES = 5 * 60 * 16_000

/** Defense-in-depth silence check matching MicCapture's −48 dBFS ([VOICED_RMS]), 250 ms minimum duration and
 * 100 ms voiced threshold (evaluated in 20 ms blocks so trimmed clips never drop at block boundaries). */
internal fun hasVoicedAudio(pcm: ShortArray, count: Int, rate: Int = 16_000): Boolean {
    val n = count.coerceAtMost(pcm.size)
    if (n < rate / 4) return false
    val block = rate / 50 // 20 ms
    var voiced = 0
    var at = 0
    while (at < n) {
        val end = minOf(at + block, n)
        val len = end - at
        var energy = 0.0
        for (i in at until end) energy += pcm[i].toDouble() * pcm[i]
        if (sqrt(energy / len) / 32768.0 > VOICED_RMS) {
            voiced += len
            if (voiced >= rate / 10) return true
        }
        at = end
    }
    return false
}

/** One small seam for a remote speech backend: 16 kHz mono PCM16 audio, explicit dictation language
 * (null when Automatic), and vocabulary hints in; raw transcript text or null out when it cannot answer. */
internal interface RemoteSpeech {
    /** Whether remote transcription is turned on and configured to handle dictations. */
    fun active(): Boolean

    /** Sends [pcm][0 until count] for [job] and returns non-blank raw text, or null to fall back on-device. */
    fun transcribe(pcm: ShortArray, count: Int, language: String?, vocabulary: List<String>, job: Long): String?

    /** Cancels an in-flight request for [job], if any. */
    fun abort(job: Long) {}

    /** English note key shown when remote transcription did not answer and on-device transcribed instead. */
    val fallbackNote: String
}

/** Routes finished dictations through [remote] when it is active and within [MAX_REMOTE_SAMPLES], and falls
 * back to [local] with [RemoteSpeech.fallbackNote] on any failure so no dictation is ever lost. */
internal class RoutedSpeech(private val local: Recognizer, private val remote: RemoteSpeech) : Recognizer {
    @Volatile private var aborted = 0L

    override fun prepare(options: SpeechOptions): Boolean =
        if (remote.active()) false else local.prepare(options)

    override fun decode(pcm: ShortArray, count: Int, options: SpeechOptions, job: Long): Heard {
        if (!remote.active()) return local.decode(pcm, count, options, job)
        if (count in 1..MAX_REMOTE_SAMPLES && !hasVoicedAudio(pcm, count)) {
            return local.decode(pcm, count, options, job)
        }
        if (count in 1..MAX_REMOTE_SAMPLES) {
            val language = if (options.automaticLanguage) null else options.spoken.code
            val text = try {
                remote.transcribe(pcm, count, language, options.recognitionHints, job)
            } catch (_: Exception) {
                null
            }
            if (aborted == job) return Heard(null)
            val cleaned = text?.trim()
            if (!cleaned.isNullOrEmpty()) return Heard(cleaned)
        }
        if (aborted == job) return Heard(null)
        val fallback = local.decode(pcm, count, options, job)
        if (aborted == job) return Heard(null)
        return if (!fallback.text.isNullOrEmpty()) {
            Heard(fallback.text, remote.fallbackNote, fallback.spoken)
        } else {
            fallback
        }
    }

    override fun abort(job: Long) {
        aborted = job
        remote.abort(job)
        local.abort(job)
    }

    override fun spent(job: Long) = local.spent(job)

    override fun timed(times: DictationTimes, options: SpeechOptions) = local.timed(times, options)
}

/** The recognizer used by every dictation surface in Hex. */
internal fun speechRecognizer(app: Context): Recognizer = RoutedSpeech(LocalSpeech(app), OpenCodeSpeech(app))