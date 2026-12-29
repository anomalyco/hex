// Native macOS Recording Editor v15 (#4177, #4241, #4247).
// C-ABI: hex_mac_rec_editor_{open,is_open,close,poll,set_sessions,set_send_status}.
#import "hex_host.h"
#import "rec_editor_media.h"
#import "rec_editor_popups.h"
#import "rec_editor_views.h"
#import <QuartzCore/QuartzCore.h>
#import <UniformTypeIdentifiers/UniformTypeIdentifiers.h>
#include <pthread.h>
#include <stdio.h>

#ifdef HEX_PARITY_SNAPSHOT
NSView *hex_snap_rec_editor(NSString *scene, BOOL dark);
#endif

static pthread_mutex_t g_re_lock = PTHREAD_MUTEX_INITIALIZER;
static uint64_t g_re_gen = 0; static int g_re_open = 0;

static uint64_t re_gen_now(void) { pthread_mutex_lock(&g_re_lock); uint64_t g = g_re_gen; pthread_mutex_unlock(&g_re_lock); return g; }
static void re_set_open_if_gen(uint64_t gen, int val) {
    BOOL wake = NO; pthread_mutex_lock(&g_re_lock);
    if (g_re_gen == gen && g_re_open != val) { g_re_open = val; wake = YES; }
    pthread_mutex_unlock(&g_re_lock);
#ifndef HEX_PARITY_SNAPSHOT
    if (wake) hex_mac_wake_ui();
#else
    (void)wake;
#endif
}

typedef enum {
    RE_DRAG_NONE = 0, RE_DRAG_WINDOW, RE_DRAG_RESIZE,
    RE_DRAG_PLAYHEAD, RE_DRAG_TRIM_START, RE_DRAG_TRIM_END,
    RE_DRAG_ZOOM, RE_DRAG_MIC, RE_DRAG_SYS,
} ReDragKind;

@interface HexRecEditorView : NSView <NSTextFieldDelegate> {
@public
    ReState _st; ReLayout _ly; ReHitList _hits;
    BOOL _forceDarkSet, _forceDark; CGImageRef _posterImg;
}
@property (nonatomic, copy) NSString *filePath, *stem, *statusNote, *sendQuery;
@property (nonatomic, strong) NSArray<NSDictionary<NSString *, NSString *> *> *sendItems;
@property (nonatomic, strong) NSArray<HexReFilmFrame *> *frames;
@property (nonatomic, strong) NSArray<NSNumber *> *micPeaks, *sysPeaks;
@property (nonatomic, strong) AVURLAsset *asset;
@property (nonatomic, strong) AVPlayer *player;
@property (nonatomic, strong) AVPlayerLayer *playerLayer;
@property (nonatomic, strong) NSArray<AVAssetTrack *> *audioTracks;
@property (nonatomic, assign) NSInteger micIdx, sysIdx;
@property (nonatomic, strong) id timeObserver, endObserver;
@property (nonatomic, strong) AVAssetImageGenerator *filmGen;
@property (nonatomic, strong) AVAssetExportSession *exportSess;
@property (nonatomic, strong) NSView *stageView;
@property (nonatomic, strong) HexReOverlayView *overlayView;
@property (nonatomic, strong) HexRePanes *panes;
@property (nonatomic, strong) NSTextField *renameField, *sendField;
@property (nonatomic, strong) NSTrackingArea *trackArea;
@property (nonatomic, assign) ReDragKind dragKind;
@property (nonatomic, assign) int resizeDx, resizeDy, lastFilmCount;
@property (nonatomic, assign) NSPoint dragScreenStart;
@property (nonatomic, assign) NSRect dragWinStart;
@property (nonatomic, assign) CGFloat dragGrabOffsetX;
@property (nonatomic, assign) BOOL wasPlayingBeforeDrag;
@property (nonatomic, strong) NSArray<HexReLayerEvent *> *layerEvents;
@property (nonatomic, assign) CGSize layerRefSize;
@property (nonatomic, assign) uint64_t flashSeq, mediaGen, exportGen;
@property (nonatomic, copy) void (^onRequestClose)(void);
- (void)loadVideoAtPath:(NSString *)path bytes:(uint64_t)bytes;
- (void)teardownMedia;
- (BOOL)handleKeyEvent:(NSEvent *)ev;
- (void)setPosterCGImage:(CGImageRef)img;
- (void)syncStageAndFields;
@end

