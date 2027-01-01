#import <CoreML/CoreML.h>
#import <Foundation/Foundation.h>
#include <stdatomic.h>
#include <stdlib.h>
#include <string.h>
#include "hex_coreml.h"

enum { WIN = 240000, MELB = 128, MELT = 1501, ENC = 1024, ENCT = 188, HID = 640, HOP = 1280 };

// The feature providers retain the arrays backing the pointers in hx_model.
// Reuse both sets of recurrent inputs, alternating read and write each step.
@interface HXContext : NSObject {
@public
    MLModel *preprocessor, *encoder, *decoder, *joint;
    MLDictionaryFeatureProvider *preprocessorIn, *encoderIn, *decoderIn[2], *jointIn;
    MLMultiArray *hidden[2], *cell[2], *decoderStep;
    MLPredictionOptions *decoderOptions[2], *jointOptions;
}
@end
@implementation HXContext
@end

struct hx_model {
    void *context;
    uint64_t tdt, mel;
    uint64_t pending[8];
    uint64_t mergedSamples;
    float *audio, *features, *encoderStep, *frames;
    int32_t *audioLength, *length, *target;
    int state;
    int32_t blank;
    atomic_bool cancelled;
};

// Internal fixed shapes only. Transfer ownership to Core ML on success.
static MLMultiArray *arr(NSArray<NSNumber *> *shape, MLMultiArrayDataType type, void **data) {
    if (data) *data = NULL;
    NSUInteger count = 1;
    NSMutableArray *strides = [NSMutableArray arrayWithCapacity:shape.count];
    if (!strides) return nil;
    for (NSUInteger i = shape.count; i > 0; --i) {
        [strides insertObject:@(count) atIndex:0];
        count *= shape[i - 1].unsignedIntegerValue;
    }
    void *buf = calloc(count, sizeof(float));
    if (!buf) return nil;
    MLMultiArray *a = [[MLMultiArray alloc] initWithDataPointer:buf shape:shape dataType:type
        strides:strides deallocator:^(void *p) { free(p); } error:NULL];
    if (!a) {
        free(buf);
        return nil;
    }
    if (data) *data = buf;
    return a;
}

static MLMultiArray *f32a(NSArray *shape, float **p) {
    void *data = NULL;
    MLMultiArray *a = arr(shape, MLMultiArrayDataTypeFloat32, &data);
    if (p) *p = data;
    return a;
}

static MLMultiArray *i32a(NSArray *shape, int32_t **p) {
    void *data = NULL;
    MLMultiArray *a = arr(shape, MLMultiArrayDataTypeInt32, &data);
    if (p) *p = data;
    return a;
}

static MLModel *load_graph(NSURL *dir, NSString *name, MLModelConfiguration *config) {
    NSURL *url = [dir URLByAppendingPathComponent:name isDirectory:YES];
    return url ? [MLModel modelWithContentsOfURL:url configuration:config error:NULL] : nil;
}

static bool prepare(hx_model *m, HXContext *x) {
    if (x->preprocessor) {
        MLMultiArray *audio = f32a(@[@1, @(WIN)], &m->audio);
        MLMultiArray *count = i32a(@[@1], &m->audioLength);
        if (!audio || !count || !m->audio || !m->audioLength) return false;
        x->preprocessorIn = [[MLDictionaryFeatureProvider alloc]
            initWithDictionary:@{@"audio_signal": audio, @"audio_length": count} error:NULL];
        if (!x->preprocessorIn) return false;
    }
    MLMultiArray *mel = f32a(@[@1, @(MELB), @(MELT)], &m->features);
    MLMultiArray *length = i32a(@[@1], &m->length);
    MLMultiArray *step = f32a(@[@1, @(ENC), @1], &m->encoderStep);
    x->decoderStep = f32a(@[@1, @(HID), @1], NULL);
    MLMultiArray *target = i32a(@[@1, @1], &m->target);
    int32_t *tl = NULL;
    MLMultiArray *targetLength = i32a(@[@1], &tl);
    if (!mel || !length || !step || !x->decoderStep || !target || !targetLength || !tl) return false;
    *tl = 1;
    for (int i = 0; i < 2; ++i) {
        x->hidden[i] = f32a(@[@2, @1, @(HID)], NULL);
        x->cell[i] = f32a(@[@2, @1, @(HID)], NULL);
        if (!x->hidden[i] || !x->cell[i]) return false;
    }

    x->encoderIn = [[MLDictionaryFeatureProvider alloc]
        initWithDictionary:@{@"mel": mel, @"mel_length": length} error:NULL];
    x->jointIn = [[MLDictionaryFeatureProvider alloc]
        initWithDictionary:@{@"encoder_step": step, @"decoder_step": x->decoderStep} error:NULL];
    if (!x->encoderIn || !x->jointIn) return false;
    for (int i = 0; i < 2; ++i) {
        x->decoderIn[i] = [[MLDictionaryFeatureProvider alloc] initWithDictionary:@{
            @"targets": target, @"target_length": targetLength,
            @"h_in": x->hidden[i], @"c_in": x->cell[i]
        } error:NULL];
        x->decoderOptions[i] = [MLPredictionOptions new];
        if (!x->decoderIn[i] || !x->decoderOptions[i]) return false;
        x->decoderOptions[i].outputBackings = @{
            @"decoder": x->decoderStep, @"h_out": x->hidden[1 - i], @"c_out": x->cell[1 - i]
        };
    }
    MLMultiArray *token = i32a(@[@1, @1, @1], NULL);
    MLMultiArray *duration = i32a(@[@1, @1, @1], NULL);
    MLMultiArray *probability = f32a(@[@1, @1, @1], NULL);
    x->jointOptions = [MLPredictionOptions new];
    if (!token || !duration || !probability || !x->jointOptions) return false;
    x->jointOptions.outputBackings = @{
        @"token_id": token, @"duration": duration, @"token_prob": probability
    };
    return true;
}

