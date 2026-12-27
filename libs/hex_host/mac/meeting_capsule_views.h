// Layout helpers, non-activating panel, display-link proxy, and surface view for meeting_capsule_mac.m.
#ifndef HEX_MEETING_CAPSULE_VIEWS_H
#define HEX_MEETING_CAPSULE_VIEWS_H

static const CGFloat kCapRadius = 14.0, kCapPad = 6.0, kCapRowPx = 10.0, kCapRowH = 32.0;
static const CGFloat kCapRowGap = 2.0, kCapRowRadius = 8.0, kCapHeaderH = 36.0, kCapBannerH = 44.0;
static const CGFloat kCapPanelW = 252.0, kCapRestPl = 12.0, kCapRestPx = 16.0, kCapMeterGap = 6.0;
static const CGFloat kCapFieldRestW = 78.0, kCapCloseBox = 28.0, kCapIconTile = 26.0;
static const CGFloat kCapIconInset = 9.0, kCapRingSize = 36.0, kCapBodyGap = 12.0;
static const CGFloat kCapPadL = 22.0, kCapPadR = 22.0, kCapPadT = 18.0, kCapPadB = 28.0;
static const double kCapAutoStopGrace = 30.0, kCapReadyStay = 15.0;

enum {
    kCapTagRecord = 1, kCapTagStop = 2, kCapTagDismiss = 3, kCapTagAlways = 4,
    kCapTagNever = 5, kCapTagKeep = 6, kCapTagOpen = 7, kCapTagCopy = 8,
    kCapTagJoin = 9, kCapTagPause = 10, kCapTagMute = 11, kCapTagCopyPrompt = 13,
    kCapTagOfferMore = 14, kCapTagOfferCancel = 15,
};
enum {
    kCapFlagPaused = 1u << 0, kCapFlagMuted = 1u << 1, kCapFlagCopiedMd = 1u << 2,
    kCapFlagCopiedPrompt = 1u << 3, kCapFlagShowSwitches = 1u << 4, kCapFlagMask = 31u,
    kCapFlagOfferOnWeb = 1u << 5, kCapFlagOfferCanAlways = 1u << 6,
    kCapFlagOfferMask = (1u << 5) | (1u << 6),
};

