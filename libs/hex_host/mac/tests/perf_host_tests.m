#import <stdatomic.h>
#include <assert.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>

static atomic_uint_fast64_t g_test_wakes = 0;

void hex_mac_wake_ui(void) {
    atomic_fetch_add_explicit(&g_test_wakes, 1u, memory_order_relaxed);
}

static atomic_uint_fast64_t g_test_now_ns = 1000000000uLL;

uint64_t hex_mac_now_ns(void) {
    return atomic_load_explicit(&g_test_now_ns, memory_order_acquire);
}

uint16_t hex_mac_undo_keycode(void) {
    return 6u;
}

#import <ApplicationServices/ApplicationServices.h>
static bool g_test_ax_trusted = false;
static size_t g_test_posted_n = 0;
static CGEventTapLocation g_test_posted_loc[8];
static int64_t g_test_posted_tag[8];
static int64_t g_test_posted_kc[8];
static CGEventFlags g_test_posted_flags[8];
static Boolean test_ax_is_trusted(void) { return g_test_ax_trusted; }
static void test_cg_event_post(CGEventTapLocation loc, CGEventRef ev) {
    if (g_test_posted_n < 8u) {
        size_t i = g_test_posted_n;
        g_test_posted_loc[i] = loc;
        g_test_posted_tag[i] = CGEventGetIntegerValueField(ev, kCGEventSourceUserData);
        g_test_posted_kc[i] = CGEventGetIntegerValueField(ev, kCGKeyboardEventKeycode);
        g_test_posted_flags[i] = CGEventGetFlags(ev);
    }
    g_test_posted_n++;
}
#define AXIsProcessTrusted test_ax_is_trusted
#define CGEventPost test_cg_event_post
#import "../hotkey_mac.m"
#undef CGEventPost
#undef AXIsProcessTrusted
#import "../cleanup_mac.m"
#import "../audio_mac.m"
#define HEX_TEST_SCREEN_REC_FIT_ONLY 1
#import "../screen_rec_mac.m"
#undef HEX_TEST_SCREEN_REC_FIT_ONLY
#import "../transcribe_parakeet_hooks.m"

static bool g_test_mel_hook_installed = false;
void transcribe_parakeet_set_mel_hook(transcribe_parakeet_mel_hook_fn fn, void *user_data) {
    (void)user_data;
    g_test_mel_hook_installed = (fn != NULL);
}
void transcribe_parakeet_set_decode_hook(transcribe_parakeet_decode_hook_fn fn, void *user_data) {
    (void)fn;
    (void)user_data;
}
transcribe_parakeet_decode_hook_fn blood_decoder_configure(const char **name) {
    if (name) *name = "cpp";
    return NULL;
}
static uint32_t fake_hex_dsp_abi_bad(void) { return HEX_DSP_ABI_VERSION + 1u; }
static uint32_t fake_hex_dsp_abi_ok(void) { return HEX_DSP_ABI_VERSION; }
static int g_fake_dl_handles[4];
static int g_fake_dl_syms[7];
static int g_fake_dl_opens = 0;
static int g_fake_dl_closes = 0;
static void *fake_dl_open(const char *path, int mode) {
    g_fake_dl_opens++;
    if (strcmp(path, "/usr/lib/libSystem.B.dylib") == 0) return dlopen(path, mode);
    if (strcmp(path, "bad-abi.dylib") == 0) return &g_fake_dl_handles[1];
    if (strcmp(path, "partial.dylib") == 0) return &g_fake_dl_handles[2];
    if (strcmp(path, "good.dylib") == 0) return &g_fake_dl_handles[3];
    return NULL;
}
static void *fake_dl_sym(void *h, const char *name) {
    if (h == &g_fake_dl_handles[1]) {
        return strcmp(name, "hex_dsp_abi_version") == 0 ? (void *)(uintptr_t)fake_hex_dsp_abi_bad : NULL;
    }
    if (h == &g_fake_dl_handles[2] || h == &g_fake_dl_handles[3]) {
        if (strcmp(name, "hex_dsp_abi_version") == 0) return (void *)(uintptr_t)fake_hex_dsp_abi_ok;
        if (h == &g_fake_dl_handles[2] && strcmp(name, "hex_dsp_rnnt_decode_flat") == 0) return NULL;
        return &g_fake_dl_syms[0];
    }
    return dlsym(h, name);
}
static int fake_dl_close(void *h) {
    g_fake_dl_closes++;
    if (h == &g_fake_dl_handles[1] || h == &g_fake_dl_handles[2] || h == &g_fake_dl_handles[3]) return 0;
    return dlclose(h);
}

static uint64_t take_wakes(void) {
    return atomic_exchange_explicit(&g_test_wakes, 0u, memory_order_acq_rel);
}

static HexAudioInputSnap g_fake_audio_snap;
static uint32_t g_fake_audio_captures = 0u;

static HexAudioInputSnap fake_capture_audio_inputs(void) {
    g_fake_audio_captures++;
    return g_fake_audio_snap;
}

static void reset_audio_route_test_state(void) {
    pthread_mutex_lock(&g_input_snap_mu);
    memset(&g_input_snap, 0, sizeof(g_input_snap));
    g_input_snap_seeded = false;
    g_input_snap_refs = 0u;
    g_input_snap_epoch = 0u;
    pthread_mutex_unlock(&g_input_snap_mu);
    memset(&g_fake_audio_snap, 0, sizeof(g_fake_audio_snap));
    g_fake_audio_captures = 0u;
    atomic_store_explicit(&g_audio_route_gen, 1u, memory_order_release);
    (void)take_wakes();
}

static void set_fake_audio_snap(const AudioDeviceID *ids, uint32_t count, bool overflow) {
    memset(&g_fake_audio_snap, 0, sizeof(g_fake_audio_snap));
    if (ids && count > 0u && count <= AUDIO_INPUT_SNAP_CAP) {
        memcpy(g_fake_audio_snap.ids, ids, (size_t)count * sizeof(AudioDeviceID));
    }
    g_fake_audio_snap.count = count;
    g_fake_audio_snap.overflow = overflow;
}