@implementation HexRecEditorView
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
        _stem = @"Hex Recording"; _sendQuery = @"";
        _frames = @[]; _micPeaks = @[]; _sysPeaks = @[]; _sendItems = @[];

        _stageView = [[NSView alloc] initWithFrame:NSZeroRect];
        _stageView.wantsLayer = YES; _stageView.layer.backgroundColor = [NSColor colorWithSRGBRed:0 green:0 blue:0 alpha:1].CGColor;
        _stageView.layer.cornerRadius = RE_WELL_R; _stageView.layer.cornerCurve = kCACornerCurveContinuous; _stageView.layer.masksToBounds = YES;
        _playerLayer = [AVPlayerLayer layer]; _playerLayer.videoGravity = AVLayerVideoGravityResizeAspect;
        [_stageView.layer addSublayer:_playerLayer]; [self addSubview:_stageView];

        _overlayView = [[HexReOverlayView alloc] initWithFrame:frame];
        _overlayView.wantsLayer = YES; _overlayView.autoresizingMask = NSViewWidthSizable | NSViewHeightSizable;
        __weak typeof(self) ws = self;
        _overlayView.drawBlock = ^(CGContextRef ctx) { [ws drawOverlay:ctx]; };
        [self addSubview:_overlayView];
    }
    return self;
}
- (void)dealloc { [self teardownMedia]; if (_posterImg) { CGImageRelease(_posterImg); _posterImg = NULL; } }
- (BOOL)isFlipped { return YES; }
- (BOOL)acceptsFirstResponder { return YES; }
- (void)setPosterCGImage:(CGImageRef)img { if (_posterImg) CGImageRelease(_posterImg); _posterImg = img ? CGImageRetain(img) : NULL; }
- (BOOL)isDarkEffective {
    if (_forceDarkSet) return _forceDark;
    return [[(self.effectiveAppearance ?: NSApp.effectiveAppearance) bestMatchFromAppearancesWithNames:@[NSAppearanceNameDarkAqua, NSAppearanceNameAqua]] isEqualToString:NSAppearanceNameDarkAqua];
}
- (void)updateTrackingAreas {
    [super updateTrackingAreas];
    if (_trackArea) [self removeTrackingArea:_trackArea];
    _trackArea = [[NSTrackingArea alloc] initWithRect:self.bounds options:NSTrackingMouseMoved | NSTrackingMouseEnteredAndExited | NSTrackingActiveAlways | NSTrackingInVisibleRect owner:self userInfo:nil];
    [self addTrackingArea:_trackArea];
}
- (void)setFrameSize:(NSSize)newSize { [super setFrameSize:newSize]; [self syncStageAndFields]; [self redrawAll]; }
- (void)redrawAll { self.needsDisplay = YES; _overlayView.needsDisplay = YES; }
- (void)syncStageAndFields {
    _ly = re_compute_layout(self.bounds, &_st);
    _stageView.hidden = _st.snapshotMode;
    _overlayView.hidden = _st.snapshotMode;
    if (!_st.snapshotMode) {
        [CATransaction begin]; [CATransaction setDisableActions:YES];
        _stageView.frame = _ly.preview; _playerLayer.frame = _stageView.bounds;
        [CATransaction commit];
        _overlayView.frame = self.bounds;
    }
    [self placeFields];
}
- (void)placeFields {
    if (_renameField && _st.renaming) _renameField.frame = NSMakeRect(_st.renameRect.origin.x + 5, _st.renameRect.origin.y + 4, fmax(40, _st.renameRect.size.width - 10), 20);
    if (_sendField && _st.openPop == RE_POP_SEND && _st.sendSearchRect.size.width > 40) {
        CGRect sr = _st.sendSearchRect;
        _sendField.frame = NSMakeRect(sr.origin.x + 30, sr.origin.y + 6, sr.size.width - 38, 20);
    }
}
- (void)teardownMedia {
    _mediaGen++; _exportGen++;
    if (_filmGen) { [_filmGen cancelAllCGImageGeneration]; _filmGen = nil; }
    if (_exportSess) { [_exportSess cancelExport]; _exportSess = nil; }
    if (_endObserver) { [[NSNotificationCenter defaultCenter] removeObserver:_endObserver]; _endObserver = nil; }
    if (_player && _timeObserver) { [_player removeTimeObserver:_timeObserver]; _timeObserver = nil; }
    if (_player) { [_player pause]; _player = nil; }
    _playerLayer.player = nil; _asset = nil; _audioTracks = nil; _layerEvents = @[]; _layerRefSize = CGSizeZero;
    _st.playing = NO; _st.exporting = NO; _st.sending = NO;
    [self dismissRename:NO]; [self dismissSendField];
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
    if (kind == RE_SEND_STATUS_SENDING) { _st.sending = YES; self.statusNote = msg.length ? msg : @"Sending…"; [self redrawAll]; return; }
    _st.sending = NO;
    NSString *fb = (kind == RE_SEND_STATUS_SENT) ? @"Sent" : @"Couldn't send";
    [self flashNote:(msg.length ? msg : fb) isCopied:NO];
}
- (void)loadVideoAtPath:(NSString *)path bytes:(uint64_t)bytes {
    [self teardownMedia];
    uint64_t seq = _mediaGen;
    self.filePath = path;
    NSString *base = path.lastPathComponent ?: @"Hex Recording.mp4";
    self.stem = [base.pathExtension.lowercaseString isEqualToString:@"mp4"] ? base.stringByDeletingPathExtension : base;
    self.statusNote = nil; _frames = @[]; _micPeaks = @[]; _sysPeaks = @[]; _lastFilmCount = 0;
    _st.fileBytes = bytes; _st.playheadSec = 0; _st.trimStartSec = 0; _st.trimEndSec = 0; _st.durationSec = 0;
    _st.rate = 1.0; _st.zoom = 1.0; _st.panSec = 0; _st.playing = NO; _st.looping = NO; _st.precision = NO;
    _st.micOn = YES; _st.sysOn = YES; _st.micPct = 100; _st.sysPct = 100;
    _st.hasMic = NO; _st.hasSys = NO; _st.openPop = RE_POP_NONE; _st.resMenuOpen = NO;
    _st.expResIdx = 0; _st.expQualityIdx = 3; _st.expMicOn = YES; _st.expSysOn = YES;
    NSArray<HexReLayerEvent *> *evts = nil; CGSize refSz = CGSizeZero;
    _st.layers = re_load_layers_sidecar_events(path, &evts, &refSz);
    _layerEvents = evts ?: @[]; _layerRefSize = refSz;
    [self resetSendItems];

    AVURLAsset *asset = [AVURLAsset URLAssetWithURL:[NSURL fileURLWithPath:path] options:@{ AVURLAssetPreferPreciseDurationAndTimingKey: @YES }];
    self.asset = asset;
    AVPlayerItem *item = [AVPlayerItem playerItemWithAsset:asset];
    AVPlayer *player = [AVPlayer playerWithPlayerItem:item];
    player.actionAtItemEnd = AVPlayerActionAtItemEndPause;
    self.player = player; _playerLayer.player = player;

    __weak typeof(self) ws = self;
    _timeObserver = [player addPeriodicTimeObserverForInterval:CMTimeMake(1, 60) queue:dispatch_get_main_queue() usingBlock:^(CMTime t) {
        HexRecEditorView *ss = ws;
        if (!ss || ss->_dragKind == RE_DRAG_PLAYHEAD || !ss->_st.playing) return;
        double s = CMTimeGetSeconds(t); if (!isfinite(s)) return;
        if (s >= ss->_st.trimEndSec - 0.005) {
            if (ss->_st.looping) { [ss seekTo:ss->_st.trimStartSec precise:YES]; [ss.player playImmediatelyAtRate:(float)ss->_st.rate]; }
            else { ss->_st.playheadSec = ss->_st.trimEndSec; ss->_st.playing = NO; [ss.player pause]; }
        } else ss->_st.playheadSec = fmax(ss->_st.trimStartSec, s);
        [ss redrawAll];
    }];
    _endObserver = [[NSNotificationCenter defaultCenter] addObserverForName:AVPlayerItemDidPlayToEndTimeNotification
                                                                     object:item queue:NSOperationQueue.mainQueue usingBlock:^(NSNotification *n) {
        (void)n; HexRecEditorView *ss = ws; if (!ss) return;
        if (ss->_st.looping && ss->_st.playing) { [ss seekTo:ss->_st.trimStartSec precise:YES]; [ss.player playImmediatelyAtRate:(float)ss->_st.rate]; }
        else { ss->_st.playing = NO; [ss redrawAll]; }
    }];
    re_probe_asset_async(asset, bytes, ^(ReMediaMeta meta, NSArray<AVAssetTrack *> *atracks) {
        HexRecEditorView *ss = ws; if (!ss || ss.mediaGen != seq) return;
        ss->_st.width = meta.width; ss->_st.height = meta.height; ss->_st.durationSec = meta.durationSec;
        ss->_st.fps = meta.fps; ss->_st.trimStartSec = 0; ss->_st.trimEndSec = meta.durationSec; ss->_st.playheadSec = 0;
        ss->_st.hasMic = meta.hasMic; ss->_st.hasSys = meta.hasSys;
        ss->_st.expMicOn = meta.hasMic; ss->_st.expSysOn = meta.hasSys;
        ss.audioTracks = atracks; ss.micIdx = meta.micTrackIdx; ss.sysIdx = meta.sysTrackIdx;
        re_populate_resolutions(&ss->_st); [ss applyAudioMix]; [ss syncStageAndFields]; [ss redrawAll]; [ss refreshFilmstrip];
        if (meta.hasMic || meta.hasSys) {
            re_extract_peaks_async(asset, atracks, meta.micTrackIdx, meta.sysTrackIdx, ^(NSArray<NSNumber *> *mic, NSArray<NSNumber *> *sys) {
                HexRecEditorView *s2 = ws; if (!s2 || s2.mediaGen != seq) return;
                s2.micPeaks = mic; s2.sysPeaks = sys; [s2 redrawAll];
            });
        }
    });
    [self syncStageAndFields]; [self redrawAll];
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
    if (_filmGen) [_filmGen cancelAllCGImageGeneration];
    __weak typeof(self) ws = self;
    _filmGen = re_generate_filmstrip_async(_asset, _st.durationSec, want, CGSizeMake(320, 180), ^(NSArray<HexReFilmFrame *> *fr) {
        HexRecEditorView *ss = ws; if (!ss || ss.mediaGen != seq) return;
        ss.frames = fr; [ss redrawAll];
    });
}
- (void)seekTo:(double)sec precise:(BOOL)precise {
    _st.playheadSec = fmax(_st.trimStartSec, fmin(_st.trimEndSec, sec));
    if (_player) {
        CMTime tol = precise ? kCMTimeZero : CMTimeMakeWithSeconds(0.03, 600);
        [_player seekToTime:CMTimeMakeWithSeconds(_st.playheadSec, 600) toleranceBefore:tol toleranceAfter:tol];
    }
}
- (void)togglePlay {
    if (_st.durationSec <= 0.0 || !_player) return;
    if (_st.playing) { [_player pause]; _st.playing = NO; }
    else { if (_st.playheadSec >= _st.trimEndSec - 0.01) [self seekTo:_st.trimStartSec precise:YES]; [_player playImmediatelyAtRate:(float)_st.rate]; _st.playing = YES; }
    [self redrawAll];
}
- (void)setZoom:(double)z {
    double nz = fmax(1.0, fmin(RE_MAX_ZOOM, z));
    double span = _st.durationSec > 0.0 ? _st.durationSec / nz : 0.0;
    _st.zoom = nz;
    _st.panSec = fmax(0.0, fmin(_st.durationSec - span, _st.playheadSec - span * 0.5));
    [self refreshFilmstrip]; [self redrawAll];
}
- (void)flashNote:(NSString *)note isCopied:(BOOL)copied {
    uint64_t s = ++_flashSeq;
    self.statusNote = note; _st.copiedFlash = copied; [self redrawAll];
    __weak typeof(self) ws = self;
    dispatch_after(dispatch_time(DISPATCH_TIME_NOW, (int64_t)(1.6 * NSEC_PER_SEC)), dispatch_get_main_queue(), ^{
        HexRecEditorView *ss = ws; if (!ss || ss.flashSeq != s) return;
        ss.statusNote = nil; ss->_st.copiedFlash = NO; [ss redrawAll];
    });
}

