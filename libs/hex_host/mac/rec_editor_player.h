// Recording Editor player view interface, frame-0 poster extraction, export defaults,
// and pure resolution/folder helpers (#4177, #4281).
#ifndef HEX_REC_EDITOR_PLAYER_H
#define HEX_REC_EDITOR_PLAYER_H

#import "rec_editor_popups.h"
#import <QuartzCore/QuartzCore.h>
#include <pthread.h>
#include <string.h>

typedef enum {
    RE_DRAG_NONE = 0, RE_DRAG_WINDOW, RE_DRAG_RESIZE,
    RE_DRAG_PLAYHEAD, RE_DRAG_TRIM_START, RE_DRAG_TRIM_END,
    RE_DRAG_ZOOM, RE_DRAG_MIC, RE_DRAG_SYS,
} ReDragKind;

@interface HexRecEditorView : NSView <NSTextFieldDelegate> {
@public
    ReState _st; ReLayout _ly; ReHitList _hits;
    BOOL _forceDarkSet, _forceDark, _observingReady, _tearingDown; CGImageRef _posterImg, _posterLayerImg;
}
@property (nonatomic, copy) NSString *filePath, *stem, *statusNote, *sendQuery;
@property (nonatomic, strong) NSArray<NSDictionary<NSString *, NSString *> *> *sendItems;
@property (nonatomic, strong) NSArray<HexReFilmFrame *> *frames;
@property (nonatomic, strong) NSArray<NSNumber *> *micPeaks, *sysPeaks;
@property (nonatomic, strong) AVURLAsset *asset;
@property (nonatomic, strong) AVPlayer *player, *camPlayer;
@property (nonatomic, strong) AVPlayerLayer *playerLayer, *camPlayerLayer;
@property (nonatomic, strong) CALayer *posterLayer, *camShadowLayer, *camClipLayer;
@property (nonatomic, strong) NSArray<AVAssetTrack *> *audioTracks;
@property (nonatomic, assign) NSInteger micIdx, sysIdx;
@property (nonatomic, strong) id timeObserver, endObserver;
@property (nonatomic, strong) AVAssetImageGenerator *filmGen, *posterGen;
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
@property (nonatomic, strong) NSArray<HexReStroke *> *layerStrokes;
@property (nonatomic, strong) NSArray<HexReCamSpan *> *camSpans;
@property (nonatomic, copy) NSString *camPath;
@property (nonatomic, assign) BOOL camMirrored;
@property (nonatomic, assign) CGSize layerRefSize;
@property (nonatomic, assign) uint64_t flashSeq, mediaGen, exportGen, filmSeq;
@property (nonatomic, copy) void (^onRequestClose)(void);
@property (nonatomic, copy) void (^onDelivered)(void);
@property (nonatomic, assign) uint64_t openGen, pendingCloseGen;
- (void)loadVideoAtPath:(NSString *)path bytes:(uint64_t)bytes;
- (void)teardownMedia;
- (void)setPosterCGImage:(CGImageRef)img;
- (void)syncStageAndFields;
- (void)applySendSessions:(NSArray<NSDictionary<NSString *, NSString *> *> *)items state:(int)state;
- (void)applySendStatus:(int)kind message:(NSString *)msg;
- (void)clearPosterLayer;
- (void)applyPosterLayerCGImage:(CGImageRef)img;
- (void)redrawAll;
- (void)placeFields;
- (BOOL)isDarkEffective;
- (void)syncCamPreview:(BOOL)forceSeek precise:(BOOL)precise;
- (void)applyAudioMix;
- (void)refreshFilmstrip;
- (void)seekTo:(double)sec precise:(BOOL)precise;
- (void)togglePlay;
- (void)setZoom:(double)z;
- (void)flashNote:(NSString *)note isCopied:(BOOL)copied closeAfter:(BOOL)close;
- (void)beginRename;
- (void)dismissRename:(BOOL)commit;
- (void)openSendField;
- (void)dismissSendField;
- (NSArray<NSDictionary<NSString *, NSString *> *> *)filteredSendItems;
- (void)resetSendItems;
- (void)copyRecordingToPasteboard;
- (void)runSendAction:(NSString *)sessionId;
- (void)promptAndExport;
- (void)resetEdits;
- (void)popover:(CGContextRef)ctx pane:(int)which hits:(ReHitList *)hits;
- (void)drawOverlay:(CGContextRef)ctx;
- (void)rebindMediaToPath:(NSString *)path;
- (void)installEndObserverForItem:(AVPlayerItem *)item;
@end

