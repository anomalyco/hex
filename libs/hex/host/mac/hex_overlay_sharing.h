// Shared capture-visibility toggle for macOS floating overlays (capture.show_overlays_in_recordings).
// Defaults to false (NSWindowSharingNone); when true, registered overlays switch to
// NSWindowSharingReadOnly so screen recordings (including Blood Hex's own) can capture them.
#ifndef HEX_OVERLAY_SHARING_H
#define HEX_OVERLAY_SHARING_H

#import <AppKit/AppKit.h>
#include <stdbool.h>

bool hg_overlay_show_in_recordings(void);
void hg_overlay_apply_sharing(NSWindow *window);

#endif