// ---- Inline rename & Send-to search text fields ----
- (void)beginRename {
    if (_st.snapshotMode || _st.renaming) return;
    _st.renaming = YES; _st.openPop = RE_POP_NONE; [self dismissSendField];
    NSTextField *tf = [[NSTextField alloc] initWithFrame:NSZeroRect];
    tf.bordered = NO; tf.drawsBackground = NO; tf.focusRingType = NSFocusRingTypeNone; tf.font = re_font(12.5, NSFontWeightRegular, NO);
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
    [self.window makeFirstResponder:self];
    if (commit && _filePath.length) {
        NSString *t = [raw stringByTrimmingCharactersInSet:NSCharacterSet.whitespaceAndNewlineCharacterSet];
        if ([t.lowercaseString hasSuffix:@".mp4"]) t = [[t substringToIndex:t.length - 4] stringByTrimmingCharactersInSet:NSCharacterSet.whitespaceAndNewlineCharacterSet];
        if (re_valid_stem(t) && ![t isEqualToString:_stem]) {
            NSString *oldPath = _filePath;
            NSString *dst = [oldPath.stringByDeletingLastPathComponent stringByAppendingPathComponent:[t stringByAppendingString:@".mp4"]];
            NSString *oldSide = [oldPath stringByAppendingString:@".hex-layers.json"];
            NSString *dstSide = [dst stringByAppendingString:@".hex-layers.json"];
            struct stat st, sideSt, dstSideSt;
            BOOL hasSide = (lstat(oldSide.fileSystemRepresentation, &sideSt) == 0 && S_ISREG(sideSt.st_mode));
            if (lstat(dst.fileSystemRepresentation, &st) == 0 || (hasSide && lstat(dstSide.fileSystemRepresentation, &dstSideSt) == 0)) {
                [self flashNote:@"Name already exists" isCopied:NO];
            } else if (rename(oldPath.fileSystemRepresentation, dst.fileSystemRepresentation) != 0) {
                [self flashNote:@"Rename failed" isCopied:NO];
            } else if (hasSide && rename(oldSide.fileSystemRepresentation, dstSide.fileSystemRepresentation) != 0) {
                (void)rename(dst.fileSystemRepresentation, oldPath.fileSystemRepresentation);
                [self flashNote:@"Rename failed" isCopied:NO];
            } else { self.filePath = dst; self.stem = t; }
        }
    }
    [self redrawAll];
}
- (void)openSendField {
    if (_st.snapshotMode) return;
    [self dismissSendField];
    self.sendQuery = @""; _st.sendSelected = 0; _st.sendScroll = 0.0;
    _st.sendState = RE_SEND_LOADING; self.sendItems = @[]; re_send_queue_refresh();
    self.sendField = re_send_make_field(self, [self isDarkEffective]); [self addSubview:_sendField]; [self redrawAll];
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
    if (!re_is_modified(&_st) && !re_has_export_layer_events(_layerEvents, _st.layers, _st.trimStartSec, _st.trimEndSec)) {
        NSPasteboard *pb = NSPasteboard.generalPasteboard;
        [pb clearContents]; [pb writeObjects:@[[NSURL fileURLWithPath:_filePath]]];
        [self flashNote:@"Copied" isCopied:YES]; return;
    }
    if (!_asset || _st.exporting) return;
    NSURL *tmp = [NSURL fileURLWithPath:NSTemporaryDirectory() isDirectory:YES];
    NSURL *dst = [tmp URLByAppendingPathComponent:[NSString stringWithFormat:@"%@.mp4", _stem.length ? _stem : @"Hex Recording"]];
    uint64_t mgen = _mediaGen, egen = ++_exportGen;
    _st.exporting = YES; _st.exportProgress = 0; self.statusNote = @"Copying…"; [self redrawAll];
    __weak typeof(self) ws = self;
    _exportSess = re_export_recording_with_layers_async(_asset, _audioTracks ?: @[], _micIdx, _st.micOn, _st.micPct, _sysIdx, _st.sysOn, _st.sysPct,
                                                        _st.trimStartSec, _st.trimEndSec, 0, 3, _st.layers, _layerEvents, _layerRefSize, dst,
                                            ^(float p) { HexRecEditorView *ss = ws; if (ss && ss.mediaGen == mgen && ss.exportGen == egen) { ss->_st.exportProgress = p; [ss redrawAll]; } },
                                            ^(BOOL ok, NSString *err) {
        HexRecEditorView *ss = ws; if (!ss || ss.mediaGen != mgen || ss.exportGen != egen) return;
        ss->_st.exporting = NO; ss.exportSess = nil;
        if (ok) { NSPasteboard *pb = NSPasteboard.generalPasteboard; [pb clearContents]; [pb writeObjects:@[dst]]; [ss flashNote:@"Copied" isCopied:YES]; }
        else [ss flashNote:(err ?: @"Copy failed") isCopied:NO];
    });
}
- (void)enqueueSend:(NSString *)sid durMs:(uint64_t)durMs path:(NSString *)path sheet:(NSString *)sheet {
    if (re_send_queue_delivery(sid, durMs, path, sheet)) { _st.sending = YES; self.statusNote = @"Sending…"; [self redrawAll]; }
    else { re_send_remove_file(sheet); [self flashNote:@"Couldn't send" isCopied:NO]; }
}
- (void)runSendAction:(NSString *)sessionId {
    _st.openPop = RE_POP_NONE; [self dismissSendField]; [self.window makeFirstResponder:self]; [self redrawAll];
    if (!_filePath.length || !sessionId.length || _st.exporting || _st.sending) return;
    uint64_t durMs = (uint64_t)llround(fmax(0.0, _st.trimEndSec - _st.trimStartSec) * 1000.0);
    NSString *sheet = re_write_contact_sheet_png(_frames, _st.trimStartSec, _st.trimEndSec);
    if (!re_is_modified(&_st) && !re_has_export_layer_events(_layerEvents, _st.layers, _st.trimStartSec, _st.trimEndSec)) { [self enqueueSend:sessionId durMs:durMs path:_filePath sheet:sheet]; return; }
    if (!_asset) { re_send_remove_file(sheet); [self flashNote:@"Couldn't send" isCopied:NO]; return; }
    uint64_t mgen = _mediaGen, egen = ++_exportGen;
    _st.exporting = YES; _st.exportProgress = 0; self.statusNote = @"Preparing…"; [self redrawAll];
    __weak typeof(self) ws = self;
    _exportSess = re_send_export_temp_async(_asset, _audioTracks, _micIdx, _sysIdx, &_st, _layerEvents, _layerRefSize, _stem,
        ^(float p) { HexRecEditorView *ss = ws; if (ss && ss.mediaGen == mgen && ss.exportGen == egen) { ss->_st.exportProgress = p; [ss redrawAll]; } },
        ^(BOOL ok, NSString *outPath, NSString *err) {
            HexRecEditorView *ss = ws;
            if (!ss || ss.mediaGen != mgen || ss.exportGen != egen) { re_send_remove_file(sheet); if (outPath.length) re_send_remove_file(outPath.stringByDeletingLastPathComponent); return; }
            ss->_st.exporting = NO; ss.exportSess = nil;
            if (ok && outPath.length) [ss enqueueSend:sessionId durMs:durMs path:outPath sheet:sheet];
            else { re_send_remove_file(sheet); [ss flashNote:(err ?: @"Couldn't send") isCopied:NO]; }
        });
}
- (void)promptAndExport {
    if (!_asset || _st.exporting) return;
    NSSavePanel *sp = [NSSavePanel savePanel]; sp.allowedContentTypes = @[UTTypeMPEG4Movie];
    sp.nameFieldStringValue = [NSString stringWithFormat:@"%@.mp4", _stem.length ? _stem : @"Hex Recording"];
    if (_filePath.length) sp.directoryURL = [NSURL fileURLWithPath:_filePath.stringByDeletingLastPathComponent];
    uint64_t mgen = _mediaGen;
    __weak typeof(self) ws = self;
    [sp beginSheetModalForWindow:self.window completionHandler:^(NSModalResponse r) {
        HexRecEditorView *ss = ws; if (!ss || r != NSModalResponseOK || !sp.URL || ss.mediaGen != mgen || !ss.asset || ss->_st.exporting) return;
        uint64_t egen = ++ss->_exportGen;
        ss->_st.exporting = YES; ss->_st.exportProgress = 0; [ss redrawAll];
        int le = (ss->_st.expResIdx >= 0 && ss->_st.expResIdx < ss->_st.resCount) ? ss->_st.resLongEdges[ss->_st.expResIdx] : 0;
        ss.exportSess = re_export_recording_with_layers_async(ss.asset, ss.audioTracks ?: @[], ss.micIdx, ss->_st.expMicOn, ss->_st.micPct,
                                                              ss.sysIdx, ss->_st.expSysOn, ss->_st.sysPct, ss->_st.trimStartSec, ss->_st.trimEndSec,
                                                              le, ss->_st.expQualityIdx, ss->_st.layers, ss.layerEvents, ss.layerRefSize, sp.URL,
                                                  ^(float p) { HexRecEditorView *s2 = ws; if (s2 && s2.mediaGen == mgen && s2.exportGen == egen) { s2->_st.exportProgress = p; [s2 redrawAll]; } },
                                                  ^(BOOL ok, NSString *err) {
            HexRecEditorView *s2 = ws; if (!s2 || s2.mediaGen != mgen || s2.exportGen != egen) return;
            s2->_st.exporting = NO; s2.exportSess = nil;
            if (ok) { s2->_st.openPop = RE_POP_NONE; [s2 flashNote:@"Exported" isCopied:NO]; }
            else { if (err) [s2 flashNote:err isCopied:NO]; [s2 redrawAll]; }
        });
    }];
}
- (void)resetEdits {
    _st.trimStartSec = 0; _st.trimEndSec = _st.durationSec; _st.micOn = _st.hasMic; _st.sysOn = _st.hasSys; _st.micPct = _st.sysPct = 100;
    _st.layers.visCam = _st.layers.capCam; _st.layers.visDraw = _st.layers.capDraw; _st.layers.visClicks = _st.layers.capClicks; _st.layers.visKeys = _st.layers.capKeys;
    [self applyAudioMix]; [self redrawAll];
}

