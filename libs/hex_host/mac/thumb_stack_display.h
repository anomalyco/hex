// Display-selection helpers for Blood Hex's macOS Quick Access stack.
#ifndef HEX_THUMB_STACK_DISPLAY_H
#define HEX_THUMB_STACK_DISPLAY_H

#import <AppKit/AppKit.h>
#import "thumb_stack_geom.h"
#include <stdint.h>
#include <stdlib.h>

typedef struct {
    uint64_t did;
    NSRect frame;
    NSRect visibleFrame;
} ThumbScreenInfo;

static inline uint64_t thumbScreenDid(NSScreen *s) {
    NSNumber *n = s.deviceDescription[@"NSScreenNumber"];
    return n ? (uint64_t)n.unsignedIntValue : 0u;
}

// Picks the exact display when targetDid != 0, the screen under the pointer when targetDid == 0,
// and otherwise falls back to mainScreen (mainIdx) or the first screen.
static inline NSUInteger thumbPickScreenIndex(const ThumbScreenInfo *screens, NSUInteger count,
                                             uint64_t targetDid, BOOL hasPointer, NSPoint pointer,
                                             NSUInteger mainIdx) {
    if (!screens || count == 0) return (NSUInteger)NSNotFound;
    if (targetDid != 0u) {
        for (NSUInteger i = 0; i < count; i++) {
            if (screens[i].did == targetDid) return i;
        }
    } else if (hasPointer) {
        for (NSUInteger i = 0; i < count; i++) {
            if (NSMouseInRect(pointer, screens[i].frame, NO)) return i;
        }
    }
    return mainIdx < count ? mainIdx : 0u;
}

static inline NSScreen *thumbResolveScreen(uint64_t targetDid, BOOL allowPointer) {
    NSArray<NSScreen *> *screens = NSScreen.screens;
    NSUInteger count = screens.count;
    if (count == 0) return [NSScreen mainScreen];
    ThumbScreenInfo stackBuf[16];
    ThumbScreenInfo *infos = count <= 16 ? stackBuf : (ThumbScreenInfo *)calloc(count, sizeof(ThumbScreenInfo));
    NSScreen *mainScr = [NSScreen mainScreen];
    if (!infos) return mainScr ?: screens.firstObject;
    NSUInteger mainIdx = (NSUInteger)NSNotFound;
    for (NSUInteger i = 0; i < count; i++) {
        NSScreen *s = screens[i];
        infos[i] = (ThumbScreenInfo){ thumbScreenDid(s), s.frame, s.visibleFrame };
        if (s == mainScr) mainIdx = i;
    }
    NSPoint ptr = (targetDid == 0u && allowPointer) ? [NSEvent mouseLocation] : NSZeroPoint;
    NSUInteger idx = thumbPickScreenIndex(infos, count, targetDid, allowPointer, ptr, mainIdx);
    if (infos != stackBuf) free(infos);
    return idx < count ? screens[idx] : (mainScr ?: screens.firstObject);
}

#endif
