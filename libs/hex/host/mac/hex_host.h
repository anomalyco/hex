#ifndef HEX_HOST_H
#define HEX_HOST_H

#include <stdint.h>

// Magic kCGEventSourceUserData marker stamped on every synthetic event posted by Blood Hex
// (Cmd+V paste, Return, Cmd+Z undo, paced typing, and 0x44 chord-breaker) so the CGEventTap
// ignores our own synthetic input. Keystrokes (Cmd+V, Return, Cmd+Z, paced typing) are posted at
// kCGSessionEventTap so they reach keyboard-focused nonactivating NSPanels (#4583) without
// entering the global HID stream and leaking Command into a simultaneous click (#4849); only the
// 0x44 chord-breaker stays at kCGHIDEventTap.
#define HEX_SYNTHETIC_EVENT_TAG 0x42484558LL

// Truncates `len` to `<= cap` without splitting a UTF-8 multibyte codepoint sequence.
static inline uint64_t hex_utf8_safe_prefix(const char *s, uint64_t len, uint64_t cap) {
    if (!s || len == 0 || cap == 0) return 0;
    if (len <= cap) return len;
    uint64_t n = cap;
    while (n > 0 && ((uint8_t)s[n] & 0xC0u) == 0x80u) {
        n--;
    }
    return n;
}

// ---- ASR (anomalyco/transcribe.cpp, single dedicated worker thread per model) ----
#define HEX_ASR_RES_STREAM_PARTIAL 1u
#define HEX_ASR_RES_STREAM_FINAL   2u
#define HEX_ASR_RES_OFFLINE_FINAL  3u
#define HEX_ASR_RES_STREAM_ERROR   4u
#define HEX_ASR_RES_OFFLINE_ERROR  5u
#define HEX_ASR_RES_MODEL_READY    6u
#define HEX_ASR_RES_MODEL_ERROR    7u

#define HEX_ASR_STATE_LOADING 0u
#define HEX_ASR_STATE_READY   1u
#define HEX_ASR_STATE_FAILED  2u

#define HEX_ASR_DEVICE_CPU    0u
#define HEX_ASR_DEVICE_GPU    1u
#define HEX_ASR_DEVICE_AUTO   2u

void     hex_asr_init_logging(uint64_t verbose);
// use_gpu: 0 = CPU, 1 = GPU without one-shot CPU retry on repeated backend error
// (existing non-Apple load-time CPU fallback in asr_shim.c still applies),
// 2 = GPU with one-shot CPU retry on repeated backend error.
uint64_t hex_asr_load_model(const uint8_t *path, uint64_t path_len, uint64_t use_gpu, uint64_t n_threads);
uint64_t hex_asr_load_model_async(const uint8_t *path, uint64_t path_len, uint64_t use_gpu, uint64_t n_threads);
uint64_t hex_asr_is_ready(uint64_t handle);
uint64_t hex_asr_supports_streaming(uint64_t handle);
uint64_t hex_asr_get_caps(uint64_t handle, uint64_t *out_words, uint64_t cap);
uint64_t hex_asr_set_language(uint64_t handle, const uint8_t *lang, uint64_t lang_len);
uint64_t hex_asr_set_vocabulary(uint64_t handle, const uint8_t *tsv, uint64_t tsv_len);
uint64_t hex_asr_free_model(uint64_t handle);
int64_t  hex_asr_run_offline(uint64_t handle, const float *pcm, uint64_t n_samples, uint8_t *out, uint64_t out_cap);
uint64_t hex_asr_stream_begin(uint64_t handle);
int64_t  hex_asr_stream_feed(uint64_t handle, const float *pcm, uint64_t n_samples, uint8_t *out, uint64_t out_cap);
int64_t  hex_asr_stream_finalize(uint64_t handle, uint8_t *out, uint64_t out_cap);
uint64_t hex_asr_stream_reset(uint64_t handle);
uint64_t hex_asr_submit_offline(uint64_t handle, uint64_t job_id, const float *pcm, uint64_t n_samples);
uint64_t hex_asr_submit_offline_timed(uint64_t handle, uint64_t job_id, const float *pcm, uint64_t n_samples);
uint64_t hex_asr_submit_stream_begin(uint64_t handle, uint64_t job_id);
uint64_t hex_asr_submit_stream_feed(uint64_t handle, uint64_t job_id, const float *pcm, uint64_t n_samples);
uint64_t hex_asr_submit_stream_finalize(uint64_t handle, uint64_t job_id);
uint64_t hex_asr_cancel_stream(uint64_t handle, uint64_t job_id);
uint64_t hex_asr_cancel(uint64_t handle, uint64_t job_id);
// Returns bytes copied >= 0, -1 if empty, or -2 if out_cap < meta_out[3] (result kept queued).
// meta: job, kind, decode_us, byte count, optional publication-to-dequeue us.
int64_t  hex_asr_poll_result(uint64_t handle, uint64_t *meta_out, uint64_t meta_cap, uint8_t *out, uint64_t out_cap);
// Takes the tagged TSV (`K`/`S`/`W`) timing sidecar for a just-polled timed offline job.
// Returns bytes copied (>0, consumes), 0 when absent, or -(required_bytes) when out_cap is too small.
int64_t  hex_asr_take_timings(uint64_t handle, uint64_t job_id, uint8_t *out, uint64_t out_cap);
uint64_t hex_asr_last_error(uint8_t *out, uint64_t out_cap);
// Stops remaining ASR workers and drains the async model-retire thread (idempotent).
void     hex_asr_shutdown(void);

