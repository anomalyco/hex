// Thin macOS companion-window drag-and-drop & async audio decode bridge.
// Zero business logic: forwards NSDraggingDestination callbacks from the companion NSWindow
// without replacing its existing delegate contract or prior dragged types, queues file URLs
// for Blood to filter, and dispatches hex_mac_audio_decode_to_wav16k onto a dedicated serial
// background queue. (Exclusive transcript writes live in pure Blood via std.sys.Fs.)

#import <AVFoundation/AVFoundation.h>
#import <AppKit/AppKit.h>
#import <Foundation/Foundation.h>
#import <objc/runtime.h>
#include <errno.h>
#include <pthread.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
#include <unistd.h>
#include "hex_host.h"

static const NSUInteger kDropMaxPerEvent = 64;
static const NSUInteger kDropMaxQueue = 64;
static const uint64_t kDropMaxPathBytes = 4096;
// 4 hours of 16 kHz mono PCM16 WAV (~460.8 MB + 64 KiB header slack); Blood streams chunks via read_at.
static const double kDropMaxDurationSec = 14400.0;
static const off_t kDropMaxDecodedWavBytes = 14400LL * 32000LL + 65536LL;

static pthread_mutex_t g_drop_lock = PTHREAD_MUTEX_INITIALIZER;
static NSMutableArray<NSString *> *g_drop_queue = nil;
static uint64_t g_drop_hovering = 0;

static uint64_t g_dec_busy = 0;
static uint64_t g_dec_job = 0;
static uint64_t g_dec_done_state = 0; // 0 none, 2 ok, 3 err, 4 too_large
static uint64_t g_dec_done_job = 0;

static dispatch_queue_t fdm_decode_queue(void) {
    static dispatch_queue_t q = nil;
    static dispatch_once_t once;
    dispatch_once(&once, ^{
        q = dispatch_queue_create("com.kitlangton.blood-hex.file-decode", DISPATCH_QUEUE_SERIAL);
    });
    return q;
}

static NSString *fdm_str(const uint8_t *p, uint64_t n) {
    if (!p || n == 0 || n > kDropMaxPathBytes) return nil;
    if (memchr(p, '\0', (size_t)n) != NULL) return nil;
    return [[NSString alloc] initWithBytes:p length:(NSUInteger)n encoding:NSUTF8StringEncoding];
}

static void fdm_set_hover(uint64_t v) {
    BOOL changed = NO;
    pthread_mutex_lock(&g_drop_lock);
    if (g_drop_hovering != v) {
        g_drop_hovering = v;
        changed = YES;
    }
    pthread_mutex_unlock(&g_drop_lock);
    if (changed) hex_mac_wake_ui();
}

static NSDictionary *fdm_file_url_opts(void) {
    return @{ NSPasteboardURLReadingFileURLsOnlyKey: @YES };
}

@class HexDropDelegateProxy;
static __weak NSWindow *g_drop_win = nil;
static HexDropDelegateProxy *g_drop_proxy = nil;
static uint64_t g_drop_epoch = 0;

@interface HexDropDelegateProxy : NSObject <NSWindowDelegate, NSDraggingDestination>
@property (nonatomic, weak) id<NSWindowDelegate> inner;
@end

@implementation HexDropDelegateProxy

- (BOOL)respondsToSelector:(SEL)aSelector {
    if ([super respondsToSelector:aSelector]) return YES;
    id<NSWindowDelegate> d = self.inner;
    return d ? [d respondsToSelector:aSelector] : NO;
}

- (id)forwardingTargetForSelector:(SEL)aSelector {
    if ([super respondsToSelector:aSelector]) return self;
    id<NSWindowDelegate> d = self.inner;
    return (d && [d respondsToSelector:aSelector]) ? d : nil;
}