// Input category declarations (implemented in rec_editor_input.h).
@interface HexRecEditorView (ReInput)
- (BOOL)handleKeyEvent:(NSEvent *)ev;
- (void)dragSliderAt:(CGFloat)x;
- (void)togglePopover:(int)pop;
- (void)activateTag:(int)tag;
@end

// ---- Export defaults shared by the C-ABI setter and the open editor ----
static pthread_mutex_t g_re_pref_lock = PTHREAD_MUTEX_INITIALIZER;
static uint64_t g_re_pref_size_cap = 0;
static char g_re_pref_folder[RE_PATH_MAX];

static inline void re_set_export_defaults(uint64_t size_cap, const char *folder) {
    pthread_mutex_lock(&g_re_pref_lock);
    g_re_pref_size_cap = size_cap;
    if (folder) {
        strncpy(g_re_pref_folder, folder, RE_PATH_MAX - 1);
        g_re_pref_folder[RE_PATH_MAX - 1] = '\0';
    } else {
        g_re_pref_folder[0] = '\0';
    }
    pthread_mutex_unlock(&g_re_pref_lock);
}

static inline uint64_t re_export_default_size_cap(void) {
    pthread_mutex_lock(&g_re_pref_lock);
    uint64_t v = g_re_pref_size_cap;
    pthread_mutex_unlock(&g_re_pref_lock);
    return v;
}

static inline NSString *re_export_default_folder(void) {
    pthread_mutex_lock(&g_re_pref_lock);
    char buf[RE_PATH_MAX];
    memcpy(buf, g_re_pref_folder, sizeof(buf));
    pthread_mutex_unlock(&g_re_pref_lock);
    return [NSString stringWithUTF8String:buf] ?: @"";
}

/// Selects the export-menu row whose long edge matches `size_cap`; falls back to
/// Original (`0`) when the source is smaller than the cap or the cap is unmatched.
static inline int re_pick_default_res_idx(const ReState *st, uint64_t size_cap) {
    if (!st || size_cap == 0) return 0;
    for (int i = 0; i < st->resCount; i++) {
        if ((uint64_t)st->resLongEdges[i] == size_cap) return i;
    }
    return 0;
}

/// Maps an export-menu long edge to the three persisted `ExportSize` caps (anything
/// other than 1080/720, including 480, persists as Original).
static inline uint64_t re_pref_size_cap(int longEdge) {
    return (longEdge == 1080 || longEdge == 720) ? (uint64_t)longEdge : 0;
}

/// Uses the configured export folder when it currently exists as a directory,
/// otherwise falls back to the recording's folder.
static inline NSString *re_resolve_export_dir(NSString *prefFolder, NSString *filePath) {
    NSString *pref = [(prefFolder ?: @"") stringByTrimmingCharactersInSet:NSCharacterSet.whitespaceAndNewlineCharacterSet];
    if (pref.length) {
        BOOL isDir = NO;
        if ([[NSFileManager defaultManager] fileExistsAtPath:pref isDirectory:&isDir] && isDir) return pref;
    }
    if (filePath.length) return filePath.stringByDeletingLastPathComponent;
    return @"";
}

static inline AVAssetImageGenerator *re_make_poster_gen(AVAsset *asset) {
    AVAssetImageGenerator *gen = [AVAssetImageGenerator assetImageGeneratorWithAsset:asset];
    gen.appliesPreferredTrackTransform = YES;
    gen.maximumSize = CGSizeMake(1280, 1280);
    gen.requestedTimeToleranceBefore = kCMTimeZero;
    gen.requestedTimeToleranceAfter = kCMTimeZero;
    return gen;
}

#endif // HEX_REC_EDITOR_PLAYER_H
