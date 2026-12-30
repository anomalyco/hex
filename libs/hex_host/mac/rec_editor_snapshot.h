// Offscreen parity snapshot entry point for the native Recording Editor (#4247).
#ifndef HEX_REC_EDITOR_SNAPSHOT_H
#define HEX_REC_EDITOR_SNAPSHOT_H

#ifdef HEX_PARITY_SNAPSHOT
static inline CGImageRef re_make_hex_logo_image(void) CF_RETURNS_RETAINED {
    CGColorSpaceRef cs = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
    CGContextRef ctx = CGBitmapContextCreate(NULL, 128, 128, 8, 512, cs, (CGBitmapInfo)kCGImageAlphaPremultipliedLast);
    if (!ctx) { CGColorSpaceRelease(cs); return NULL; }
    CGPathRef bg = CGPathCreateWithRoundedRect(CGRectMake(6, 6, 116, 116), 26, 26, NULL);
    CGContextSaveGState(ctx); CGContextAddPath(ctx, bg); CGContextClip(ctx);
    CGFloat locs[2] = {0, 1}, cols[8] = {0.16, 0.16, 0.17, 1, 0.03, 0.03, 0.04, 1};
    CGGradientRef gr = CGGradientCreateWithColorComponents(cs, cols, locs, 2);
    CGContextDrawLinearGradient(ctx, gr, CGPointMake(64, 122), CGPointMake(64, 6), 0);
    CGGradientRelease(gr); CGColorSpaceRelease(cs); CGContextRestoreGState(ctx);
    CGContextAddPath(ctx, bg); CGContextSetRGBStrokeColor(ctx, 1, 1, 1, 0.24); CGContextSetLineWidth(ctx, 2.0); CGContextStrokePath(ctx);
    CGPathRelease(bg);
    const CGFloat radii[3] = {39.0, 26.5, 12.5}, lws[3] = {4.5, 3.6, 0.0}, alphas[3] = {0.95, 0.88, 0.96};
    for (int k = 0; k < 3; k++) {
        CGMutablePathRef p = CGPathCreateMutable();
        for (int i = 0; i < 6; i++) {
            CGFloat a = (CGFloat)M_PI_2 + (CGFloat)i * (CGFloat)M_PI / 3.0;
            CGFloat px = 64.0 + radii[k] * cos(a), py = 64.0 + radii[k] * sin(a);
            if (i == 0) CGPathMoveToPoint(p, NULL, px, py); else CGPathAddLineToPoint(p, NULL, px, py);
        }
        CGPathCloseSubpath(p); CGContextAddPath(ctx, p);
        if (k == 2) { CGContextSetRGBFillColor(ctx, 0.94, 0.94, 0.95, alphas[k]); CGContextFillPath(ctx); }
        else { CGContextSetRGBStrokeColor(ctx, 0.92, 0.92, 0.94, alphas[k]); CGContextSetLineWidth(ctx, lws[k]); CGContextSetLineJoin(ctx, kCGLineJoinRound); CGContextStrokePath(ctx); }
        CGPathRelease(p);
    }
    CGImageRef img = CGBitmapContextCreateImage(ctx); CGContextRelease(ctx); return img;
}