hx_model *hx_load(const char *directory, hx_variant variant) {
    return hx_load_with_mel(directory, variant, HX_MEL_BLOOD);
}

hx_model *hx_load_with_mel(const char *directory, hx_variant variant, hx_mel_mode mel_mode) {
    if (mel_mode != HX_MEL_BLOOD && mel_mode != HX_MEL_COREML) return NULL;
    if (!directory || (variant != HX_PARAKEET_V2 && variant != HX_PARAKEET_V3)) return NULL;
    @autoreleasepool {
        NSString *path = [NSString stringWithUTF8String:directory];
        if (!path.length) return NULL;
        NSURL *dir = [NSURL fileURLWithPath:path isDirectory:YES];
        NSURL *url = [dir URLByAppendingPathComponent:@"parakeet_vocab.json"];
        NSData *vocab = url ? [NSData dataWithContentsOfURL:url] : nil;
        if (!vocab.length) return NULL;
        HXContext *x = [HXContext new];
        MLModelConfiguration *config = [MLModelConfiguration new];
        if (!x || !config) return NULL;
        if (mel_mode == HX_MEL_COREML) {
            config.computeUnits = MLComputeUnitsCPUOnly;
            x->preprocessor = load_graph(dir, @"Preprocessor.mlmodelc", config);
            if (!x->preprocessor) return NULL;
        }
        config.computeUnits = MLComputeUnitsCPUAndNeuralEngine;
        hx_model *m = calloc(1, sizeof *m);
        if (!m) return NULL;
        atomic_init(&m->cancelled, false);
        m->context = (__bridge_retained void *)x;
        m->blank = variant;
        m->tdt = hex_tdt_new(vocab.bytes, vocab.length, variant);
        if (mel_mode == HX_MEL_BLOOD) m->mel = hex_mel_new();
        m->frames = calloc(ENC * ENCT, sizeof(float));
        if (!m->tdt || (!m->mel && !x->preprocessor) || !m->frames || !prepare(m, x)) {
            hx_free(m);
            return NULL;
        }
        x->encoder = load_graph(dir, @"Encoder.mlmodelc", config);
        x->decoder = load_graph(dir, @"Decoder.mlmodelc", config);
        x->joint = load_graph(dir, @"JointDecision.mlmodelc", config);
        if (!x->encoder || !x->decoder || !x->joint) {
            hx_free(m);
            return NULL;
        }
        return m;
    }
}

void hx_free(hx_model *m) {
    if (!m) return;
    @autoreleasepool { CFRelease(m->context); }
    if (m->tdt) hex_tdt_free(m->tdt);
    if (m->mel) hex_mel_free(m->mel);
    free(m->frames);
    free(m);
}

void hx_cancel(hx_model *m) {
    if (m) atomic_store(&m->cancelled, true);
}

static int reset_tokens(hx_model *m) {
    m->pending[0] = 0;
    m->mergedSamples = 0;
    return hex_tdt_reset(m->tdt) < 0 || hexm_last_trap_code() ? -1 : 0;
}

int hx_begin(hx_model *m) {
    if (!m) return -1;
    atomic_store(&m->cancelled, false);
    return reset_tokens(m);
}

static MLMultiArray *feature(id<MLFeatureProvider> p, NSString *name) {
    MLFeatureValue *value = [p featureValueForName:name];
    return value.type == MLFeatureTypeMultiArray ? value.multiArrayValue : nil;
}