static void run_audio_route_tests(void) {
    // 1. Own aggregate UID prefixes (matching tap_mac.m and meeting_mac.m) vs external / invalid.
    assert(hex_audio_uid_is_own_aggregate("com.kitlangton.blood-hex.muffle.1111-2222"));
    assert(hex_audio_uid_is_own_aggregate("com.kitlangton.blood-hex.meeting-tap.AAAA-BBBB"));
    assert(!hex_audio_uid_is_own_aggregate("com.kitlangton.blood-hex.muffle"));
    assert(!hex_audio_uid_is_own_aggregate("com.kitlangton.blood-hex.meeting-tap"));
    assert(!hex_audio_uid_is_own_aggregate("com.kitlangton.blood-hex.muffle-tap.1111"));
    assert(!hex_audio_uid_is_own_aggregate("AppleUSBAudioEngine:Shure:MV7:123"));
    assert(!hex_audio_uid_is_own_aggregate("BuiltInMicrophoneDevice"));
    assert(!hex_audio_uid_is_own_aggregate(""));
    assert(!hex_audio_uid_is_own_aggregate(NULL));

    // 2. External input set comparison (ordering-independent, duplicates, mutations, fail-open).
    const AudioDeviceID s1[] = { 42u, 10u, 99u };
    const AudioDeviceID s1_reordered[] = { 99u, 42u, 10u };
    const AudioDeviceID s1_dup[] = { 10u, 42u, 42u, 99u };
    const AudioDeviceID s_added[] = { 10u, 42u, 99u, 120u };
    const AudioDeviceID s_removed[] = { 10u, 99u };
    const AudioDeviceID s_swapped[] = { 10u, 43u, 99u };
    assert(!hex_audio_input_set_changed(NULL, 0u, false, NULL, 0u, false));
    assert(!hex_audio_input_set_changed(s1, 3u, false, s1_reordered, 3u, false));
    assert(!hex_audio_input_set_changed(s1, 3u, false, s1_dup, 4u, false));
    assert(hex_audio_input_set_changed(s1, 3u, false, s_added, 4u, false));
    assert(hex_audio_input_set_changed(s1, 3u, false, s_removed, 2u, false));
    assert(hex_audio_input_set_changed(s1, 3u, false, s_swapped, 3u, false));
    assert(hex_audio_input_set_changed(s1, 3u, true, s1, 3u, false));
    assert(hex_audio_input_set_changed(s1, 3u, false, s1, 3u, true));
    assert(hex_audio_input_set_changed(s1, AUDIO_INPUT_SNAP_CAP + 1u, false, s1, 3u, false));
    assert(hex_audio_input_set_changed(s1, 3u, false, s1, AUDIO_INPUT_SNAP_CAP + 1u, false));
    assert(hex_audio_input_set_changed(NULL, 1u, false, s1, 1u, false));
    assert(hex_audio_input_set_changed(s1, 1u, false, NULL, 1u, false));

    // 3. Urgent vs inventory-only selector classification.
    bool refresh = false;
    assert(hex_audio_addrs_are_urgent(1u, &kDefaultInAddr, &refresh) && refresh);
    assert(hex_audio_addrs_are_urgent(1u, &kServiceRestartAddr, &refresh) && refresh);
    assert(hex_audio_addrs_are_urgent(1u, &kDeviceAliveAddr, &refresh) && refresh);
    assert(hex_audio_addrs_are_urgent(1u, &kNominalRateAddr, &refresh) && !refresh);
    assert(!hex_audio_addrs_are_urgent(1u, &kDevicesAddr, &refresh) && refresh);
    const AudioObjectPropertyAddress out_only = {
        kAudioHardwarePropertyDefaultOutputDevice,
        kAudioObjectPropertyScopeGlobal,
        kAudioObjectPropertyElementMain,
    };
    assert(!hex_audio_addrs_are_urgent(1u, &out_only, &refresh) && !refresh);
    assert(!hex_audio_addrs_are_urgent(0u, NULL, &refresh) && !refresh);
    const AudioObjectPropertyAddress batched[] = { kDevicesAddr, kNominalRateAddr };
    assert(hex_audio_addrs_are_urgent(2u, batched, &refresh) && refresh);

    // 4. End-to-end route-change handling without live CoreAudio.
    reset_audio_route_test_state();
    HexAudio a;
    memset(&a, 0, sizeof(a));
    assert(hex_mac_audio_route_dirty(0u) == 0u);
    assert(hex_mac_audio_route_dirty((uint64_t)(uintptr_t)&a) == 0u);
    HexAudioRouteBox *route_box = [HexAudioRouteBox new];
    atomic_init(&route_box->dirty, false);
    a.route_box = (void *)CFBridgingRetain(route_box);

    // Unseeded inventory event fails open once and seeds the snapshot.
    set_fake_audio_snap(s1, 3u, false);
    hex_audio_handle_route_changed_flag(&route_box->dirty, 1u, &kDevicesAddr, fake_capture_audio_inputs);
    assert(hex_mac_audio_route_gen() == 2u);
    assert(take_wakes() == 1u);
    assert(!atomic_load(&route_box->dirty));

    // Same external inputs (even reordered, or after output-only/own-aggregate filtering) -> silent.
    set_fake_audio_snap(s1_reordered, 3u, false);
    hex_audio_handle_route_changed_flag(&route_box->dirty, 1u, &kDevicesAddr, fake_capture_audio_inputs);
    hex_audio_handle_route_changed_flag(&route_box->dirty, 1u, &out_only, fake_capture_audio_inputs);
    assert(hex_mac_audio_route_gen() == 2u);
    assert(take_wakes() == 0u);
    assert(!atomic_load(&route_box->dirty));

    // Pinned-mic replug (added / swapped / removed) bumps gen and wakes UI without setting route dirty.
    set_fake_audio_snap(s_added, 4u, false);
    hex_audio_handle_route_changed_flag(&route_box->dirty, 1u, &kDevicesAddr, fake_capture_audio_inputs);
    assert(hex_mac_audio_route_gen() == 3u);
    assert(take_wakes() == 1u);
    assert(!atomic_load(&route_box->dirty));

    // Query failure / overflow fails open; next clean capture also fails open once, then stabilizes.
    set_fake_audio_snap(NULL, 0u, true);
    hex_audio_handle_route_changed_flag(&route_box->dirty, 1u, &kDevicesAddr, fake_capture_audio_inputs);
    assert(hex_mac_audio_route_gen() == 4u && take_wakes() == 1u);
    set_fake_audio_snap(s_added, 4u, false);
    hex_audio_handle_route_changed_flag(&route_box->dirty, 1u, &kDevicesAddr, fake_capture_audio_inputs);
    assert(hex_mac_audio_route_gen() == 5u && take_wakes() == 1u);
    hex_audio_handle_route_changed_flag(&route_box->dirty, 1u, &kDevicesAddr, fake_capture_audio_inputs);
    assert(hex_mac_audio_route_gen() == 5u && take_wakes() == 0u);

    // Urgent selector marks route dirty, bumps gen, wakes UI, and refreshes snapshot when applicable.
    set_fake_audio_snap(s_removed, 2u, false);
    hex_audio_handle_route_changed_flag(&route_box->dirty, 1u, &kDefaultInAddr, fake_capture_audio_inputs);
    assert(hex_mac_audio_route_dirty((uint64_t)(uintptr_t)&a) == 1u);
    assert(hex_mac_audio_route_gen() == 6u && take_wakes() == 1u);
    atomic_store(&route_box->dirty, false);
    // Subsequent inventory event with the same post-DefaultIn set does not spuriously bump again.
    hex_audio_handle_route_changed_flag(&route_box->dirty, 1u, &kDevicesAddr, fake_capture_audio_inputs);
    assert(hex_mac_audio_route_gen() == 6u && take_wakes() == 0u);

    // NominalRate is urgent and does not re-enumerate devices unless paired with kDevicesAddr.
    uint32_t captures_before = g_fake_audio_captures;
    hex_audio_handle_route_changed_flag(&route_box->dirty, 1u, &kNominalRateAddr, fake_capture_audio_inputs);
    assert(hex_mac_audio_route_dirty((uint64_t)(uintptr_t)&a) == 1u);
    assert(hex_mac_audio_route_gen() == 7u && take_wakes() == 1u);
    assert(g_fake_audio_captures == captures_before);
    atomic_store(&route_box->dirty, false);

    // NULL dirty flag on urgent selector bumps and wakes safely.
    hex_audio_handle_route_changed_flag(NULL, 1u, &kServiceRestartAddr, fake_capture_audio_inputs);
    assert(hex_mac_audio_route_gen() == 8u && take_wakes() == 1u);

    // 5. Seed-once ref counting: initial open seeds silently; concurrent open keeps active snapshot;
    //    reopen after last close re-seeds.
    reset_audio_route_test_state();
    set_fake_audio_snap(s1, 3u, false);
    acquire_input_snap_ref_with(fake_capture_audio_inputs);
    assert(hex_mac_audio_route_gen() == 1u && take_wakes() == 0u);
    set_fake_audio_snap(s_added, 4u, false);
    acquire_input_snap_ref_with(fake_capture_audio_inputs); // concurrent open must not swallow delta
    hex_audio_handle_route_changed_flag(&route_box->dirty, 1u, &kDevicesAddr, fake_capture_audio_inputs);
    assert(hex_mac_audio_route_gen() == 2u && take_wakes() == 1u);
    release_input_snap_ref();
    release_input_snap_ref();
    set_fake_audio_snap(s_swapped, 3u, false);
    acquire_input_snap_ref_with(fake_capture_audio_inputs); // re-seeds silently after all closed
    assert(hex_mac_audio_route_gen() == 2u && take_wakes() == 0u);
    hex_audio_handle_route_changed_flag(&route_box->dirty, 1u, &kDevicesAddr, fake_capture_audio_inputs);
    assert(hex_mac_audio_route_gen() == 2u && take_wakes() == 0u);
    release_input_snap_ref();
    (void)CFBridgingRelease(a.route_box);
    a.route_box = NULL;

    // 6. Route box outlives HexAudio after teardown (no UAF when a late listener block fires).
    assert(audio_route_queue() != NULL && audio_route_queue() == audio_route_queue());
    reset_audio_route_test_state();
    __weak HexAudioRouteBox *weak_box = nil;
    @autoreleasepool {
        HexAudio *ha = (HexAudio *)calloc(1, sizeof(*ha));
        assert(ha != NULL);
        HexAudioRouteBox *box = [HexAudioRouteBox new];
        atomic_init(&box->dirty, false);
        weak_box = box;
        AudioObjectPropertyListenerBlock blk = make_route_listener_block(box, fake_capture_audio_inputs);
        ha->route_box = (void *)CFBridgingRetain(box);
        ha->listener_block = (void *)CFBridgingRetain(blk);
        assert(hex_mac_audio_route_dirty((uint64_t)(uintptr_t)ha) == 0u);
        blk(1u, &kNominalRateAddr);
        assert(hex_mac_audio_route_dirty((uint64_t)(uintptr_t)ha) == 1u);
        assert(hex_mac_audio_route_gen() == 2u && take_wakes() == 1u);
        atomic_store(&box->dirty, false);
        remove_listeners(ha);
        assert(ha->route_box == NULL && ha->listener_block == NULL);
        free(ha);
        box = nil;
        // Only the retained block keeps HexAudioRouteBox alive after HexAudio is freed.
        blk(1u, &kNominalRateAddr);
        HexAudioRouteBox *alive = weak_box;
        assert(alive != nil && atomic_load(&alive->dirty));
        assert(hex_mac_audio_route_gen() == 3u && take_wakes() == 1u);
        alive = nil;
        blk = nil;
    }
    assert(weak_box == nil);
}