// ---- CoreAudio capture (AUHAL -> mono downmix + finite scrub -> lock-free SPSC ring) ----
uint64_t hex_mac_mic_auth_status(void);
uint64_t hex_mac_mic_request_auth(void);
uint64_t hex_mac_audio_open(void);
uint64_t hex_mac_audio_open_device(const uint8_t *uid, uint64_t uid_len);
uint64_t hex_mac_audio_list_inputs(uint8_t *out, uint64_t out_cap);
uint64_t hex_mac_audio_close(uint64_t handle);
uint64_t hex_mac_audio_sample_rate(uint64_t handle);
uint64_t hex_mac_audio_channels(uint64_t handle);
uint64_t hex_mac_audio_drain(uint64_t handle, float *out, uint64_t out_cap);
uint64_t hex_mac_audio_dropped(uint64_t handle);
uint64_t hex_mac_audio_route_dirty(uint64_t handle);
uint64_t hex_mac_audio_route_gen(void);

// ---- CoreAudio PCM output player + HAL output volume/mute/running + media key ----
uint64_t hex_mac_play_pcm_f32(const float *pcm, uint64_t n_frames, uint64_t sample_rate);
uint64_t hex_mac_play_stop(void);
uint64_t hex_mac_play_is_active(void);
uint64_t hex_mac_play_cursor_frames(void);
float    hex_mac_output_get_volume(void);
uint64_t hex_mac_output_set_volume(float scalar);
uint64_t hex_mac_output_ramp_volume(float target, uint64_t duration_ms);
int64_t  hex_mac_output_get_muted(void);
uint64_t hex_mac_muffle_start(void);
uint64_t hex_mac_muffle_stop(void);
uint64_t hex_mac_muffle_teardown(void);
uint64_t hex_mac_output_set_muted(uint64_t muted);
uint64_t hex_mac_output_is_running_somewhere(void);
uint64_t hex_mac_media_send_play_pause(void);
uint64_t hex_mac_media_pause(void);
uint64_t hex_mac_media_resume(void);

// ---- CGEventTap hotkey listener (active w/ listen-only fallback) ----
// Packed into 4 u64 words per event: [kind, key_code, mod_bits, t_ns].
// kind: 1=KeyDown, 2=KeyUp, 3=FlagsChanged, 4=KeyDown(repeat), 5=PointerDown, 6=Drag, 7=Click, 8=CapsLock, 9=MiddleMouse, 10=Reset
uint64_t hex_mac_hotkey_trusted(void);
uint64_t hex_mac_hotkey_listen_access(void);
uint64_t hex_mac_hotkey_is_active(uint64_t handle);
uint64_t hex_mac_hotkey_has_key_events(uint64_t handle);
uint64_t hex_mac_hotkey_start(void);
uint64_t hex_mac_hotkey_stop(uint64_t handle);
uint64_t hex_mac_hotkey_set_active(uint64_t handle, uint64_t active);
uint64_t hex_mac_hotkey_set_aux_triggers(uint64_t handle, uint64_t caps_on, uint64_t middle_on);
uint64_t hex_mac_hotkey_set_wake_filter(
    uint64_t handle, uint64_t wake_all,
    uint64_t mod_keys_lo, uint64_t mod_keys_hi,
    uint64_t plain_keys_lo, uint64_t plain_keys_hi,
    uint64_t bare_mod_spec
);
uint64_t hex_mac_hotkey_set_swallow_chords(
    uint64_t handle,
    uint64_t c0, uint64_t c1, uint64_t c2, uint64_t c3, uint64_t c4, uint64_t c5, uint64_t c6, uint64_t c7,
    uint64_t c8, uint64_t c9, uint64_t c10, uint64_t c11, uint64_t c12, uint64_t c13, uint64_t c14
);
uint64_t hex_mac_hotkey_reset_caps_lock(uint64_t handle);
uint64_t hex_mac_hotkey_post_chord_breaker(uint64_t mod_bits);
uint64_t hex_mac_hotkey_poll(uint64_t handle, uint64_t *out_words, uint64_t word_cap);
uint64_t hex_mac_hotkey_secure_input_active(void);
typedef uint64_t (*hex_mac_key_intercept_fn)(uint64_t kind, uint64_t key_code, uint64_t mods, uint64_t active_tap);
void hex_mac_hotkey_set_picker_intercept(hex_mac_key_intercept_fn fn);

