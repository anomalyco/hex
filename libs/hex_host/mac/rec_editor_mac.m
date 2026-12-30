// Native macOS Recording Editor v15 (#4177, #4241, #4247, #4281).
// C-ABI: hex_mac_rec_editor_{open,is_open,close,poll,set_sessions,set_send_status,set_export_defaults}.
#import "hex_host.h"
#import "rec_editor_player.h"
#import "rec_editor_abi.h"
#import <UniformTypeIdentifiers/UniformTypeIdentifiers.h>
#include <pthread.h>
#include <stdio.h>

#ifdef HEX_PARITY_SNAPSHOT
NSView *hex_snap_rec_editor(NSString *scene, BOOL dark);
#endif

static char kReReadyCtx;

@implementation HexRecEditorView
- (void)observeValueForKeyPath:(NSString *)keyPath ofObject:(id)object change:(NSDictionary<NSKeyValueChangeKey, id> *)change context:(void *)context {
    if (context == &kReReadyCtx) {
        (void)keyPath; (void)object; (void)change;
        __weak typeof(self) ws = self;
        dispatch_async(dispatch_get_main_queue(), ^{
            HexRecEditorView *ss = ws; if (!ss) return;
            if (ss.playerLayer.readyForDisplay) [ss clearPosterLayer];
        });
        return;
    }
    [super observeValueForKeyPath:keyPath ofObject:object change:change context:context];
}
- (instancetype)initWithFrame:(NSRect)frame {
    if ((self = [super initWithFrame:frame])) {
        self.wantsLayer = YES;
        self.layer.contentsScale = 2.0;
        memset(&_st, 0, sizeof(_st));
        _st.width = 880; _st.height = 462; _st.fps = 60.0; _st.rate = 1.0; _st.zoom = 1.0;
        _st.micOn = YES; _st.sysOn = YES; _st.micPct = 100; _st.sysPct = 100;
        _st.expQualityIdx = 3; _st.expMicOn = YES; _st.expSysOn = YES;
        _micIdx = -1; _sysIdx = -1;
        re_populate_resolutions(&_st);
        _st.expResIdx = re_pick_default_res_idx(&_st, re_export_default_size_cap());
        _stem = @"Hex Recording"; _sendQuery = @"";
        _frames = @[]; _micPeaks = @[]; _sysPeaks = @[]; _sendItems = @[];

        _stageView = [[NSView alloc] initWithFrame:NSZeroRect];
        _stageView.wantsLayer = YES;
        _stageView.layer.cornerRadius = RE_INNER_R; _stageView.layer.cornerCurve = kCACornerCurveContinuous; _stageView.layer.masksToBounds = YES;
        [self styleStage:[self isDarkEffective]];
        _playerLayer = [AVPlayerLayer layer]; _playerLayer.videoGravity = AVLayerVideoGravityResizeAspect;
        _posterLayer = [CALayer layer]; _posterLayer.contentsGravity = kCAGravityResizeAspect; _posterLayer.hidden = YES;
        _camShadowLayer = [CALayer layer]; _camShadowLayer.hidden = YES;
        _camShadowLayer.backgroundColor = [NSColor colorWithSRGBRed:0.08 green:0.08 blue:0.09 alpha:1.0].CGColor;
        _camShadowLayer.shadowColor = NSColor.blackColor.CGColor; _camShadowLayer.shadowOpacity = 0.34f;
        _camShadowLayer.shadowOffset = CGSizeMake(0, -4); _camShadowLayer.shadowRadius = 12.0;
        _camClipLayer = [CALayer layer]; _camClipLayer.masksToBounds = YES;
        _camClipLayer.borderWidth = 0.5; _camClipLayer.borderColor = [NSColor colorWithWhite:1.0 alpha:0.30].CGColor;
        _camPlayerLayer = [AVPlayerLayer layer]; _camPlayerLayer.videoGravity = AVLayerVideoGravityResizeAspectFill;
        _camPlayerLayer.anchorPoint = CGPointMake(0.5, 0.5);
        [_camClipLayer addSublayer:_camPlayerLayer]; [_camShadowLayer addSublayer:_camClipLayer];
        [_stageView.layer addSublayer:_playerLayer]; [_stageView.layer addSublayer:_posterLayer];
        [_stageView.layer addSublayer:_camShadowLayer]; [self addSubview:_stageView];

        _overlayView = [[HexReOverlayView alloc] initWithFrame:frame];
        _overlayView.wantsLayer = YES; _overlayView.autoresizingMask = NSViewWidthSizable | NSViewHeightSizable;
        __weak typeof(self) ws = self;
        _overlayView.drawBlock = ^(CGContextRef ctx) { [ws drawOverlay:ctx]; };
        [self addSubview:_overlayView];
    }
    return self;
}
- (void)dealloc {
    _tearingDown = YES;
    [self teardownMedia];
    if (_posterImg) { CGImageRelease(_posterImg); _posterImg = NULL; }
    if (_posterLayerImg) { CGImageRelease(_posterLayerImg); _posterLayerImg = NULL; }
}
- (BOOL)isFlipped { return YES; }
- (BOOL)acceptsFirstResponder { return YES; }
- (void)setPosterCGImage:(CGImageRef)img { if (_posterImg) CGImageRelease(_posterImg); _posterImg = img ? CGImageRetain(img) : NULL; }
- (BOOL)isDarkEffective {
    if (_forceDarkSet) return _forceDark;
    return [[(self.effectiveAppearance ?: NSApp.effectiveAppearance) bestMatchFromAppearancesWithNames:@[NSAppearanceNameDarkAqua, NSAppearanceNameAqua]] isEqualToString:NSAppearanceNameDarkAqua];
}
- (void)viewDidChangeEffectiveAppearance {
    [super viewDidChangeEffectiveAppearance];
    BOOL dark = [self isDarkEffective];
    [self styleStage:dark];
    NSColor *ink = re_col(re_palette(dark).textBase);
    if (_renameField) _renameField.textColor = ink;
    if (_sendField) _sendField.textColor = ink;
    [self redrawAll];
}
- (void)styleStage:(BOOL)dark { hg_quiet(^{ self->_stageView.layer.backgroundColor = hg_ink(dark, 0.06).CGColor; }); }
- (void)updateTrackingAreas {
    [super updateTrackingAreas];
    if (_trackArea) [self removeTrackingArea:_trackArea];
    _trackArea = [[NSTrackingArea alloc] initWithRect:self.bounds options:NSTrackingMouseMoved | NSTrackingMouseEnteredAndExited | NSTrackingActiveAlways | NSTrackingInVisibleRect owner:self userInfo:nil];
    [self addTrackingArea:_trackArea];
}
- (void)setFrameSize:(NSSize)newSize { [super setFrameSize:newSize]; [self syncStageAndFields]; [self redrawAll]; }
- (void)redrawAll { _platesStale = YES; [self redrawMotion]; }
// For what only moves the playhead: the bar plates stay as they are.
- (void)redrawMotion { self.needsDisplay = YES; _overlayView.needsDisplay = YES; }
- (NSString *)displayName { return re_display_name(_stem, _filePath.pathExtension); }
- (void)fitWindowToVideo {
    if (!_autoFit) return;
    _autoFit = NO;
    NSWindow *w = self.window;
    if (!w || !w.isVisible || _st.snapshotMode || _st.durationSec <= 0.0) return;
    NSScreen *scr = w.screen ?: re_screen_for_cursor();
    if (!scr) return;
    re_apply_window_frame(w, re_initial_window_frame(_st.width, _st.height, re_video_scale(_st.width, _layerRefSize, scr.backingScaleFactor), re_wave_lane_count(&_st), scr.visibleFrame), !hg_reduce_motion());
}
- (void)syncCamPreview:(BOOL)forceSeek precise:(BOOL)precise {
    if (_st.snapshotMode) return;
    // The camera lives inside the stage, which is exactly `_ly.videoRect`.
    CGRect local = CGRectMake(0.0, 0.0, _ly.videoRect.size.width, _ly.videoRect.size.height);
    re_sync_cam_preview(_camShadowLayer, _camClipLayer, _camPlayerLayer, _camPlayer,
                        local, _st.width, _st.height, _layerRefSize,
                        _camSpans, _st.layers.hasSidecar && _st.layers.visCam, _camMirrored,
                        _st.playheadSec, _st.playing, _st.rate, forceSeek, precise);
}
- (void)syncStageAndFields {
    [self plan];
    _stageView.hidden = _st.snapshotMode;
    _overlayView.hidden = _st.snapshotMode;
    if (!_st.snapshotMode) {
        [CATransaction begin]; [CATransaction setDisableActions:YES];
        _stageView.frame = _ly.videoRect; _playerLayer.frame = _stageView.bounds; _posterLayer.frame = _stageView.bounds;
        [CATransaction commit];
        [self syncCamPreview:NO precise:NO];
        _overlayView.frame = self.bounds;
    }
    [self placeFields];
}
- (void)placeFields {
    if (_renameField && _st.renaming) {
        CGRect rr = _st.renameRect; CGFloat in = RE_TITLE_PAD - RE_PLATE_IN - 2.0;
        _renameField.frame = NSMakeRect(rr.origin.x + in, floor(CGRectGetMidY(rr) - 9.0), fmax(40, rr.size.width - 2.0 * in), 18);
    }
    if (_sendField && _st.openPop == RE_POP_SEND && _st.sendSearchRect.size.width > 40) {
        CGRect sr = _st.sendSearchRect;
        _sendField.frame = NSMakeRect(sr.origin.x + 30, sr.origin.y + 6, sr.size.width - 38, 20);
    }
}
- (void)teardownMedia {
    _mediaGen++; _exportGen++; _filmSeq++;
    if (_filmGen) { [_filmGen cancelAllCGImageGeneration]; _filmGen = nil; }
    if (_posterGen) { [_posterGen cancelAllCGImageGeneration]; _posterGen = nil; }
    if (_observingReady) { [_playerLayer removeObserver:self forKeyPath:@"readyForDisplay"]; _observingReady = NO; }
    [self clearPosterLayer];
    if (_exportSess) { [_exportSess cancelExport]; _exportSess = nil; }
    if (_endObserver) { [[NSNotificationCenter defaultCenter] removeObserver:_endObserver]; _endObserver = nil; }
    if (_player && _timeObserver) { [_player removeTimeObserver:_timeObserver]; _timeObserver = nil; }
    if (_player) { [_player pause]; _player = nil; }
    if (_camPlayer) { [_camPlayer pause]; _camPlayer = nil; }
    _camPlayerLayer.player = nil; _camShadowLayer.hidden = YES;
    _playerLayer.player = nil; _asset = nil; _audioTracks = nil;
    _layerEvents = @[]; _layerStrokes = @[]; _camSpans = @[]; _camPath = @""; _camMirrored = NO; _layerRefSize = CGSizeZero;
    _st.playing = NO; _st.exporting = NO; _st.sending = NO;
    [self dismissRename:NO]; [self dismissSendField];
}
- (void)clearPosterLayer {
    _posterLayer.contents = nil;
    _posterLayer.hidden = YES;
    if (_posterLayerImg) { CGImageRelease(_posterLayerImg); _posterLayerImg = NULL; }
}
- (void)applyPosterLayerCGImage:(CGImageRef)img {
    if (!img || _playerLayer.readyForDisplay) { [self clearPosterLayer]; return; }
    if (_posterLayerImg) CGImageRelease(_posterLayerImg);
    _posterLayerImg = CGImageRetain(img);
    _posterLayer.contents = (__bridge id)_posterLayerImg;
    _posterLayer.hidden = NO;
}
- (void)resetSendItems { self.sendItems = @[]; _st.sendState = RE_SEND_IDLE; _st.sendSelected = 0; _st.sendScroll = 0.0; }
- (NSArray<NSDictionary<NSString *, NSString *> *> *)filteredSendItems {
    return re_filter_send_items(_sendItems, _sendQuery, _st.snapshotMode);
}
- (void)applySendSessions:(NSArray<NSDictionary<NSString *, NSString *> *> *)items state:(int)state {
    _st.sendState = state; self.sendItems = items ?: @[];
    re_send_clamp_selection(&_st, [self filteredSendItems].count); [self redrawAll];
}
- (void)applySendStatus:(int)kind message:(NSString *)msg {
    if (kind == RE_SEND_STATUS_SENDING) {
        _flashSeq++;
        _st.sending = YES;
        self.statusNote = msg.length ? msg : @"Sending…";
        [self redrawAll];
        return;
    }
    _st.sending = NO;
    BOOL sent = (kind == RE_SEND_STATUS_SENT);
    NSString *fb = sent ? @"Sent" : @"Couldn't send";
    [self flashNote:(msg.length ? msg : fb) isCopied:NO closeAfter:sent];
}
- (void)loadVideoAtPath:(NSString *)path bytes:(uint64_t)bytes {
    [self teardownMedia];
    uint64_t seq = _mediaGen;
    self.filePath = path;
    NSString *base = path.lastPathComponent ?: @"Hex Recording.mp4";
    self.stem = base.pathExtension.length ? base.stringByDeletingPathExtension : base;
    _st.hasFile = (path.length > 0); _autoFit = NO; self.toolTip = nil;
    [self clearHistory];
    if (self.window) self.window.title = path.lastPathComponent ?: @"Recording";
    self.statusNote = nil; _frames = @[]; _micPeaks = @[]; _sysPeaks = @[]; _lastFilmCount = 0;
    _st.fileBytes = bytes; _st.playheadSec = 0; _st.trimStartSec = 0; _st.trimEndSec = 0; _st.durationSec = 0;
    _st.rate = 1.0; _st.zoom = 1.0; _st.panSec = 0; _st.playing = NO; _st.looping = NO; _st.precision = NO;
    _st.micOn = YES; _st.sysOn = YES; _st.micPct = 100; _st.sysPct = 100;
    _st.hasMic = NO; _st.hasSys = NO; _st.openPop = RE_POP_NONE; _st.resMenuOpen = NO;
    _st.hoverTag = RE_HIT_NONE; _st.pressedTag = RE_HIT_NONE; _st.showGrips = NO;
    _st.hoveringTimeline = NO; _st.hoverSec = 0.0; _st.exportProgress = 0.0f; _st.copiedFlash = NO;
    _dragKind = RE_DRAG_NONE;
    _st.expResIdx = 0; _st.expQualityIdx = 3; _st.expMicOn = YES; _st.expSysOn = YES;
    NSArray<HexReLayerEvent *> *evts = nil; NSArray<HexReStroke *> *strokes = nil;
    NSArray<HexReCamSpan *> *spans = nil; NSString *cpath = @""; BOOL cmir = NO; CGSize refSz = CGSizeZero;
    _st.layers = re_load_layers_sidecar_full(path, &evts, &strokes, &spans, &cpath, &cmir, &refSz);
    _layerEvents = evts ?: @[]; _layerStrokes = strokes ?: @[]; _camSpans = spans ?: @[];
    _camPath = cpath ?: @""; _camMirrored = cmir; _layerRefSize = refSz;
    if (_st.layers.capCam && _camPath.length > 0) {
        AVURLAsset *ca = [AVURLAsset URLAssetWithURL:[NSURL fileURLWithPath:_camPath isDirectory:NO]
                                             options:@{ AVURLAssetPreferPreciseDurationAndTimingKey: @YES }];
        AVPlayer *cp = [AVPlayer playerWithPlayerItem:[AVPlayerItem playerItemWithAsset:ca]];
        cp.muted = YES; cp.actionAtItemEnd = AVPlayerActionAtItemEndPause;
        self.camPlayer = cp; _camPlayerLayer.player = cp;
    }
    [self resetSendItems];

    AVURLAsset *asset = [AVURLAsset URLAssetWithURL:[NSURL fileURLWithPath:path] options:@{ AVURLAssetPreferPreciseDurationAndTimingKey: @YES }];
    self.asset = asset;
    AVPlayerItem *item = [AVPlayerItem playerItemWithAsset:asset];
    AVPlayer *player = [AVPlayer playerWithPlayerItem:item];
    player.actionAtItemEnd = AVPlayerActionAtItemEndPause;
    self.player = player; _playerLayer.player = player;

    __weak typeof(self) ws = self;
    [self clearPosterLayer];
    [_playerLayer addObserver:self forKeyPath:@"readyForDisplay" options:NSKeyValueObservingOptionNew context:&kReReadyCtx];
    _observingReady = YES;
    AVAssetImageGenerator *pgen = re_make_poster_gen(asset);
    _posterGen = pgen;
    [pgen generateCGImagesAsynchronouslyForTimes:@[[NSValue valueWithCMTime:kCMTimeZero]] completionHandler:^(CMTime req, CGImageRef img, CMTime act, AVAssetImageGeneratorResult r, NSError *e) {
        (void)req; (void)act; (void)e;
        if (r != AVAssetImageGeneratorSucceeded || !img) return;
        CGImageRef keep = CGImageRetain(img);
        dispatch_async(dispatch_get_main_queue(), ^{
            HexRecEditorView *ss = ws;
            if (!ss || ss.mediaGen != seq) { CGImageRelease(keep); return; }
            [ss applyPosterLayerCGImage:keep];
            CGImageRelease(keep);
        });
    }];

    _timeObserver = [player addPeriodicTimeObserverForInterval:CMTimeMake(1, 60) queue:dispatch_get_main_queue() usingBlock:^(CMTime t) {
        HexRecEditorView *ss = ws;
        if (!ss || ss->_dragKind == RE_DRAG_PLAYHEAD || !ss->_st.playing) return;
        double s = CMTimeGetSeconds(t); if (!isfinite(s)) return;
        if (s >= ss->_st.trimEndSec - 0.005) {
            if (ss->_st.looping) { [ss seekTo:ss->_st.trimStartSec precise:YES]; [ss.player playImmediatelyAtRate:(float)ss->_st.rate]; }
            else { ss->_st.playheadSec = ss->_st.trimEndSec; ss->_st.playing = NO; [ss.player pause]; }
        } else ss->_st.playheadSec = fmax(ss->_st.trimStartSec, s);
        [ss syncCamPreview:NO precise:NO];
        [ss redrawMotion];
    }];
    [self installEndObserverForItem:item];
    [self probeAsset:asset bytes:bytes];
    [self syncStageAndFields]; [self redrawAll];
}
- (void)probeAsset:(AVURLAsset *)asset bytes:(uint64_t)bytes {
    uint64_t seq = _mediaGen;
    __weak typeof(self) ws = self;
    re_probe_asset_async(asset, bytes, ^(ReMediaMeta meta, NSArray<AVAssetTrack *> *atracks) {
        HexRecEditorView *ss = ws; if (!ss || ss.mediaGen != seq) return;
        ss->_st.width = meta.width; ss->_st.height = meta.height; ss->_st.durationSec = meta.durationSec;
        ss->_st.fps = meta.fps; ss->_st.trimStartSec = 0; ss->_st.trimEndSec = meta.durationSec; ss->_st.playheadSec = 0;
        if (ss->_st.layers.capCam && !re_cam_spans_overlap_duration(ss.camSpans, meta.durationSec)) {
            ss->_st.layers.capCam = NO; ss->_st.layers.visCam = NO;
            [ss.camPlayer pause]; ss.camPlayer = nil; ss.camPlayerLayer.player = nil;
        }
        ss->_st.hasMic = meta.hasMic; ss->_st.hasSys = meta.hasSys;
        ss->_st.expMicOn = meta.hasMic; ss->_st.expSysOn = meta.hasSys;
        ss.audioTracks = atracks; ss.micIdx = meta.micTrackIdx; ss.sysIdx = meta.sysTrackIdx;
        re_populate_resolutions(&ss->_st);
        ss->_st.expResIdx = re_pick_default_res_idx(&ss->_st, re_export_default_size_cap());
        [ss clearHistory]; [ss fitWindowToVideo];
        [ss applyAudioMix]; [ss syncStageAndFields]; [ss redrawAll]; [ss refreshFilmstrip];
        if (meta.hasMic || meta.hasSys) {
            re_extract_peaks_async(asset, atracks, meta.micTrackIdx, meta.sysTrackIdx, ^(NSArray<NSNumber *> *mic, NSArray<NSNumber *> *sys) {
                HexRecEditorView *s2 = ws; if (!s2 || s2.mediaGen != seq) return;
                s2.micPeaks = mic; s2.sysPeaks = sys; [s2 redrawAll];
            });
        }
    });
}
- (void)applyAudioMix {
    if (_player.currentItem && _audioTracks) _player.currentItem.audioMix = re_build_audio_mix(_audioTracks, _micIdx, _st.micOn, _st.micPct, _sysIdx, _st.sysOn, _st.sysPct);
}
- (void)refreshFilmstrip {
    if (_st.snapshotMode || !_asset || _st.durationSec <= 0.0) return;
    int want = (int)fmax(8, fmin(20, (int)round(8.0 * _st.zoom)));
    if (want <= _lastFilmCount && _frames.count > 0) return;
    _lastFilmCount = want;
    uint64_t seq = _mediaGen;
    uint64_t fseq = ++_filmSeq;
    if (_filmGen) [_filmGen cancelAllCGImageGeneration];
    __weak typeof(self) ws = self;
    _filmGen = re_generate_filmstrip_async(_asset, _st.durationSec, want, CGSizeMake(320, 180), ^(NSArray<HexReFilmFrame *> *fr) {
        HexRecEditorView *ss = ws; if (!ss || ss.mediaGen != seq || ss.filmSeq != fseq) return;
        ss.frames = fr; [ss redrawAll];
    });
}
- (void)seekTo:(double)sec precise:(BOOL)precise {
    _st.playheadSec = fmax(_st.trimStartSec, fmin(_st.trimEndSec, sec));
    if (_player) {
        CMTime tol = precise ? kCMTimeZero : CMTimeMakeWithSeconds(0.03, 600);
        [_player seekToTime:CMTimeMakeWithSeconds(_st.playheadSec, 600) toleranceBefore:tol toleranceAfter:tol];
    }
    [self syncCamPreview:YES precise:precise];
}
- (void)togglePlay {
    if (_st.durationSec <= 0.0 || !_player) return;
    if (_st.playing) { [_player pause]; _st.playing = NO; }
    else { if (_st.playheadSec >= _st.trimEndSec - 0.01) [self seekTo:_st.trimStartSec precise:YES]; [_player playImmediatelyAtRate:(float)_st.rate]; _st.playing = YES; }
    [self syncCamPreview:NO precise:NO];
    [self redrawAll];
}
- (void)setZoom:(double)z {
    double nz = fmax(1.0, fmin(RE_MAX_ZOOM, z));
    double span = _st.durationSec > 0.0 ? _st.durationSec / nz : 0.0;
    _st.zoom = nz;
    _st.panSec = fmax(0.0, fmin(_st.durationSec - span, _st.playheadSec - span * 0.5));
    [self refreshFilmstrip]; [self redrawAll];
}
- (void)flashNote:(NSString *)note isCopied:(BOOL)copied closeAfter:(BOOL)close {
    uint64_t s = ++_flashSeq;
    self.statusNote = note; _st.copiedFlash = copied; [self redrawAll];
    __weak typeof(self) ws = self;
    if (close) {
        uint64_t gen = _openGen; _pendingCloseGen = gen;
        dispatch_after(dispatch_time(DISPATCH_TIME_NOW, (int64_t)(0.3 * NSEC_PER_SEC)), dispatch_get_main_queue(), ^{
            HexRecEditorView *ss = ws;
            if (!ss || !re_close_gen_matches(gen, re_gen_now(), ss.openGen) || !ss.window.isVisible) return;
            ss.pendingCloseGen = 0; if (ss.onDelivered) ss.onDelivered();
        });
    }
    dispatch_after(dispatch_time(DISPATCH_TIME_NOW, (int64_t)(1.6 * NSEC_PER_SEC)), dispatch_get_main_queue(), ^{
        HexRecEditorView *ss = ws; if (!ss || ss.flashSeq != s) return;
        ss.statusNote = nil; ss->_st.copiedFlash = NO; [ss redrawAll];
    });
}

