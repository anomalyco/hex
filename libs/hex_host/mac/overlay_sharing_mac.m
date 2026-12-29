#import "hex_host.h"
#import "hex_overlay_sharing.h"
#import <dispatch/dispatch.h>
#include <stdatomic.h>

static atomic_bool g_show_overlays_in_recordings = false;
static NSHashTable<NSWindow *> *g_overlay_windows = nil;

static NSWindowSharingType current_sharing_type(void) {
    return atomic_load_explicit(&g_show_overlays_in_recordings, memory_order_acquire)
        ? NSWindowSharingReadOnly
        : NSWindowSharingNone;
}

static void register_overlay_main(NSWindow *window) {
    if (!window) return;
    if (!g_overlay_windows) g_overlay_windows = [NSHashTable weakObjectsHashTable];
    [g_overlay_windows addObject:window];
    window.sharingType = current_sharing_type();
}

static void sync_overlays_main(void) {
    if (!g_overlay_windows) return;
    NSWindowSharingType st = current_sharing_type();
    for (NSWindow *w in [g_overlay_windows allObjects]) {
        if (w) w.sharingType = st;
    }
}

bool hg_overlay_show_in_recordings(void) {
    return atomic_load_explicit(&g_show_overlays_in_recordings, memory_order_acquire);
}

void hg_overlay_apply_sharing(NSWindow *window) {
    if (!window) return;
    if ([NSThread isMainThread]) {
        register_overlay_main(window);
    } else {
        dispatch_async(dispatch_get_main_queue(), ^{ register_overlay_main(window); });
    }
}

uint64_t hex_mac_overlays_set_show_in_recordings(uint64_t show) {
    atomic_store_explicit(&g_show_overlays_in_recordings, show != 0, memory_order_release);
    if ([NSThread isMainThread]) {
        sync_overlays_main();
    } else {
        dispatch_async(dispatch_get_main_queue(), ^{ sync_overlays_main(); });
    }
    return 1;
}