// ---- Multi-type NSPasteboard snapshot/restore + layout-aware Cmd+V + frontmost app ----
uint64_t hex_mac_ax_trusted(void);
uint64_t hex_mac_ax_caret_prefetch(uint32_t mask);
uint64_t hex_mac_ax_caret_prefix(uint8_t *out, uint64_t cap);
uint64_t hex_mac_ax_screen_context(uint8_t *out, uint64_t cap);
uint64_t hex_mac_ax_url_prefetch(void);
uint64_t hex_mac_ax_url_read(uint64_t token, uint8_t *out, uint64_t cap);
uint64_t hex_mac_ax_title_prefetch(void);
uint64_t hex_mac_ax_title_read(uint64_t token, uint8_t *out, uint64_t cap);
uint64_t hex_mac_ax_correction_prefetch(void);
int64_t  hex_mac_ax_correction_poll(uint8_t *out, uint64_t cap);
uint64_t hex_mac_ax_click_begin(void);
int64_t hex_mac_ax_click_poll(uint64_t ticket);
uint64_t hex_mac_bundle_resources_dir(uint8_t *out, uint64_t cap);
uint64_t hex_mac_bundle_short_version(uint8_t *out, uint64_t cap);
uint64_t hex_mac_bundle_id(uint8_t *out, uint64_t cap);
uint64_t hex_mac_bundle_path(uint8_t *out, uint64_t cap);
uint64_t hex_mac_bundle_executable_path(uint8_t *out, uint64_t cap);
uint64_t hex_mac_bundle_replaceable(const uint8_t *path, uint64_t len);
uint64_t hex_mac_relaunch_bundle(const uint8_t *path, uint64_t len);
uint64_t hex_mac_updater_fetch(const uint8_t *url, uint64_t url_len, const uint8_t *user_agent, uint64_t ua_len, const uint8_t *dst_path, uint64_t dst_len, uint64_t max_bytes, uint64_t timeout_s);
int64_t hex_mac_updater_stage(const uint8_t *zip_path, uint64_t zip_len, const uint8_t *install_dir, uint64_t dir_len, const uint8_t *sha256_hex, uint64_t sha_len, uint64_t expected_size, const uint8_t *expected_ver, uint64_t ver_len, uint8_t *out, uint64_t out_cap);
int64_t hex_mac_updater_apply(const uint8_t *stage_dir, uint64_t stage_len, const uint8_t *install_dir, uint64_t dir_len, uint8_t *out, uint64_t out_cap);
uint64_t hex_mac_updater_discard(const uint8_t *stage_dir, uint64_t stage_len);
uint64_t hex_mac_updater_cleanup(const uint8_t *install_dir, uint64_t dir_len);
int64_t  hex_mac_pb_change_count(void);
uint64_t hex_mac_pb_snapshot(void);
uint64_t hex_mac_pb_restore(uint64_t snap_handle);
uint64_t hex_mac_pb_drop(uint64_t snap_handle);
uint64_t hex_mac_pb_write_text(const uint8_t *utf8, uint64_t len);
uint64_t hex_mac_pb_write_user_text(const uint8_t *utf8, uint64_t len);
uint64_t hex_mac_send_cmd_v(void);
uint64_t hex_mac_send_undo(void);
uint64_t hex_mac_send_return(void);
uint64_t hex_mac_frontmost_app(uint8_t *bundle_out, uint64_t bundle_cap, int64_t *pid_out, uint64_t pid_cap);
uint64_t hex_mac_frontmost_app_name(uint8_t *out, uint64_t out_cap);
uint64_t hex_mac_activate_bundle(const uint8_t *bundle, uint64_t bundle_len);
uint64_t hex_mac_pb_read_text(uint8_t *out, uint64_t out_cap);
// System Settings privacy pane deep-links (0=Mic, 1=Accessibility, 2=InputMonitoring, 3=site, 4=ScreenCapture, 5=Calendars).
uint64_t hex_mac_open_settings_pane(uint64_t kind);
// Launch at Login via SMAppService (status: 0=off, 1=enabled, 2=requires_approval, 3=unavailable).
uint64_t hex_mac_login_item_status(void);
uint64_t hex_mac_login_item_set(uint64_t enable);
// Offloads atomic file writes (archived dictation WAVs) onto a private serial background queue.
uint64_t hex_mac_write_file_async(const uint8_t *path, uint64_t path_len, const uint8_t *bytes, uint64_t len);

