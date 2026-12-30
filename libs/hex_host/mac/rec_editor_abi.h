// Recording Editor C-ABI surface, flow controller, and export-defaults setter (#4177, #4281).
#ifndef HEX_REC_EDITOR_ABI_H
#define HEX_REC_EDITOR_ABI_H

#import "hex_host.h"
#import "rec_editor_player.h"
#import "rec_editor_send.h"
#include <pthread.h>
#include <stdio.h>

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

// ---- Borderless resizable rounded window & controller ----
@interface HexRecEditorWindow : NSWindow
@property (nonatomic, weak) HexRecEditorView *editorView;
@end
@implementation HexRecEditorWindow
- (BOOL)canBecomeKeyWindow { return YES; } - (BOOL)canBecomeMainWindow { return YES; }
- (void)keyDown:(NSEvent *)ev { if (![self.editorView handleKeyEvent:ev]) [super keyDown:ev]; }
// Ahead of the app's menu, which would otherwise swallow ⌘Z, ⇧⌘Z, ⌘C and ⌘W. A focused text field keeps its own:
// `handleKeyEvent:` declines those.
- (BOOL)performKeyEquivalent:(NSEvent *)ev {
    if (self.isKeyWindow && self.attachedSheet == nil && re_is_editor_chord(ev) && [self.editorView handleKeyEvent:ev]) return YES;
    return [super performKeyEquivalent:ev];
}
@end

static NSScreen *re_screen_for_cursor(void) {
    NSPoint pt = [NSEvent mouseLocation];
    for (NSScreen *s in NSScreen.screens) {
        if (NSMouseInRect(pt, s.frame, NO)) return s;
    }
    return NSScreen.mainScreen ?: NSScreen.screens.firstObject;
}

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
        _window.animationBehavior = hg_reduce_motion() ? NSWindowAnimationBehaviorNone : NSWindowAnimationBehaviorDocumentWindow;
        _view = [[HexRecEditorView alloc] initWithFrame:NSMakeRect(0, 0, RE_WIN_W, RE_WIN_H)];
        _view.layer.cornerRadius = RE_PANEL_R; _view.layer.masksToBounds = YES;
        _view.layer.cornerCurve = kCACornerCurveContinuous;
        __weak typeof(self) ws = self;
        _view.onRequestClose = ^{ [ws closeAndNotify]; };
        _view.onDelivered = ^{ [ws closeAndNotify]; };
        _window.editorView = _view; _window.contentView = _view;
    }
    return self;
}
- (void)presentPath:(NSString *)path bytes:(uint64_t)bytes gen:(uint64_t)gen {
    if (re_gen_now() != gen) return;
    _activeGen = gen; _view.openGen = gen;
    if (_window.attachedSheet) [_window endSheet:_window.attachedSheet returnCode:NSModalResponseCancel];
    _window.title = path.lastPathComponent ?: @"Recording";
    BOOL fresh = !_window.isVisible;
    if (fresh) {
        NSScreen *scr = re_screen_for_cursor();
        NSRect vf = scr ? scr.visibleFrame : NSZeroRect;
        _window.animationBehavior = hg_reduce_motion() ? NSWindowAnimationBehaviorNone : NSWindowAnimationBehaviorDocumentWindow;
        _window.minSize = re_min_window_size(vf);
        [_window setFrame:re_default_window_frame(vf) display:NO];
        if (!scr) [_window center];
    }
    [_view loadVideoAtPath:path bytes:bytes];
    _view->_autoFit = fresh;
    [_window makeKeyAndOrderFront:nil]; [_window makeFirstResponder:_view]; [NSApp activate];
}
- (void)closeAndNotify { uint64_t g = _activeGen; re_send_queue_clear(); [self closeEditor]; re_set_open_if_gen(g, 0); }
- (void)closeEditor {
    if (_window.attachedSheet) [_window endSheet:_window.attachedSheet returnCode:NSModalResponseCancel];
    [_view teardownMedia];
    if (_window.isVisible) [_window orderOut:nil];
}
- (void)windowWillStartLiveResize:(NSNotification *)n { (void)n; _view->_autoFit = NO; }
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

uint64_t hex_mac_rec_editor_set_export_defaults(uint64_t size_cap, const uint8_t *folder, uint64_t len) {
    if (size_cap != 0 && size_cap != 1080 && size_cap != 720) return 0;
    if (len > 0 && !folder) return 0;
    if (len >= RE_PATH_MAX) return 0;
    if (len > 0 && memchr(folder, '\0', (size_t)len) != NULL) return 0;
    char buf[RE_PATH_MAX];
    if (len > 0) memcpy(buf, folder, (size_t)len);
    buf[len] = '\0';
    if (len > 0) {
        NSString *decoded = [[NSString alloc] initWithBytes:buf length:(NSUInteger)len encoding:NSUTF8StringEncoding];
        if (!decoded) return 0;
    }
    re_set_export_defaults(size_cap, buf);
    return 1;
}

#endif // HEX_REC_EDITOR_ABI_H