// ---- Drawing. Popovers are on glass over the picture; the rest is this view's ----
- (void)popover:(CGContextRef)ctx pane:(int)which hits:(ReHitList *)hits {
    RePal pal = re_palette([self isDarkEffective]);
    if (which == 0) re_draw_popover(ctx, &pal, &_ly, &_st, [self filteredSendItems], _sendQuery, _stem, hits);
    else re_draw_res_menu(ctx, &pal, &_st, hits);
}
- (void)viewWillDraw {
    [super viewWillDraw];
    if (_st.snapshotMode) return;
    BOOL dark = [self isDarkEffective];
    RePal pal = re_palette(dark);
    _ly = re_compute_layout(self.bounds, &_st);
    memset(_st.pops, 0, sizeof(_st.pops));
    re_draw_footer(NULL, &pal, &_ly, &_st, _statusNote, NULL); // Send to opens from its button
    for (int i = 0; i < 2; i++) [self popover:NULL pane:i hits:NULL];
    [self placeFields];
    if (!_panes || _panes->dark != dark) {
        [_panes removeFromSuperview];
        __weak HexRecEditorView *ws = self;
        self.panes = [[HexRePanes alloc] initWithFrame:self.bounds dark:dark count:2 specs:RE_PANES behind:NO paint:^(CGContextRef ctx, int which) { [ws popover:ctx pane:which hits:NULL]; }];
        [self addSubview:_panes positioned:NSWindowAbove relativeTo:_overlayView];
    }
    [_panes place:0 at:_st.pops[0] radius:re_pop_radius(&_st) kind:_st.openPop];
    [_panes place:1 at:_st.pops[1] radius:HG_POP_R kind:1];
    [_panes redraw];
}
- (void)drawRect:(NSRect)dirtyRect {
    (void)dirtyRect;
    CGContextRef ctx = NSGraphicsContext.currentContext.CGContext; if (!ctx) return;
    RePal pal = re_palette([self isDarkEffective]);
    _ly = re_compute_layout(self.bounds, &_st);
    _hits.count = 0;
    CGContextSaveGState(ctx);
    if (_st.snapshotMode) hg_draw_sheet(ctx, _ly.panel, _ly.panelRadius, pal.dark);
    re_fill_rr(ctx, _ly.panel, _ly.panelRadius, pal.bgBase); re_stroke_rr(ctx, _ly.panel, _ly.panelRadius, 0.5, pal.borderWeak);
    re_draw_header(ctx, &pal, &_ly, &_st, _stem, &_hits);
    re_fill_rr(ctx, _ly.preview, RE_WELL_R, (ReRgba){0x000000, 1});
    if (_st.snapshotMode && _posterImg) {
        CGContextSaveGState(ctx);
        hg_clip(ctx, _ly.preview, RE_WELL_R);
        CGFloat iw = (CGFloat)_st.width, ih = (CGFloat)_st.height;
        CGFloat fit = fmin(_ly.preview.size.width / fmax(1, iw), _ly.preview.size.height / fmax(1, ih));
        CGRect dst = CGRectMake(_ly.preview.origin.x + (_ly.preview.size.width - iw * fit) * 0.5,
                                _ly.preview.origin.y + (_ly.preview.size.height - ih * fit) * 0.5, iw * fit, ih * fit);
        re_draw_img_flipped(ctx, _posterImg, dst);
        CGContextRestoreGState(ctx);
    }
    re_draw_transport(ctx, &pal, &_ly, &_st, &_hits);
    if (_ly.hasPrecision) re_draw_precision(ctx, &pal, &_ly, &_st, _frames, &_hits);
    re_draw_timeline(ctx, &pal, &_ly, &_st, _frames, _micPeaks, _sysPeaks, &_hits);
    re_draw_footer(ctx, &pal, &_ly, &_st, _statusNote, &_hits);
    CGContextRef flat = _st.snapshotMode ? ctx : NULL;
    if (flat) [self drawOverlay:ctx];
    for (int i = 0; i < 2; i++) [self popover:flat pane:i hits:&_hits];
    CGContextRestoreGState(ctx);
}
// Over the video, which has a layer of its own: what was drawn on the recording, the frame under the pointer, and
// the shade behind the Export sheet.
- (void)drawOverlay:(CGContextRef)ctx {
    if (!_st.snapshotMode && _layerEvents.count > 0) {
        CGFloat sc = self.window.backingScaleFactor > 0.0 ? self.window.backingScaleFactor : (NSScreen.mainScreen.backingScaleFactor > 0.0 ? NSScreen.mainScreen.backingScaleFactor : 1.0);
        re_draw_layer_events(ctx, _ly.preview, _st.width, _st.height, _layerRefSize, sc, _st.playheadSec, _st.layers, _layerEvents);
    }
    RePal pal = re_palette([self isDarkEffective]);
    if (_st.openPop == RE_POP_NONE) re_draw_hover_peek(ctx, &pal, &_ly, &_st, _frames);
    else if (_st.openPop == RE_POP_EXPORT) re_fill_rr(ctx, _ly.panel, _ly.panelRadius, pal.scrim);
}
// ---- Pointer & wheel input ----
- (void)mouseMoved:(NSEvent *)ev {
    CGPoint pt = [self convertPoint:ev.locationInWindow fromView:nil];
    const ReHit *h = re_hit_test(&_hits, pt);
    int nt = (h && h->enabled) ? h->tag : RE_HIT_NONE;
    BOOL onTl = (_st.openPop == RE_POP_NONE && CGRectContainsPoint(_ly.timeline, pt) && _st.durationSec > 0.0);
    BOOL dirty = (nt != _st.hoverTag || onTl != _st.hoveringTimeline);
    _st.hoverTag = nt; _st.hoveringTimeline = onTl;
    if (onTl) {
        double ht = fmax(_st.trimStartSec, fmin(_st.trimEndSec, re_x_to_time(&_ly, &_st, pt.x)));
        if (fabs(ht - _st.hoverSec) > 0.002) { _st.hoverSec = ht; dirty = YES; }
    }
    int ck = (h && h->enabled) ? h->cursorKind : 0;
    [(ck == 1 ? NSCursor.pointingHandCursor : ck == 2 ? NSCursor.IBeamCursor : ck == 3 ? NSCursor.resizeLeftRightCursor : NSCursor.arrowCursor) set];
    if (dirty) [self redrawAll];
}
- (void)mouseExited:(NSEvent *)ev { (void)ev; _st.hoverTag = RE_HIT_NONE; _st.hoveringTimeline = NO; [self redrawAll]; }
- (void)scrollWheel:(NSEvent *)ev {
    CGPoint pt = [self convertPoint:ev.locationInWindow fromView:nil];
    BOOL sdirty = NO;
    if (re_send_scroll_wheel(&_st, ev, pt, [self filteredSendItems].count, &sdirty)) { if (sdirty) [self redrawAll]; return; }
    if (_st.zoom <= 1.001 || _st.durationSec <= 0.0) return;
    if (!CGRectContainsPoint(_ly.timeline, pt)) return;
    CGFloat d = fabs(ev.scrollingDeltaX) > fabs(ev.scrollingDeltaY) ? ev.scrollingDeltaX : ev.scrollingDeltaY;
    double span = re_visible_span(&_st);
    _st.panSec = fmax(0.0, fmin(_st.durationSec - span, _st.panSec - (d / fmax(1.0, _ly.trackW)) * span));
    [self redrawAll];
}
- (void)togglePopover:(int)pop {
    BOOL same = (_st.openPop == pop);
    _st.openPop = same ? RE_POP_NONE : pop; _st.resMenuOpen = NO;
    if (_st.openPop == RE_POP_SEND) [self openSendField]; else [self dismissSendField];
    if (_st.openPop == RE_POP_EXPORT) { _st.expMicOn = _st.micOn; _st.expSysOn = _st.sysOn; }
    [self redrawAll];
}
- (void)mouseDown:(NSEvent *)ev {
    CGPoint pt = [self convertPoint:ev.locationInWindow fromView:nil];
    if (_st.renaming && !CGRectContainsPoint(_st.renameRect, pt)) [self dismissRename:YES];
    // Borderless edge resize (6pt margin) when no modal open
    if (!_st.snapshotMode && self.window && _st.openPop == RE_POP_NONE) {
        CGFloat m = 6.0, w = self.bounds.size.width, h = self.bounds.size.height;
        int dx = (pt.x < m) ? -1 : ((pt.x > w - m) ? 1 : 0);
        int dy = (pt.y < m) ? -1 : ((pt.y > h - m) ? 1 : 0);
        if (dx != 0 || dy != 0) {
            _dragKind = RE_DRAG_RESIZE; _resizeDx = dx; _resizeDy = dy;
            _dragScreenStart = NSEvent.mouseLocation; _dragWinStart = self.window.frame; return;
        }
    }
    const ReHit *h = re_hit_test(&_hits, pt);
    int tag = h ? h->tag : RE_HIT_NONE;
    if (_st.openPop != RE_POP_NONE && tag < RE_HIT_POP_SHELL) {
        if (_st.openPop == RE_POP_EXPORT) return;
        _st.openPop = RE_POP_NONE; [self dismissSendField]; [self.window makeFirstResponder:self];
        if (tag == RE_HIT_NONE || tag == RE_HIT_HEADER_DRAG) { [self redrawAll]; return; }
    }
    if (!h || !h->enabled) {
        if (tag == RE_HIT_SCRIM && !_st.exporting) { _st.openPop = RE_POP_NONE; [self redrawAll]; }
        return;
    }
    if (tag == RE_HIT_HEADER_DRAG) { _dragKind = RE_DRAG_WINDOW; _dragScreenStart = NSEvent.mouseLocation; _dragWinStart = self.window.frame; return; }
    if (tag == RE_HIT_TIMELINE) {
        _wasPlayingBeforeDrag = _st.playing; if (_st.playing) { [_player pause]; _st.playing = NO; }
        _st.showGrips = YES;
        CGFloat ax = re_time_to_x(&_ly, &_st, _st.trimStartSec), bx = re_time_to_x(&_ly, &_st, _st.trimEndSec);
        if (pt.y >= _ly.wellTracks.origin.y && fmin(fabs(pt.x - ax), fabs(pt.x - bx)) <= RE_HANDLE_REACH) {
            BOOL isStart = (fabs(pt.x - ax) < fabs(pt.x - bx)) || (fabs(pt.x - ax) == fabs(pt.x - bx) && pt.x <= ax);
            _dragKind = isStart ? RE_DRAG_TRIM_START : RE_DRAG_TRIM_END;
            _dragGrabOffsetX = (isStart ? ax : bx) - pt.x;
        } else {
            _dragKind = RE_DRAG_PLAYHEAD; [self seekTo:re_x_to_time(&_ly, &_st, pt.x) precise:NO];
        }
        [self redrawAll]; return;
    }
    if (tag == RE_HIT_ZOOM_SLIDER || tag == RE_HIT_AUDIO_MIC_SLIDER || tag == RE_HIT_AUDIO_SYS_SLIDER) {
        _dragKind = (tag == RE_HIT_ZOOM_SLIDER) ? RE_DRAG_ZOOM : (tag == RE_HIT_AUDIO_MIC_SLIDER ? RE_DRAG_MIC : RE_DRAG_SYS);
        [self dragSliderAt:pt.x]; return;
    }
    _st.pressedTag = tag; [self redrawAll];
}
- (void)dragSliderAt:(CGFloat)x {
    if (_dragKind == RE_DRAG_ZOOM && _st.zoomSliderRect.size.width > 1) {
        double f = fmax(0.0, fmin(1.0, (x - _st.zoomSliderRect.origin.x) / _st.zoomSliderRect.size.width));
        [self setZoom:1.0 + f * (RE_MAX_ZOOM - 1.0)];
    } else if (_dragKind == RE_DRAG_MIC && _st.audioMicSliderRect.size.width > 1) {
        double f = fmax(0.0, fmin(1.0, (x - _st.audioMicSliderRect.origin.x) / _st.audioMicSliderRect.size.width));
        _st.micPct = (int)llround(f * 100.0); [self applyAudioMix]; [self redrawAll];
    } else if (_dragKind == RE_DRAG_SYS && _st.audioSysSliderRect.size.width > 1) {
        double f = fmax(0.0, fmin(1.0, (x - _st.audioSysSliderRect.origin.x) / _st.audioSysSliderRect.size.width));
        _st.sysPct = (int)llround(f * 100.0); [self applyAudioMix]; [self redrawAll];
    }
}
- (void)mouseDragged:(NSEvent *)ev {
    if (_dragKind == RE_DRAG_WINDOW && self.window) {
        NSPoint cur = NSEvent.mouseLocation;
        [self.window setFrameOrigin:NSMakePoint(_dragWinStart.origin.x + cur.x - _dragScreenStart.x, _dragWinStart.origin.y + cur.y - _dragScreenStart.y)]; return;
    }
    if (_dragKind == RE_DRAG_RESIZE && self.window) {
        NSPoint cur = NSEvent.mouseLocation;
        CGFloat ddx = cur.x - _dragScreenStart.x, ddy = cur.y - _dragScreenStart.y;
        NSRect f = _dragWinStart;
        if (_resizeDx > 0) f.size.width = fmax(RE_MIN_W, _dragWinStart.size.width + ddx);
        else if (_resizeDx < 0) { CGFloat nw = fmax(RE_MIN_W, _dragWinStart.size.width - ddx); f.origin.x += f.size.width - nw; f.size.width = nw; }
        if (_resizeDy < 0) f.size.height = fmax(RE_MIN_H, _dragWinStart.size.height + ddy);
        else if (_resizeDy > 0) { CGFloat nh = fmax(RE_MIN_H, _dragWinStart.size.height - ddy); f.origin.y += f.size.height - nh; f.size.height = nh; }
        [self.window setFrame:f display:YES]; return;
    }
    CGPoint pt = [self convertPoint:ev.locationInWindow fromView:nil];
    if (_dragKind == RE_DRAG_PLAYHEAD) { [self seekTo:re_x_to_time(&_ly, &_st, pt.x) precise:NO]; [self redrawAll]; }
    else if (_dragKind == RE_DRAG_TRIM_START) {
        double t = re_x_to_time(&_ly, &_st, pt.x + _dragGrabOffsetX);
        _st.trimStartSec = fmax(0.0, fmin(_st.trimEndSec - RE_MIN_TRIM, t));
        if (_st.playheadSec < _st.trimStartSec) [self seekTo:_st.trimStartSec precise:NO];
        [self redrawAll];
    } else if (_dragKind == RE_DRAG_TRIM_END) {
        double t = re_x_to_time(&_ly, &_st, pt.x + _dragGrabOffsetX);
        _st.trimEndSec = fmax(_st.trimStartSec + RE_MIN_TRIM, fmin(_st.durationSec, t));
        if (_st.playheadSec > _st.trimEndSec) [self seekTo:_st.trimEndSec precise:NO];
        [self redrawAll];
    } else if (_dragKind == RE_DRAG_ZOOM || _dragKind == RE_DRAG_MIC || _dragKind == RE_DRAG_SYS) {
        [self dragSliderAt:pt.x];
    }
}
- (void)mouseUp:(NSEvent *)ev {
    if (_dragKind != RE_DRAG_NONE) {
        ReDragKind k = _dragKind; _dragKind = RE_DRAG_NONE;
        if (k == RE_DRAG_PLAYHEAD || k == RE_DRAG_TRIM_START || k == RE_DRAG_TRIM_END) {
            [self seekTo:_st.playheadSec precise:YES]; _st.showGrips = NO;
            if (_wasPlayingBeforeDrag) { _st.playing = YES; [_player playImmediatelyAtRate:(float)_st.rate]; }
            [self redrawAll];
        }
        return;
    }
    int tag = _st.pressedTag; _st.pressedTag = RE_HIT_NONE;
    CGPoint pt = [self convertPoint:ev.locationInWindow fromView:nil];
    const ReHit *h = re_hit_test(&_hits, pt);
    if (tag != RE_HIT_NONE && h && h->tag == tag && h->enabled) [self activateTag:tag];
    [self redrawAll];
}
- (void)activateTag:(int)tag {
    switch (tag) {
        case RE_HIT_CLOSE: if (self.onRequestClose) self.onRequestClose(); return;
        case RE_HIT_FILENAME: [self beginRename]; return;
        case RE_HIT_RESET: [self resetEdits]; return;
        case RE_HIT_AUDIO: [self togglePopover:RE_POP_AUDIO]; return;
        case RE_HIT_LAYERS: [self togglePopover:RE_POP_LAYERS]; return;
        case RE_HIT_SHORTCUTS: [self togglePopover:RE_POP_SHORTCUTS]; return;
        case RE_HIT_SEND: [self togglePopover:RE_POP_SEND]; return;
        case RE_HIT_EXPORT: [self togglePopover:RE_POP_EXPORT]; return;
        case RE_HIT_COPY: [self copyRecordingToPasteboard]; return;
        case RE_HIT_PLAY: [self togglePlay]; return;
        case RE_HIT_LOOP: _st.looping = !_st.looping; return;
        case RE_HIT_PRECISION: _st.precision = !_st.precision; [self syncStageAndFields]; return;
        case RE_HIT_PREV: [self seekTo:_st.playheadSec - 1.0 / fmax(1.0, _st.fps) precise:YES]; return;
        case RE_HIT_NEXT: [self seekTo:_st.playheadSec + 1.0 / fmax(1.0, _st.fps) precise:YES]; return;
        case RE_HIT_ZOOM_IN: [self setZoom:_st.zoom + 1.0]; return;
        case RE_HIT_ZOOM_OUT: [self setZoom:_st.zoom - 1.0]; return;
        case RE_HIT_AUDIO_MIC_ROW: _st.micOn = !_st.micOn; [self applyAudioMix]; return;
        case RE_HIT_AUDIO_SYS_ROW: _st.sysOn = !_st.sysOn; [self applyAudioMix]; return;
        case RE_HIT_EXP_RES: _st.resMenuOpen = !_st.resMenuOpen; return;
        case RE_HIT_EXP_MIC: _st.expMicOn = !_st.expMicOn; return;
        case RE_HIT_EXP_SYS: _st.expSysOn = !_st.expSysOn; return;
        case RE_HIT_EXP_CONFIRM: [self promptAndExport]; return;
        default: break;
    }
    if (tag == RE_HIT_SPEED) {
        static const double kR[4] = { 0.5, 1.0, 1.5, 2.0 }; int idx = 1;
        for (int i = 0; i < 4; i++) if (fabs(_st.rate - kR[i]) < 0.05) { idx = i; break; }
        _st.rate = kR[(idx + 1) % 4]; if (_st.playing) _player.rate = (float)_st.rate; return;
    }
    if (tag >= RE_HIT_LAYER_BASE && tag < RE_HIT_LAYER_BASE + 4) {
        BOOL cap[4] = { _st.layers.capCam, _st.layers.capDraw, _st.layers.capClicks, _st.layers.capKeys };
        BOOL *v[4] = { &_st.layers.visCam, &_st.layers.visDraw, &_st.layers.visClicks, &_st.layers.visKeys };
        int li = tag - RE_HIT_LAYER_BASE; if (_st.layers.hasSidecar && cap[li]) *(v[li]) = !*(v[li]); return;
    }
    if (tag >= RE_HIT_PREC_FRAME_BASE && tag < RE_HIT_PREC_FRAME_BASE + 7) {
        double fps = fmax(1.0, _st.fps); int ci = (int)llround(_st.playheadSec * fps);
        [self seekTo:(double)(ci + (tag - RE_HIT_PREC_FRAME_BASE) - 3) / fps precise:YES]; return;
    }
    if (tag == RE_HIT_SEND_SEARCH) { if (_sendField) [self.window makeFirstResponder:_sendField]; return; }
    if (tag >= RE_HIT_SEND_ROW_BASE && tag < RE_HIT_SEND_ROW_BASE + RE_SEND_MAX_SESSIONS) {
        NSArray *rows = [self filteredSendItems]; int i = tag - RE_HIT_SEND_ROW_BASE;
        if (i >= 0 && (NSUInteger)i < rows.count) [self runSendAction:rows[(NSUInteger)i][@"id"]]; return;
    }
    if (tag >= RE_HIT_EXP_RES_ITEM_BASE && tag < RE_HIT_EXP_RES_ITEM_BASE + _st.resCount) { _st.expResIdx = tag - RE_HIT_EXP_RES_ITEM_BASE; _st.resMenuOpen = NO; return; }
    if (tag >= RE_HIT_EXP_QUAL_BASE && tag < RE_HIT_EXP_QUAL_BASE + 5) { _st.expQualityIdx = tag - RE_HIT_EXP_QUAL_BASE; return; }
    if (tag == RE_HIT_EXP_CANCEL) { if (_st.exporting && _exportSess) { _exportGen++; [_exportSess cancelExport]; _exportSess = nil; _st.exporting = NO; } _st.openPop = RE_POP_NONE; _st.resMenuOpen = NO; return; }
    if (tag == RE_HIT_SCRIM && !_st.exporting) { _st.openPop = RE_POP_NONE; _st.resMenuOpen = NO; return; }
}
- (BOOL)handleKeyEvent:(NSEvent *)ev {
    if (_st.renaming || _st.openPop == RE_POP_SEND) return NO;
    NSEventModifierFlags m = ev.modifierFlags & NSEventModifierFlagDeviceIndependentFlagsMask;
    NSString *ch = ev.charactersIgnoringModifiers.lowercaseString ?: @"";
    unsigned short kc = ev.keyCode;
    if (kc == 53) { // Escape
        if (_st.resMenuOpen) { _st.resMenuOpen = NO; [self redrawAll]; return YES; }
        if (_st.openPop != RE_POP_NONE) { if (!_st.exporting) { _st.openPop = RE_POP_NONE; [self redrawAll]; } return YES; }
        if (self.onRequestClose) self.onRequestClose(); return YES;
    }
    if (m & NSEventModifierFlagCommand) {
        if ([ch isEqualToString:@"w"]) { if (self.onRequestClose) self.onRequestClose(); return YES; }
        if ([ch isEqualToString:@"c"]) { [self copyRecordingToPasteboard]; return YES; }
        if ([ch isEqualToString:@"e"] || [ch isEqualToString:@"s"]) { [self togglePopover:RE_POP_EXPORT]; return YES; }
        return NO;
    }
    if (_st.openPop != RE_POP_NONE) return NO;
    BOOL shift = (m & NSEventModifierFlagShift) != 0;
    double step = shift ? 1.0 : (1.0 / fmax(1.0, _st.fps));
    if (kc == 49 || [ch isEqualToString:@" "]) { [self togglePlay]; return YES; }
    if ([ch isEqualToString:@"l"]) { _st.looping = !_st.looping; [self redrawAll]; return YES; }
    if ([ch isEqualToString:@"p"]) { _st.precision = !_st.precision; [self syncStageAndFields]; [self redrawAll]; return YES; }
    if ([ch isEqualToString:@"r"]) { [self resetEdits]; return YES; }
    if ([ch isEqualToString:@"?"] || [ev.characters isEqualToString:@"?"]) { [self togglePopover:RE_POP_SHORTCUTS]; return YES; }
    if ([ch isEqualToString:@"i"]) { _st.trimStartSec = fmax(0.0, fmin(_st.trimEndSec - RE_MIN_TRIM, _st.playheadSec)); [self redrawAll]; return YES; }
    if ([ch isEqualToString:@"o"]) { _st.trimEndSec = fmax(_st.trimStartSec + RE_MIN_TRIM, fmin(_st.durationSec, _st.playheadSec)); [self redrawAll]; return YES; }
    if (kc == 123 || [ch isEqualToString:@","]) { [self seekTo:_st.playheadSec - step precise:YES]; [self redrawAll]; return YES; }
    if (kc == 124 || [ch isEqualToString:@"."]) { [self seekTo:_st.playheadSec + step precise:YES]; [self redrawAll]; return YES; }
    return NO;
}
@end