// ---- NSStatusBar menu bar item (SF Symbol "waveform", never sparkles) ----
// Command tags: see MENU_TAG_* in src/status_menu.blood (1-31 plus dynamic bases 1000/2000/2999/3000/4000/5000-5215).
uint64_t hex_mac_status_open(void);
uint64_t hex_mac_icon_rgba(const uint8_t *name, uint64_t len, uint64_t side, uint8_t *out, uint64_t cap);
uint64_t hex_mac_status_set_icon(uint64_t handle, const uint8_t *name, uint64_t len);
uint64_t hex_mac_status_set_mode(uint64_t handle, uint64_t mode);
uint64_t hex_mac_status_set_visible(uint64_t handle, uint64_t visible);
uint64_t hex_mac_status_set_title(uint64_t handle, const uint8_t *title, uint64_t len);
uint64_t hex_mac_status_set_menu(uint64_t handle, const uint8_t *spec, uint64_t len);
uint64_t hex_mac_status_poll(uint64_t handle);
uint64_t hex_mac_status_close(uint64_t handle);
uint64_t hex_mac_hud_set_alpha(float alpha);
uint64_t hex_mac_hud_set_glass_pills(
    float px, float py, float pw, float ph, float pr, float pa,
    float cx, float cy, float cw, float ch, float cr, float ca);
uint64_t hex_mac_hud_poll_hover(
    float hx, float hy, float hw, float hh, float end_width, uint64_t interactive, float *out_xy, uint64_t cap);
// 0=regular(smoked 0.22), 1=clear(0.12), 2=smoked(clear 0.34), 3=pure(regular nil), 4=crystal(clear nil)
uint64_t hex_mac_hud_set_glass_style(uint64_t preset);
uint64_t hex_mac_hud_set_glass_slot(
    uint64_t slot, float x, float y, float w, float h, float r, float a,
    uint64_t style_val, float tint_alpha, float border_w, float border_a, float inset_pt, float inset_a, uint64_t border_rgb);

// ---- CoreML CPU-only Cleanup v3 neural tagger (5-head ModernBERT int8) ----
uint64_t hex_mac_cleanup_open(const uint8_t *folder, uint64_t folder_len);
uint64_t hex_mac_cleanup_open_async(const uint8_t *folder, uint64_t folder_len);
uint64_t hex_mac_cleanup_poll(uint64_t loader, uint64_t *out_handle, uint64_t out_cap);
uint64_t hex_mac_cleanup_loader_close(uint64_t loader);
uint64_t hex_mac_cleanup_run_v3_until(
    uint64_t handle,
    uint64_t deadline_ns,
    const int32_t *ids, uint64_t len,
    float *action, uint64_t action_cap,
    float *left, uint64_t left_cap,
    float *right, uint64_t right_cap,
    float *casing, uint64_t casing_cap,
    float *span, uint64_t span_cap
);
uint64_t hex_mac_cleanup_submit_v3(uint64_t handle, uint64_t deadline_ns, const int32_t *ids, uint64_t len);
uint64_t hex_mac_cleanup_job_state_v3(uint64_t job_handle);
uint64_t hex_mac_cleanup_poll_v3(
    uint64_t job_handle,
    float *action, uint64_t action_cap,
    float *left, uint64_t left_cap,
    float *right, uint64_t right_cap,
    float *casing, uint64_t casing_cap,
    float *span, uint64_t span_cap
);
uint64_t hex_mac_cleanup_cancel_v3(uint64_t job_handle);
uint64_t hex_mac_cleanup_warm_v3(void);
uint64_t hex_mac_cleanup_close(uint64_t handle);
uint64_t hex_mac_cleanup_last_error(uint8_t *out, uint64_t cap);

// ---- Meetings: passive CoreAudio Process Tap, active mic process query, Trash & Finder reveal ----
uint64_t hex_mac_sys_audio_auth(void);
uint64_t hex_mac_sys_audio_open(void);
uint64_t hex_mac_sys_audio_sample_rate(uint64_t handle);
uint64_t hex_mac_sys_audio_drain(uint64_t handle, float *out, uint64_t out_cap);
uint64_t hex_mac_sys_audio_dropped(uint64_t handle);
uint64_t hex_mac_sys_audio_close(uint64_t handle);
uint64_t hex_mac_active_mic_apps(uint8_t *out, uint64_t out_cap);
uint64_t hex_mac_browser_call_pages(const uint8_t *bundle, uint64_t bundle_len, uint8_t *out, uint64_t out_cap);
uint64_t hex_mac_slack_speakers_start(void);
uint64_t hex_mac_slack_speakers_stop(void);
uint64_t hex_mac_slack_speakers_poll(uint8_t *out, uint64_t out_cap);
uint64_t hex_mac_trash_path(const uint8_t *path, uint64_t path_len);
uint64_t hex_mac_reveal_path(const uint8_t *path, uint64_t path_len, uint64_t select_file);
uint64_t hex_mac_audio_decode_to_wav16k(const uint8_t *in_path, uint64_t in_len, const uint8_t *out_path, uint64_t out_len);

