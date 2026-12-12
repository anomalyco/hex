#include <jni.h>
#ifndef NDEBUG
#include <android/log.h>
#include <time.h>
#endif

#include <atomic>
#include <cerrno>
#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <cstring>

#include "tstt.h"

// Faster English dictation (Labs): NVIDIA's Parakeet TDT-CTC 110M through vendored tstt, on the CPU only, from the
// file ModelStore verified. The library is loaded only while that switch is on.

// The dictation the person discarded (✕, or Home's Cancel), by MicCapture's job number, as in hexspeech.cpp.
// tstt checks before subsampling, at every Conformer layer, at every TDT/CTC step, and between chunks.
static std::atomic<jlong> abandoned{0};
// Whether the last failed load ran out of memory (ENOMEM), so the app can distinguish memory pressure from a bad file.
static std::atomic<bool> last_load_oom{false};

static int is_job_abandoned(void *mine) {
    return abandoned.load(std::memory_order_relaxed) == *static_cast<const jlong *>(mine);
}

#ifndef NDEBUG
static long long now_ms(void) {
    struct timespec ts {};
    clock_gettime(CLOCK_MONOTONIC, &ts);
    return static_cast<long long>(ts.tv_sec) * 1000LL + ts.tv_nsec / 1000000LL;
}
#endif

extern "C" JNIEXPORT jlong JNICALL
Java_ly_anoma_hex_speech_Parakeet_load(JNIEnv *env, jobject, jstring file, jint threads) {
    if (!file) {
        last_load_oom.store(false, std::memory_order_relaxed);
        return 0;
    }
    const char *path = env->GetStringUTFChars(file, nullptr);
    if (!path) {
        env->ExceptionClear();
        last_load_oom.store(true, std::memory_order_relaxed);
        return 0;
    }
    errno = 0;
    tstt_model *model = tstt_load(path);
    const int err = errno;
    env->ReleaseStringUTFChars(file, path);
    if (!model) {
        last_load_oom.store(err == ENOMEM, std::memory_order_relaxed);
        return 0;
    }
    last_load_oom.store(false, std::memory_order_relaxed);
    const int n = threads < 1 ? 1 : (threads > 4 ? 4 : threads);
    tstt_set_threads(model, n);
    return reinterpret_cast<jlong>(model);
}

extern "C" JNIEXPORT jboolean JNICALL
Java_ly_anoma_hex_speech_Parakeet_outOfMemory(JNIEnv *, jobject) {
    return last_load_oom.load(std::memory_order_relaxed) ? JNI_TRUE : JNI_FALSE;
}

extern "C" JNIEXPORT void JNICALL
Java_ly_anoma_hex_speech_Parakeet_free(JNIEnv *, jobject, jlong handle) {
    tstt_free(reinterpret_cast<tstt_model *>(handle));
}

extern "C" JNIEXPORT void JNICALL
Java_ly_anoma_hex_speech_Parakeet_abort(JNIEnv *, jobject, jlong job) {
    abandoned.store(job, std::memory_order_relaxed);
}

extern "C" JNIEXPORT jbyteArray JNICALL
Java_ly_anoma_hex_speech_Parakeet_decode(JNIEnv *env, jobject, jlong handle, jshortArray samples, jint count,
                                          jlong job) {
    auto *model = reinterpret_cast<tstt_model *>(handle);
    if (!model || !samples || count < 1 || count > TSTT_MAX_SAMPLES || count > env->GetArrayLength(samples) ||
        abandoned.load(std::memory_order_relaxed) == job) {
        return nullptr;
    }

    auto *pcm = static_cast<float *>(malloc(static_cast<size_t>(count) * sizeof(float)));
    if (!pcm) return nullptr;
    jshort page[2048];
    for (int i = 0; i < count; i += 2048) {
        const int n = count - i < 2048 ? count - i : 2048;
        env->GetShortArrayRegion(samples, i, n, page);
        if (env->ExceptionCheck()) {
            env->ExceptionClear();
            free(pcm);
            return nullptr;
        }
        for (int j = 0; j < n; ++j) pcm[i + j] = page[j] / 32768.0f;
    }

    const size_t out_cap = static_cast<size_t>(count / 64) + 4096;
    const size_t words_cap = static_cast<size_t>(count / 256) + 512;
    auto *out = static_cast<char *>(malloc(out_cap));
    auto *words = static_cast<tstt_word *>(malloc(words_cap * sizeof(tstt_word)));
    if (!out || !words) {
        free(pcm);
        free(out);
        free(words);
        return nullptr;
    }

    tstt_set_cancel(model, is_job_abandoned, &job);
#ifndef NDEBUG
    const long long started = now_ms();
#endif
    size_t n_words = 0;
    const int len = tstt_transcribe_chunked_words(model, pcm, count, 30.0f, out, out_cap, words, words_cap, &n_words);
    tstt_set_cancel(model, nullptr, nullptr);
    free(pcm);

#ifndef NDEBUG
    // Engine and outcome only, never audio or words.
    __android_log_print(ANDROID_LOG_DEBUG, "HexSpeech", "english %s in %lld ms, %d samples",
                        len >= 0 ? "complete" : len == TSTT_ERR_CANCELLED ? "abandoned" : "failed",
                        now_ms() - started, count);
#endif
    if (len < 0) {
        free(out);
        free(words);
        return nullptr;
    }

    const size_t stored_words = n_words < words_cap ? n_words : words_cap;
    const size_t text_len = static_cast<size_t>(len);
    // Line 1 is the full transcript (`text_len` bytes, single-space-separated), then `\n<start>\t<end>\t<word>` per word.
    const size_t payload_cap = text_len * 2 + stored_words * 28 + 1;
    auto *payload = static_cast<char *>(malloc(payload_cap));
    if (!payload) {
        free(out);
        free(words);
        return nullptr;
    }

    memcpy(payload, out, text_len);
    size_t pos = text_len;
    for (size_t i = 0; i < stored_words; ++i) {
        const tstt_word &w = words[i];
        if (w.text_len == 0 || w.text_off > text_len || w.text_len > text_len - w.text_off) continue;
        const int hdr = snprintf(payload + pos, payload_cap - pos, "\n%d\t%d\t",
                                 static_cast<int>(w.start_ms), static_cast<int>(w.end_ms));
        if (hdr <= 0 || static_cast<size_t>(hdr) + w.text_len >= payload_cap - pos) break;
        pos += static_cast<size_t>(hdr);
        memcpy(payload + pos, out + w.text_off, w.text_len);
        pos += w.text_len;
    }
    free(out);
    free(words);

    // JNI's modified UTF-8 is not standard UTF-8 (notably for supplementary code points).
    jbyteArray result = env->NewByteArray(static_cast<jsize>(pos));
    if (result) env->SetByteArrayRegion(result, 0, static_cast<jsize>(pos), reinterpret_cast<const jbyte *>(payload));
    else env->ExceptionClear();
    free(payload);
    return result;
}