// ---- Borderless resizable rounded window & controller ----
@interface HexRecEditorWindow : NSWindow
@property (nonatomic, weak) HexRecEditorView *editorView;
@end
@implementation HexRecEditorWindow
- (BOOL)canBecomeKeyWindow { return YES; } - (BOOL)canBecomeMainWindow { return YES; }
- (void)keyDown:(NSEvent *)ev { if (![self.editorView handleKeyEvent:ev]) [super keyDown:ev]; }
@end

@interface HexRecEditorController : NSObject <NSWindowDelegate>
@property (nonatomic, strong) HexRecEditorWindow *window;
@property (nonatomic, strong) HexRecEditorView *view;
@property (nonatomic, assign) uint64_t activeGen;
@end
@implementation HexRecEditorController
- (instancetype)init {
    if ((self = [super init])) {
        _window = [[HexRecEditorWindow alloc] initWithContentRect:NSMakeRect(0, 0, RE_WIN_W, RE_WIN_H) styleMask:NSWindowStyleMaskBorderless | NSWindowStyleMaskResizable backing:NSBackingStoreBuffered defer:NO];
        _window.opaque = NO; _window.backgroundColor = NSColor.clearColor; _window.hasShadow = YES; _window.releasedWhenClosed = NO;
        _window.minSize = NSMakeSize(RE_MIN_W, RE_MIN_H); _window.delegate = self;
        _view = [[HexRecEditorView alloc] initWithFrame:NSMakeRect(0, 0, RE_WIN_W, RE_WIN_H)];
        _view.layer.cornerRadius = RE_PANEL_R; _view.layer.masksToBounds = YES;
        _view.layer.cornerCurve = kCACornerCurveContinuous;
        __weak typeof(self) ws = self;
        _view.onRequestClose = ^{ [ws closeAndNotify]; };
        _window.editorView = _view; _window.contentView = _view;
    }
    return self;
}
- (void)presentPath:(NSString *)path bytes:(uint64_t)bytes gen:(uint64_t)gen {
    if (re_gen_now() != gen) return;
    _activeGen = gen;
    [_view loadVideoAtPath:path bytes:bytes];
    if (!_window.isVisible) { [_window setContentSize:NSMakeSize(RE_WIN_W, RE_WIN_H)]; [_window center]; }
    [_window makeKeyAndOrderFront:nil]; [_window makeFirstResponder:_view]; [NSApp activate];
}
- (void)closeAndNotify { uint64_t g = _activeGen; re_send_queue_clear(); [self closeEditor]; re_set_open_if_gen(g, 0); }
- (void)closeEditor { [_view teardownMedia]; if (_window.isVisible) [_window orderOut:nil]; }
- (void)windowWillClose:(NSNotification *)n { (void)n; [self closeAndNotify]; }
@end