// ---- Calendar (EventKit) & floating meeting capsule ----
uint64_t hex_mac_calendar_auth(void);
uint64_t hex_mac_calendar_request_access(void);
uint64_t hex_mac_calendar_change_count(void);
uint64_t hex_mac_calendar_events(int64_t from_ms, int64_t to_ms, uint8_t *out, uint64_t out_cap);
uint64_t hex_mac_open_url(const uint8_t *url, uint64_t len);
uint64_t hex_mac_meeting_capsule_update(uint64_t kind, uint64_t corner, uint64_t flags, uint64_t elapsed_sec, uint64_t countdown_sec, float level, const uint8_t *title, uint64_t title_len, const uint8_t *subtitle, uint64_t subtitle_len, const uint8_t *url, uint64_t url_len);
uint64_t hex_mac_meeting_capsule_levels(float mic, float sys);
uint64_t hex_mac_meeting_capsule_poll(void);
uint64_t hex_mac_meeting_capsule_close(void);

// ---- Screenshots, Vision OCR, screen recording, interactive picker & thumbnail stack ----
uint64_t hex_mac_screen_cap_auth(void);
uint64_t hex_mac_screen_cap_request_auth(void);
uint64_t hex_mac_screen_list_windows(uint8_t *out, uint64_t out_cap);
uint64_t hex_mac_screen_capture_png(uint64_t mode, uint64_t display_or_wid, double x, double y, double w, double h, uint64_t format_jpeg, uint64_t jpeg_quality, uint64_t scale_1x, uint64_t copy_clip, const uint8_t *out_path, uint64_t out_len);
uint64_t hex_mac_screen_capture_set_style(uint64_t hide_desktop_icons, uint64_t window_wallpaper, uint64_t window_padding, uint64_t window_shadow);
uint64_t hex_mac_screen_ocr_area(uint64_t display_or_wid, double x, double y, double w, double h, uint8_t *out, uint64_t out_cap, uint64_t *status_out, uint64_t status_cap);
uint64_t hex_mac_screen_ocr_start(uint64_t display_or_wid, double x, double y, double w, double h);
uint64_t hex_mac_image_ocr_start(const uint8_t *path, uint64_t path_len);
uint64_t hex_mac_screen_ocr_poll(uint64_t job_id, uint8_t *out, uint64_t out_cap, uint64_t *status_out, uint64_t status_cap);
uint64_t hex_mac_screen_ocr_cancel(uint64_t job_id);
uint64_t hex_mac_screen_ocr_prewarm(void);
uint64_t hex_mac_screen_ocr_is_cold(void);
uint64_t hex_mac_pb_write_file(const uint8_t *path, uint64_t len);
// freeze_screen is a bitmask: bit 0 (1) = freeze screen, bit 1 (2) = hide toolbar (direct capture).
uint64_t hex_mac_picker_open(uint64_t initial_mode, uint64_t rec_mic, uint64_t rec_sys, uint64_t freeze_screen);
uint64_t hex_mac_picker_close(void);
uint64_t hex_mac_picker_poll(uint64_t *out_words, uint64_t words_cap, double *out_rect, uint64_t rect_cap);
uint64_t hex_mac_picker_set_options(uint64_t timer_seconds, uint64_t flags, uint64_t pos_kind, double pos_x, double pos_y);
uint64_t hex_mac_picker_poll_options(uint64_t *out_words, uint64_t words_cap, double *out_pos, uint64_t pos_cap);
// ---- Opt-in macOS screenshot shortcut replacement (com.apple.symbolichotkeys, macOS-only) ----
uint64_t hex_mac_sym_hotkeys_available(void);
uint64_t hex_mac_sym_hotkeys_replace(const uint8_t *backup_path, uint64_t backup_len, const uint8_t *hex_before, uint64_t hex_len);
uint64_t hex_mac_sym_hotkeys_read_backup(const uint8_t *backup_path, uint64_t backup_len, uint8_t *out_hex_before, uint64_t out_cap);
uint64_t hex_mac_sym_hotkeys_restore(const uint8_t *backup_path, uint64_t backup_len);
uint64_t hex_mac_screen_rec_start(uint64_t mode, uint64_t display_or_wid, double x, double y, double w, double h, uint64_t fps, uint64_t codec_hevc, uint64_t max_height, uint64_t scale_1x, uint64_t cap_system_audio, uint64_t cap_mic, const uint8_t *out_path, uint64_t out_len);
uint64_t hex_mac_screen_rec_pause(uint64_t paused);
uint64_t hex_mac_screen_rec_set_audio_mute(uint64_t mic_muted, uint64_t sys_muted);
uint64_t hex_mac_screen_rec_set_effects_flags(uint64_t flags);
uint64_t hex_mac_screen_rec_stop(uint64_t cancel);
uint64_t hex_mac_screen_rec_status(void);
uint64_t hex_mac_screen_rec_elapsed_ms(void);
uint64_t hex_mac_screen_rec_last_error(uint8_t *out, uint64_t cap);
uint64_t hex_mac_screen_rec_levels(float *out, uint64_t cap);
uint64_t hex_mac_screen_rec_set_mic_uid(const uint8_t *uid, uint64_t len);
uint64_t hex_mac_screen_rec_set_quality(uint64_t quality);
uint64_t hex_mac_screen_rec_video_offset_ms(void);
uint64_t hex_mac_cursor_display_rect(uint64_t *out_did, uint64_t did_cap, double *out_xywh, uint64_t rect_cap);
uint64_t hex_mac_display_rect(uint64_t did, double *out_xywh, uint64_t rect_cap);
uint64_t hex_mac_thumb_push(const uint8_t *path, uint64_t path_len, uint64_t kind, uint64_t corner);
uint64_t hex_mac_thumb_poll(uint64_t *out_action, uint64_t action_cap, uint8_t *out_path, uint64_t out_cap);
uint64_t hex_mac_thumb_clear(void);
uint64_t hex_mac_thumb_dismiss(const uint8_t *path, uint64_t path_len);
uint64_t hex_mac_thumb_set_auto_close(uint64_t enabled);
uint64_t hex_mac_thumb_set_confirm_delete(uint64_t enabled);
uint64_t hex_mac_thumb_resolve_delete(const uint8_t *path, uint64_t path_len, uint64_t deleted);
uint64_t hex_mac_thumb_set_stack_order(uint64_t order);
uint64_t hex_mac_thumb_show_hint(const uint8_t *text, uint64_t text_len);
uint64_t hex_mac_thumb_set_display(uint64_t did);
uint64_t hex_mac_thumb_set_editor_open(const uint8_t *path, uint64_t path_len, uint64_t open);
uint64_t hex_mac_overlays_set_show_in_recordings(uint64_t show);
uint64_t hex_mac_pin_open(const uint8_t *path, uint64_t path_len);
uint64_t hex_mac_pin_poll(uint64_t *out_action, uint64_t action_cap, uint8_t *out_path, uint64_t out_cap);
uint64_t hex_mac_pin_close_all(void);
uint64_t hex_mac_rec_hud_update(uint64_t kind, uint64_t mode, uint64_t flags, uint64_t elapsed_ms, uint64_t fps, uint64_t max_height, float mic_level, float sys_level, const uint8_t *meta_tsv, uint64_t meta_len);
uint64_t hex_mac_rec_hud_poll(uint64_t *out_words, uint64_t cap);
uint64_t hex_mac_rec_hud_set_rect(double x, double y, double w, double h);
uint64_t hex_mac_rec_hud_get_rect(double *out_xywh, uint64_t cap);
uint64_t hex_mac_rec_hud_set_display(uint64_t did);
uint64_t hex_mac_rec_hud_close(void);