- (void)installEndObserverForItem:(AVPlayerItem *)item {
    if (_endObserver) {
        [[NSNotificationCenter defaultCenter] removeObserver:_endObserver];
        _endObserver = nil;
    }
    __weak typeof(self) ws = self;
    _endObserver = [[NSNotificationCenter defaultCenter] addObserverForName:AVPlayerItemDidPlayToEndTimeNotification
                                                                     object:item queue:NSOperationQueue.mainQueue usingBlock:^(NSNotification *n) {
        (void)n;
        HexRecEditorView *ss = ws;
        if (!ss) return;
        if (ss->_st.looping && ss->_st.playing) {
            [ss seekTo:ss->_st.trimStartSec precise:YES];
            [ss.player playImmediatelyAtRate:(float)ss->_st.rate];
        } else {
            ss->_st.playing = NO;
            [ss syncCamPreview:NO precise:NO];
            [ss redrawAll];
        }
    }];
}
- (void)rebindMediaToPath:(NSString *)path {
    AVURLAsset *asset = [AVURLAsset URLAssetWithURL:[NSURL fileURLWithPath:path isDirectory:NO]
                                            options:@{ AVURLAssetPreferPreciseDurationAndTimingKey: @YES }];
    if (!asset) return;
    self.mediaGen++;
    self.filmSeq++;
    uint64_t seq = _mediaGen;
    if (_filmGen) {
        [_filmGen cancelAllCGImageGeneration];
        _filmGen = nil;
    }
    if (_posterGen) {
        [_posterGen cancelAllCGImageGeneration];
        _posterGen = nil;
    }
    self.asset = asset;
    AVPlayerItem *item = [AVPlayerItem playerItemWithAsset:asset];
    if (_player) {
        [_player replaceCurrentItemWithPlayerItem:item];
        _player.actionAtItemEnd = AVPlayerActionAtItemEndPause;
        [self installEndObserverForItem:item];
    } else {
        _playerLayer.player = nil;
    }
    BOOL needMicPeaks = _st.hasMic && _micPeaks.count == 0;
    BOOL needSysPeaks = _st.hasSys && _sysPeaks.count == 0;
    __weak typeof(self) ws = self;
    [asset loadTracksWithMediaType:AVMediaTypeAudio completionHandler:^(NSArray<AVAssetTrack *> *tracks, NSError *e) {
        (void)e;
        if (!tracks) return;
        NSArray<AVAssetTrack *> *loaded = tracks;
        dispatch_async(dispatch_get_main_queue(), ^{
            HexRecEditorView *ss = ws;
            if (!ss || ss.mediaGen != seq) return;
            ss.audioTracks = loaded;
            [ss applyAudioMix];
            if ((needMicPeaks || needSysPeaks) && loaded.count > 0) {
                re_extract_peaks_async(asset, loaded, ss.micIdx, ss.sysIdx, ^(NSArray<NSNumber *> *mic, NSArray<NSNumber *> *sys) {
                    HexRecEditorView *s2 = ws;
                    if (!s2 || s2.mediaGen != seq) return;
                    s2.micPeaks = mic;
                    s2.sysPeaks = sys;
                    [s2 redrawAll];
                });
            }
        });
    }];
    if (_camPlayer && _camPath.length > 0) {
        AVURLAsset *camAsset = [AVURLAsset URLAssetWithURL:[NSURL fileURLWithPath:_camPath isDirectory:NO]
                                                    options:@{ AVURLAssetPreferPreciseDurationAndTimingKey: @YES }];
        [_camPlayer replaceCurrentItemWithPlayerItem:[AVPlayerItem playerItemWithAsset:camAsset]];
        _camPlayer.muted = YES;
        _camPlayer.actionAtItemEnd = AVPlayerActionAtItemEndPause;
    }
    [self seekTo:_st.playheadSec precise:YES];
    if (_st.playing && _player) [_player playImmediatelyAtRate:(float)_st.rate];
    if (_st.durationSec <= 0.0) {
        [self probeAsset:asset bytes:_st.fileBytes];
    }
    if (_frames.count == 0) {
        _lastFilmCount = 0;
        [self refreshFilmstrip];
    }
    [self redrawAll];
}