static atomic_uint_fast64_t g_test_intercept_calls = 0;
static atomic_uint_fast64_t g_test_intercept_last_kc = 0;
static atomic_bool g_test_intercept_open = false;

static uint64_t fake_picker_intercept(uint64_t kind, uint64_t kc, uint64_t mods, uint64_t active_tap) {
    if (!atomic_load_explicit(&g_test_intercept_open, memory_order_acquire) || !active_tap || kind != 1u || mods != 0u) return 0u;
    atomic_fetch_add_explicit(&g_test_intercept_calls, 1u, memory_order_relaxed);
    atomic_store_explicit(&g_test_intercept_last_kc, kc, memory_order_relaxed);
    return 1u;
}

static void test_hotkey_layout_and_picker_intercept(void) {
    HexHotkey h;
    memset(&h, 0, sizeof(h));
    // Before layout init, raw keycodes pass through unchanged.
    atomic_store_explicit(&g_hk_layout_initialized, false, memory_order_release);
    assert(hk_map_key_event(&h, 1u, 41, 0u) == 41u);
    assert(hk_map_key_event(&h, 2u, 41, 0u) == 41u);

    // Dvorak plain layer (S=41->1, V=47->9, O=1->31, K=9->40, 4=21->21) with QWERTY Cmd layer.
    uint8_t plain[128], cmd[128];
    for (uint16_t i = 0; i < 128u; i++) { plain[i] = (uint8_t)i; cmd[i] = (uint8_t)i; }
    plain[41] = 1u; plain[47] = 9u; plain[1] = 31u; plain[9] = 40u; plain[12] = 39u;
    hk_store_layout_tables(plain, cmd);

    uint64_t opt_shift = (1uLL << 2) | (1uLL << 6);
    uint64_t l_cmd = (1uLL << 0);
    assert(hk_map_key_event(&h, 1u, 41, opt_shift) == 1u);
    assert(hk_map_key_event(&h, 4u, 41, opt_shift) == 1u);
    assert(hk_map_key_event(&h, 2u, 41, opt_shift) == 1u);
    assert(hk_map_key_event(&h, 1u, 47, opt_shift) == 9u);
    assert(hk_map_key_event(&h, 2u, 47, opt_shift) == 9u);
    assert(hk_map_key_event(&h, 1u, 21, l_cmd | (1uLL << 6)) == 21u);
    assert(hk_map_key_event(&h, 2u, 21, l_cmd | (1uLL << 6)) == 21u);
    // Cmd+S down uses cmd layer (1->1); lifting Cmd before S keeps KeyUp paired on 1 (not Dvorak 31).
    assert(hk_map_key_event(&h, 1u, 1, l_cmd) == 1u);
    assert(hk_map_key_event(&h, 4u, 1, 0u) == 1u);
    assert(hk_map_key_event(&h, 2u, 1, 0u) == 1u);
    // Next press without Cmd uses Dvorak plain layer (1->31).
    assert(hk_map_key_event(&h, 1u, 1, 0u) == 31u);
    assert(hk_map_key_event(&h, 2u, 1, 0u) == 31u);
    // Non-remappable special/keypad keys stay invariant.
    assert(!hk_is_remappable_key(36u) && !hk_is_remappable_key(48u) && !hk_is_remappable_key(49u));
    assert(!hk_is_remappable_key(53u) && !hk_is_remappable_key(86u) && !hk_is_remappable_key(122u));
    assert(hk_ascii_to_ansi_keycode('s') == 1u && hk_ascii_to_ansi_keycode('S') == 1u && hk_ascii_to_ansi_keycode('v') == 9u);

    // Picker intercept: only active tap + unmodified Esc/Space down, plus matching repeat/up.
    hex_mac_hotkey_set_picker_intercept(fake_picker_intercept);
    atomic_store_explicit(&g_test_intercept_open, true, memory_order_release);
    h.active_tap = false;
    assert(!hk_check_picker_intercept(&h, 1u, HK_KEY_SPACE, 0u));
    h.active_tap = true;
    assert(!hk_check_picker_intercept(&h, 1u, HK_KEY_SPACE, l_cmd)); // Cmd+Space passes through
    assert(!hk_check_picker_intercept(&h, 2u, HK_KEY_SPACE, 0u));    // orphan up passes through
    assert(hk_check_picker_intercept(&h, 1u, HK_KEY_SPACE, 0u));
    assert(hk_check_picker_intercept(&h, 4u, HK_KEY_SPACE, 0u));
    assert(atomic_load(&g_test_intercept_calls) == 1u && atomic_load(&g_test_intercept_last_kc) == HK_KEY_SPACE);
    atomic_store_explicit(&g_test_intercept_open, false, memory_order_release);
    assert(hk_check_picker_intercept(&h, 2u, HK_KEY_SPACE, 0u));     // paired up still swallowed after close
    assert(!hk_check_picker_intercept(&h, 2u, HK_KEY_SPACE, 0u));
    // A missed swallowed key-up is cleared on the next pass-through key-down (no stuck key).
    h.picker_swallowed = 1uLL << HK_KEY_SPACE;
    assert(!hk_check_picker_intercept(&h, 1u, HK_KEY_SPACE, 0u));
    assert(!hk_check_picker_intercept(&h, 4u, HK_KEY_SPACE, 0u));
    assert(!hk_check_picker_intercept(&h, 2u, HK_KEY_SPACE, 0u));
    hex_mac_hotkey_set_picker_intercept(NULL);

    // Exact secondary-chord swallowing: Opt+Shift+S (ANSI 1), unmodified A (ANSI 0),
    // rejects extra modifiers / listen-only tap / wrong key, keeps repeat & paired up swallowed.
    uint64_t opt_shift_any = 0x0CuLL | 0xC0uLL | (1uLL << 26) | (1uLL << 28);
    uint64_t slot_opt_shift_s = (1uLL << 32) | (1uLL << 31) | opt_shift_any;
    uint64_t slot_plain_a = (0uLL << 32) | (1uLL << 31);
    uint64_t slot_plain_f5 = (96uLL << 32) | (1uLL << 31);
    uint64_t slot_lcmd_4 = (21uLL << 32) | (1uLL << 31) | (1uLL << 0) | (1uLL << 16);
    uint64_t hh = (uint64_t)(uintptr_t)&h;
    assert(hex_mac_hotkey_set_swallow_chords(0u, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0) == 0u);
    assert(hex_mac_hotkey_set_swallow_chords(hh, 0, slot_lcmd_4, 0, 0, 0, 0, slot_opt_shift_s, 0, 0, 0, 0, 0, 0, 0, 0) == 1u);
    h.active_tap = false;
    assert(!hk_check_chord_swallow(&h, 1u, 41, 1u, opt_shift));
    h.active_tap = true;
    assert(!hk_check_chord_swallow(&h, 1u, 41, 1u, opt_shift | l_cmd)); // extra Cmd passes through
    assert(!hk_check_chord_swallow(&h, 1u, 41, 1u, 1uLL << 2));         // missing Shift passes through
    assert(!hk_check_chord_swallow(&h, 1u, 47, 9u, opt_shift));         // wrong key passes through
    assert(hk_check_chord_swallow(&h, 1u, 41, 1u, opt_shift));          // Dvorak S -> ANSI 1 swallowed
    assert(hk_check_chord_swallow(&h, 4u, 41, 1u, opt_shift));          // repeat swallowed
    assert(hex_mac_hotkey_set_swallow_chords(hh, slot_plain_a, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0) == 1u);
    assert(hk_check_chord_swallow(&h, 2u, 41, 1u, 0u));                 // paired up swallowed even after clear & mod release
    assert(!hk_check_chord_swallow(&h, 2u, 41, 1u, 0u));                // orphan up passes through
    assert(!hk_check_chord_swallow(&h, 1u, 41, 1u, opt_shift));         // cleared slot passes through
    assert(!hk_check_chord_swallow(&h, 1u, 0, 0u, 0u));                 // unmodified printable A must never be swallowed
    assert(!hk_check_chord_swallow(&h, 1u, 41, 1u, 0u));                // unmodified S must never be swallowed
    assert(hex_mac_hotkey_set_swallow_chords(hh, slot_plain_f5, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0) == 1u);
    assert(hk_check_chord_swallow(&h, 1u, 96, 96u, 0u));                // unmodified function key F5 allowed
    assert(hk_check_chord_swallow(&h, 2u, 96, 96u, 0u));
    assert(!hk_check_chord_swallow(&h, 1u, 96, 96u, l_cmd));
    assert(hex_mac_hotkey_set_swallow_chords(hh, slot_lcmd_4, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0) == 1u);
    assert(!hk_check_chord_swallow(&h, 1u, 21, 21u, 1uLL << 1));        // right Cmd != left Cmd
    assert(hk_check_chord_swallow(&h, 1u, 21, 21u, l_cmd));
    assert(hk_check_chord_swallow(&h, 2u, 21, 21u, l_cmd));
    // Dvorak Opt+Shift+V (raw 47 -> ANSI 9): autorepeat (kind 4) must still be swallowed
    // when chord_swallowed was cleared (e.g. after tap timeout) as long as slot 0 is armed.
    uint64_t slot_opt_shift_v = (9uLL << 32) | (1uLL << 31) | opt_shift_any;
    assert(hex_mac_hotkey_set_swallow_chords(hh, slot_opt_shift_v, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0) == 1u);
    h.chord_swallowed[0] = 0u;
    assert(hk_check_chord_swallow(&h, 4u, 47, 9u, opt_shift));          // armed repeat swallowed
    assert(hk_check_chord_swallow(&h, 2u, 47, 9u, opt_shift));          // paired up swallowed
    assert(!hk_check_chord_swallow(&h, 4u, 47, 9u, 0u));                // unmodified repeat passes through
    // Stale swallowed bit from a missed key-up resets on next non-matching key-down.
    h.chord_swallowed[0] |= 1uLL << 10;
    assert(!hk_check_chord_swallow(&h, 1u, 10, 10u, 0u));
    assert(!hk_check_chord_swallow(&h, 4u, 10, 10u, 0u));
    assert(!hk_check_chord_swallow(&h, 2u, 10, 10u, 0u));
    assert(hex_mac_hotkey_set_swallow_chords(hh, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, slot_lcmd_4, slot_opt_shift_s, 0) == 1u);
    assert(hk_check_chord_swallow(&h, 1u, 21, 21u, l_cmd));
    assert(hk_check_chord_swallow(&h, 2u, 21, 21u, l_cmd));
    assert(hk_check_chord_swallow(&h, 1u, 41, 1u, opt_shift));
    assert(hk_check_chord_swallow(&h, 2u, 41, 1u, opt_shift));
    assert(hex_mac_hotkey_set_swallow_chords(hh, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0) == 1u);

    // Implied macOS SecondaryFn (0x800000 -> bit 8) and built-in Mic key (176) swallowing (#4506, #4504).
    const uint64_t fn_mod = 1uLL << 8;
    const uint64_t fn_spec = fn_mod | (fn_mod << 16);
    const uint16_t fn_keys[31] = {
        122, 120, 99, 118, 96, 97, 98, 100, 101, 109,
        103, 111, 105, 107, 113, 106, 64, 79, 80, 90,
        123, 124, 125, 126, 115, 119, 116, 121, 117, 114, 176,
    };
    size_t fn_count = 0;
    for (uint64_t kc = 0; kc < 256u; kc++) {
        bool want = false;
        for (size_t i = 0; i < 31u; i++) {
            if (fn_keys[i] == kc) { want = true; break; }
        }
        assert(hk_key_reports_fn(kc) == want);
        if (want) fn_count++;
    }
    assert(fn_count == 31u);
    assert(!hk_is_bare_hotkey_kc(102u) && !hk_is_bare_hotkey_kc(104u) && !hk_is_bare_hotkey_kc(117u));
    assert(hk_is_bare_hotkey_kc(64u) && hk_is_bare_hotkey_kc(90u) && hk_is_bare_hotkey_kc(176u));
    assert(hk_is_bare_hotkey_kc(115u) && hk_is_bare_hotkey_kc(116u) && hk_is_bare_hotkey_kc(119u) && hk_is_bare_hotkey_kc(121u));
    assert(hk_chord_matches(119u, fn_mod, (119uLL << 32) | (1uLL << 31)));

    uint64_t slot_f13 = (105uLL << 32) | (1uLL << 31);
    uint64_t slot_f20 = (90uLL << 32) | (1uLL << 31);
    uint64_t slot_mic = (176uLL << 32) | (1uLL << 31);
    uint64_t slot_fn_mic = slot_mic | fn_spec;
    uint64_t slot_fn_f13 = slot_f13 | fn_spec;
    uint64_t slot_cmd_right = (124uLL << 32) | (1uLL << 31) | 0x03uLL | (1uLL << 25);
    uint64_t slot_opt_fwddel = (117uLL << 32) | (1uLL << 31) | 0x0CuLL | (1uLL << 26);
    uint64_t slot_cmd_space = (49uLL << 32) | (1uLL << 31) | 0x03uLL | (1uLL << 25);
    uint64_t slot_bare_fwddel = (117uLL << 32) | (1uLL << 31);
    uint64_t slot_bare_jis = (102uLL << 32) | (1uLL << 31);

    assert(hk_chord_matches(105u, fn_mod, slot_f13));
    assert(hk_chord_matches(105u, 0u, slot_f13));
    assert(!hk_chord_matches(105u, fn_mod | l_cmd, slot_f13));
    assert(hk_chord_matches(90u, fn_mod, slot_f20));
    assert(hk_chord_matches(105u, fn_mod, slot_fn_f13));
    assert(!hk_chord_matches(105u, 0u, slot_fn_f13));
    assert(hk_chord_matches(124u, l_cmd | fn_mod, slot_cmd_right));
    assert(hk_chord_matches(117u, (1uLL << 2) | fn_mod, slot_opt_fwddel));
    assert(!hk_chord_matches(49u, l_cmd | fn_mod, slot_cmd_space)); // Fn stays significant on Space
    assert(!hk_chord_matches(117u, fn_mod, slot_bare_fwddel));     // bare Forward Delete never swallowed
    assert(!hk_chord_matches(102u, 0u, slot_bare_jis));            // JIS Eisu never swallowed
    assert(!hk_chord_matches(48u, 0u, slot_mic));                  // 176 (0xB0) must not alias Tab (48)
    assert(!hk_chord_matches(48u, fn_mod, slot_fn_mic));

    // Drive on_cg_event directly with keycode 176 and observed flags 0x800100 (SecondaryFn | NonCoalesced).
    const CGEventFlags mic_flags = (CGEventFlags)0x800100uLL;
    CGEventRef mic_down = CGEventCreateKeyboardEvent(NULL, (CGKeyCode)176, true);
    CGEventRef mic_rep  = CGEventCreateKeyboardEvent(NULL, (CGKeyCode)176, true);
    CGEventRef mic_up   = CGEventCreateKeyboardEvent(NULL, (CGKeyCode)176, false);
    CGEventRef mic_sh   = CGEventCreateKeyboardEvent(NULL, (CGKeyCode)176, true);
    CGEventRef tab_down = CGEventCreateKeyboardEvent(NULL, (CGKeyCode)48, true);
    CGEventRef a_down   = CGEventCreateKeyboardEvent(NULL, (CGKeyCode)0, true);
    assert(mic_down && mic_rep && mic_up && mic_sh && tab_down && a_down);
    CGEventSetFlags(mic_down, mic_flags);
    CGEventSetFlags(mic_rep, mic_flags);
    CGEventSetIntegerValueField(mic_rep, kCGKeyboardEventAutorepeat, 1);
    CGEventSetFlags(mic_up, mic_flags);
    CGEventSetFlags(mic_sh, mic_flags | kCGEventFlagMaskShift);
    CGEventSetFlags(tab_down, 0);
    CGEventSetFlags(a_down, 0);

    // Primary slot c7 armed with bare Mic (176): swallows down, repeat, and paired up (even after clear),
    // while still enqueueing the event for Hex and passing Shift+Mic, Tab, and A through.
    assert(hex_mac_hotkey_set_swallow_chords(hh, 0, 0, 0, 0, 0, 0, 0, slot_mic, 0, 0, 0, 0, 0, 0, 0) == 1u);
    uint64_t w0 = atomic_load(&h.w);
    assert(on_cg_event(NULL, kCGEventKeyDown, mic_down, &h) == NULL);
    assert(atomic_load(&h.w) == w0 + 1u);
    assert(h.ring[w0 & HK_RING_MASK].kind == 1u && h.ring[w0 & HK_RING_MASK].key_code == 176u);
    assert(on_cg_event(NULL, kCGEventKeyDown, mic_rep, &h) == NULL);
    assert(on_cg_event(NULL, kCGEventKeyDown, tab_down, &h) == tab_down);
    assert(on_cg_event(NULL, kCGEventKeyDown, a_down, &h) == a_down);
    assert(hex_mac_hotkey_set_swallow_chords(hh, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0) == 1u);
    assert(on_cg_event(NULL, kCGEventKeyUp, mic_up, &h) == NULL);      // paired up still swallowed
    assert(on_cg_event(NULL, kCGEventKeyUp, mic_up, &h) == mic_up);    // orphan up passes through

    // Shift+Mic passes through when only bare Mic is bound; legacy fn+Key176 also swallows.
    assert(hex_mac_hotkey_set_swallow_chords(hh, 0, 0, 0, 0, 0, 0, 0, slot_mic, 0, 0, 0, 0, 0, 0, 0) == 1u);
    assert(on_cg_event(NULL, kCGEventKeyDown, mic_sh, &h) == mic_sh);
    assert(hex_mac_hotkey_set_swallow_chords(hh, 0, 0, 0, 0, 0, 0, 0, slot_fn_mic, 0, 0, 0, 0, 0, 0, 0) == 1u);
    assert(on_cg_event(NULL, kCGEventKeyDown, mic_down, &h) == NULL);
    assert(on_cg_event(NULL, kCGEventKeyUp, mic_up, &h) == NULL);

    // Tap timeout clears chord_swallowed[2] so a stale 176 release is not swallowed.
    assert(on_cg_event(NULL, kCGEventKeyDown, mic_down, &h) == NULL);
    assert((h.chord_swallowed[2] & (1uLL << (176u & 63u))) != 0uLL);
    (void)on_cg_event(NULL, kCGEventTapDisabledByTimeout, mic_down, &h);
    assert(h.chord_swallowed[2] == 0uLL);
    assert(on_cg_event(NULL, kCGEventKeyUp, mic_up, &h) == mic_up);

    // Listen-only fallback (no Accessibility): passes Mic through while still recording it.
    h.active_tap = false;
    uint64_t w1 = atomic_load(&h.w);
    assert(on_cg_event(NULL, kCGEventKeyDown, mic_down, &h) == mic_down);
    assert(atomic_load(&h.w) == w1 + 1u);
    h.active_tap = true;
    assert(hex_mac_hotkey_set_swallow_chords(hh, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0) == 1u);

    CFRelease(mic_down);
    CFRelease(mic_rep);
    CFRelease(mic_up);
    CFRelease(mic_sh);
    CFRelease(tab_down);
    CFRelease(a_down);
    (void)take_wakes();

    // Smoke-test live TIS refresh on main thread and ensure special keys stay identity.
    hk_refresh_layout_main();
    assert(hk_translate_keycode(36, 0u) == 36u && hk_translate_keycode(48, 0u) == 48u);
    assert(hk_translate_keycode(49, 0u) == 49u && hk_translate_keycode(53, 0u) == 53u);
    assert(hk_translate_keycode(86, 0u) == 86u);
    atomic_store_explicit(&g_hk_layout_initialized, false, memory_order_release);
}