// ---- Hex Annotation overlay & CoreGraphics/AVFoundation media renderer ----
uint64_t hex_mac_annot_overlay_open(double x, double y, double w, double h, uint64_t start_passthrough);
uint64_t hex_mac_annot_overlay_update(uint64_t elapsed_ms, float mic_level);
uint64_t hex_mac_annot_overlay_poll_action(void);
uint64_t hex_mac_annot_overlay_drain_strokes_tsv(uint8_t *out, uint64_t out_cap);
uint64_t hex_mac_annot_overlay_set_hold_draw(uint64_t active);
uint64_t hex_mac_annot_capsule_set_result(uint64_t kind, const uint8_t *title, uint64_t title_len, const uint8_t *detail, uint64_t detail_len, const uint8_t *thumb_path, uint64_t thumb_len, const uint8_t *sessions_tsv, uint64_t sessions_len);
uint64_t hex_mac_annot_overlay_close(void);
uint64_t hex_mac_annot_extract_frame(const uint8_t *video_path, uint64_t vp_len, uint64_t seek_ms, uint64_t max_width, const uint8_t *out_png, uint64_t op_len);
uint64_t hex_mac_annot_render_frame(const uint8_t *clean_png, uint64_t cp_len, const uint8_t *out_png, uint64_t op_len, double crop_x0, double crop_y0, double crop_x1, double crop_y1, const uint8_t *strokes_tsv, uint64_t st_len, const uint8_t *badges_tsv, uint64_t bg_len);
uint64_t hex_mac_annot_render_contact_sheet(uint64_t width, uint64_t height, const uint8_t *cells_tsv, uint64_t ct_len, const uint8_t *title, uint64_t title_len, const uint8_t *out_png, uint64_t op_len);
// Async native-resolution batch export (extract -> crop -> scale -> draw -> PNG + in-memory sheet).
// poll: 0 pending, >0 bytes written (out[0]=sheet_ok, out[1..n]=frame_ok, consumes slot), -1 unknown/cancelled, -2 out_cap too small.
// cancel mode: 0 keep until poll observes exit, 1 wait and reclaim, 2 detach and auto-reclaim.
uint64_t hex_mac_annot_batch_submit(const uint8_t *video_path, uint64_t vp_len, const uint8_t *spec_tsv, uint64_t spec_len, const uint8_t *sheet_png, uint64_t sp_len, const uint8_t *title, uint64_t title_len);
int64_t  hex_mac_annot_batch_poll(uint64_t token, uint8_t *out, uint64_t out_cap);
uint64_t hex_mac_annot_batch_cancel(uint64_t token, uint64_t mode);