static inline CGImageRef re_make_synthetic_frame(int frameIdx, int w, int h, CGImageRef logo) CF_RETURNS_RETAINED {
    uint8_t *buf = (uint8_t *)malloc((size_t)w * (size_t)h * 4u);
    if (!buf) return NULL;
    // Other shapes than the usual 880x462 keep the pattern and the logo unstretched.
    BOOL odd = abs(w * 462 - h * 880) > 880 * 2;
    double k = odd ? 660.0 / (double)MAX(w, h) : 0.0;
    int vw = odd ? (int)lround(w * k) : 880, vh = odd ? (int)lround(h * k) : 462;
    int rad = frameIdx * 2, tol = 3 + (w < vw ? (vw / w) : 0);
    for (int y = 0; y < h; y++) {
        int oy = (y * vh) / h, dy = abs(oy - vh / 2);
        for (int x = 0; x < w; x++) {
            int ox = (x * vw) / w, d = abs(ox - vw / 2) + dy;
            int sh = 10 + (500 - (d < 500 ? d : 500)) / 36;
            if (abs(d - rad) < tol && ((ox + oy / 2) % 37) < 24) sh = 210;
            size_t o = ((size_t)y * (size_t)w + (size_t)x) * 4u;
            buf[o] = buf[o + 1] = buf[o + 2] = (uint8_t)sh; buf[o + 3] = 255;
        }
    }
    CGColorSpaceRef cs = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
    CGContextRef ctx = CGBitmapContextCreate(buf, (size_t)w, (size_t)h, 8, (size_t)w * 4u, cs, (CGBitmapInfo)kCGImageAlphaPremultipliedLast);
    CGColorSpaceRelease(cs);
    if (ctx && logo) {
        CGFloat lw = 128.0 * ((CGFloat)w / vw), lh = odd ? lw : 128.0 * ((CGFloat)h / 462.0);
        CGContextDrawImage(ctx, CGRectMake((w - lw) * 0.5, (h - lh) * 0.5, lw, lh), logo);
    }
    CGImageRef img = ctx ? CGBitmapContextCreateImage(ctx) : NULL;
    if (ctx) CGContextRelease(ctx);
    free(buf); return img;
}
static inline NSArray<NSNumber *> *re_snap_peaks(int lane) {
    NSMutableArray<NSNumber *> *out = [NSMutableArray arrayWithCapacity:300];
    for (int i = 0; i < 300; i++) {
        int t = (i + 11 * lane) % 47, env = 23 - abs(t - 23), det = 40 + (i * 31 + lane * 7) % 60;
        [out addObject:@((lane == 0 && (i < 18 || i > 255)) ? 0.0f : (float)(env * det) / 2300.0f)];
    }
    return out;
}
static inline NSArray<HexReFilmFrame *> *re_snap_frames_sized(CGImageRef logo, int w, int h) {
    static const int idxs[] = { 0, 30, 60, 90, 120, 132, 133, 134, 135, 136, 137, 138, 150, 175, 180, 210, 240, 269 };
    NSMutableArray<HexReFilmFrame *> *fr = [NSMutableArray arrayWithCapacity:18];
    for (size_t i = 0; i < sizeof(idxs) / sizeof(idxs[0]); i++) {
        CGImageRef im = re_make_synthetic_frame(idxs[i], w, h, logo);
        if (im) { [fr addObject:[[HexReFilmFrame alloc] initWithTime:(double)idxs[i] / 60.0 image:im]]; CGImageRelease(im); }
    }
    return fr;
}
static inline NSArray<HexReFilmFrame *> *re_snap_frames(CGImageRef logo) { return re_snap_frames_sized(logo, 440, 231); }

NSView *hex_snap_rec_editor(NSString *scene, BOOL dark) {
    NSString *sc = [(scene ?: @"default") stringByReplacingOccurrencesOfString:@"-" withString:@"_"];
    CGFloat w = 1024.0, h = 679.0;
    if ([sc isEqualToString:@"narrow"]) { w = 580.0; h = 620.0; }
    else if ([sc isEqualToString:@"portrait"]) { w = RE_PREF_MIN_W; h = 800.0; }
    else if ([sc isEqualToString:@"precision"]) { w = 1024.0; h = 784.5; }
    HexRecEditorView *v = [[HexRecEditorView alloc] initWithFrame:NSMakeRect(0, 0, w, h)];
    v->_forceDarkSet = YES; v->_forceDark = dark;
    v.appearance = [NSAppearance appearanceNamed:(dark ? NSAppearanceNameDarkAqua : NSAppearanceNameAqua)];
    v.layer.contentsScale = 2.0; v.layer.opaque = YES;
    v.stem = @"Hex Recording 2026-12-18 at 16.19.04";
    NSArray<NSDictionary<NSString *, NSString *> *> *snapSend = nil;
    re_snap_apply_scene(&v->_st, sc, &snapSend);
    if (snapSend) v.sendItems = snapSend;
    v.micPeaks = re_snap_peaks(0); v.sysPeaks = re_snap_peaks(1);
    CGImageRef logo = re_make_hex_logo_image();
    v.frames = re_snap_frames_sized(logo, v->_st.width / 2, v->_st.height / 2);
    int posterIdx = (int)llround(v->_st.playheadSec * 60.0);
    if ([sc isEqualToString:@"portrait"]) posterIdx = 120;
    CGImageRef poster = re_make_synthetic_frame(posterIdx, v->_st.width, v->_st.height, logo);
    if (poster) { [v setPosterCGImage:poster]; CGImageRelease(poster); }
    if (logo) CGImageRelease(logo);
    [v syncStageAndFields]; v.needsDisplay = YES;
    return v;
}
#endif

#endif // HEX_REC_EDITOR_SNAPSHOT_H