// ---- Inline rename & Send-to search text fields ----
- (void)beginRename {
    if (_st.snapshotMode || _st.renaming || _st.exporting || _st.sending) return;
    _st.renaming = YES; _st.openPop = RE_POP_NONE; [self dismissSendField];
    NSTextField *tf = [[NSTextField alloc] initWithFrame:NSZeroRect];
    tf.bordered = NO; tf.bezeled = NO; tf.drawsBackground = NO; tf.focusRingType = NSFocusRingTypeNone; tf.font = hg_font(HG_F_BODY);
    tf.accessibilityLabel = @"Recording filename";
    tf.textColor = re_col(re_palette([self isDarkEffective]).textBase); tf.stringValue = _stem ?: @"Hex Recording";
    tf.delegate = self; tf.cell.wraps = NO; tf.cell.scrollable = YES;
    self.renameField = tf; [self addSubview:tf]; [self syncStageAndFields];
    [self.window makeFirstResponder:tf]; [tf selectText:nil]; [self redrawAll];
}
- (void)dismissRename:(BOOL)commit {
    if (!_st.renaming && !_renameField) return;
    NSString *raw = _renameField.stringValue ?: @"";
    _st.renaming = NO;
    NSTextField *tf = _renameField; self.renameField = nil; [tf removeFromSuperview];
    if (self.window && !_tearingDown) [self.window makeFirstResponder:self];
    if (commit && _filePath.length) {
        NSCharacterSet *ws = NSCharacterSet.whitespaceAndNewlineCharacterSet;
        NSString *t = [raw stringByTrimmingCharactersInSet:ws];
        NSString *oldPath = _filePath;
        NSString *ext = oldPath.pathExtension.length ? oldPath.pathExtension : @"mp4";
        NSString *suffix = [@"." stringByAppendingString:ext];
        if (t.length >= suffix.length && [t.lowercaseString hasSuffix:suffix.lowercaseString]) {
            t = [[t substringToIndex:t.length - suffix.length] stringByTrimmingCharactersInSet:ws];
        }
        if (![t isEqualToString:_stem]) {
            if (!re_valid_stem(t)) {
                [self flashNote:@"Invalid name" isCopied:NO closeAfter:NO];
            } else {
                NSString *dst = [oldPath.stringByDeletingLastPathComponent stringByAppendingPathComponent:[t stringByAppendingPathExtension:ext]];
                BOOL exists = NO;
                if (!re_rename_recording_with_sidecars(oldPath, dst, &exists)) {
                    [self flashNote:(exists ? @"Name already exists" : @"Rename failed") isCopied:NO closeAfter:NO];
                } else {
                    self.filePath = dst;
                    self.stem = t;
                    if (_camPath.length > 0) self.camPath = re_camera_sidecar_path(dst);
                    if (self.window) self.window.title = dst.lastPathComponent;
                    (void)re_send_queue_renamed(oldPath, dst);
                    [self rebindMediaToPath:dst];
                }
            }
        }
    }
    [self redrawAll];
}
- (void)openSendField {
    if (_st.snapshotMode || _st.exporting) return;
    [self dismissSendField];
    self.sendQuery = @""; _st.sendSelected = 0; _st.sendScroll = 0.0;
    _st.sendState = RE_SEND_LOADING; self.sendItems = @[]; re_send_queue_refresh();
    self.sendField = re_send_make_field(self, [self isDarkEffective]); [self addSubview:_sendField]; [self plan]; [self placeFields]; [self redrawAll];
    __weak typeof(self) ws = self;
    dispatch_async(dispatch_get_main_queue(), ^{ [ws syncStageAndFields]; [ws.window makeFirstResponder:ws.sendField]; });
}
- (void)dismissSendField { if (_sendField) { [_sendField removeFromSuperview]; self.sendField = nil; } self.sendQuery = @""; }
- (void)controlTextDidChange:(NSNotification *)n { if (n.object == _sendField) { self.sendQuery = _sendField.stringValue ?: @""; _st.sendSelected = 0; _st.sendScroll = 0.0; [self redrawAll]; } }
- (void)controlTextDidEndEditing:(NSNotification *)n { if (n.object == _renameField) [self dismissRename:YES]; }
- (BOOL)control:(NSControl *)c textView:(NSTextView *)tv doCommandBySelector:(SEL)sel {
    (void)tv;
    if (c == _renameField) {
        if (sel == @selector(cancelOperation:)) { [self dismissRename:NO]; return YES; }
        if (sel == @selector(insertNewline:)) { [self dismissRename:YES]; return YES; }
    } else if (c == _sendField) {
        NSArray *rows = [self filteredSendItems];
        if (sel == @selector(cancelOperation:)) { _st.openPop = RE_POP_NONE; [self dismissSendField]; [self.window makeFirstResponder:self]; [self redrawAll]; return YES; }
        if (sel == @selector(moveDown:) && rows.count) { _st.sendSelected = (_st.sendSelected + 1) % (int)rows.count; _st.sendScroll = re_send_scroll_to_row(_st.sendScroll, _st.sendSelected, rows.count); [self redrawAll]; return YES; }
        if (sel == @selector(moveUp:) && rows.count) { _st.sendSelected = (_st.sendSelected + (int)rows.count - 1) % (int)rows.count; _st.sendScroll = re_send_scroll_to_row(_st.sendScroll, _st.sendSelected, rows.count); [self redrawAll]; return YES; }
        if (sel == @selector(insertNewline:) && rows.count && _st.sendSelected < (int)rows.count) { [self runSendAction:rows[(NSUInteger)_st.sendSelected][@"id"]]; return YES; }
    }
    return NO;
}

