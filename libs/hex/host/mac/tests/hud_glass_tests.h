// Headless HUD glass slot tests (imported by glass_kit_tests.m).
static void test_hud_glass_slots(void) {
    // Invalid slots, invalid styles, and missing HUD window fail closed without crashing.
    assert(hex_mac_hud_set_glass_slot(HexGlassCount, 0, 0, 100, 40, 20, 1.0f, 0, 0.2f, 0, 0, 0, 0, 0) == 0);
    assert(hex_mac_hud_set_glass_slot(0, 0, 0, 100, 40, 20, 1.0f, 2, 0.2f, 0, 0, 0, 0, 0) == 0);
    assert(hex_mac_hud_set_glass_slot(0, 10, 10, 100, 40, 20, 1.0f, HG_CLEAR, 0.46f, 0, 0, 0, 0, 0) == 0);
    assert(hex_mac_hud_set_glass_pills(10, 10, 100, 40, 20, 1.0f, 0, 0, 0, 0, 0, 0) == 0);
    assert(hex_mac_hud_set_alpha(0.5f) == 0);
    assert(hex_mac_hud_poll_hover(0, 0, 100, 40, 20, 1, NULL, 0) == 0);
    float xy[3] = { 9.0f, 9.0f, 9.0f };
    assert(hex_mac_hud_poll_hover(0, 0, 100, 40, 20, 1, xy, 1) == 0);
    assert(hex_mac_hud_poll_hover(0, 0, 100, 40, 20, 1, xy, 3) == 0);
    assert(xy[0] == -1.0f && xy[1] == -1.0f && xy[2] == 0.0f);

    // Preset index clamps out-of-range values to 0.
    assert(hex_mac_hud_set_glass_style(99) == 1);
    assert(atomic_load_explicit(&g_hud_glass_preset, memory_order_acquire) == 0u);
    assert(hex_mac_hud_set_glass_style(2) == 1);
    assert(atomic_load_explicit(&g_hud_glass_preset, memory_order_acquire) == 2u);

    // Direct slot updates on a headless view tree (no window opened).
    bool changed = false;
    NSView *root = [[NSView alloc] initWithFrame:NSMakeRect(0, 0, 500, 200)];
    root.wantsLayer = YES;
    assert(!update_glass(nil, 0, 10, 20, 120, 40, 20, 1.0f, HG_CLEAR, 0.46f, 0, 0, 0, 0, 0, &changed));
    assert(!update_glass(root, HexGlassCount, 10, 20, 120, 40, 20, 1.0f, HG_CLEAR, 0.46f, 0, 0, 0, 0, 0, &changed));
    assert(!update_glass(root, 0, 10, 20, 120, 40, 20, 1.0f, HG_CLEAR, 0.46f, 0, 0, 0, 0, 0, &changed));
    (void)hex_make_hud_glass(NSMakeRect(0, 0, 80, 32), 0.2f, HG_CLEAR, NULL);

    NSView *metal = [[NSView alloc] initWithFrame:root.bounds];
    [root addSubview:metal];
    Class cls = NSClassFromString(@"NSGlassEffectView");
    changed = false;
    bool ok = update_glass(root, 0, 10, 20, 120, 40, 20, 0.8f, HG_CLEAR, 0.46f, 0, 0, 0, 0, 0, &changed);
    if (cls != Nil) {
        assert(ok && changed);
        NSView *first = hud_glass[0].view;
        assert(first != nil && [first isKindOfClass:cls]);
        assert(root.subviews.firstObject == first && root.subviews.lastObject == metal);
        assert([first valueForKey:@"contentView"] == hud_glass[0].rim);
        assert(hud_glass[0].rim.layer.borderWidth == 0.0);
        assert([hud_glass[0].rim.layer.cornerCurve isEqualToString:kCACornerCurveContinuous]);
        assert(NSEqualRects(first.frame, NSMakeRect(10, 140, 120, 40)));
        assert(fabs(first.alphaValue - 0.8) < 0.001);
        assert([[first valueForKey:@"style"] integerValue] == HG_CLEAR);
        assert([first valueForKey:@"tintColor"] != nil);
        assert([[first valueForKey:@"cornerRadius"] doubleValue] == 20.0);

        // Identical frame is a no-op and reuses the existing glass view.
        changed = false;
        assert(update_glass(root, 0, 10, 20, 120, 40, 20, 0.8f, HG_CLEAR, 0.46f, 0, 0, 0, 0, 0, &changed));
        assert(!changed && hud_glass[0].view == first);

        // Material, border, and inset updates reuse the same slot view via hg_set.
        changed = false;
        assert(update_glass(root, 0, 10, 20, 120, 40, 20, 0.8f, HG_FROSTED, 0.0f, 1.0f, 0.5f, 2.0f, 0.25f, 0xFFFFFF, &changed));
        assert(changed && hud_glass[0].view == first);
        assert([[first valueForKey:@"style"] integerValue] == HG_FROSTED);
        assert([first valueForKey:@"tintColor"] == nil);
        assert(hud_glass[0].rim.layer.borderWidth == 1.0);
        assert(hud_glass[0].inset != nil && !hud_glass[0].inset.hidden);
        assert(hud_glass[0].inset.cornerRadius == 18.0);

        // Hiding flips hidden once and becomes a no-op on repeat.
        changed = false;
        assert(update_glass(root, 0, 10, 20, 120, 40, 20, 0.0f, HG_FROSTED, 0.0f, 0, 0, 0, 0, 0, &changed));
        assert(changed && first.hidden && hud_glass[0].hidden);
        changed = false;
        assert(update_glass(root, 0, 10, 20, 120, 40, 20, 0.0f, HG_FROSTED, 0.0f, 0, 0, 0, 0, 0, &changed));
        assert(!changed);
    } else {
        assert(!ok && hud_glass[0].view == nil);
    }
    [hud_glass[0].view removeFromSuperview];
    hud_glass[0] = (HexGlassSlot){ 0 };
}