static int32_t scalar(MLMultiArray *a) {
    if (!a || a.dataType != MLMultiArrayDataTypeInt32 || a.count != 1) return -1;
    __block int32_t result = -1;
    [a getBytesWithHandler:^(const void *bytes, NSInteger size) {
        if (bytes && size >= (NSInteger)sizeof result) memcpy(&result, bytes, sizeof result);
    }];
    return result;
}

// Singleton axes may have any positive stride since their only index is zero.
static bool contiguous(MLMultiArray *a, NSArray<NSNumber *> *strides) {
    NSArray<NSNumber *> *shape = a.shape;
    if (!shape.count || shape.count != strides.count) return false;
    NSInteger count = 1;
    for (NSUInteger i = shape.count; i > 0; --i) {
        NSInteger dim = shape[i - 1].integerValue;
        NSInteger stride = strides[i - 1].integerValue;
        if (dim <= 0 || stride <= 0 || (dim > 1 && stride != count) ||
            dim > NSIntegerMax / count) return false;
        count *= dim;
    }
    return count == a.count && count <= NSIntegerMax / (NSInteger)sizeof(float);
}

// Core ML may return a different contiguous array despite outputBackings.
static bool adopt(MLMultiArray *got, MLMultiArray *dst) {
    if (!got || got.dataType != MLMultiArrayDataTypeFloat32 || got.dataType != dst.dataType ||
        ![got.shape isEqual:dst.shape] || !contiguous(dst, dst.strides)) return false;
    if (got == dst) return true;
    __block bool ok = false;
    NSInteger bytes = dst.count * (NSInteger)sizeof(float);
    [got getBytesWithHandler:^(const void *src, NSInteger size) {
        if (!src || size < bytes || !contiguous(got, got.strides)) return;
        [dst getMutableBytesWithHandler:^(void *out, NSInteger length, NSArray<NSNumber *> *strides) {
            if (!out || length < bytes || !contiguous(dst, strides)) return;
            memmove(out, src, (size_t)bytes);
            ok = true;
        }];
    }];
    return ok;
}

static uint64_t step_fast(hx_model *m, uint32_t frame, int32_t feed) {
    HXContext *x = (__bridge HXContext *)m->context;
    @autoreleasepool {
        if (feed >= 0) {
            *m->target = feed;
            int i = m->state;
            id<MLFeatureProvider> p = [x->decoder predictionFromFeatures:x->decoderIn[i]
                options:x->decoderOptions[i] error:NULL];
            if (!adopt(feature(p, @"decoder"), x->decoderStep) ||
                !adopt(feature(p, @"h_out"), x->hidden[1 - i]) ||
                !adopt(feature(p, @"c_out"), x->cell[1 - i])) return UINT64_MAX;
            m->state = 1 - i;
        }
        memcpy(m->encoderStep, m->frames + frame * ENC, ENC * sizeof(float));
        id<MLFeatureProvider> p = [x->joint predictionFromFeatures:x->jointIn
            options:x->jointOptions error:NULL];
        int32_t token = scalar(feature(p, @"token_id"));
        int32_t duration = scalar(feature(p, @"duration"));
        if (token < 0 || token > m->blank || duration < 0 || duration > 4) return UINT64_MAX;
        return (uint64_t)token | ((uint64_t)duration << 24);
    }
}

uint64_t hex_host_tdt_step(uint64_t context, uint32_t frame, int32_t feed) {
    hx_model *m = (hx_model *)(uintptr_t)context;
    if (!m || frame >= ENCT || feed > m->blank || atomic_load(&m->cancelled)) return UINT64_MAX;
    return step_fast(m, frame, feed);
}

static bool clear_state(MLMultiArray *a) {
    if (!a || a.dataType != MLMultiArrayDataTypeFloat32 || a.count != 2 * HID) return false;
    __block bool cleared = false;
    [a getMutableBytesWithHandler:^(void *p, NSInteger size, NSArray<NSNumber *> *strides) {
        if (!p || !contiguous(a, strides) || size < (NSInteger)(2 * HID * sizeof(float))) return;
        memset(p, 0, 2 * HID * sizeof(float));
        cleared = true;
    }];
    return cleared;
}

