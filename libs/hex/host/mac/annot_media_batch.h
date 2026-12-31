// Included exclusively by annot_media_mac.m.
// ---- Async native-resolution batch exporter (single generator, pipelined render/encode, in-memory sheet) ----
#define HEX_ANNOT_BATCH_SLOTS 4u
#define HEX_ANNOT_BATCH_MAX_FRAMES 256u
#define HEX_ANNOT_BATCH_MAX_RAW 4

@interface HexAnnotFrameSpec : NSObject
@property (nonatomic, copy) NSString *label;
@property (nonatomic, copy) NSString *outPath;
@property (nonatomic, assign) uint64_t seekMs;
@property (nonatomic, assign) double cx0, cy0, cx1, cy1;
@property (nonatomic, strong) NSMutableString *strokes;
@property (nonatomic, strong) NSMutableString *badges;
@end
@implementation HexAnnotFrameSpec
@end

@interface HexAnnotBatchJob : NSObject {
@public
    uint64_t token, maxEdge, cellW, cellH, pad, headerH;
    NSString *videoPath, *sheetPath, *title;
    NSArray<HexAnnotFrameSpec *> *frames;
    atomic_bool cancelled;
    // Guarded by g_batch_mu:
    BOOL done, detached;
    uint8_t sheetOk;
    AVAssetImageGenerator *gen;
    dispatch_semaphore_t decodeSem;
    // Guarded by mu (never held together with g_batch_mu):
    pthread_mutex_t mu;
    BOOL abandoned;
    NSUInteger remaining;
    uint8_t *ok;
    CGImageRef *thumbs;
    NSUInteger count;
}
- (instancetype)initWithFrames:(NSArray<HexAnnotFrameSpec *> *)list;
@end
@implementation HexAnnotBatchJob
- (instancetype)initWithFrames:(NSArray<HexAnnotFrameSpec *> *)list {
    if ((self = [super init])) {
        frames = list;
        count = list.count;
        pthread_mutex_init(&mu, NULL);
        atomic_init(&cancelled, false);
        decodeSem = dispatch_semaphore_create(0);
        ok = (uint8_t *)calloc(count ? count : 1, sizeof(uint8_t));
        thumbs = (CGImageRef *)calloc(count ? count : 1, sizeof(CGImageRef));
        if (!ok || !thumbs) return nil;
    }
    return self;
}
- (void)dealloc {
    if (thumbs) {
        for (NSUInteger i = 0; i < count; i++) if (thumbs[i]) CGImageRelease(thumbs[i]);
        free(thumbs);
    }
    free(ok);
    pthread_mutex_destroy(&mu);
}
@end

static pthread_mutex_t g_batch_mu = PTHREAD_MUTEX_INITIALIZER;
static pthread_cond_t g_batch_cv = PTHREAD_COND_INITIALIZER;
static HexAnnotBatchJob *g_batch_slots[HEX_ANNOT_BATCH_SLOTS];
static uint64_t g_batch_next_tok = 1;