int main(void) {
    @autoreleasepool {
        test_hotkey_layout_and_picker_intercept();
        HexHotkey h;
        memset(&h, 0, sizeof(h));
        atomic_init(&h.wake_all, true);
        atomic_init(&h.w, 0);
        atomic_init(&h.r, 0);
        uint64_t hh = (uint64_t)(uintptr_t)&h;

        // Default wake_all=true wakes on every event.
        push_hk_event(&h, 1u, 0u, 0u);
        assert(take_wakes() == 1u);

        // Configure idle filter: Cmd(Any)+Shift(Any) bare chord, plus Cmd+Shift+V (key 9) and F5 (key 96).
        uint64_t bare_cmd_shift = 0x03uLL | 0xC0uLL | (1uLL << 25) | (1uLL << 28);
        assert(hex_mac_hotkey_set_wake_filter(hh, 0u, 1uLL << 9, 0u, 0u, 1uLL << (96 - 64), bare_cmd_shift) == 1u);

        // Ordinary typing, Shift+A, Cmd+C, mouse clicks, repeats, and key-ups do not wake UI while queued.
        push_hk_event(&h, 1u, 0u, 0u);         // 'a'
        push_hk_event(&h, 2u, 0u, 0u);         // 'a' up
        push_hk_event(&h, 3u, 56u, 1uLL << 6); // LShift alone
        push_hk_event(&h, 1u, 0u, 1uLL << 6);  // Shift+A
        push_hk_event(&h, 3u, 55u, 1uLL << 0); // LCmd alone
        push_hk_event(&h, 1u, 8u, 1uLL << 0);  // Cmd+C
        push_hk_event(&h, 1u, 9u, 0u);         // plain 'v' (needs modifier)
        push_hk_event(&h, 4u, 96u, 0u);        // F5 repeat
        push_hk_event(&h, 5u, 0u, 0u);         // mouse down
        push_hk_event(&h, 7u, 0u, 0u);         // mouse click
        assert(take_wakes() == 0u);
        assert(atomic_load(&h.w) == 11u);      // still queued, never dropped

        // Matching bare chord, mod+key, plain key, and aux/resync events wake immediately.
        push_hk_event(&h, 3u, 56u, (1uLL << 0) | (1uLL << 6)); // LCmd+LShift
        assert(take_wakes() == 1u);
        push_hk_event(&h, 1u, 9u, (1uLL << 0) | (1uLL << 6));  // Cmd+Shift+V
        assert(take_wakes() == 1u);
        push_hk_event(&h, 1u, 96u, 0u);                         // plain F5
        assert(take_wakes() == 1u);
        push_hk_event(&h, 8u, 1u, 0u);                          // CapsLock aux
        assert(take_wakes() == 1u);
        push_hk_event(&h, 9u, 0u, 0u);                          // Middle mouse aux
        assert(take_wakes() == 1u);
        push_hk_event(&h, 10u, 0u, 0u);                         // Tap resync
        assert(take_wakes() == 1u);

        // Ring half-full forces a wake even for unrelated keys.
        atomic_store(&h.r, 0u);
        atomic_store(&h.w, (HK_RING_CAP / 2u) - 1u);
        push_hk_event(&h, 1u, 0u, 0u);
        assert(take_wakes() == 1u);

        // Async cleanup v3 validation edge cases (no MLModel required).
        int32_t ids[2] = { 1, 2 };
        assert(hex_mac_cleanup_submit_v3(0u, 0u, ids, 2u) == 0u);
        assert(hex_mac_cleanup_submit_v3(1u, 0u, NULL, 2u) == 0u);
        assert(hex_mac_cleanup_submit_v3(1u, 0u, ids, 0u) == 0u);
        assert(hex_mac_cleanup_submit_v3(1u, 0u, ids, 513u) == 0u);
        assert(hex_mac_cleanup_submit_v3(1u, 1000000000uLL, ids, 2u) == 0u);
        assert(hex_mac_cleanup_job_state_v3(0u) == 2u);
        CleanupJob dummy_job;
        memset(&dummy_job, 0, sizeof(dummy_job));
        atomic_init(&dummy_job.state, 0u);
        atomic_init(&dummy_job.refcount, 1);
        uint64_t dummy_h = (uint64_t)(uintptr_t)&dummy_job;
        assert(hex_mac_cleanup_job_state_v3(dummy_h) == 0u);
        atomic_store_explicit(&dummy_job.state, 1u, memory_order_release);
        assert(hex_mac_cleanup_job_state_v3(dummy_h) == 1u);
        assert(atomic_load_explicit(&dummy_job.refcount, memory_order_acquire) == 1);

        // Idle-wake warm_v3: unloaded, missing path, fresh, idle dispatch, and 30s rate limit.
        assert(hex_mac_cleanup_warm_v3() == 0u);
        atomic_store_explicit(&g_cleanup_last_used_ns, 1000000000uLL, memory_order_release);
        atomic_store_explicit(&g_test_now_ns, 40000000000uLL, memory_order_release);
        assert(hex_mac_cleanup_warm_v3() == 0u); // no weight path cached
        pthread_mutex_lock(&g_cleanup_weight_mu);
        snprintf(g_cleanup_weight_path, sizeof(g_cleanup_weight_path), "/nonexistent/blood-hex/weight.bin");
        pthread_mutex_unlock(&g_cleanup_weight_mu);
        atomic_store_explicit(&g_test_now_ns, 20000000000uLL, memory_order_release);
        assert(hex_mac_cleanup_warm_v3() == 0u); // fresh (< 30s idle)
        atomic_store_explicit(&g_test_now_ns, 40000000000uLL, memory_order_release);
        assert(hex_mac_cleanup_warm_v3() == 1u); // idle (>= 30s) -> dispatched
        assert(hex_mac_cleanup_warm_v3() == 0u); // rate-limited immediately
        atomic_store_explicit(&g_test_now_ns, 69000000000uLL, memory_order_release);
        assert(hex_mac_cleanup_warm_v3() == 0u); // still within 30s cooldown
        atomic_store_explicit(&g_test_now_ns, 70000000000uLL, memory_order_release);
        assert(hex_mac_cleanup_warm_v3() == 1u); // cooldown expired
        pthread_mutex_lock(&g_cleanup_weight_mu);
        g_cleanup_weight_path[0] = '\0';
        pthread_mutex_unlock(&g_cleanup_weight_mu);
        atomic_store_explicit(&g_cleanup_last_used_ns, 0u, memory_order_release);
        atomic_store_explicit(&g_cleanup_last_warm_ns, 0u, memory_order_release);
        atomic_store_explicit(&g_test_now_ns, 1000000000uLL, memory_order_release);

        assert(hex_mac_cleanup_poll_v3(0u, NULL, 0u, NULL, 0u, NULL, 0u, NULL, 0u, NULL, 0u) == 2u);
        assert(hex_mac_cleanup_cancel_v3(0u) == 0u);
        assert(cleanup_bucket_index(16u) == 0 && cleanup_bucket_index(32u) == 1 && cleanup_bucket_index(512u) == 5 && cleanup_bucket_index(40u) == -1);

        // hex_mac_cleanup_poll validates out_handle/out_cap before clearing loader.model.
        {
            HexCleanupLoader *loader = [[HexCleanupLoader alloc] init];
            id sentinel = [[NSObject alloc] init];
            loader.model = sentinel;
            atomic_init(&loader->state, 1);
            uint64_t lh = (uint64_t)(uintptr_t)loader;
            uint64_t out_h = 0xdeadbeefuLL;
            assert(hex_mac_cleanup_poll(lh, NULL, 1u) == 2u);
            assert(loader.model == sentinel);
            assert(hex_mac_cleanup_poll(lh, &out_h, 0u) == 2u);
            assert(out_h == 0xdeadbeefuLL);
            assert(loader.model == sentinel);
            assert(hex_mac_cleanup_poll(0u, &out_h, 1u) == 2u);
            assert(out_h == 0u);
            assert(hex_mac_cleanup_poll(lh, &out_h, 1u) == 1u);
            assert(out_h == (uint64_t)(uintptr_t)sentinel);
            assert(loader.model == nil);
            (void)CFBridgingRelease((CFTypeRef)(uintptr_t)out_h);
            assert(hex_mac_cleanup_poll(lh, &out_h, 1u) == 2u);
            assert(out_h == 0u);
        }

        // hex_screen_rec_fit_size never lets minSide upscaling exceed max_h.
        {
            uint32_t w = 0, h = 0;
            hex_screen_rec_fit_size(10u, 200u, 100u, &w, &h);
            assert(w == 36u && h == 100u);
            hex_screen_rec_fit_size(10u, 50u, 100u, &w, &h);
            assert(w == 36u && h == 100u);
            hex_screen_rec_fit_size(10u, 49u, 100u, &w, &h);
            assert(w == 36u && h == 100u);
            hex_screen_rec_fit_size(10u, 200u, 101u, &w, &h);
            assert(w == 36u && h == 100u);
            hex_screen_rec_fit_size(20u, 40u, 100u, &w, &h);
            assert(w == 36u && h == 72u);
            hex_screen_rec_fit_size(200u, 10u, 100u, &w, &h);
            assert(w == 720u && h == 36u);
            hex_screen_rec_fit_size(200u, 10u, 20u, &w, &h);
            assert(w == 400u && h == 20u);
            hex_screen_rec_fit_size(100u, 100u, 20u, &w, &h);
            assert(w == 20u && h == 20u);
            hex_screen_rec_fit_size(100u, 100u, 1u, &w, &h);
            assert(w == 1u && h == 1u);
            hex_screen_rec_fit_size(1920u, 1080u, 720u, &w, &h);
            assert(w == 1280u && h == 720u);
            hex_screen_rec_fit_size(10u, 20u, 0u, &w, &h);
            assert(w == 36u && h == 72u);
            hex_screen_rec_fit_size(10000u, 10u, 0u, &w, &h);
            assert(w == 16384u && h == 36u);
            hex_screen_rec_fit_size(0u, 100u, 100u, &w, &h);
            assert(w == 0u && h == 0u);
            hex_screen_rec_fit_size(100u, 0u, 100u, &w, &h);
            assert(w == 0u && h == 0u);

            hex_screen_rec_cap_codec(5120u, 2880u, 0, &w, &h);
            assert(w == 3840u && h == 2160u);
            hex_screen_rec_cap_codec(2880u, 5120u, 0, &w, &h);
            assert(w == 2160u && h == 3840u);
            hex_screen_rec_cap_codec(5120u, 2880u, 1, &w, &h);
            assert(w == 5120u && h == 2880u);
            hex_screen_rec_cap_codec(10000u, 5000u, 1, &w, &h);
            assert(w <= 8192u && h <= 4320u && (w % 2u) == 0u && (h % 2u) == 0u && w >= 2u && h >= 2u);
            hex_screen_rec_cap_codec(1920u, 1080u, 0, &w, &h);
            assert(w == 1920u && h == 1080u);
            hex_screen_rec_cap_codec(0u, 1080u, 0, &w, &h);
            assert(w == 0u && h == 0u);
        }

        // hex_dsp ABI gate rejects missing/mismatched versions and missing symbols.
        {
            assert(!hex_dsp_check_abi(NULL, "missing.dylib"));
            assert(!hex_dsp_check_abi(fake_hex_dsp_abi_bad, "stale.dylib"));
            assert(hex_dsp_check_abi(fake_hex_dsp_abi_ok, "good.dylib"));
            assert(hex_dsp_sym_with(RTLD_SELF, "hex_dsp_missing_symbol_probe", "self", NULL) == NULL);
            const HexDspDlOps ops = { .open = fake_dl_open, .sym = fake_dl_sym, .close = fake_dl_close };
            HexDspTable tbl;
            void *dl_out = NULL;
            // Auto-discovery skips missing, missing-ABI (real libSystem), bad-ABI, and incomplete candidates.
            const char *mixed[] = { "missing.dylib", "/usr/lib/libSystem.B.dylib", "bad-abi.dylib", "partial.dylib", "good.dylib" };
            g_fake_dl_opens = 0;
            g_fake_dl_closes = 0;
            assert(hex_dsp_load_from_candidates(mixed, 5u, false, &ops, &tbl, &dl_out));
            assert(dl_out == &g_fake_dl_handles[3] && tbl.mel_open_options != NULL && g_fake_dl_opens == 5 && g_fake_dl_closes == 3);
            // fail_closed stops at the first candidate (missing, bad-ABI, or incomplete) without trying fallbacks.
            const char *fc_miss[] = { "missing.dylib", "good.dylib" };
            g_fake_dl_opens = 0;
            g_fake_dl_closes = 0;
            assert(!hex_dsp_load_from_candidates(fc_miss, 2u, true, &ops, &tbl, &dl_out));
            assert(dl_out == NULL && tbl.mel_open_options == NULL && g_fake_dl_opens == 1 && g_fake_dl_closes == 0);
            const char *fc_sys[] = { "/usr/lib/libSystem.B.dylib", "good.dylib" };
            g_fake_dl_opens = 0;
            g_fake_dl_closes = 0;
            assert(!hex_dsp_load_from_candidates(fc_sys, 2u, true, &ops, &tbl, &dl_out));
            assert(dl_out == NULL && tbl.mel_open_options == NULL && g_fake_dl_opens == 1 && g_fake_dl_closes == 1);
            const char *fc_part[] = { "partial.dylib", "good.dylib" };
            g_fake_dl_opens = 0;
            g_fake_dl_closes = 0;
            assert(!hex_dsp_load_from_candidates(fc_part, 2u, true, &ops, &tbl, &dl_out));
            assert(dl_out == NULL && tbl.mel_open_options == NULL && g_fake_dl_opens == 1 && g_fake_dl_closes == 1);
            const char *prev = getenv("BLOOD_HEX_DSP_DYLIB");
            NSString *saved = prev ? [NSString stringWithUTF8String:prev] : nil;
            setenv("BLOOD_HEX_DSP_DYLIB", "/nonexistent/hex_dsp.dylib", 1);
            assert(!load_hex_dsp_dylib());
            setenv("BLOOD_HEX_DSP_DYLIB", "/usr/lib/libSystem.B.dylib", 1);
            assert(!load_hex_dsp_dylib());
            assert(g_dsp.mel_open_options == NULL);
            blood_parakeet_install_hooks();
            assert(!g_test_mel_hook_installed);
            if (saved) setenv("BLOOD_HEX_DSP_DYLIB", saved.UTF8String, 1);
            else unsetenv("BLOOD_HEX_DSP_DYLIB");
        }

        // Synthetic keystrokes (Cmd+V, Cmd+Z, Return) post at kCGSessionEventTap (#4849, still
        // reaching nonactivating NSPanels for #4583), while the 0x44 chord-breaker stays at
        // kCGHIDEventTap. Both carry HEX_SYNTHETIC_EVENT_TAG and bypass on_cg_event queueing.
        {
            g_test_ax_trusted = true;
            g_test_posted_n = 0;
            assert(hex_mac_send_undo() == 1u);
            assert(g_test_posted_n == 2u);
            for (size_t i = 0; i < 2u; i++) {
                assert(g_test_posted_loc[i] == kCGSessionEventTap);
                assert(g_test_posted_tag[i] == HEX_SYNTHETIC_EVENT_TAG);
                assert(g_test_posted_kc[i] == 6);
                assert((g_test_posted_flags[i] & kCGEventFlagMaskCommand) != 0);
            }
            g_test_posted_n = 0;
            assert(hex_mac_hotkey_post_chord_breaker(0u) == 1u);
            assert(g_test_posted_n == 2u);
            for (size_t i = 0; i < 2u; i++) {
                assert(g_test_posted_loc[i] == kCGHIDEventTap);
                assert(g_test_posted_tag[i] == HEX_SYNTHETIC_EVENT_TAG);
                assert(g_test_posted_kc[i] == HK_KEY_CHORD_BREAKER);
            }
            g_test_ax_trusted = false;

            HexHotkey sh;
            memset(&sh, 0, sizeof(sh));
            sh.active_tap = true;
            atomic_init(&sh.wake_all, true);
            uint64_t shh = (uint64_t)(uintptr_t)&sh;
            // Arm a swallow chord matching Cmd+V (keycode 9, Cmd=Any) to prove tagged events bypass it.
            uint64_t cmd_v_slot = (9uLL << 32) | (1uLL << 31) | 0x03uLL | (1uLL << 25);
            assert(hk_chord_matches(9u, pack_cg_mods(kCGEventFlagMaskCommand), cmd_v_slot));
            assert(hex_mac_hotkey_set_swallow_chords(shh, 0, 0, 0, 0, 0, 0, 0, cmd_v_slot, 0, 0, 0, 0, 0, 0, 0) == 1u);
            (void)take_wakes();
            const CGKeyCode kcs[3] = { 9, 6, 36 };
            const CGEventFlags fls[3] = { kCGEventFlagMaskCommand, kCGEventFlagMaskCommand, 0 };
            for (int i = 0; i < 3; i++) {
                CGEventRef dn = CGEventCreateKeyboardEvent(NULL, kcs[i], true);
                CGEventRef up = CGEventCreateKeyboardEvent(NULL, kcs[i], false);
                CGEventSetFlags(dn, fls[i]);
                CGEventSetFlags(up, fls[i]);
                CGEventSetIntegerValueField(dn, kCGEventSourceUserData, HEX_SYNTHETIC_EVENT_TAG);
                CGEventSetIntegerValueField(up, kCGEventSourceUserData, HEX_SYNTHETIC_EVENT_TAG);
                assert(on_cg_event(NULL, kCGEventKeyDown, dn, &sh) == dn);
                assert(on_cg_event(NULL, kCGEventKeyUp, up, &sh) == up);
                CFRelease(dn);
                CFRelease(up);
            }
            assert(atomic_load(&sh.w) == 0u);
            assert(take_wakes() == 0u);
        }

        run_audio_route_tests();
    }
    printf("ok: perf_host_tests (ASan + UBSan)\n");
    return 0;
}
