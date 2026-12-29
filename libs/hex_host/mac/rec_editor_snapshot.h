// Offscreen parity snapshot entry point for the native Recording Editor (#4247).
#ifndef HEX_REC_EDITOR_SNAPSHOT_H
#define HEX_REC_EDITOR_SNAPSHOT_H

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

#endif // HEX_REC_EDITOR_SNAPSHOT_H