- (NSMethodSignature *)methodSignatureForSelector:(SEL)aSelector {
    NSMethodSignature *sig = [super methodSignatureForSelector:aSelector];
    if (sig) return sig;
    id<NSWindowDelegate> d = self.inner;
    if (d && [(NSObject *)d respondsToSelector:@selector(methodSignatureForSelector:)]) {
        sig = [(NSObject *)d methodSignatureForSelector:aSelector];
        if (sig) return sig;
    }
    // Guard against cached NSWindow delegate callbacks after weak inner deallocates.
    Protocol *protos[2] = { @protocol(NSWindowDelegate), @protocol(NSDraggingDestination) };
    for (int i = 0; i < 2; i++) {
        struct objc_method_description md = protocol_getMethodDescription(protos[i], aSelector, NO, YES);
        if (!md.types) md = protocol_getMethodDescription(protos[i], aSelector, YES, YES);
        if (md.types) return [NSMethodSignature signatureWithObjCTypes:md.types];
    }
    return [NSMethodSignature signatureWithObjCTypes:"v@:"];
}

- (void)forwardInvocation:(NSInvocation *)anInvocation {
    id<NSWindowDelegate> d = self.inner;
    if (d && [d respondsToSelector:anInvocation.selector]) {
        [anInvocation invokeWithTarget:d];
        return;
    }
    NSUInteger retLen = anInvocation.methodSignature.methodReturnLength;
    if (retLen > 0) {
        uint8_t stackZero[64];
        if (retLen <= sizeof(stackZero)) {
            memset(stackZero, 0, retLen);
            [anInvocation setReturnValue:stackZero];
        } else {
            void *heapZero = calloc(1, retLen);
            if (heapZero) { [anInvocation setReturnValue:heapZero]; free(heapZero); }
        }
    }
}

- (void)restoreWindow:(NSWindow *)w {
    if (!w || w.delegate != self) return;
    w.delegate = self.inner;
    [w unregisterDraggedTypes];
}

- (void)windowWillClose:(NSNotification *)notification {
    id<NSWindowDelegate> d = self.inner;
    NSWindow *w = [notification.object isKindOfClass:[NSWindow class]] ? (NSWindow *)notification.object : nil;
    [self restoreWindow:w];
    if (g_drop_proxy == self) {
        g_drop_proxy = nil;
        g_drop_win = nil;
    }
    fdm_set_hover(0);
    if (d && [d respondsToSelector:@selector(windowWillClose:)]) {
        [d windowWillClose:notification];
    }
}

- (NSDragOperation)draggingEntered:(id<NSDraggingInfo>)sender {
    NSPasteboard *pb = [sender draggingPasteboard];
    if (pb && [pb canReadObjectForClasses:@[[NSURL class]] options:fdm_file_url_opts()]) {
        fdm_set_hover(1);
        return NSDragOperationCopy;
    }
    return NSDragOperationNone;
}

- (NSDragOperation)draggingUpdated:(id<NSDraggingInfo>)sender {
    return [self draggingEntered:sender];
}

- (void)draggingExited:(id<NSDraggingInfo>)sender {
    (void)sender;
    fdm_set_hover(0);
}

- (void)draggingEnded:(id<NSDraggingInfo>)sender {
    (void)sender;
    fdm_set_hover(0);
}

- (BOOL)prepareForDragOperation:(id<NSDraggingInfo>)sender {
    NSPasteboard *pb = [sender draggingPasteboard];
    return pb && [pb canReadObjectForClasses:@[[NSURL class]] options:fdm_file_url_opts()];
}