static NSString *cap_string(const uint8_t *bytes, uint64_t len) {
    if (!bytes || len == 0) return @"";
    NSString *s = [[NSString alloc] initWithBytes:bytes length:(NSUInteger)len encoding:NSUTF8StringEncoding];
    if (!s) s = [[NSString alloc] initWithBytes:bytes length:(NSUInteger)len encoding:NSISOLatin1StringEncoding];
    return s ?: @"";
}
static float cap_clamp_level(float level) { return !(level >= 0.0f) ? 0.0f : (level > 1.0f ? 1.0f : level); }
static BOOL cap_reduce_motion(void) { return NSWorkspace.sharedWorkspace.accessibilityDisplayShouldReduceMotion; }
static NSString *cap_elapsed_string(uint64_t secs) {
    unsigned long long h = secs / 3600u, m = (secs % 3600u) / 60u, s = secs % 60u;
    return h > 0 ? [NSString stringWithFormat:@"%llu:%02llu:%02llu", h, m, s]
                 : [NSString stringWithFormat:@"%02llu:%02llu", m, s];
}
static CGFloat cap_timer_width(uint64_t secs) {
    uint64_t h = secs / 3600u; if (h == 0) return 38.0;
    uint64_t extra = 0; for (uint64_t t = h; t >= 10u; t /= 10u) extra++;
    return 50.0 + (CGFloat)extra * 8.0;
}
static NSString *cap_auto_subtitle(NSString *raw) {
    NSString *s = [raw ?: @"" stringByReplacingOccurrencesOfString:@" call \u2014 " withString:@" \u00B7 "];
    s = [s stringByReplacingOccurrencesOfString:@" \u2014 " withString:@" \u00B7 "];
    return [s stringByTrimmingCharactersInSet:[NSCharacterSet whitespaceAndNewlineCharacterSet]];
}
static NSString *cap_call_ended_title(NSString *raw) {
    NSString *t = [(raw ?: @"") stringByTrimmingCharactersInSet:[NSCharacterSet whitespaceAndNewlineCharacterSet]];
    if (t.length == 0) return @"Call ended";
    if ([t hasPrefix:@"Microsoft Teams"]) t = [@"Teams" stringByAppendingString:[t substringFromIndex:15]];
    else if ([t hasPrefix:@"Slack Huddle"]) t = [@"Slack" stringByAppendingString:[t substringFromIndex:12]];
    return [[t lowercaseString] hasSuffix:@"ended"] ? t : [t stringByAppendingString:@" call ended"];
}
static int cap_recording_row_count(uint64_t flags) {
    return ((flags & (kCapFlagPaused | kCapFlagMuted | kCapFlagShowSwitches)) != 0) ? 6 : 4;
}
static NSSize cap_compute_size(uint64_t kind, BOOL expanded, uint64_t flags, uint64_t elapsed_sec, NSString *title, NSString *subtitle) {
    if (kind == 1) {
        if (!expanded) return NSMakeSize(fmin(kCapPanelW, kCapRestPl + kCapFieldRestW + kCapMeterGap + cap_timer_width(elapsed_sec) + kCapRestPx), kCapHeaderH);
        int n = cap_recording_row_count(flags);
        return NSMakeSize(kCapPanelW, kCapHeaderH + (CGFloat)n * kCapRowH + (CGFloat)(n - 1) * kCapRowGap + kCapPad);
    }
    if (kind == 2) {
        NSFont *fm = cap_font(13.0, NSFontWeightMedium, NO), *fs = cap_font(11.0, NSFontWeightRegular, NO);
        CGFloat pl = 10.0, icon = 24.0, markGap = 6.0, groupGap = 16.0, gap = 8.0, pr = 8.0;
        if (!expanded) {
            CGFloat textW = fmin(280.0, cap_measure_w(title, fm, -0.04));
            CGFloat moreW = (subtitle.length > 0) ? (34.0 + gap) : 0.0;
            CGFloat actW = moreW + cap_push_btn_w(@"Not now") + gap + cap_push_btn_w(@"Record");
            return NSMakeSize(ceil(pl + icon + markGap + textW + groupGap + actW + pr), kCapBannerH);
        }
        NSString *prov = subtitle.length > 0 ? subtitle : title;
        CGFloat textW = fmin(280.0, fmax(cap_measure_w(prov, fm, -0.04), cap_measure_w(@"Change anytime in Settings", fs, 0.05)));
        BOOL canAlways = (flags & kCapFlagOfferCanAlways) != 0;
        CGFloat actW = cap_push_btn_w(@"Cancel") + gap + cap_push_btn_w(@"Don't offer") + (canAlways ? (gap + cap_push_btn_w(@"Always record")) : 0.0);
        return NSMakeSize(ceil(pl + icon + markGap + textW + groupGap + actW + pr), kCapBannerH);
    }
    if (kind == 3) return NSMakeSize(452.0, kCapBannerH);
    if (kind == 4) return NSMakeSize(512.0, kCapBannerH);
    if (kind == 5) return NSMakeSize(kCapPanelW, 122.0);
    if (kind == 6) return NSMakeSize(292.0, kCapBannerH);
    return NSMakeSize(150.0, kCapHeaderH);
}
static CGFloat cap_field_width_for(uint64_t kind, CGFloat pillW, uint64_t elapsed_sec) {
    if (kind != 1) return kCapFieldRestW;
    return fmax(40.0, pillW - kCapRestPl - kCapRestPx - kCapMeterGap - cap_timer_width(elapsed_sec));
}
static NSPoint cap_corner_origin(uint64_t corner, NSSize size, NSRect vf) {
    BOOL right = (corner == 1 || corner == 3), bottom = (corner >= 2);
    return NSMakePoint(round(right ? NSMaxX(vf) - 12.0 - size.width : NSMinX(vf) + 12.0),
                       round(bottom ? NSMinY(vf) + 12.0 : NSMaxY(vf) - 12.0 - size.height));
}
static NSScreen *cap_screen_at(NSPoint mid) {
    NSArray<NSScreen *> *screens = [NSScreen screens];
    for (NSScreen *s in screens) if (NSPointInRect(mid, s.frame)) return s;
    NSScreen *best = nil; CGFloat bestD = CGFLOAT_MAX;
    for (NSScreen *s in screens) {
        NSRect f = s.frame;
        CGFloat cx = fmax(NSMinX(f), fmin(NSMaxX(f), mid.x)), cy = fmax(NSMinY(f), fmin(NSMaxY(f), mid.y));
        CGFloat d = (mid.x - cx) * (mid.x - cx) + (mid.y - cy) * (mid.y - cy);
        if (d < bestD) { bestD = d; best = s; }
    }
    return best ?: ([NSScreen mainScreen] ?: screens.firstObject);
}
static NSRect cap_pill_in_bounds(NSSize bounds, NSSize pill, uint64_t corner, BOOL snapshot) {
    if (snapshot) return NSMakeRect(0.0, 0.0, bounds.width, bounds.height);
    BOOL right = (corner == 1 || corner == 3), bottom = (corner >= 2);
    CGFloat px = right ? (bounds.width - kCapPadR - pill.width) : kCapPadL;
    CGFloat py = bottom ? (bounds.height - kCapPadB - pill.height) : kCapPadT;
    return NSMakeRect(px, py, pill.width, pill.height);
}
static NSPoint cap_win_origin_for_pill(NSPoint pillScreenOrigin, NSSize winSize, NSSize pill, uint64_t corner) {
    NSRect pr = cap_pill_in_bounds(winSize, pill, corner, NO);
    return NSMakePoint(pillScreenOrigin.x - pr.origin.x, pillScreenOrigin.y - (winSize.height - NSMaxY(pr)));
}

typedef struct { NSRect rect; uint32_t tag; } CapHit;
typedef struct {
    NSRect rect; uint32_t tag; CapIconKind icon; const char *label;
    BOOL lead, highlighted, success, warning;
} CapRowSpec;

@interface HexCapsulePanel : NSPanel
@end
@implementation HexCapsulePanel
- (BOOL)canBecomeKeyWindow { return NO; }
- (BOOL)canBecomeMainWindow { return NO; }
@end

@interface HexCapLinkProxy : NSObject
@property (nonatomic, weak) id target;
@property (nonatomic, assign) SEL action;
- (void)tick:(id)sender;
@end
@implementation HexCapLinkProxy
- (void)tick:(id)sender {
    id t = _target;
    if (t && _action) {
#pragma clang diagnostic push
#pragma clang diagnostic ignored "-Warc-performSelector-leaks"
        [t performSelector:_action withObject:sender];
#pragma clang diagnostic pop
    }
}
@end

@protocol HexCapsuleSurfaceDelegate <NSObject>
- (void)capsuleSurfaceHoverChanged:(BOOL)inside;
- (void)capsuleSurfaceDragBeganAt:(CFTimeInterval)now;
- (void)capsuleSurfaceDraggedTo:(NSPoint)winOrigin at:(CFTimeInterval)now;
- (void)capsuleSurfaceDragEndedAt:(CFTimeInterval)now;
- (void)capsuleSurfaceClickedBackground;
- (void)capsuleSurfaceAction:(uint32_t)tag;
@end