// Copy a [1, rows, time] float tensor. The decoder needs time-major encoder
// frames; the encoder needs the full band-major mel matrix, including padding.
static bool copy_features(MLMultiArray *a, NSInteger frames, float *out, bool timeMajor) {
    NSInteger rows = timeMajor ? ENC : MELB;
    NSInteger limit = timeMajor ? ENCT : MELT;
    if (!a || !out || a.dataType != MLMultiArrayDataTypeFloat32 || frames < 1 || frames > limit ||
        a.shape.count != 3 || a.shape[0].integerValue != 1 || a.shape[1].integerValue != rows) return false;
    NSInteger width = a.shape[2].integerValue;
    if (width < frames || width > limit || a.count != rows * width) return false;
    __block bool ok = false;
    [a getBytesWithHandler:^(const void *buf, NSInteger size) {
        NSArray<NSNumber *> *strides = a.strides;
        if (!buf || size < (NSInteger)sizeof(float) || strides.count != 3 ||
            strides[0].integerValue <= 0 || strides[1].integerValue <= 0 ||
            strides[2].integerValue <= 0) return;
        size_t row = strides[1].unsignedIntegerValue;
        size_t col = strides[2].unsignedIntegerValue;
        size_t last = (size_t)size / sizeof(float) - 1;
        size_t bands = (size_t)rows;
        if (row > last / (bands - 1)) return;
        if ((size_t)(width - 1) > (last - row * (bands - 1)) / col) return;
        if (width > 1 && row <= col * (width - 1) && col <= row * (bands - 1)) return;
        const float *src = buf;
        for (size_t t = 0; t < (size_t)frames; ++t) {
            for (size_t k = 0; k < bands; ++k) {
                out[timeMajor ? t * bands + k : k * MELT + t] = src[k * row + t * col];
            }
        }
        ok = true;
    }];
    return ok;
}

static bool preprocess(hx_model *m, HXContext *x, const float *pcm, size_t n) {
    if (m->mel) {
        int64_t nf = hex_mel_compute(m->mel, pcm, n, m->features, MELB * MELT);
        if (nf < 1 || nf > MELT || hexm_last_trap_code()) return false;
        *m->length = (int32_t)nf;
        return true;
    }
    // hx_window bounds n by WIN. Clear the entire suffix on every reuse.
    memcpy(m->audio, pcm, n * sizeof(float));
    memset(m->audio + n, 0, (WIN - n) * sizeof(float));
    *m->audioLength = (int32_t)n;
    id<MLFeatureProvider> p = [x->preprocessor predictionFromFeatures:x->preprocessorIn error:NULL];
    MLMultiArray *a = feature(p, @"mel_length");
    if (a.shape.count != 1 || a.shape[0].integerValue != 1 || !contiguous(a, a.strides)) return false;
    int32_t nf = scalar(a);
    if (nf < 1 || nf > MELT || !copy_features(feature(p, @"mel"), MELT, m->features, false)) return false;
    *m->length = nf;
    return true;
}

int64_t hx_window(hx_model *m, const float *pcm, size_t n, const uint64_t tag[8]) {
    if (!m) return -1;
    m->pending[0] = 0;
    if (!pcm || !tag || !tag[0] || tag[2] % HOP || tag[3] < tag[2] || tag[3] - tag[2] != n ||
        tag[2] / HOP > UINT32_MAX || n < 320 || n > WIN || atomic_load(&m->cancelled)) return -1;
    @autoreleasepool {
        HXContext *x = (__bridge HXContext *)m->context;
        if (!preprocess(m, x, pcm, n) || atomic_load(&m->cancelled)) return -10;
        id<MLFeatureProvider> p = [x->encoder predictionFromFeatures:x->encoderIn error:NULL];
        int32_t frames = scalar(feature(p, @"encoder_length"));
        if (!copy_features(feature(p, @"encoder"), frames, m->frames, true)) return -11;
        m->state = 0;
        if (!clear_state(x->hidden[0]) || !clear_state(x->cell[0])) return -11;
        int64_t result = hex_tdt_decode(m->tdt, (uintptr_t)m, frames, (uint32_t)(tag[2] / HOP));
        if (result < 0 || hexm_last_trap_code() || atomic_load(&m->cancelled)) return -7;
        memcpy(m->pending, tag, sizeof m->pending);
        return result & 0xffff;
    }
}

int64_t hx_merge(hx_model *m, const uint64_t tag[8]) {
    if (!m || !tag || !tag[0] || memcmp(m->pending, tag, sizeof m->pending) ||
        atomic_load(&m->cancelled)) return -1;
    m->pending[0] = 0;
    int64_t n = hex_tdt_merge(m->tdt, (uint32_t)(tag[2] / HOP), (uint32_t)(tag[3] / HOP), tag[2] == 0);
    if (n < 0 || hexm_last_trap_code()) return -1;
    m->mergedSamples = tag[3];
    return n;
}

int64_t hx_commit(hx_model *m, uint64_t samples, uint8_t *out, size_t capacity) {
    if (!m || !out || atomic_load(&m->cancelled)) return -1;
    if (samples < 320) return reset_tokens(m);
    if (samples != m->mergedSamples) return -1;
    int64_t bytes = hex_tdt_text(m->tdt, 1, out, capacity);
    if (bytes < 0 || hexm_last_trap_code()) return -1;
    // The raw decoder stops before a partial UTF-8 scalar (up to four bytes).
    if (capacity - (size_t)bytes < 4) return -5;
    return bytes;
}