- (BOOL)performDragOperation:(id<NSDraggingInfo>)sender {
    fdm_set_hover(0);
    NSPasteboard *pb = [sender draggingPasteboard];
    if (!pb) return NO;
    NSArray *objs = [pb readObjectsForClasses:@[[NSURL class]] options:fdm_file_url_opts()];
    if (objs.count == 0) return NO;
    NSUInteger added = 0;
    pthread_mutex_lock(&g_drop_lock);
    if (!g_drop_queue) g_drop_queue = [[NSMutableArray alloc] init];
    for (id obj in objs) {
        if (added >= kDropMaxPerEvent || g_drop_queue.count >= kDropMaxQueue) break;
        if (![obj isKindOfClass:[NSURL class]]) continue;
        NSURL *u = (NSURL *)obj;
        if (!u.isFileURL) continue;
        NSString *p = u.URLByResolvingSymlinksInPath.path ?: u.path;
        if (p.length == 0 || [p rangeOfString:@"\n"].location != NSNotFound) continue;
        const char *utf8 = p.UTF8String;
        if (!utf8 || strlen(utf8) == 0 || strlen(utf8) > kDropMaxPathBytes) continue;
        [g_drop_queue addObject:p];
        added++;
    }
    pthread_mutex_unlock(&g_drop_lock);
    if (added > 0) hex_mac_wake_ui();
    return added > 0;
}

@end

static void fdm_detach_main(BOOL clear_queue) {
    NSWindow *w = g_drop_win;
    HexDropDelegateProxy *proxy = g_drop_proxy;
    if (w && proxy) {
        [proxy restoreWindow:w];
    }
    g_drop_proxy = nil;
    g_drop_win = nil;
    pthread_mutex_lock(&g_drop_lock);
    g_drop_hovering = 0;
    if (clear_queue && g_drop_queue) [g_drop_queue removeAllObjects];
    pthread_mutex_unlock(&g_drop_lock);
}

static uint64_t fdm_attach_main(NSString *title) {
    if (!NSApp || title.length == 0) return 0;
    NSWindow *target = nil;
    NSWindow *fallback = nil;
    for (NSWindow *w in [NSApp windows]) {
        if (!w || [w isKindOfClass:[NSPanel class]]) continue;
        if (![w.title isEqualToString:title]) continue;
        if (w.isVisible) { target = w; break; }
        if (!fallback) fallback = w;
    }
    if (!target) target = fallback;
    if (!target) return 0;
    if (g_drop_win == target && g_drop_proxy && target.delegate == g_drop_proxy) return 1;
    fdm_detach_main(NO);
    HexDropDelegateProxy *proxy = [[HexDropDelegateProxy alloc] init];
    id<NSWindowDelegate> cur = target.delegate;
    if (cur != proxy) proxy.inner = cur;
    g_drop_proxy = proxy;
    g_drop_win = target;
    target.delegate = proxy;
    [target registerForDraggedTypes:@[NSPasteboardTypeFileURL]];
    return 1;
}

uint64_t hex_mac_file_drop_attach(const uint8_t *title, uint64_t title_len) {
    @autoreleasepool {
        NSString *t = fdm_str(title, title_len);
        if (t.length == 0) return 0;
        pthread_mutex_lock(&g_drop_lock);
        uint64_t ep = ++g_drop_epoch;
        pthread_mutex_unlock(&g_drop_lock);
        if ([NSThread isMainThread]) return fdm_attach_main(t);
        dispatch_async(dispatch_get_main_queue(), ^{
            @autoreleasepool {
                pthread_mutex_lock(&g_drop_lock);
                BOOL cur = (g_drop_epoch == ep);
                pthread_mutex_unlock(&g_drop_lock);
                if (cur) (void)fdm_attach_main(t);
            }
        });
        return 1;
    }
}

void hex_mac_file_drop_detach(void) {
    pthread_mutex_lock(&g_drop_lock);
    uint64_t ep = ++g_drop_epoch;
    g_drop_hovering = 0;
    if (g_drop_queue) [g_drop_queue removeAllObjects];
    pthread_mutex_unlock(&g_drop_lock);
    if ([NSThread isMainThread]) {
        @autoreleasepool { fdm_detach_main(YES); }
        return;
    }
    dispatch_async(dispatch_get_main_queue(), ^{
        @autoreleasepool {
            pthread_mutex_lock(&g_drop_lock);
            BOOL cur = (g_drop_epoch == ep);
            pthread_mutex_unlock(&g_drop_lock);
            if (cur) fdm_detach_main(YES);
        }
    });
}