@interface HexCapsuleSurfaceView : NSView {
    CapHit _hits[12];
    int _hitCount;
    HexDotScope _wave;
}
@property (nonatomic, weak) id<HexCapsuleSurfaceDelegate> delegate;
@property (nonatomic, assign) uint64_t kind, corner, flags, elapsedSec, countdownSec;
@property (nonatomic, assign) BOOL expanded, forceDarkSet, forceDark, snapshotMode, pointerInside, pointerInTarget, stageMoving;
@property (nonatomic, assign) double countdownRem, stayPast;
@property (nonatomic, assign) NSSize targetSize, animSize;
@property (nonatomic, assign) CGFloat animRadius, animFieldW, animScale, animPresence, veilX, veilY, offerAlpha, offerPageW;
@property (nonatomic, assign) BOOL offerShowRules;
@property (nonatomic, assign) NSRect lastWaveRect;
@property (nonatomic, copy) NSString *titleText, *subtitleText, *urlText;
@property (nonatomic, assign, readonly) BOOL dragging;
- (HexDotScope *)waveScope;
- (void)setRowAlpha:(float)alpha atIndex:(int)idx;
- (NSRect)currentPillRect;
- (NSRect)targetPillRect;
- (void)cancelDrag;
@end

@interface HexCapsuleSurfaceView () {
    float _rowAlpha[CAP_MAX_ROWS];
}
@property (nonatomic, assign) BOOL dragging, moved;
@property (nonatomic, assign) NSPoint downMouse, downOrigin;
@property (nonatomic, assign) uint32_t hoveredTag, pressedTag;
@property (nonatomic, strong) NSTrackingArea *trackArea;
@end

@implementation HexCapsuleSurfaceView
- (instancetype)initWithFrame:(NSRect)frameRect {
    if (!(self = [super initWithFrame:frameRect])) return nil;
    _titleText = @""; _subtitleText = @""; _urlText = @"";
    _targetSize = NSMakeSize(150.0, kCapHeaderH); _animSize = _targetSize;
    _animRadius = kCapRadius; _animFieldW = kCapFieldRestW; _animScale = 1.0; _animPresence = 1.0; _offerAlpha = 1.0;
    for (int i = 0; i < CAP_MAX_ROWS; i++) _rowAlpha[i] = 1.0f;
    self.wantsLayer = YES;
    self.layerContentsRedrawPolicy = NSViewLayerContentsRedrawOnSetNeedsDisplay;
    self.layer.backgroundColor = nil; self.layer.opaque = NO;
    hex_wave_reset(&_wave, (float)kCapFieldRestW, true);
    return self;
}
- (BOOL)isFlipped { return YES; }
- (BOOL)isOpaque { return NO; }
- (BOOL)acceptsFirstMouse:(NSEvent *)event { (void)event; return YES; }
- (HexDotScope *)waveScope { return &_wave; }
- (void)setRowAlpha:(float)alpha atIndex:(int)idx { if (idx >= 0 && idx < CAP_MAX_ROWS) _rowAlpha[idx] = alpha; }
- (NSRect)currentPillRect { return cap_pill_in_bounds(self.bounds.size, _animSize, _corner, _snapshotMode); }
- (NSRect)targetPillRect { return cap_pill_in_bounds(self.bounds.size, _targetSize, _corner, _snapshotMode); }
- (NSView *)hitTest:(NSPoint)point {
    if (_snapshotMode) return [super hitTest:point];
    NSPoint local = self.superview ? [self convertPoint:point fromView:self.superview] : point;
    return NSPointInRect(local, [self currentPillRect]) ? self : nil;
}
- (void)cancelDrag { _dragging = NO; _moved = NO; _pressedTag = 0; _hoveredTag = 0; }
- (void)viewDidChangeEffectiveAppearance { [super viewDidChangeEffectiveAppearance]; self.needsDisplay = YES; }
- (void)updateTrackingAreas {
    [super updateTrackingAreas];
    if (_trackArea) { [self removeTrackingArea:_trackArea]; _trackArea = nil; }
    if (_snapshotMode) return;
    _trackArea = [[NSTrackingArea alloc] initWithRect:self.bounds
        options:(NSTrackingMouseEnteredAndExited | NSTrackingMouseMoved | NSTrackingActiveAlways | NSTrackingInVisibleRect)
        owner:self userInfo:nil];
    [self addTrackingArea:_trackArea];
}
- (BOOL)resolvedDark {
    if (_kind == 1 || _kind == 5) return YES;
    if (_forceDarkSet) return _forceDark;
    NSAppearance *eff = self.effectiveAppearance ?: NSApp.effectiveAppearance;
    return [[eff bestMatchFromAppearancesWithNames:@[ NSAppearanceNameAqua, NSAppearanceNameDarkAqua ]] isEqualToString:NSAppearanceNameDarkAqua];
}
- (void)addHit:(NSRect)r tag:(uint32_t)tag { if (_hitCount < 12) _hits[_hitCount++] = (CapHit){ r, tag }; }
- (uint32_t)hitTagAt:(NSPoint)pt {
    for (int i = _hitCount - 1; i >= 0; i--) if (NSPointInRect(pt, _hits[i].rect)) return _hits[i].tag;
    return 0;
}
- (void)updateCursorForPoint:(NSPoint)pt inside:(BOOL)inside {
    if (!inside && !_dragging) return;
    [(_dragging ? [NSCursor closedHandCursor] : ([self hitTagAt:pt] ? [NSCursor pointingHandCursor] : [NSCursor openHandCursor])) set];
}
- (NSRect)pushBtnRight:(CGFloat *)rx y:(CGFloat)y label:(NSString *)label primary:(BOOL)primary dark:(BOOL)dark
                   tag:(uint32_t)tag ctx:(CGContextRef)ctx hair:(CGFloat)hair addHit:(BOOL)hit {
    CGFloat bw = cap_button_w(label); *rx -= bw;
    NSRect r = NSMakeRect(*rx, y, bw, kCapRowH);
    if (hit) [self addHit:r tag:tag];
    cap_draw_button(ctx, r, label, primary, dark, _hoveredTag == tag, _pressedTag == tag, hair);
    *rx -= kCapPad;
    return r;
}
- (NSRect)pushOfferBtnRight:(CGFloat *)rx y:(CGFloat)y label:(NSString *)label variant:(CapBtnVariant)variant
                       dark:(BOOL)dark tag:(uint32_t)tag ctx:(CGContextRef)ctx hair:(CGFloat)hair addHit:(BOOL)hit {
    CGFloat bw = cap_push_btn_w(label); *rx -= bw;
    NSRect r = NSMakeRect(*rx, y, bw, 28.0);
    if (hit) [self addHit:r tag:tag];
    cap_draw_button_v(ctx, r, label, 6.0, variant, dark, _hoveredTag == tag, _pressedTag == tag, hair);
    *rx -= 8.0;
    return r;
}
- (void)drawDismiss:(CGContextRef)ctx rect:(NSRect)r dark:(BOOL)dark fillRest:(BOOL)fillRest {
    [self addHit:r tag:kCapTagDismiss];
    BOOL hov = (_hoveredTag == kCapTagDismiss), prs = (_pressedTag == kCapTagDismiss);
    if (prs || hov || fillRest) {
        int v = dark ? (prs || hov ? 48 : 36) : (prs ? 232 : 242);
        cap_fill_rrect(ctx, NSRectToCGRect(r), kCapRowRadius, cap_gray(v, 1.0));
    }
    cap_draw_icon(ctx, kCapIconClose, NSMakeRect(NSMidX(r) - 8.0, NSMidY(r) - 8.0, 16.0, 16.0), cap_gray(dark ? 174 : 92, 1.0), 1.0, NO);
}
- (void)drawRow:(CapRowSpec)row ctx:(CGContextRef)ctx alpha:(CGFloat)alpha {
    if (alpha <= 0.01) return;
    if (alpha > 0.25) [self addHit:row.rect tag:row.tag];
    CGContextSaveGState(ctx);
    if (alpha < 0.999) CGContextSetAlpha(ctx, alpha);
    BOOL hov = (_hoveredTag == row.tag), prs = (_pressedTag == row.tag);
    if (prs || hov || row.highlighted) {
        cap_fill_rrect(ctx, NSRectToCGRect(row.rect), kCapRowRadius, cap_gray(prs || (hov && row.highlighted) ? 48 : 36, 1.0));
    }
    NSColor *ink = row.success ? cap_rgb(107, 213, 134, 1.0) : (row.warning ? cap_rgb(235, 163, 36, 1.0) : cap_gray(row.lead ? 250 : 174, 1.0));
    BOOL bold = row.lead || row.highlighted;
    NSRect ir = NSMakeRect(NSMinX(row.rect) + kCapRowPx, NSMidY(row.rect) - 8.0, 16.0, 16.0);
    cap_draw_icon(ctx, row.icon, ir, ink, 1.0, bold);
    NSRect tr = NSMakeRect(NSMaxX(ir) + 8.0, NSMinY(row.rect), NSWidth(row.rect) - kCapRowPx * 2.0 - 24.0, NSHeight(row.rect));
    cap_draw_text([NSString stringWithUTF8String:row.label], tr, cap_font(13.0, bold ? NSFontWeightMedium : NSFontWeightRegular, NO), ink, -0.04, NSTextAlignmentLeft);
    CGContextRestoreGState(ctx);
}