// ---- POSIX file & randomness helpers ----
uint64_t hex_mac_file_stat_dev_ino(const uint8_t *path, uint64_t path_len, uint64_t *out_words, uint64_t cap);
uint64_t hex_mac_chmod_private(const uint8_t *path, uint64_t path_len, uint64_t is_dir);
uint64_t hex_mac_redirect_stderr_if_null(const uint8_t *path, uint64_t path_len);
uint64_t hex_mac_realpath(const uint8_t *path, uint64_t path_len, uint8_t *out, uint64_t out_cap);
uint64_t hex_mac_random_u64(void);
uint64_t hex_mac_write_file_private(const uint8_t *path, uint64_t path_len, const uint8_t *data, uint64_t data_len);
uint64_t hex_mac_write_file_atomic(const uint8_t *path, uint64_t path_len, const uint8_t *data, uint64_t data_len, uint64_t max_bytes, uint64_t follow_parent);

// ---- Floating Paste Last picker panel ----
uint64_t hex_mac_paste_picker_open(const uint8_t *rows_tsv, uint64_t len, uint64_t selected_idx);
uint64_t hex_mac_paste_picker_close(void);
uint64_t hex_mac_paste_picker_is_open(void);
uint64_t hex_mac_paste_picker_poll(uint64_t *out_words, uint64_t cap);

