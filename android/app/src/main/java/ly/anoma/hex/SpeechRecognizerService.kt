package ly.anoma.hex

import android.Manifest
import android.content.ComponentName
import android.content.Context
import android.content.ContextParams
import android.content.Intent
import android.content.pm.PackageManager
import android.os.Bundle
import android.speech.RecognitionService
import android.speech.RecognizerIntent
import android.speech.SpeechRecognizer
import kotlin.math.log10
import ly.anoma.hex.speech.DictationPlace
import ly.anoma.hex.speech.dictationRecognizer
import ly.anoma.hex.speech.MIC_MUTED_NOTE
import ly.anoma.hex.speech.MicCapture
import ly.anoma.hex.speech.SpeechEnd
import ly.anoma.hex.speech.SpeechPhase
import ly.anoma.hex.speech.SpeechPreferences

/** Labs › Dictation › Speech recognizer for apps: Hex answers apps that use Android's `SpeechRecognizer` with
 * [HexRecognitionService]. The lab is that service's enabled state, off in the manifest: while it is off Android never
 * lists Hex as a speech recognizer, and no setting can disagree with what Android offers. */
internal object SpeechRecognizerLab {
    private fun component(context: Context) = ComponentName(context, HexRecognitionService::class.java)

    fun enabled(context: Context) =
        context.packageManager.getComponentEnabledSetting(component(context)) == PackageManager.COMPONENT_ENABLED_STATE_ENABLED

    fun setEnabled(context: Context, on: Boolean) {
        context.packageManager.setComponentEnabledSetting(component(context),
            if (on) PackageManager.COMPONENT_ENABLED_STATE_ENABLED else PackageManager.COMPONENT_ENABLED_STATE_DEFAULT,
            PackageManager.DONT_KILL_APP)
    }

    /** Quiet after the speech that ends a recording, unless the app asks for another length. */
    const val QUIET_MS = 1_500
    /** How long a recording waits for speech to begin. */
    const val WAIT_MS = 8_000

    /** The quiet that ends a recording: the app's `EXTRA_SPEECH_INPUT_COMPLETE_SILENCE_LENGTH_MILLIS` ([asked], 0 for
     * none), kept between 300 ms and 10 s, else [QUIET_MS]. */
    fun quietMs(asked: Long) = if (asked <= 0L) QUIET_MS else asked.coerceIn(300L, 10_000L).toInt()

    /** Android's error for a dictation that ended with [note] and no text. */
    fun error(note: String?) = when (note) {
        "No speech heard" -> SpeechRecognizer.ERROR_SPEECH_TIMEOUT
        "Allow the microphone in Hex" -> SpeechRecognizer.ERROR_INSUFFICIENT_PERMISSIONS
        "Microphone unavailable. Try again.", MIC_MUTED_NOTE -> SpeechRecognizer.ERROR_AUDIO
        else -> SpeechRecognizer.ERROR_CLIENT
    }

    /** The level [rms] (0–1 of full scale) as `onRmsChanged`'s dB, which callers draw from about -2 to 10:
     * Hex's voiced test (−48 dBFS) reads 0.4 and full scale 10. */
    fun rmsDb(rms: Float) = ((20 * log10(rms.coerceAtLeast(1e-5f)) + 50) / 5).coerceIn(-2f, 10f)
}

/**
 * Android's speech recognizer service: an app (a voice assistant, the companion app of a headset or smart glasses)
 * calls `startListening` and Hex records with the keyboard's dictation (the same language, style, models, custom words
 * and 1-minute stop), through a connected Bluetooth headset when there is one, as every dictation does. The recording
 * stops when the app calls `stopListening`, or by itself once the speech has ended ([SpeechEnd]); the text goes back as
 * the one result. It has no window, so it runs as the app that called it does, the screen off included; the
 * microphone is opened for that app ([ContextParams.Builder.setNextAttributionSource]), so Android's microphone rules
 * and indicator count it, and the app must hold the microphone permission too. It makes no network request.
 */
class HexRecognitionService : RecognitionService() {
    private val speech by lazy { SpeechPreferences(this) }
    private lateinit var capture: MicCapture
    /** The app's callback for the recording in progress; null once it was answered or cancelled. */
    private var listener: Callback? = null
    private var ready = false
    private var ended = false

    override fun onCreate() {
        super.onCreate()
        capture = MicCapture(applicationContext, dictationRecognizer(applicationContext), DictationPlace.Recognizer,
            update = ::status, meter = { rms -> tell { it.rmsChanged(SpeechRecognizerLab.rmsDb(rms)) } },
            insert = { text, _, _, _ -> answer(text) }, speaking = { tell { it.beginningOfSpeech() } })
    }

    override fun onStartListening(intent: Intent?, callback: Callback) {
        when {
            // The lab turned off while the app was bound: nothing to answer.
            !SpeechRecognizerLab.enabled(this) -> callback.send { it.error(SpeechRecognizer.ERROR_CLIENT) }
            listener != null || capture.phase != SpeechPhase.Idle ->
                callback.send { it.error(SpeechRecognizer.ERROR_RECOGNIZER_BUSY) }
            checkSelfPermission(Manifest.permission.RECORD_AUDIO) != PackageManager.PERMISSION_GRANTED ->
                callback.send { it.error(SpeechRecognizer.ERROR_INSUFFICIENT_PERMISSIONS) }
            else -> {
                listener = callback
                ready = false
                ended = false
                val asked = intent?.getLongExtra(RecognizerIntent.EXTRA_SPEECH_INPUT_COMPLETE_SILENCE_LENGTH_MILLIS, 0L) ?: 0L
                val audio = runCatching {
                    createContext(ContextParams.Builder().setNextAttributionSource(callback.callingAttributionSource).build())
                }.getOrNull()
                capture.start(speech.options(null), end = SpeechEnd(SpeechRecognizerLab.quietMs(asked), SpeechRecognizerLab.WAIT_MS),
                    audio = audio)
            }
        }
    }

    override fun onStopListening(callback: Callback) {
        if (listener != null) capture.finish()
    }

    override fun onCancel(callback: Callback) {
        if (listener == null) return
        listener = null
        capture.cancel()
    }

    override fun onDestroy() {
        listener = null
        if (::capture.isInitialized) capture.close()
        super.onDestroy()
    }

    private fun status(next: SpeechPhase, note: String?) {
        val to = listener ?: return
        when (next) {
            SpeechPhase.Opening -> Unit
            SpeechPhase.Listening -> if (!ready) { ready = true; to.send { it.readyForSpeech(Bundle()) } }
            SpeechPhase.Transcribing -> if (!ended) { ended = true; to.send { it.endOfSpeech() } }
            // Idle with the recording still unanswered: it ended with a note and no text.
            SpeechPhase.Idle -> {
                listener = null
                to.send { it.error(SpeechRecognizerLab.error(note)) }
            }
        }
    }

    private fun answer(text: String) {
        val to = listener ?: return
        listener = null
        if (!ended) { ended = true; to.send { it.endOfSpeech() } }
        to.send {
            it.results(Bundle().apply {
                putStringArrayList(SpeechRecognizer.RESULTS_RECOGNITION, arrayListOf(text))
                putFloatArray(SpeechRecognizer.CONFIDENCE_SCORES, floatArrayOf(1f))
            })
        }
    }

    private fun tell(say: (Callback) -> Unit) { listener?.send(say) }

    /** The app may have gone: its callback then throws, and there is nobody left to answer. */
    private fun Callback.send(say: (Callback) -> Unit) { try { say(this) } catch (_: Exception) {} }
}
