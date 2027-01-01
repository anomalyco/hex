#import <CoreML/CoreML.h>
#import <Foundation/Foundation.h>
#include <stdatomic.h>
#include <stdlib.h>
#include <string.h>
#include "hex_coreml.h"

enum { MELB = 128, MELT = 1501, ENC = 1024, ENCT = 188, HID = 640, HOP = 1280 };

// The feature providers retain the arrays backing the pointers in hx_model.
// Reuse both sets of recurrent inputs, alternating read and write each step.
@interface HXContext : NSObject {
@public
    MLModel *encoder, *decoder, *joint;
    MLDictionaryFeatureProvider *encoderIn, *decoderIn[2], *jointIn;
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
    float *features, *encoderStep, *frames;
    int32_t *length, *target;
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
        config.computeUnits = MLComputeUnitsCPUAndNeuralEngine;
        hx_model *m = calloc(1, sizeof *m);
        if (!m) return NULL;
        atomic_init(&m->cancelled, false);
        m->context = (__bridge_retained void *)x;
        m->blank = variant;
        m->tdt = hex_tdt_new(vocab.bytes, vocab.length, variant);
        m->mel = hex_mel_new();
        m->frames = calloc(ENC * ENCT, sizeof(float));
        if (!m->tdt || !m->mel || !m->frames || !prepare(m, x)) {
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

int hx_begin(hx_model *m) {
    if (!m) return -1;
    atomic_store(&m->cancelled, false);
    m->pending[0] = 0;
    m->mergedSamples = 0;
    return hex_tdt_reset(m->tdt) < 0 || hexm_last_trap_code() ? -1 : 0;
}

static MLMultiArray *feature(id<MLFeatureProvider> p, NSString *name) {
    MLFeatureValue *value = [p featureValueForName:name];
    return value.type == MLFeatureTypeMultiArray ? value.multiArrayValue : nil;
}

static int32_t scalar(id<MLFeatureProvider> p, NSString *name) {
    MLMultiArray *a = feature(p, name);
    if (!a || a.dataType != MLMultiArrayDataTypeInt32 || a.count != 1) return -1;
    __block int32_t result = -1;
    [a getBytesWithHandler:^(const void *bytes, NSInteger size) {
        if (bytes && size >= (NSInteger)sizeof result) memcpy(&result, bytes, sizeof result);
    }];
    return result;
}

// Core ML may return a different contiguous array despite outputBackings.
static bool adopt(MLMultiArray *got, MLMultiArray *dst) {
    if (got == dst) return true;
    if (!got || got.dataType != dst.dataType || ![got.shape isEqual:dst.shape]) return false;
    __block bool ok = false;
    NSInteger bytes = dst.count * (NSInteger)sizeof(float);
    [got getBytesWithHandler:^(const void *src, NSInteger size) {
        if (!src || size < bytes) return;
        [dst getMutableBytesWithHandler:^(void *out, NSInteger length, NSArray<NSNumber *> *strides) {
            if (!out || length < bytes || ![got.strides isEqual:strides]) return;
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
        int32_t token = scalar(p, @"token_id");
        int32_t duration = scalar(p, @"duration");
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
    __block bool cleared = false;
    [a getMutableBytesWithHandler:^(void *p, NSInteger size, NSArray<NSNumber *> *strides) {
        (void)strides;
        if (!p || size < (NSInteger)(2 * HID * sizeof(float))) return;
        memset(p, 0, 2 * HID * sizeof(float));
        cleared = true;
    }];
    return cleared;
}

static bool transpose(MLMultiArray *a, int32_t frames, float *out) {
    if (!a || a.dataType != MLMultiArrayDataTypeFloat32 || frames < 1 || frames > ENCT ||
        a.shape.count != 3 || a.shape[0].integerValue != 1 || a.shape[1].integerValue != ENC ||
        a.shape[2].integerValue < frames || a.shape[2].integerValue > ENCT) return false;
    __block bool ok = false;
    [a getBytesWithHandler:^(const void *buf, NSInteger size) {
        NSArray<NSNumber *> *strides = a.strides;
        if (!buf || size < (NSInteger)sizeof(float) || strides.count != 3 ||
            strides[1].integerValue <= 0 || strides[2].integerValue <= 0) return;
        size_t row = strides[1].unsignedIntegerValue;
        size_t col = strides[2].unsignedIntegerValue;
        // Prove the last element fits before forming either product.
        size_t last = (size_t)size / sizeof(float) - 1;
        if (row > last / (ENC - 1)) return;
        if ((size_t)(frames - 1) > (last - row * (ENC - 1)) / col) return;
        const float *src = buf;
        for (size_t t = 0; t < (size_t)frames; ++t) {
            for (size_t k = 0; k < ENC; ++k) out[t * ENC + k] = src[k * row + t * col];
        }
        ok = true;
    }];
    return ok;
}

int64_t hx_window(hx_model *m, const float *pcm, size_t n, const uint64_t tag[8]) {
    if (!m) return -1;
    m->pending[0] = 0;
    if (!pcm || !tag || !tag[0] || tag[2] % HOP || tag[3] < tag[2] || tag[3] - tag[2] != n ||
        tag[2] / HOP > UINT32_MAX || n < 320 || n > 240000 || atomic_load(&m->cancelled)) return -1;
    @autoreleasepool {
        HXContext *x = (__bridge HXContext *)m->context;
        int64_t nf = hex_mel_compute(m->mel, pcm, n, m->features, MELB * MELT);
        if (nf < 1 || nf > MELT || hexm_last_trap_code()) return -10;
        *m->length = (int32_t)nf;
        id<MLFeatureProvider> p = [x->encoder predictionFromFeatures:x->encoderIn error:NULL];
        int32_t frames = scalar(p, @"encoder_length");
        if (!transpose(feature(p, @"encoder"), frames, m->frames)) return -11;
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
    if (samples < 320) return hx_begin(m);
    if (samples != m->mergedSamples) return -1;
    int64_t bytes = hex_tdt_text(m->tdt, 1, out, capacity);
    if (bytes < 0 || hexm_last_trap_code()) return -1;
    // The raw decoder stops before a partial UTF-8 scalar (up to four bytes).
    if (capacity - (size_t)bytes < 4) return -5;
    return bytes;
}