static HexRecEditorController *g_re_ctrl = nil;

uint64_t hex_mac_rec_editor_open(const uint8_t *path, uint64_t path_len) {
    char copy[RE_PATH_MAX]; uint64_t bytes = 0;
    if (!re_validate_video_path_bytes(path, path_len, copy, &bytes)) return 0;
    NSString *nsPath = nil;
    @autoreleasepool { nsPath = [[NSString alloc] initWithBytes:copy length:(NSUInteger)path_len encoding:NSUTF8StringEncoding]; }
    if (!nsPath.length) return 0;
    re_send_queue_clear();
    pthread_mutex_lock(&g_re_lock); uint64_t gen = ++g_re_gen; g_re_open = 1; pthread_mutex_unlock(&g_re_lock);
    re_send_on_main(^{ @autoreleasepool { if (re_gen_now() != gen) return; if (!g_re_ctrl) g_re_ctrl = [[HexRecEditorController alloc] init]; [g_re_ctrl presentPath:nsPath bytes:bytes gen:gen]; } });
    return 1;
}

uint64_t hex_mac_rec_editor_is_open(void) { pthread_mutex_lock(&g_re_lock); uint64_t v = (uint64_t)g_re_open; pthread_mutex_unlock(&g_re_lock); return v; }

void hex_mac_rec_editor_close(void) {
    re_send_queue_clear();
    pthread_mutex_lock(&g_re_lock); uint64_t gen = ++g_re_gen; g_re_open = 0; pthread_mutex_unlock(&g_re_lock);
    re_send_on_main(^{ @autoreleasepool { if (re_gen_now() == gen && g_re_ctrl) [g_re_ctrl closeEditor]; } });
}

