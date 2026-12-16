package ly.anoma.hex.speech

import android.content.Context
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import java.security.KeyStore
import java.util.Base64
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

/** English note key shown when OpenCode failed to answer and on-device Whisper/Parakeet transcribed instead. */
internal const val OPENCODE_FALLBACK_NOTE = "OpenCode didn’t answer: transcribed on this phone"

internal data class PairedOpenCodeServer(val name: String, val urls: List<String>)

/** Private storage for Labs › Transcribe with OpenCode.
 *
 * Lives in Hex's own `MODE_PRIVATE` SharedPreferences (`opencode`), excluded from Android cloud backup and
 * device-to-device transfer (`allowBackup="false"` and `res/xml/data_extraction_rules.xml`), with the pairing
 * token encrypted at rest under a non-exportable AES-256-GCM key in `AndroidKeyStore`. */
internal class OpenCodeStore(context: Context) {
    private val prefs = context.applicationContext.getSharedPreferences(FILE, Context.MODE_PRIVATE)

    val paired: PairedOpenCodeServer?
        get() {
            if (token() == null) return null
            val urls = prefs.getString(KEY_URLS, null)?.split('\n').orEmpty()
                .mapNotNull(OpenCodeProtocol::normalizeUrl)
                .filter { it.startsWith("https://") }
                .distinct()
            if (urls.isEmpty()) return null
            val name = prefs.getString(KEY_NAME, null)?.trim()?.takeIf { it.isNotEmpty() } ?: "OpenCode"
            return PairedOpenCodeServer(name, urls)
        }

    var enabled: Boolean
        get() = paired != null && prefs.getBoolean(KEY_ENABLED, false)
        set(value) { prefs.edit().putBoolean(KEY_ENABLED, value).apply() }

    var model: OpenCodeModel?
        get() {
            val providerID = prefs.getString(KEY_MODEL_PROVIDER, null)?.takeIf { it.isNotBlank() } ?: return null
            val id = prefs.getString(KEY_MODEL_ID, null)?.takeIf { it.isNotBlank() } ?: return null
            val name = prefs.getString(KEY_MODEL_NAME, null)?.takeIf { it.isNotBlank() } ?: id
            return OpenCodeModel(providerID, id, name)
        }
        set(value) {
            val edit = prefs.edit()
            if (value == null) {
                edit.remove(KEY_MODEL_PROVIDER).remove(KEY_MODEL_ID).remove(KEY_MODEL_NAME)
            } else {
                edit.putString(KEY_MODEL_PROVIDER, value.providerID)
                    .putString(KEY_MODEL_ID, value.id)
                    .putString(KEY_MODEL_NAME, value.name)
            }
            edit.apply()
        }

    /** True only when paired, turned on, and a speech model has been chosen. */
    val active: Boolean
        get() = enabled && model != null

    fun savePaired(name: String, urls: List<String>, token: String): Boolean {
        val https = urls.mapNotNull(OpenCodeProtocol::normalizeUrl).filter { it.startsWith("https://") }.distinct()
        if (https.isEmpty() || token.isBlank()) return false
        val encrypted = encryptToken(token) ?: return false
        prefs.edit()
            .putString(KEY_TOKEN, encrypted)
            .putString(KEY_NAME, name.trim().ifEmpty { "OpenCode" })
            .putString(KEY_URLS, https.joinToString("\n"))
            .putBoolean(KEY_ENABLED, true)
            .remove(KEY_MODEL_PROVIDER)
            .remove(KEY_MODEL_ID)
            .remove(KEY_MODEL_NAME)
            .apply()
        return true
    }

    fun token(): String? {
        val blob = prefs.getString(KEY_TOKEN, null)?.takeIf { it.isNotBlank() } ?: return null
        return decryptToken(blob)?.takeIf { it.isNotBlank() }
    }

    /** Deletes the saved server, model selection, and Keystore-encrypted pairing token. */
    fun forget() {
        prefs.edit().clear().apply()
        runCatching {
            val ks = KeyStore.getInstance(ANDROID_KEYSTORE).apply { load(null) }
            if (ks.containsAlias(KEY_ALIAS)) ks.deleteEntry(KEY_ALIAS)
        }
    }

    private fun secretKey(create: Boolean): SecretKey? = try {
        val ks = KeyStore.getInstance(ANDROID_KEYSTORE).apply { load(null) }
        (ks.getKey(KEY_ALIAS, null) as? SecretKey) ?: if (!create) null else {
            val gen = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, ANDROID_KEYSTORE)
            gen.init(
                KeyGenParameterSpec.Builder(KEY_ALIAS, KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT)
                    .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
                    .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
                    .setKeySize(256)
                    .build()
            )
            gen.generateKey()
        }
    } catch (_: Exception) {
        null
    }

    private fun encryptToken(plain: String): String? {
        return try {
            val key = secretKey(create = true) ?: return null
            val cipher = Cipher.getInstance(TRANSFORMATION)
            cipher.init(Cipher.ENCRYPT_MODE, key)
            val iv = cipher.iv
            val encrypted = cipher.doFinal(plain.toByteArray(Charsets.UTF_8))
            val combined = ByteArray(iv.size + encrypted.size)
            iv.copyInto(combined, 0)
            encrypted.copyInto(combined, iv.size)
            Base64.getEncoder().encodeToString(combined)
        } catch (_: Exception) {
            null
        }
    }

    private fun decryptToken(blob: String): String? {
        return try {
            val key = secretKey(create = false) ?: return null
            val combined = Base64.getDecoder().decode(blob)
            if (combined.size <= GCM_IV_BYTES) return null
            val cipher = Cipher.getInstance(TRANSFORMATION)
            cipher.init(Cipher.DECRYPT_MODE, key, GCMParameterSpec(GCM_TAG_BITS, combined, 0, GCM_IV_BYTES))
            cipher.doFinal(combined, GCM_IV_BYTES, combined.size - GCM_IV_BYTES).toString(Charsets.UTF_8)
        } catch (_: Exception) {
            null
        }
    }

    companion object {
        const val FILE = "opencode"
        private const val KEY_TOKEN = "token_enc"
        private const val KEY_NAME = "name"
        private const val KEY_URLS = "urls"
        private const val KEY_ENABLED = "enabled"
        private const val KEY_MODEL_PROVIDER = "model_provider"
        private const val KEY_MODEL_ID = "model_id"
        private const val KEY_MODEL_NAME = "model_name"
        private const val ANDROID_KEYSTORE = "AndroidKeyStore"
        private const val KEY_ALIAS = "ly.anoma.hex.opencode.token"
        private const val TRANSFORMATION = "AES/GCM/NoPadding"
        private const val GCM_IV_BYTES = 12
        private const val GCM_TAG_BITS = 128
    }
}

/** [RemoteSpeech] backed by a paired OpenCode server. */
internal class OpenCodeSpeech(context: Context) : RemoteSpeech {
    private val store = OpenCodeStore(context)

    override val fallbackNote: String = OPENCODE_FALLBACK_NOTE

    override fun active(): Boolean = store.active

    override fun transcribe(pcm: ShortArray, count: Int, language: String?, vocabulary: List<String>, job: Long): String? {
        if (!store.active) return null
        val server = store.paired ?: return null
        val model = store.model ?: return null
        val token = store.token() ?: return null
        return OpenCodeClient.transcribe(server.urls, token, model, pcm, count, language, job)
    }

    override fun abort(job: Long) = OpenCodeClient.abort(job)
}