// ---- Actions: Copy, Send, Export ----
- (void)copyRecordingToPasteboard {
    if (!_filePath.length) return;
    if (!re_is_modified(&_st) && !re_has_export_layers(_layerEvents, _layerStrokes, _camSpans, _st.layers, _st.trimStartSec, _st.trimEndSec)) {
        NSPasteboard *pb = NSPasteboard.generalPasteboard;
        [pb clearContents]; [pb writeObjects:@[[NSURL fileURLWithPath:_filePath]]];
        [self flashNote:@"Copied" isCopied:YES closeAfter:YES]; return;
    }
    if (!_asset || _st.exporting) return;
    NSString *safeStem = re_valid_stem(_stem) ? _stem : @"Hex Recording";
    NSString *tmpDir = [NSTemporaryDirectory() stringByAppendingPathComponent:[NSString stringWithFormat:@"hex-rec-copy-%@", NSUUID.UUID.UUIDString]];
    if (![[NSFileManager defaultManager] createDirectoryAtPath:tmpDir withIntermediateDirectories:YES attributes:nil error:nil]) return;
    NSURL *dst = [NSURL fileURLWithPath:[tmpDir stringByAppendingPathComponent:[NSString stringWithFormat:@"%@.mp4", safeStem]] isDirectory:NO];
    uint64_t mgen = _mediaGen, egen = ++_exportGen;
    _st.exporting = YES; _st.exportProgress = 0; self.statusNote = @"Copying…"; [self redrawAll];
    __weak typeof(self) ws = self;
    _exportSess = re_export_recording_with_sidecar_async(_asset, _audioTracks ?: @[], _micIdx, _st.micOn, _st.micPct, _sysIdx, _st.sysOn, _st.sysPct,
                                                         _st.trimStartSec, _st.trimEndSec, 0, 3, _st.layers, _layerEvents,
                                                         _layerStrokes, _camSpans, _camPath, _camMirrored, _layerRefSize, dst,
                                            ^(float p) { HexRecEditorView *ss = ws; if (ss && ss.mediaGen == mgen && ss.exportGen == egen) { ss->_st.exportProgress = p; [ss redrawAll]; } },
                                            ^(BOOL ok, NSString *err) {
        HexRecEditorView *ss = ws;
        if (!ss || ss.mediaGen != mgen || ss.exportGen != egen) {
            [[NSFileManager defaultManager] removeItemAtPath:tmpDir error:nil];
            return;
        }
        ss->_st.exporting = NO; ss.exportSess = nil;
        if (ok) { NSPasteboard *pb = NSPasteboard.generalPasteboard; [pb clearContents]; [pb writeObjects:@[dst]]; [ss flashNote:@"Copied" isCopied:YES closeAfter:YES]; }
        else {
            [[NSFileManager defaultManager] removeItemAtPath:tmpDir error:nil];
            [ss flashNote:(err ?: @"Copy failed") isCopied:NO closeAfter:NO];
        }
    });
}
- (void)enqueueSend:(NSString *)sid durMs:(uint64_t)durMs path:(NSString *)path sheet:(NSString *)sheet {
    if (re_send_queue_delivery(sid, durMs, path, sheet)) { _st.sending = YES; self.statusNote = @"Sending…"; [self redrawAll]; }
    else { re_send_remove_file(sheet); [self flashNote:@"Couldn't send" isCopied:NO closeAfter:NO]; }
}
- (void)runSendAction:(NSString *)sessionId {
    _st.openPop = RE_POP_NONE; [self dismissSendField]; [self.window makeFirstResponder:self]; [self redrawAll];
    if (!_filePath.length || !sessionId.length || _st.exporting || _st.sending) return;
    uint64_t durMs = (uint64_t)llround(fmax(0.0, _st.trimEndSec - _st.trimStartSec) * 1000.0);
    NSString *sheet = re_write_contact_sheet_png(_frames, _st.trimStartSec, _st.trimEndSec);
    if (!re_is_modified(&_st) && !re_has_export_layers(_layerEvents, _layerStrokes, _camSpans, _st.layers, _st.trimStartSec, _st.trimEndSec)) { [self enqueueSend:sessionId durMs:durMs path:_filePath sheet:sheet]; return; }
    if (!_asset) { re_send_remove_file(sheet); [self flashNote:@"Couldn't send" isCopied:NO closeAfter:NO]; return; }
    uint64_t mgen = _mediaGen, egen = ++_exportGen;
    _st.exporting = YES; _st.exportProgress = 0; self.statusNote = @"Preparing…"; [self redrawAll];
    __weak typeof(self) ws = self;
    _exportSess = re_send_export_temp_async(_asset, _audioTracks, _micIdx, _sysIdx, &_st, _layerEvents,
                                            _layerStrokes, _camSpans, _camPath, _camMirrored, _layerRefSize, _stem,
        ^(float p) { HexRecEditorView *ss = ws; if (ss && ss.mediaGen == mgen && ss.exportGen == egen) { ss->_st.exportProgress = p; [ss redrawAll]; } },
        ^(BOOL ok, NSString *outPath, NSString *err) {
            HexRecEditorView *ss = ws;
            if (!ss || ss.mediaGen != mgen || ss.exportGen != egen) { re_send_remove_file(sheet); if (outPath.length) re_send_remove_file(outPath.stringByDeletingLastPathComponent); return; }
            ss->_st.exporting = NO; ss.exportSess = nil;
            if (ok && outPath.length) [ss enqueueSend:sessionId durMs:durMs path:outPath sheet:sheet];
            else { re_send_remove_file(sheet); [ss flashNote:(err ?: @"Couldn't send") isCopied:NO closeAfter:NO]; }
        });
}
- (void)promptAndExport {
    if (!_asset || _st.exporting) return;
    NSSavePanel *sp = [NSSavePanel savePanel]; sp.allowedContentTypes = @[UTTypeMPEG4Movie];
    sp.nameFieldStringValue = [NSString stringWithFormat:@"%@.mp4", _stem.length ? _stem : @"Hex Recording"];
    NSString *dir = re_resolve_export_dir(re_export_default_folder(), _filePath);
    if (dir.length) sp.directoryURL = [NSURL fileURLWithPath:dir];
    uint64_t mgen = _mediaGen;
    __weak typeof(self) ws = self;
    [sp beginSheetModalForWindow:self.window completionHandler:^(NSModalResponse r) {
        HexRecEditorView *ss = ws; if (!ss || r != NSModalResponseOK || !sp.URL || ss.mediaGen != mgen || !ss.asset || ss->_st.exporting) return;
        uint64_t egen = ++ss->_exportGen;
        ss->_st.exporting = YES; ss->_st.exportProgress = 0; [ss redrawAll];
        int le = (ss->_st.expResIdx >= 0 && ss->_st.expResIdx < ss->_st.resCount) ? ss->_st.resLongEdges[ss->_st.expResIdx] : 0;
        uint64_t prefCap = re_pref_size_cap(le);
        NSString *outDir = sp.URL.path.stringByDeletingLastPathComponent ?: @"";
        ss.exportSess = re_export_recording_with_sidecar_async(ss.asset, ss.audioTracks ?: @[], ss.micIdx, ss->_st.expMicOn, ss->_st.micPct,
                                                               ss.sysIdx, ss->_st.expSysOn, ss->_st.sysPct, ss->_st.trimStartSec, ss->_st.trimEndSec,
                                                               le, ss->_st.expQualityIdx, ss->_st.layers, ss.layerEvents,
                                                               ss.layerStrokes, ss.camSpans, ss.camPath, ss.camMirrored, ss.layerRefSize, sp.URL,
                                                  ^(float p) { HexRecEditorView *s2 = ws; if (s2 && s2.mediaGen == mgen && s2.exportGen == egen) { s2->_st.exportProgress = p; [s2 redrawAll]; } },
                                                  ^(BOOL ok, NSString *err) {
            HexRecEditorView *s2 = ws; if (!s2 || s2.mediaGen != mgen || s2.exportGen != egen) return;
            s2->_st.exporting = NO; s2.exportSess = nil;
            if (ok) {
                s2->_st.openPop = RE_POP_NONE;
                s2->_st.resMenuOpen = NO;
                (void)re_send_queue_export_pref(prefCap, outDir);
                (void)re_send_queue_exported(sp.URL.path ?: @"");
                [s2 flashNote:@"Exported" isCopied:NO closeAfter:YES];
            } else { if (err) [s2 flashNote:err isCopied:NO closeAfter:NO]; [s2 redrawAll]; }
        });
    }];
}
- (void)resetEdits {
    if (re_is_busy(&_st) || !re_is_modified(&_st)) return;
    ReEditSnap before = re_edit_snap(&_st);
    _st.trimStartSec = 0; _st.trimEndSec = _st.durationSec; _st.micOn = _st.hasMic; _st.sysOn = _st.hasSys; _st.micPct = _st.sysPct = 100;
    _st.layers.visCam = _st.layers.capCam; _st.layers.visDraw = _st.layers.capDraw; _st.layers.visClicks = _st.layers.capClicks; _st.layers.visKeys = _st.layers.capKeys;
    [self commitEdit:before];
    [self applyAudioMix]; [self syncCamPreview:YES precise:YES]; [self redrawAll];
}