uint64_t hex_mac_file_drop_is_hovering(void) {
    pthread_mutex_lock(&g_drop_lock);
    uint64_t v = g_drop_hovering;
    pthread_mutex_unlock(&g_drop_lock);
    return v;
}

uint64_t hex_mac_file_drop_poll(uint8_t *out, uint64_t cap) {
    if (!out || cap == 0) return 0;
    @autoreleasepool {
        uint64_t written = 0;
        pthread_mutex_lock(&g_drop_lock);
        while (g_drop_queue.count > 0) {
            NSString *p = g_drop_queue.firstObject;
            [g_drop_queue removeObjectAtIndex:0];
            NSData *d = [p dataUsingEncoding:NSUTF8StringEncoding];
            if (d && d.length > 0 && (uint64_t)d.length <= cap) {
                memcpy(out, d.bytes, d.length);
                written = (uint64_t)d.length;
                break;
            }
        }
        pthread_mutex_unlock(&g_drop_lock);
        return written;
    }
}

static BOOL fdm_job_still_active(uint64_t job_id) {
    pthread_mutex_lock(&g_drop_lock);
    BOOL ok = (g_dec_job == job_id);
    pthread_mutex_unlock(&g_drop_lock);
    return ok;
}

// Returns 1 if started, 2 if busy/pending result (retry later), 0 on permanent invalid input.
uint64_t hex_mac_audio_decode_start(uint64_t job_id, const uint8_t *in_path, uint64_t in_len, const uint8_t *out_path, uint64_t out_len) {
    if (job_id == 0 || !in_path || in_len == 0 || in_len > kDropMaxPathBytes || !out_path || out_len == 0 || out_len > kDropMaxPathBytes) return 0;
    if (memchr(in_path, '\0', (size_t)in_len) != NULL || memchr(out_path, '\0', (size_t)out_len) != NULL) return 0;
    @autoreleasepool {
        NSString *inStr = [[NSString alloc] initWithBytes:in_path length:(NSUInteger)in_len encoding:NSUTF8StringEncoding];
        NSString *outStr = [[NSString alloc] initWithBytes:out_path length:(NSUInteger)out_len encoding:NSUTF8StringEncoding];
        if (inStr.length == 0 || outStr.length == 0) return 0;
        NSData *inData = [inStr dataUsingEncoding:NSUTF8StringEncoding];
        NSData *outData = [outStr dataUsingEncoding:NSUTF8StringEncoding];
        if (!inData || !outData) return 0;
        const char *preCs = outStr.fileSystemRepresentation;
        if (!preCs || preCs[0] == '\0') return 0;
        struct stat preSt;
        if (lstat(preCs, &preSt) == 0 && (S_ISLNK(preSt.st_mode) || S_ISDIR(preSt.st_mode))) return 0;
        pthread_mutex_lock(&g_drop_lock);
        if (g_dec_busy != 0 || g_dec_done_state != 0) {
            pthread_mutex_unlock(&g_drop_lock);
            return 2;
        }
        g_dec_busy = 1;
        g_dec_job = job_id;
        pthread_mutex_unlock(&g_drop_lock);
        dispatch_async(fdm_decode_queue(), ^{
            @autoreleasepool {
                const char *cs = outStr.fileSystemRepresentation;
                uint64_t state = 3;
                BOOL tooLong = NO;
                char tmpDir[4096];
                char stageCs[4096];
                tmpDir[0] = '\0';
                stageCs[0] = '\0';
                BOOL readyToPublish = NO;
                if (fdm_job_still_active(job_id) && cs) {
                    struct stat curSt;
                    if (lstat(cs, &curSt) == 0 && !S_ISREG(curSt.st_mode)) goto finish;
                    NSError *err = nil;
                    AVAudioFile *probe = [[AVAudioFile alloc] initForReading:[NSURL fileURLWithPath:inStr] error:&err];
                    if (probe && !err && probe.processingFormat && probe.processingFormat.sampleRate > 0.0) {
                        double dur = (probe.length > 0) ? ((double)probe.length / probe.processingFormat.sampleRate) : 0.0;
                        if (dur > kDropMaxDurationSec) tooLong = YES;
                    }
                    probe = nil;
                    if (tooLong) {
                        state = 4;
                    } else if (fdm_job_still_active(job_id)) {
                        NSString *parent = [outStr stringByDeletingLastPathComponent];
                        const char *pCs = (parent.length > 0 ? parent : @".").fileSystemRepresentation;
                        int dn = pCs ? snprintf(tmpDir, sizeof(tmpDir), "%s/.hexdrop-XXXXXX", pCs) : -1;
                        if (dn <= 0 || (size_t)dn >= sizeof(tmpDir) || !mkdtemp(tmpDir)) {
                            tmpDir[0] = '\0';
                            goto finish;
                        }
                        int sn = snprintf(stageCs, sizeof(stageCs), "%s/decoded.wav", tmpDir);
                        if (sn <= 0 || (size_t)sn >= sizeof(stageCs)) {
                            stageCs[0] = '\0';
                            goto finish;
                        }
                        uint64_t ok = hex_mac_audio_decode_to_wav16k(
                            (const uint8_t *)inData.bytes, (uint64_t)inData.length,
                            (const uint8_t *)stageCs, (uint64_t)sn
                        );
                        struct stat st;
                        BOOL statOk = (ok != 0 && lstat(stageCs, &st) == 0 && S_ISREG(st.st_mode));
                        if (statOk && st.st_size > 0 && st.st_size <= kDropMaxDecodedWavBytes) {
                            readyToPublish = YES;
                        } else if (statOk && st.st_size > kDropMaxDecodedWavBytes) {
                            state = 4;
                        }
                    }
                }
            finish:
                pthread_mutex_lock(&g_drop_lock);
                BOOL keep = (g_dec_job == job_id);
                if (keep && readyToPublish && cs) {
                    struct stat dstSt;
                    if ((lstat(cs, &dstSt) != 0 ? (errno == ENOENT) : S_ISREG(dstSt.st_mode)) && rename(stageCs, cs) == 0) {
                        state = 2;
                        stageCs[0] = '\0';
                    }
                }
                g_dec_busy = 0;
                if (keep) {
                    g_dec_done_job = job_id;
                    g_dec_done_state = state;
                }
                pthread_mutex_unlock(&g_drop_lock);
                if (stageCs[0] != '\0') (void)unlink(stageCs);
                if (tmpDir[0] != '\0') (void)rmdir(tmpDir);
                if (keep) hex_mac_wake_ui();
            }
        });
        return 1;
    }
}

void hex_mac_audio_decode_cancel(void) {
    pthread_mutex_lock(&g_drop_lock);
    g_dec_job = 0;
    g_dec_done_state = 0;
    g_dec_done_job = 0;
    pthread_mutex_unlock(&g_drop_lock);
}

uint64_t hex_mac_audio_decode_poll(uint64_t *out_job_id, uint64_t cap) {
    if (!out_job_id || cap < 1) return 0;
    pthread_mutex_lock(&g_drop_lock);
    uint64_t st = g_dec_done_state;
    uint64_t jid = g_dec_done_job;
    if (st != 0) {
        g_dec_done_state = 0;
        g_dec_done_job = 0;
    } else if (g_dec_busy != 0) {
        st = 1;
        jid = g_dec_job;
    } else {
        jid = 0;
    }
    pthread_mutex_unlock(&g_drop_lock);
    out_job_id[0] = jid;
    return st;
}