uint64_t hex_mac_rec_editor_poll(uint8_t *out, uint64_t cap) { return re_send_queue_poll(out, cap); }

void hex_mac_rec_editor_set_sessions(uint64_t state, const uint8_t *sessions_tsv, uint64_t len) {
    int st = RE_SEND_FAILED; uint64_t gen = re_gen_now();
    NSArray<NSDictionary<NSString *, NSString *> *> *items = re_send_decode_sessions(state, sessions_tsv, len, &st);
    re_send_on_main(^{ @autoreleasepool { if (re_gen_now() == gen && g_re_ctrl && hex_mac_rec_editor_is_open()) [g_re_ctrl.view applySendSessions:items state:st]; } });
}
void hex_mac_rec_editor_set_send_status(uint64_t kind, const uint8_t *msg, uint64_t len) {
    NSString *text = re_send_decode_message(msg, len); uint64_t gen = re_gen_now(); int k = (int)kind;
    re_send_on_main(^{ @autoreleasepool { if (re_gen_now() == gen && g_re_ctrl && hex_mac_rec_editor_is_open()) [g_re_ctrl.view applySendStatus:k message:text]; } });
}

#ifdef HEX_PARITY_SNAPSHOT
NSView *hex_snap_rec_editor(NSString *scene, BOOL dark) {
    NSString *sc = [(scene ?: @"default") stringByReplacingOccurrencesOfString:@"-" withString:@"_"];
    CGFloat w = 1024.0, h = 679.0;
    if ([sc isEqualToString:@"narrow"]) { w = 389.0; h = 548.0; }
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
    v.frames = re_snap_frames(logo);
    int posterIdx = ([sc isEqualToString:@"trimmed"] || [sc isEqualToString:@"trimmed_hover"] || [sc isEqualToString:@"precision"]) ? 135 : 0;
    CGImageRef poster = re_make_synthetic_frame(posterIdx, 880, 462, logo);
    if (poster) { [v setPosterCGImage:poster]; CGImageRelease(poster); }
    if (logo) CGImageRelease(logo);
    [v syncStageAndFields]; v.needsDisplay = YES;
    return v;
}
#endif