static dispatch_queue_t hex_annot_batch_queue(void) {
    static dispatch_queue_t q; static dispatch_once_t once;
    dispatch_once(&once, ^{
        dispatch_queue_attr_t a = dispatch_queue_attr_make_with_qos_class(DISPATCH_QUEUE_SERIAL, QOS_CLASS_USER_INITIATED, 0);
        q = dispatch_queue_create("com.kitlangton.blood-hex.annot-batch", a);
    });
    return q;
}
static dispatch_queue_t hex_annot_render_queue(void) {
    static dispatch_queue_t q; static dispatch_once_t once;
    dispatch_once(&once, ^{
        dispatch_queue_attr_t a = dispatch_queue_attr_make_with_qos_class(DISPATCH_QUEUE_CONCURRENT, QOS_CLASS_USER_INITIATED, 0);
        q = dispatch_queue_create("com.kitlangton.blood-hex.annot-render", a);
    });
    return q;
}
static BOOL hex_annot_parse_u64(NSString *s, uint64_t *out) {
    const char *c = s.UTF8String;
    if (!c || !c[0] || c[0] == '-') return NO;
    errno = 0; char *end = NULL;
    unsigned long long v = strtoull(c, &end, 10);
    if (errno != 0 || end == c || *end != '\0') return NO;
    *out = (uint64_t)v;
    return YES;
}
static BOOL hex_annot_write_batch_sheet(HexAnnotBatchJob *job) {
    if (!job->sheetPath.length || atomic_load_explicit(&job->cancelled, memory_order_acquire)) return NO;
    NSUInteger kept = 0;
    for (NSUInteger i = 0; i < job->count; i++) if (job->ok[i]) kept++;
    if (kept == 0) return NO;
    NSUInteger cols = kept <= 1 ? 1 : kept <= 4 ? 2 : kept <= 9 ? 3 : 4;
    NSUInteger rows = (kept + cols - 1) / cols;
    double cw = (double)job->cellW, ch = (double)job->cellH, pad = (double)job->pad, hh = (double)job->headerH;
    double sw = cols * cw + (cols + 1) * pad, sh = hh + rows * ch + (rows + 1) * pad;
    if (sw > 4096.0 || sh > 4096.0) {
        double aw = 4096.0 - (cols + 1) * pad, ah = 4096.0 - hh - (rows + 1) * pad;
        if (aw < cols * 16.0 || ah < rows * 16.0) {
            pad = 2.0; hh = fmin(hh, 24.0);
            aw = 4096.0 - (cols + 1) * pad; ah = 4096.0 - hh - (rows + 1) * pad;
        }
        double s = fmin(aw / (cols * cw), ah / (rows * ch));
        if (!(s > 0.0)) return NO;
        if (s < 1.0) { cw = fmax(8.0, floor(cw * s)); ch = fmax(8.0, floor(ch * s)); }
        sw = cols * cw + (cols + 1) * pad; sh = hh + rows * ch + (rows + 1) * pad;
        if (sw > 4096.0 || sh > 4096.0) return NO;
    }
    size_t swi = (size_t)llround(sw), shi = (size_t)llround(sh);
    CGContextRef ctx = hex_annot_begin_sheet(swi, shi, hh >= 36.0 ? job->title : @"");
    if (!ctx) return NO;
    NSUInteger pos = 0;
    for (NSUInteger i = 0; i < job->count; i++) {
        if (!job->ok[i]) continue;
        NSUInteger col = pos % cols, row = pos / cols;
        double x = pad + col * (cw + pad), y = hh + pad + row * (ch + pad);
        CGRect rect = CGRectMake((CGFloat)x, (CGFloat)shi - (CGFloat)y - (CGFloat)ch, (CGFloat)cw, (CGFloat)ch);
        hex_annot_draw_sheet_cell(ctx, job->frames[i].label, rect, job->thumbs[i]);
        pos++;
    }
    CGImageRef outImg = CGBitmapContextCreateImage(ctx);
    CGContextRelease(ctx);
    if (!outImg) return NO;
    BOOL ok = !atomic_load_explicit(&job->cancelled, memory_order_acquire) && hex_annot_write_png(outImg, job->sheetPath);
    CGImageRelease(outImg);
    return ok;
}
static void hex_annot_batch_run(HexAnnotBatchJob *job) {
    @autoreleasepool {
        if (!atomic_load_explicit(&job->cancelled, memory_order_acquire)) {
            AVURLAsset *asset = [AVURLAsset URLAssetWithURL:[NSURL fileURLWithPath:job->videoPath]
                                                    options:@{ AVURLAssetPreferPreciseDurationAndTimingKey: @YES }];
            AVAssetImageGenerator *gen = asset ? [AVAssetImageGenerator assetImageGeneratorWithAsset:asset] : nil;
            if (gen) {
                gen.appliesPreferredTrackTransform = YES;
                gen.requestedTimeToleranceBefore = CMTimeMake(50, 1000);
                gen.requestedTimeToleranceAfter = CMTimeMake(50, 1000);
                gen.maximumSize = CGSizeZero; // Native resolution: crop first, then scale down.
                NSMutableDictionary<NSNumber *, NSMutableArray<NSNumber *> *> *byTime = [NSMutableDictionary dictionary];
                for (NSUInteger i = 0; i < job->count; i++) {
                    NSNumber *k = @(job->frames[i].seekMs);
                    NSMutableArray<NSNumber *> *arr = byTime[k];
                    if (!arr) { arr = [NSMutableArray array]; byTime[k] = arr; }
                    [arr addObject:@(i)];
                }
                NSArray<NSNumber *> *sorted = [byTime.allKeys sortedArrayUsingSelector:@selector(compare:)];
                NSMutableArray<NSValue *> *times = [NSMutableArray arrayWithCapacity:sorted.count];
                for (NSNumber *k in sorted) [times addObject:[NSValue valueWithCMTime:CMTimeMake((int64_t)k.unsignedLongLongValue, 1000)]];
                pthread_mutex_lock(&job->mu);
                job->remaining = sorted.count;
                pthread_mutex_unlock(&job->mu);
                pthread_mutex_lock(&g_batch_mu);
                BOOL wasCancelled = atomic_load_explicit(&job->cancelled, memory_order_acquire);
                if (!wasCancelled) job->gen = gen;
                pthread_mutex_unlock(&g_batch_mu);
                if (!wasCancelled) {
                    dispatch_group_t rg = dispatch_group_create();
                    dispatch_semaphore_t rawSlots = dispatch_semaphore_create(HEX_ANNOT_BATCH_MAX_RAW);
                    dispatch_queue_t rq = hex_annot_render_queue();
                    BOOL wantSheet = job->sheetPath.length > 0;
                    [gen generateCGImagesAsynchronouslyForTimes:times completionHandler:^(CMTime req, CGImageRef _Nullable img,
                        CMTime actual, AVAssetImageGeneratorResult res, NSError * _Nullable err) {
                        (void)actual; (void)err;
                        int64_t ms = req.timescale == 1000 ? req.value : (int64_t)llround(CMTimeGetSeconds(req) * 1000.0);
                        NSArray<NSNumber *> *idxs = ms >= 0 ? byTime[@((uint64_t)ms)] : nil;
                        BOOL enqueue = NO, allDone = NO;
                        pthread_mutex_lock(&job->mu);
                        if (!job->abandoned && !atomic_load_explicit(&job->cancelled, memory_order_acquire) &&
                            res == AVAssetImageGeneratorSucceeded && img && idxs.count > 0) {
                            for (NSUInteger k = 0; k < idxs.count; k++) dispatch_group_enter(rg);
                            enqueue = YES;
                        }
                        if (job->remaining > 0) job->remaining--;
                        allDone = (job->remaining == 0);
                        pthread_mutex_unlock(&job->mu);
                        if (enqueue) {
                            for (NSNumber *num in idxs) {
                                NSUInteger fi = num.unsignedIntegerValue;
                                CGImageRef raw = CGImageRetain(img);
                                dispatch_semaphore_wait(rawSlots, DISPATCH_TIME_FOREVER);
                                dispatch_async(rq, ^{
                                    @autoreleasepool {
                                        HexAnnotFrameSpec *fs = job->frames[fi];
                                        CGImageRef outImg = NULL;
                                        if (!atomic_load_explicit(&job->cancelled, memory_order_acquire)) {
                                            outImg = hex_annot_render_cgimage(raw, job->maxEdge, YES,
                                                fs.cx0, fs.cy0, fs.cx1, fs.cy1, fs.strokes, fs.badges);
                                        }
                                        CGImageRelease(raw);
                                        dispatch_semaphore_signal(rawSlots);
                                        if (outImg && !atomic_load_explicit(&job->cancelled, memory_order_acquire)) {
                                            if (hex_annot_write_png(outImg, fs.outPath) &&
                                                !atomic_load_explicit(&job->cancelled, memory_order_acquire)) {
                                                CGImageRef th = wantSheet ? hex_annot_make_thumb(outImg, job->cellW, job->cellH) : NULL;
                                                pthread_mutex_lock(&job->mu);
                                                job->ok[fi] = 1;
                                                if (job->thumbs[fi]) CGImageRelease(job->thumbs[fi]);
                                                job->thumbs[fi] = th;
                                                pthread_mutex_unlock(&job->mu);
                                            }
                                        }
                                        if (outImg) CGImageRelease(outImg);
                                        dispatch_group_leave(rg);
                                    }
                                });
                            }
                        }
                        if (allDone) dispatch_semaphore_signal(job->decodeSem);
                    }];
                    long waited = dispatch_semaphore_wait(job->decodeSem, dispatch_time(DISPATCH_TIME_NOW, (int64_t)(20 * NSEC_PER_SEC)));
                    pthread_mutex_lock(&job->mu);
                    job->abandoned = YES;
                    pthread_mutex_unlock(&job->mu);
                    if (waited != 0 || atomic_load_explicit(&job->cancelled, memory_order_acquire)) {
                        [gen cancelAllCGImageGeneration];
                    }
                    dispatch_group_wait(rg, DISPATCH_TIME_FOREVER);
                    BOOL sok = hex_annot_write_batch_sheet(job);
                    for (NSUInteger i = 0; i < job->count; i++) {
                        if (job->thumbs[i]) { CGImageRelease(job->thumbs[i]); job->thumbs[i] = NULL; }
                    }
                    pthread_mutex_lock(&g_batch_mu);
                    job->sheetOk = sok ? 1u : 0u;
                    job->gen = nil;
                    pthread_mutex_unlock(&g_batch_mu);
                }
            }
        }
        pthread_mutex_lock(&g_batch_mu);
        job->done = YES;
        job->gen = nil;
        if (job->detached) {
            for (uint32_t i = 0; i < HEX_ANNOT_BATCH_SLOTS; i++) if (g_batch_slots[i] == job) g_batch_slots[i] = nil;
        }
        pthread_cond_broadcast(&g_batch_cv);
        pthread_mutex_unlock(&g_batch_mu);
        hex_mac_wake_ui();
    }
}
uint64_t hex_mac_annot_batch_submit(const uint8_t *video_path, uint64_t vp_len,
                                    const uint8_t *spec_tsv, uint64_t spec_len,
                                    const uint8_t *sheet_png, uint64_t sp_len,
                                    const uint8_t *title, uint64_t title_len) {
    @autoreleasepool {
        NSString *vStr = hex_annot_path_string(video_path, vp_len);
        NSString *sStr = sp_len > 0 ? hex_annot_path_string(sheet_png, sp_len) : @"";
        if (!vStr || !sStr || !spec_tsv || spec_len == 0 || spec_len > (1u << 23)) return 0;
        if (memchr(spec_tsv, 0, (size_t)spec_len)) return 0;
        NSString *spec = [[NSString alloc] initWithBytes:spec_tsv length:(NSUInteger)spec_len encoding:NSUTF8StringEncoding];
        if (!spec) return 0;
        uint64_t maxEdge = 1920, cellW = 560, cellH = 315, pad = 12, headerH = 48;
        NSMutableArray<HexAnnotFrameSpec *> *list = [NSMutableArray array];
        HexAnnotFrameSpec *cur = nil;
        for (NSString *raw in [spec componentsSeparatedByString:@"\n"]) {
            NSString *line = hex_annot_drop_cr(raw);
            if (line.length < 2 || [line characterAtIndex:1] != '\t') continue;
            unichar tag = [line characterAtIndex:0];
            NSString *rest = [line substringFromIndex:2];
            if (tag == 'H') {
                NSArray<NSString *> *f = [rest componentsSeparatedByString:@"\t"];
                if (f.count < 5) return 0;
                if (!hex_annot_parse_u64(f[0], &maxEdge) || !hex_annot_parse_u64(f[1], &cellW) ||
                    !hex_annot_parse_u64(f[2], &cellH) || !hex_annot_parse_u64(f[3], &pad) ||
                    !hex_annot_parse_u64(f[4], &headerH)) return 0;
                if (!cellW || !cellH || cellW > 4096 || cellH > 4096 || pad > 256 || headerH > 512 || maxEdge > 8192) return 0;
            } else if (tag == 'F') {
                if (list.count >= HEX_ANNOT_BATCH_MAX_FRAMES) return 0;
                NSArray<NSString *> *f = [rest componentsSeparatedByString:@"\t"];
                if (f.count != 7) return 0;
                uint64_t seekMs = 0;
                if (!hex_annot_parse_u64(f[1], &seekMs) || seekMs > (uint64_t)INT64_MAX) return 0;
                NSString *op = f[6];
                if (!op.length || [op lengthOfBytesUsingEncoding:NSUTF8StringEncoding] > 4096 || [op hasSuffix:@"/"]) return 0;
                cur = [HexAnnotFrameSpec new];
                cur.label = hex_annot_truncate(hex_annot_trim(f[0]), 8);
                if (!cur.label.length) cur.label = [NSString stringWithFormat:@"%lu", (unsigned long)(list.count + 1)];
                cur.seekMs = seekMs;
                cur.cx0 = [f[2] doubleValue]; cur.cy0 = [f[3] doubleValue];
                cur.cx1 = [f[4] doubleValue]; cur.cy1 = [f[5] doubleValue];
                cur.outPath = op;
                cur.strokes = [NSMutableString string];
                cur.badges = [NSMutableString string];
                [list addObject:cur];
            } else if (tag == 'S' && cur) {
                [cur.strokes appendString:rest]; [cur.strokes appendString:@"\n"];
            } else if (tag == 'B' && cur) {
                [cur.badges appendString:rest]; [cur.badges appendString:@"\n"];
            }
        }
        if (list.count == 0) return 0;
        HexAnnotBatchJob *job = [[HexAnnotBatchJob alloc] initWithFrames:list];
        if (!job) return 0;
        job->videoPath = vStr; job->sheetPath = sStr;
        job->title = hex_annot_nsstring(title, title_len, 240);
        job->maxEdge = maxEdge; job->cellW = cellW; job->cellH = cellH; job->pad = pad; job->headerH = headerH;
        pthread_mutex_lock(&g_batch_mu);
        int slot = -1;
        for (uint32_t i = 0; i < HEX_ANNOT_BATCH_SLOTS; i++) if (!g_batch_slots[i]) { slot = (int)i; break; }
        if (slot < 0) { pthread_mutex_unlock(&g_batch_mu); return 0; }
        uint64_t tok = g_batch_next_tok++;
        if (tok == 0) tok = g_batch_next_tok++;
        job->token = tok;
        g_batch_slots[slot] = job;
        pthread_mutex_unlock(&g_batch_mu);
        dispatch_async(hex_annot_batch_queue(), ^{ hex_annot_batch_run(job); });
        return tok;
    }
}
int64_t hex_mac_annot_batch_poll(uint64_t token, uint8_t *out, uint64_t out_cap) {
    if (token == 0) return -1;
    pthread_mutex_lock(&g_batch_mu);
    int slot = -1;
    for (uint32_t i = 0; i < HEX_ANNOT_BATCH_SLOTS; i++) {
        if (g_batch_slots[i] && g_batch_slots[i]->token == token) { slot = (int)i; break; }
    }
    if (slot < 0) { pthread_mutex_unlock(&g_batch_mu); return -1; }
    HexAnnotBatchJob *job = g_batch_slots[slot];
    if (!job->done) { pthread_mutex_unlock(&g_batch_mu); return 0; }
    if (atomic_load_explicit(&job->cancelled, memory_order_acquire)) {
        g_batch_slots[slot] = nil;
        pthread_mutex_unlock(&g_batch_mu);
        return -1;
    }
    uint64_t need = 1u + (uint64_t)job->count;
    if (!out || out_cap < need) { pthread_mutex_unlock(&g_batch_mu); return -2; }
    out[0] = job->sheetOk;
    memcpy(out + 1, job->ok, job->count);
    g_batch_slots[slot] = nil;
    pthread_mutex_unlock(&g_batch_mu);
    return (int64_t)need;
}
uint64_t hex_mac_annot_batch_cancel(uint64_t token, uint64_t mode) {
    if (token == 0) return 0;
    pthread_mutex_lock(&g_batch_mu);
    int slot = -1;
    for (uint32_t i = 0; i < HEX_ANNOT_BATCH_SLOTS; i++) {
        if (g_batch_slots[i] && g_batch_slots[i]->token == token) { slot = (int)i; break; }
    }
    if (slot < 0) { pthread_mutex_unlock(&g_batch_mu); return 0; }
    HexAnnotBatchJob *job = g_batch_slots[slot];
    atomic_store_explicit(&job->cancelled, true, memory_order_release);
    AVAssetImageGenerator *gen = job->gen;
    dispatch_semaphore_t sem = job->decodeSem;
    if (mode == 2u) {
        job->detached = YES;
        if (job->done) g_batch_slots[slot] = nil;
    }
    pthread_mutex_unlock(&g_batch_mu);
    if (gen) [gen cancelAllCGImageGeneration];
    if (sem) dispatch_semaphore_signal(sem);
    if (mode == 1u) {
        pthread_mutex_lock(&g_batch_mu);
        while (!job->done) pthread_cond_wait(&g_batch_cv, &g_batch_mu);
        for (uint32_t i = 0; i < HEX_ANNOT_BATCH_SLOTS; i++) if (g_batch_slots[i] == job) g_batch_slots[i] = nil;
        pthread_mutex_unlock(&g_batch_mu);
    }
    return 1u;
}
