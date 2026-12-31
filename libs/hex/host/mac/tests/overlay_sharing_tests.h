// Overlay recording-visibility toggle tests, included by glass_kit_tests.m.
static void test_overlay_sharing(void) {
    assert(hex_mac_overlays_set_show_in_recordings(0) == 1);
    assert(!hg_overlay_show_in_recordings());
    NSPanel *p1 = [[NSPanel alloc] initWithContentRect:NSMakeRect(0, 0, 10, 10)
                                             styleMask:NSWindowStyleMaskBorderless
                                               backing:NSBackingStoreBuffered defer:YES];
    hg_overlay_apply_sharing(p1);
    assert(p1.sharingType == NSWindowSharingNone);
    assert(hex_mac_overlays_set_show_in_recordings(1) == 1);
    assert(hg_overlay_show_in_recordings());
    assert(p1.sharingType == NSWindowSharingReadOnly);
    NSPanel *p2 = [[NSPanel alloc] initWithContentRect:NSMakeRect(0, 0, 10, 10)
                                             styleMask:NSWindowStyleMaskBorderless
                                               backing:NSBackingStoreBuffered defer:YES];
    hg_overlay_apply_sharing(p2);
    assert(p2.sharingType == NSWindowSharingReadOnly);
    assert(hex_mac_overlays_set_show_in_recordings(0) == 1);
    assert(p1.sharingType == NSWindowSharingNone && p2.sharingType == NSWindowSharingNone);
}