- (void)drawRect:(NSRect)dirtyRect {
    CGContextRef ctx = NSGraphicsContext.currentContext.CGContext;
    if (!ctx || NSWidth(self.bounds) < 1.0 || NSHeight(self.bounds) < 1.0 || _kind == 0) return;

    // Fast path: repaint only the tiny waveform strip when steady at rest (skips shadow, text, and SF symbols).
    if (!_snapshotMode && _kind == 1 && !_stageMoving && _animPresence >= 0.999 &&
        !NSIsEmptyRect(_lastWaveRect) && NSContainsRect(NSInsetRect(_lastWaveRect, -2.0, -2.0), dirtyRect)) {
        CGContextSetFillColorWithColor(ctx, cap_rgb(25, 25, 28, 1.0).CGColor);
        CGContextFillRect(ctx, NSRectToCGRect(dirtyRect));
        hex_wave_draw(ctx, &_wave, NSRectToCGRect(_lastWaveRect));
        return;
    }

    _hitCount = 0;
    CGFloat hair = (fabs(CGContextConvertSizeToDeviceSpace(ctx, CGSizeMake(1.0, 1.0)).width) >= 1.5) ? 0.5 : 1.0;
    BOOL dark = [self resolvedDark], bottom = (_corner >= 2), right = (_corner == 1 || _corner == 3);
    NSRect pr = [self currentPillRect];
    CGRect cr = NSRectToCGRect(pr);
    if (CGRectGetWidth(cr) < 1.0 || CGRectGetHeight(cr) < 1.0) return;

    CGContextClearRect(ctx, NSRectToCGRect(dirtyRect));
    CGContextSaveGState(ctx);
    if (!_snapshotMode && fabs(_animScale - 1.0) > 0.0002) {
        CGFloat ax = right ? CGRectGetMaxX(cr) : CGRectGetMinX(cr);
        CGFloat ay = bottom ? CGRectGetMaxY(cr) : CGRectGetMinY(cr);
        CGContextTranslateCTM(ctx, ax, ay);
        CGContextScaleCTM(ctx, _animScale, _animScale);
        CGContextTranslateCTM(ctx, -ax, -ay);
    }

    cap_draw_shell_bg(ctx, cr, _animRadius, dark, !_snapshotMode);

    CGFloat px = CGRectGetMinX(cr), py = CGRectGetMinY(cr), aw = CGRectGetWidth(cr), ah = CGRectGetHeight(cr);
    CGFloat rad = cap_clamp_rrect_rad(cr, _animRadius);
    CGPathRef clipPath = CGPathCreateWithRoundedRect(cr, rad, rad, NULL);
    CGContextSaveGState(ctx);
    CGContextAddPath(ctx, clipPath); CGContextClip(ctx);
    CGPathRelease(clipPath);

    NSFont *fMed = cap_font(13.0, NSFontWeightMedium, NO), *fSmall = cap_font(11.0, NSFontWeightRegular, NO);
    NSColor *cText = cap_gray(dark ? 250 : 22, 1.0), *cMuted = cap_gray(dark ? 174 : 92, 1.0), *cFaint = cap_gray(128, 1.0);
    CGFloat step = kCapRowH + kCapRowGap;
    _lastWaveRect = NSZeroRect;

    if (_kind == 1) {
        CGFloat hdrY = bottom ? (py + ah - kCapHeaderH) : py;
        CGFloat tw = cap_timer_width(_elapsedSec);
        CGFloat maxFw = fmax(40.0, aw - kCapRestPl - kCapRestPx - kCapMeterGap - tw);
        CGFloat fw = _snapshotMode ? maxFw : fmax(40.0, fmin(_animFieldW, maxFw));
        if (fabsf(_wave.width - (float)fw) > 0.25f || _wave.hold_right != (bool)right) {
            hex_wave_update_span(&_wave, (float)fw, (bool)right);
            if (_wave.steps > 0) hex_wave_beam(&_wave, 0.0f);
        }
        CGRect wr = CGRectMake(px + kCapRestPl, hdrY + (kCapHeaderH - HEX_WAVE_PLATE_H) * 0.5, fw, HEX_WAVE_PLATE_H);
        _lastWaveRect = NSRectFromCGRect(wr);
        hex_wave_draw(ctx, &_wave, wr);
        cap_draw_text(cap_elapsed_string(_elapsedSec), NSMakeRect(px + aw - kCapRestPx - tw, hdrY, tw, kCapHeaderH),
                      cap_font(13.0, NSFontWeightMedium, YES), cMuted, -0.04, NSTextAlignmentRight);
        BOOL anyRow = _snapshotMode ? _expanded : (ah > kCapHeaderH + 1.0);
        if (anyRow) {
            BOOL paused = (_flags & kCapFlagPaused) != 0, muted = (_flags & kCapFlagMuted) != 0;
            BOOL cMd = (_flags & kCapFlagCopiedMd) != 0, cPr = (_flags & kCapFlagCopiedPrompt) != 0;
            BOOL sw = paused || muted || ((_flags & kCapFlagShowSwitches) != 0);
            int n = sw ? 6 : 4;
            CGFloat fullW = kCapPanelW, fullH = kCapHeaderH + (CGFloat)n * kCapRowH + (CGFloat)(n - 1) * kCapRowGap + kCapPad;
            CGFloat rx0 = right ? (px + aw - fullW + kCapPad) : (px + kCapPad);
            CGFloat rw = fullW - 2.0 * kCapPad;
            CGFloat y = bottom ? (py + ah - fullH + kCapPad) : (py + kCapHeaderH);
            CapRowSpec specs[6]; int k = 0;
            specs[k++] = (CapRowSpec){ NSMakeRect(rx0, y, rw, kCapRowH), kCapTagStop, kCapIconStop, "Stop", YES, NO, NO, NO }; y += step;
            if (sw) {
                specs[k++] = (CapRowSpec){ NSMakeRect(rx0, y, rw, kCapRowH), kCapTagPause, paused ? kCapIconPlay : kCapIconPause, paused ? "Resume" : "Pause", YES, NO, NO, paused }; y += step;
                specs[k++] = (CapRowSpec){ NSMakeRect(rx0, y, rw, kCapRowH), kCapTagMute, muted ? kCapIconMic : kCapIconMicOff, muted ? "Unmute mic" : "Mute mic", YES, NO, NO, muted }; y += step;
            }
            specs[k++] = (CapRowSpec){ NSMakeRect(rx0, y, rw, kCapRowH), kCapTagCopyPrompt, cPr ? kCapIconCheck : kCapIconTerminal, cPr ? "Copied agent prompt" : "Copy agent prompt", NO, NO, cPr, NO }; y += step;
            specs[k++] = (CapRowSpec){ NSMakeRect(rx0, y, rw, kCapRowH), kCapTagCopy, cMd ? kCapIconCheck : kCapIconCopy, cMd ? "Copied transcript" : "Copy transcript", NO, NO, cMd, NO }; y += step;
            specs[k++] = (CapRowSpec){ NSMakeRect(rx0, y, rw, kCapRowH), kCapTagOpen, kCapIconOpenSquare, "Open in Hex", NO, NO, NO, NO };
            for (int i = 0; i < k; i++) {
                int ord = bottom ? (k - 1 - i) : i;
                CGFloat ra = _snapshotMode ? 1.0 : (CGFloat)_rowAlpha[ord];
                [self drawRow:specs[i] ctx:ctx alpha:ra];
            }
        }
    } else if (_kind == 5) {
        CGFloat fullW = _targetSize.width, fullH = _targetSize.height;
        CGFloat cx0 = right ? (px + aw - fullW) : px, cy0 = bottom ? (py + ah - fullH) : py;
        CGFloat hdrY = bottom ? (cy0 + fullH - kCapPad - 42.0) : (cy0 + kCapPad);
        CGFloat rowsY = bottom ? (cy0 + kCapPad) : (cy0 + kCapPad + 42.0 + kCapRowGap);
        NSRect linkR = NSMakeRect(cx0 + kCapPad, hdrY, fullW - 2.0 * kCapPad - kCapCloseBox - kCapRowGap, 42.0);
        [self addHit:linkR tag:kCapTagOpen];
        if (_hoveredTag == kCapTagOpen || _pressedTag == kCapTagOpen)
            cap_fill_rrect(ctx, NSRectToCGRect(linkR), kCapRowRadius, cap_gray(_pressedTag == kCapTagOpen ? 48 : 36, 1.0));
        NSString *tStr = _titleText.length > 0 ? _titleText : @"Meeting";
        CGFloat maxTW = NSWidth(linkR) - 2.0 * kCapRowPx - 20.0, measTW = fmin(cap_measure_w(tStr, fMed, -0.04), maxTW);
        cap_draw_text(tStr, NSMakeRect(cx0 + kCapPad + kCapRowPx, hdrY + 3.0, maxTW, 20.0), fMed, cText, -0.04, NSTextAlignmentLeft);
        cap_draw_icon(ctx, kCapIconArrowUR, NSMakeRect(cx0 + kCapPad + kCapRowPx + measTW + 6.0, hdrY + 6.0, 14.0, 14.0), cMuted, _hoveredTag == kCapTagOpen ? 1.0 : 0.6, NO);
        cap_draw_text(cap_elapsed_string(_elapsedSec), NSMakeRect(cx0 + kCapPad + kCapRowPx, hdrY + 25.0, NSWidth(linkR) - 2.0 * kCapRowPx, 12.0),
                      cap_font(11.0, NSFontWeightRegular, YES), cMuted, 0.05, NSTextAlignmentLeft);
        NSRect closeR = NSMakeRect(cx0 + fullW - kCapPad - kCapCloseBox, hdrY, kCapCloseBox, kCapCloseBox);
        [self drawDismiss:ctx rect:closeR dark:YES fillRest:YES];
        hex_draw_countdown_ring(ctx, NSRectToCGRect(closeR), 1.5, kCapRowRadius - 0.75, (CGFloat)_stayPast, cap_gray(49, 1.0).CGColor, cap_gray(174, 1.0).CGColor);
        BOOL cPr = (_flags & kCapFlagCopiedPrompt) != 0, cMd = (_flags & kCapFlagCopiedMd) != 0;
        CGFloat rw = fullW - 2.0 * kCapPad;
        [self drawRow:(CapRowSpec){ NSMakeRect(cx0 + kCapPad, rowsY, rw, kCapRowH), kCapTagCopyPrompt, cPr ? kCapIconCheck : kCapIconTerminal, cPr ? "Copied" : "Copy agent prompt", YES, YES, cPr, NO } ctx:ctx alpha:1.0];
        [self drawRow:(CapRowSpec){ NSMakeRect(cx0 + kCapPad, rowsY + step, rw, kCapRowH), kCapTagCopy, cMd ? kCapIconCheck : kCapIconCopy, cMd ? "Copied" : "Copy transcript", NO, NO, cMd, NO } ctx:ctx alpha:1.0];
    } else if (_kind == 6) {
        CGFloat fullW = _targetSize.width, cx0 = right ? (px + aw - fullW) : px;
        cap_draw_app_tile(ctx, NSMakeRect(cx0 + kCapIconInset, py + kCapIconInset, kCapIconTile, kCapIconTile), [NSString stringWithFormat:@"%@ %@", _titleText, _subtitleText], dark, hair);
        CGFloat rx = cx0 + fullW - kCapPad - kCapRowH;
        [self drawDismiss:ctx rect:NSMakeRect(rx, py + kCapPad, kCapRowH, kCapRowH) dark:dark fillRest:NO];
        rx -= kCapPad;
        [self pushBtnRight:&rx y:py + kCapPad label:@"Stop" primary:NO dark:dark tag:kCapTagStop ctx:ctx hair:hair addHit:YES];
        CGFloat lx = cx0 + kCapIconInset + kCapIconTile + kCapBodyGap, lw = rx + kCapPad - kCapBodyGap - lx;
        NSString *sub = cap_auto_subtitle(_subtitleText.length > 0 ? _subtitleText : _titleText);
        CGFloat y0 = py + (sub.length > 0 ? 4.5 : 10.5);
        CGContextSetFillColorWithColor(ctx, (dark ? cap_rgb(237, 114, 111, 1.0) : cap_rgb(186, 50, 58, 1.0)).CGColor);
        CGContextFillEllipseInRect(ctx, CGRectMake(lx, y0 + 7.0, 6.0, 6.0));
        cap_draw_text(@"Recording", NSMakeRect(lx + 12.0, y0, lw - 12.0, 20.0), fMed, cText, -0.04, NSTextAlignmentLeft);
        if (sub.length > 0) cap_draw_text(sub, NSMakeRect(lx, y0 + 20.0, lw, 12.0), fSmall, cFaint, 0.05, NSTextAlignmentLeft);
    } else if (_kind == 3) {
        CGFloat fullW = _targetSize.width, cx0 = right ? (px + aw - fullW) : px;
        BOOL hasCd = (_countdownRem > 0.0);
        CGFloat lx = cx0 + kCapIconInset + kCapIconTile + kCapBodyGap;
        if (hasCd) {
            CGFloat pl = (kCapBannerH - kCapRingSize) * 0.5;
            double past = 1.0 - fmin(_countdownRem, kCapAutoStopGrace) / kCapAutoStopGrace;
            hex_draw_countdown_ring(ctx, CGRectMake(cx0 + pl, py + pl, kCapRingSize, kCapRingSize), 2.0, 9.0, (CGFloat)past,
                                    cap_gray(dark ? 49 : 228, 1.0).CGColor, cap_gray(dark ? 174 : 92, 1.0).CGColor);
            lx = cx0 + pl + kCapRingSize + kCapBodyGap;
        }
        cap_draw_app_tile(ctx, NSMakeRect(cx0 + kCapIconInset, py + kCapIconInset, kCapIconTile, kCapIconTile), _titleText, dark, hair);
        CGFloat rx = cx0 + fullW - kCapPad;
        [self pushBtnRight:&rx y:py + kCapPad label:(hasCd ? @"Stop now" : @"Stop & transcribe") primary:YES dark:dark tag:kCapTagStop ctx:ctx hair:hair addHit:YES];
        [self pushBtnRight:&rx y:py + kCapPad label:@"Keep recording" primary:NO dark:dark tag:kCapTagKeep ctx:ctx hair:hair addHit:YES];
        CGFloat lw = rx + kCapPad - kCapBodyGap - lx;
        cap_draw_text(cap_call_ended_title(_titleText), NSMakeRect(lx, py + 4.5, lw, 20.0), fMed, cText, -0.04, NSTextAlignmentLeft);
        NSString *sub = hasCd ? [NSString stringWithFormat:@"Recording stops in %llu s", (unsigned long long)fmax(1.0, ceil(_countdownRem))] : @"Hex is still recording.";
        cap_draw_text(sub, NSMakeRect(lx, py + 24.5, lw, 12.0), cap_font(11.0, NSFontWeightRegular, hasCd), cFaint, 0.05, NSTextAlignmentLeft);
    } else if (_kind == 2) {
        BOOL onWeb = (_flags & kCapFlagOfferOnWeb) != 0, canAlways = (_flags & kCapFlagOfferCanAlways) != 0;
        BOOL rules = _snapshotMode ? _expanded : _offerShowRules;
        CGFloat pageW = _snapshotMode ? aw : (_offerPageW > 1.0 ? _offerPageW : aw);
        CGFloat oa = _snapshotMode ? 1.0 : _offerAlpha;
        CGFloat cx0 = right ? (px + aw - pageW) : px;
        (void)onWeb;
        if (oa > 0.01) {
            BOOL hit = (oa > 0.35);
            CGContextSaveGState(ctx);
            CGContextClipToRect(ctx, CGRectMake(px + 36.0, py, fmax(0.0, aw - 36.0), ah));
            if (oa < 0.999) CGContextSetAlpha(ctx, oa);
            CGFloat lx = cx0 + 10.0 + 24.0 + 6.0, rx = cx0 + pageW - 8.0;
            if (!rules) {
                [self pushOfferBtnRight:&rx y:py + 8.0 label:@"Record" variant:kCapBtnSubmit dark:dark tag:kCapTagRecord ctx:ctx hair:hair addHit:hit];
                [self pushOfferBtnRight:&rx y:py + 8.0 label:@"Not now" variant:kCapBtnNeutral dark:dark tag:kCapTagDismiss ctx:ctx hair:hair addHit:hit];
                if (_subtitleText.length > 0) {
                    rx -= 34.0; NSRect mr = NSMakeRect(rx, py + 8.0, 34.0, 28.0);
                    if (hit) [self addHit:mr tag:kCapTagOfferMore];
                    cap_draw_more_button(ctx, mr, 6.0, dark, _hoveredTag == kCapTagOfferMore, _pressedTag == kCapTagOfferMore, hair);
                    rx -= 8.0;
                }
                CGFloat lw = fmax(20.0, rx + 8.0 - 16.0 - lx);
                cap_draw_text(_titleText, NSMakeRect(lx, py, lw, kCapBannerH), fMed, cText, -0.04, NSTextAlignmentLeft);
            } else {
                if (canAlways) [self pushOfferBtnRight:&rx y:py + 8.0 label:@"Always record" variant:kCapBtnContrast dark:dark tag:kCapTagAlways ctx:ctx hair:hair addHit:hit];
                [self pushOfferBtnRight:&rx y:py + 8.0 label:@"Don't offer" variant:kCapBtnNeutral dark:dark tag:kCapTagNever ctx:ctx hair:hair addHit:hit];
                [self pushOfferBtnRight:&rx y:py + 8.0 label:@"Cancel" variant:kCapBtnNeutral dark:dark tag:kCapTagOfferCancel ctx:ctx hair:hair addHit:hit];
                CGFloat lw = fmax(20.0, rx + 8.0 - 16.0 - lx);
                cap_draw_text(_subtitleText.length > 0 ? _subtitleText : _titleText, NSMakeRect(lx, py + 4.5, lw, 20.0), fMed, cText, -0.04, NSTextAlignmentLeft);
                cap_draw_text(@"Change anytime in Settings", NSMakeRect(lx, py + 24.5, lw, 12.0), fSmall, cFaint, 0.05, NSTextAlignmentLeft);
            }
            CGContextRestoreGState(ctx);
        }
    } else if (_kind == 4) {
        CGFloat fullW = _targetSize.width, cx0 = right ? (px + aw - fullW) : px;
        CGContextSetFillColorWithColor(ctx, (dark ? cap_rgb(162, 188, 255, 1.0) : cap_rgb(59, 92, 246, 1.0)).CGColor);
        CGContextFillEllipseInRect(ctx, CGRectMake(cx0 + kCapRestPx, py + (kCapBannerH - 6.0) * 0.5, 6.0, 6.0));
        CGFloat lx = cx0 + kCapRestPx + 6.0 + kCapBodyGap, rx = cx0 + fullW - kCapPad - kCapRowH;
        [self drawDismiss:ctx rect:NSMakeRect(rx, py + kCapPad, kCapRowH, kCapRowH) dark:dark fillRest:NO];
        rx -= kCapPad;
        [self pushBtnRight:&rx y:py + kCapPad label:@"Record" primary:YES dark:dark tag:kCapTagRecord ctx:ctx hair:hair addHit:YES];
        if (_urlText.length > 0) [self pushBtnRight:&rx y:py + kCapPad label:@"Join" primary:NO dark:dark tag:kCapTagJoin ctx:ctx hair:hair addHit:YES];
        CGFloat lw = rx + kCapPad - kCapBodyGap - lx;
        cap_draw_text(_titleText, NSMakeRect(lx, py + (_subtitleText.length > 0 ? 4.5 : 10.5), lw, 20.0), fMed, cText, -0.04, NSTextAlignmentLeft);
        if (_subtitleText.length > 0) cap_draw_text(_subtitleText, NSMakeRect(lx, py + 24.5, lw, 12.0), fSmall, cFaint, 0.05, NSTextAlignmentLeft);
    }

    if (!_snapshotMode) cap_draw_edge_veil(ctx, cr, right, bottom, _veilX, _veilY, dark);
    if (_kind == 2) cap_draw_offer_mark(ctx, NSMakeRect(px + 10.0, py + (kCapBannerH - 24.0) * 0.5, 24.0, 24.0), _urlText, _subtitleText.length > 0 ? _subtitleText : _titleText, (_flags & kCapFlagOfferOnWeb) != 0, dark);
    CGContextRestoreGState(ctx);
    cap_draw_shell_rim(ctx, cr, _animRadius, dark, hair);
    CGContextRestoreGState(ctx);
}