// ---- Screenshot markup editor & system appearance ----
uint64_t hex_mac_shot_editor_open(const uint8_t *path, uint64_t path_len);
uint64_t hex_mac_shot_editor_is_open(void);
void hex_mac_shot_editor_close(void);
uint64_t hex_mac_shot_editor_set_config(uint64_t flags);
uint64_t hex_mac_shot_editor_poll(uint64_t *out_action, uint64_t action_cap, uint8_t *out_payload, uint64_t out_cap);
uint64_t hex_mac_shot_editor_set_sessions(uint64_t status, const uint8_t *tsv, uint64_t tsv_len);
uint64_t hex_mac_shot_editor_set_send_state(uint64_t status, const uint8_t *msg, uint64_t msg_len);
uint64_t hex_mac_rec_editor_open(const uint8_t *path, uint64_t path_len);
uint64_t hex_mac_rec_editor_is_open(void);
void hex_mac_rec_editor_close(void);
uint64_t hex_mac_rec_editor_poll(uint8_t *out, uint64_t cap);
void hex_mac_rec_editor_set_sessions(uint64_t state, const uint8_t *sessions_tsv, uint64_t len);
void hex_mac_rec_editor_set_send_status(uint64_t kind, const uint8_t *msg, uint64_t len);
uint64_t hex_mac_rec_editor_set_export_defaults(uint64_t size_cap, const uint8_t *folder, uint64_t len);
uint64_t hex_mac_capture_history_open(void);
uint64_t hex_mac_capture_history_is_open(void);
void hex_mac_capture_history_close(void);
uint64_t hex_mac_capture_history_set_config(uint64_t flags, uint64_t retention_days, uint64_t used_bytes, uint64_t cap_bytes);
uint64_t hex_mac_capture_history_set_items(const uint8_t *json, uint64_t json_len);
uint64_t hex_mac_capture_history_set_state(uint64_t kind, uint64_t code, const uint8_t *payload, uint64_t payload_len);
uint64_t hex_mac_capture_history_poll(uint64_t *out_action, uint64_t action_cap, uint8_t *out_payload, uint64_t out_cap);
uint64_t hex_mac_cam_pip_set(uint64_t visible, uint64_t frame_shape, double anchor_x, double anchor_y, double size_pt);
uint64_t hex_mac_cam_pip_list_tsv(uint8_t *out, uint64_t cap);
uint64_t hex_mac_cam_pip_set_device_uid(const uint8_t *uid, uint64_t len);
uint64_t hex_mac_system_is_dark(void);
uint64_t hex_mac_system_has_backdrop(void);
uint64_t hex_mac_system_reduce_motion(void);
uint64_t hex_mac_wayland_focused_output(uint8_t *out_name, uint64_t name_cap, uint64_t *out_idx, uint64_t idx_cap);
uint64_t hex_mac_pick_open_file(const uint8_t *title, uint64_t title_len, const uint8_t *exts_csv, uint64_t exts_len, uint8_t *out, uint64_t cap);
uint64_t hex_mac_pick_folder(const uint8_t *title, uint64_t title_len, uint8_t *out, uint64_t cap);
uint64_t hex_mac_pick_save_file(const uint8_t *title, uint64_t title_len, const uint8_t *default_name, uint64_t name_len, const uint8_t *exts_csv, uint64_t exts_len, uint8_t *out, uint64_t cap);
uint64_t hex_mac_show_error_dialog(const uint8_t *title, uint64_t title_len, const uint8_t *body, uint64_t body_len);
uint64_t hex_mac_file_drop_attach(const uint8_t *title, uint64_t title_len);
void     hex_mac_file_drop_detach(void);
uint64_t hex_mac_file_drop_is_hovering(void);
uint64_t hex_mac_file_drop_poll(uint8_t *out, uint64_t cap);
uint64_t hex_mac_audio_decode_start(uint64_t job_id, const uint8_t *in_path, uint64_t in_len, const uint8_t *out_path, uint64_t out_len);
void     hex_mac_audio_decode_cancel(void);
uint64_t hex_mac_audio_decode_poll(uint64_t *out_job_id, uint64_t cap);
uint64_t hex_mac_write_file_excl(const uint8_t *path, uint64_t path_len, const uint8_t *data, uint64_t data_len, uint64_t max_bytes);
// ---- Verified HTTPS model downloader (flock-coordinated with regular Hex's models folder) ----
uint64_t hex_mac_download_start(uint64_t job_id, uint64_t slot, uint64_t kind,
                                const uint8_t *url, uint64_t url_len,
                                const uint8_t *models_dir, uint64_t dir_len,
                                const uint8_t *filename, uint64_t name_len,
                                uint64_t expected_bytes,
                                const uint8_t *sha256_hex, uint64_t sha_len,
                                const uint8_t *user_agent, uint64_t ua_len);
void     hex_mac_download_cancel(void);
uint64_t hex_mac_download_poll(uint64_t *out_words, uint64_t words_cap,
                               uint8_t *err_out, uint64_t err_cap);

// ---- In-process JavaScriptCore scripting host (hex.config.ts / hex.config.js) ----
uint64_t hex_mac_jsc_load_bundle(const uint8_t *bundle_json, uint64_t bundle_len,
                                 const uint8_t *entry_name, uint64_t entry_len,
                                 const uint8_t *config_dir, uint64_t dir_len,
                                 const uint8_t *trust_path, uint64_t trust_len,
                                 uint64_t timeout_ms,
                                 uint8_t *status_out, uint64_t status_cap,
                                 uint64_t *out_len, uint64_t out_len_cap);
void     hex_mac_jsc_unload(void);
void     hex_mac_jsc_set_error(const uint8_t *err, uint64_t err_len);
uint64_t hex_mac_jsc_status_json(uint8_t *out, uint64_t cap);
uint64_t hex_mac_jsc_transform(const uint8_t *id, uint64_t id_len,
                               const uint8_t *text, uint64_t text_len,
                               const uint8_t *ctx_json, uint64_t ctx_len,
                               uint64_t timeout_ms,
                               uint8_t *out, uint64_t out_cap,
                               uint64_t *out_len, uint64_t out_len_cap);
uint64_t hex_mac_jsc_match_command(const uint8_t *phrase, uint64_t phrase_len,
                                   const uint8_t *ctx_json, uint64_t ctx_len,
                                   uint64_t timeout_ms,
                                   uint8_t *out, uint64_t out_cap,
                                   uint64_t *out_len, uint64_t out_len_cap);
uint64_t hex_mac_jsc_dir_fingerprint(const uint8_t *dir_path, uint64_t dir_len);

// ---- Clock, sleep & coalesced UI wakeup ----
uint64_t hex_mac_now_ns(void);
uint64_t hex_mac_epoch_ms(void);
int64_t  hex_mac_local_tz_offset_secs(int64_t epoch_secs);
void     hex_mac_sleep_ms(uint64_t ms);
void     hex_mac_wake_ui(void);

#endif