// ---- Drawing. Bars and popovers are on glass; the canvas, transport, timeline and Export are this view's ----
- (void)drawPlate:(int)which in:(CGContextRef)ctx pal:(const RePal *)pal hits:(ReHitList *)hits {
    re_draw_bar_plate(ctx, which, pal, &_st, &_bars, which == RE_PLATE_TITLE ? [self displayName] : nil, _statusNote, hits);
}
- (void)drawBody:(CGContextRef)ctx pal:(const RePal *)pal hits:(ReHitList *)hits {
    re_draw_transport(ctx, pal, &_ly, &_st, hits);
    if (_ly.hasPrecision) re_draw_precision(ctx, pal, &_ly, &_st, _frames, hits);
    re_draw_timeline(ctx, pal, &_ly, &_st, _frames, _micPeaks, _sysPeaks, hits);
}
// Lays everything out and records what can be clicked, before anything is drawn.
- (void)plan {
    RePal pal = re_palette([self isDarkEffective]);
    _ly = re_compute_layout(self.bounds, &_st);
    _bars = re_layout_bars(&_ly, &_st, [self displayName], _statusNote);
    re_store_anchors(&_bars, &_st);
    memset(_st.pops, 0, sizeof(_st.pops));
    _hits.count = 0;
    re_hit_add(&_hits, CGRectMake(_ly.panel.origin.x, _ly.panel.origin.y, _ly.panel.size.width, RE_BAR_RESERVE), RE_HIT_HEADER_DRAG, YES, 0);
    [self drawBody:NULL pal:&pal hits:&_hits];
    for (int i = 0; i < RE_PLATE_COUNT; i++) [self drawPlate:i in:NULL pal:&pal hits:&_hits];
    re_draw_export(NULL, &pal, &_st, &_bars, &_hits);
    for (int i = 0; i < RE_PANE_COUNT; i++) [self popover:NULL pane:i hits:&_hits];
}
- (void)popover:(CGContextRef)ctx pane:(int)which hits:(ReHitList *)hits {
    RePal pal = re_palette([self isDarkEffective]);
    if (which == 0) re_draw_popover(ctx, &pal, &_ly, &_st, [self filteredSendItems], _sendQuery, _stem, hits);
    else re_draw_res_menu(ctx, &pal, &_st, hits);
}
- (void)viewWillDraw {
    [super viewWillDraw];
    if (_st.snapshotMode || !_overlayView) return;
    BOOL dark = [self isDarkEffective];
    CGRect was = _ly.videoRect;
    [self plan];
    if (!CGRectEqualToRect(was, _ly.videoRect) || !CGRectEqualToRect(_stageView.frame, _ly.videoRect)) [self syncStageAndFields];
    else [self placeFields];
    if (!_platePanes || !_popPanes || _platePanes->dark != dark || _popPanes->dark != dark) {
        [_platePanes removeFromSuperview]; [_popPanes removeFromSuperview];
        [self styleStage:dark];
        __weak HexRecEditorView *ws = self;
        self.platePanes = [[HexRePanes alloc] initWithFrame:self.bounds dark:dark count:RE_PLATE_COUNT specs:RE_GLASS behind:NO paint:^(CGContextRef ctx, int which) {
            HexRecEditorView *ss = ws; if (!ss) return;
            RePal pal = re_palette(dark); [ss drawPlate:which in:ctx pal:&pal hits:NULL];
        }];
        self.popPanes = [[HexRePanes alloc] initWithFrame:self.bounds dark:dark count:RE_PANE_COUNT specs:RE_POP_GLASS behind:NO paint:^(CGContextRef ctx, int which) {
            [ws popover:ctx pane:which hits:NULL];
        }];
        // Stage, bars, the overlay that shades them, popovers, then any text field already in place.
        [self addSubview:_platePanes positioned:NSWindowBelow relativeTo:_overlayView];
        [self addSubview:_popPanes positioned:NSWindowAbove relativeTo:_overlayView];
        _platesStale = YES;
    }
    for (int i = 0; i < RE_PLATE_COUNT; i++) {
        NSView *g = _platePanes->glass[i].view;
        BOOL moved = g.hidden || !CGRectEqualToRect(g.frame, _bars.plate[i]);
        [_platePanes place:i at:_bars.plate[i] radius:RE_PLATE_R kind:0];
        if (moved || _platesStale) [_platePanes redraw:i in:_bars.plate[i]];
    }
    _platesStale = NO;
    [_popPanes place:RE_PANE_POP at:_st.pops[RE_PANE_POP] radius:re_pop_radius(&_st) kind:_st.openPop];
    [_popPanes place:RE_PANE_MENU at:_st.pops[RE_PANE_MENU] radius:HG_POP_R kind:1];
    [_popPanes redraw];
}
- (void)drawRect:(NSRect)dirtyRect {
    (void)dirtyRect;
    CGContextRef ctx = NSGraphicsContext.currentContext.CGContext; if (!ctx) return;
    BOOL flat = _st.snapshotMode;
    if (flat || !_platePanes) [self plan];
    RePal pal = re_palette([self isDarkEffective]);
    CGRect vr = _ly.videoRect;
    CGContextSaveGState(ctx);
    CGContextSaveGState(ctx);
    hg_clip(ctx, _ly.panel, _ly.panelRadius);
    re_fill_rr(ctx, _ly.panel, 0.0, pal.bgBase);
    re_draw_video_shadow(ctx, &pal, &_ly);
    if (flat) {
        CGContextSaveGState(ctx);
        hg_clip(ctx, vr, RE_INNER_R);
        hg_fill(ctx, vr, 0.0, hg_ink(pal.dark, 0.06));
        if (_posterImg) re_draw_img_flipped(ctx, _posterImg, vr);
        CGContextRestoreGState(ctx);
    }
    [self drawBody:ctx pal:&pal hits:NULL];
    CGContextRestoreGState(ctx);
    re_stroke_rr(ctx, _ly.panel, _ly.panelRadius, 0.5, pal.edge);
    for (int i = 0; flat && i < RE_PLATE_COUNT; i++) {
        re_draw_flat_plate(ctx, &pal, _bars.plate[i]);
        [self drawPlate:i in:ctx pal:&pal hits:NULL];
    }
    re_draw_export(ctx, &pal, &_st, &_bars, NULL);
    if (flat) {
        [self drawOverlay:ctx];
        for (int i = 0; i < RE_PANE_COUNT; i++) [self popover:ctx pane:i hits:NULL];
    }
    CGContextRestoreGState(ctx);
}
// Over the video and the bars: what was drawn on the recording, the video's rim, the frame under the pointer,
// and the shade behind the Export sheet.
- (void)drawOverlay:(CGContextRef)ctx {
    RePal pal = re_palette([self isDarkEffective]);
    CGRect vr = _ly.videoRect;
    if (!_st.snapshotMode && (_layerStrokes.count > 0 || _layerEvents.count > 0) && !CGRectIsEmpty(vr)) {
        CGContextSaveGState(ctx);
        hg_clip(ctx, vr, RE_INNER_R);
        re_draw_layer_strokes(ctx, vr, _st.width, _st.height, _layerRefSize, _st.playheadSec, _st.layers, _layerStrokes);
        CGFloat sc = self.window.backingScaleFactor > 0.0 ? self.window.backingScaleFactor : (NSScreen.mainScreen.backingScaleFactor > 0.0 ? NSScreen.mainScreen.backingScaleFactor : 1.0);
        re_draw_layer_events(ctx, vr, _st.width, _st.height, _layerRefSize, sc, _st.playheadSec, _st.layers, _layerEvents);
        CGContextRestoreGState(ctx);
    }
    hg_stroke(ctx, vr, RE_INNER_R, 0.5, hg_ink(pal.dark, 0.16));
    if (_st.openPop == RE_POP_NONE) re_draw_hover_peek(ctx, &pal, &_ly, &_st, _frames);
    else if (_st.openPop == RE_POP_EXPORT) re_fill_rr(ctx, _ly.panel, _ly.panelRadius, pal.scrim);
}
// ---- Pointer, wheel, drag, and keyboard input live in rec_editor_input.h ----
@end

#include "rec_editor_input.h"
#include "rec_editor_snapshot.h"