- (void)handlePointerAt:(NSPoint)pt {
    BOOL inPill = NSPointInRect(pt, [self currentPillRect]);
    _pointerInTarget = NSPointInRect(pt, [self targetPillRect]);
    uint32_t tag = inPill ? [self hitTagAt:pt] : 0;
    if (tag != _hoveredTag) { _hoveredTag = tag; self.needsDisplay = YES; }
    if (inPill != _pointerInside) {
        _pointerInside = inPill;
        if (!inPill && !_dragging) [[NSCursor arrowCursor] set];
        [self.delegate capsuleSurfaceHoverChanged:inPill];
    }
    [self updateCursorForPoint:pt inside:inPill];
}
- (void)mouseEntered:(NSEvent *)event { [self handlePointerAt:[self convertPoint:event.locationInWindow fromView:nil]]; }
- (void)mouseMoved:(NSEvent *)event { [self handlePointerAt:[self convertPoint:event.locationInWindow fromView:nil]]; }
- (void)mouseExited:(NSEvent *)event {
    (void)event;
    _pointerInTarget = NO;
    if (_hoveredTag != 0) { _hoveredTag = 0; self.needsDisplay = YES; }
    if (_pointerInside) {
        _pointerInside = NO;
        if (!_dragging) [[NSCursor arrowCursor] set];
        [self.delegate capsuleSurfaceHoverChanged:NO];
    }
}
- (void)mouseDown:(NSEvent *)event {
    NSPoint pt = [self convertPoint:event.locationInWindow fromView:nil];
    if (!NSPointInRect(pt, [self currentPillRect])) return;
    uint32_t tag = [self hitTagAt:pt];
    _downMouse = [NSEvent mouseLocation]; _moved = NO;
    if (tag != 0) { _pressedTag = tag; _dragging = NO; self.needsDisplay = YES; return; }
    if (!self.window) return;
    _downOrigin = self.window.frame.origin; _dragging = YES; _pressedTag = 0;
    [self.delegate capsuleSurfaceDragBeganAt:CACurrentMediaTime()];
    [[NSCursor closedHandCursor] set];
}
- (void)mouseDragged:(NSEvent *)event {
    NSPoint now = [NSEvent mouseLocation];
    CGFloat dx = now.x - _downMouse.x, dy = now.y - _downMouse.y;
    if (_pressedTag != 0) {
        if (hypot(dx, dy) > 4.0) _moved = YES;
        uint32_t htag = [self hitTagAt:[self convertPoint:event.locationInWindow fromView:nil]];
        if (htag != _hoveredTag) { _hoveredTag = htag; self.needsDisplay = YES; }
        return;
    }
    if (!_dragging || !self.window) return;
    if (!_moved && (fabs(dx) + fabs(dy)) > 3.0) _moved = YES;
    if (_moved) [self.delegate capsuleSurfaceDraggedTo:NSMakePoint(_downOrigin.x + dx, _downOrigin.y + dy) at:CACurrentMediaTime()];
}
- (void)mouseUp:(NSEvent *)event {
    NSPoint pt = [self convertPoint:event.locationInWindow fromView:nil];
    if (_pressedTag != 0) {
        uint32_t tag = _pressedTag; BOOL swiped = _moved; _pressedTag = 0; self.needsDisplay = YES;
        if (!swiped && [self hitTagAt:pt] == tag) [self.delegate capsuleSurfaceAction:tag];
        return;
    }
    if (!_dragging) return;
    _dragging = NO;
    [self updateCursorForPoint:pt inside:NSPointInRect(pt, [self currentPillRect])];
    if (_moved) [self.delegate capsuleSurfaceDragEndedAt:CACurrentMediaTime()];
    else [self.delegate capsuleSurfaceClickedBackground];
}
@end

#endif
