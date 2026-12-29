//! Labs › Screenshots (macOS): ⌘⇧4 picks an area (Space for a window), as
//! CleanShot does, and the shot lands on the clipboard, in the folder, and
//! in a thumbnail in the corner.
//!
//! The shortcut is taken in Hex's session tap ([`key`]), never by the
//! listener: a press opens a second capture picker, Escape closes it and
//! Space switches it between an area and a window. What it picks is shot
//! by ScreenCaptureKit at the display's own pixels, with Hex's overlays and
//! the pointer left out, on its own thread.
//!
//! The record shortcut (⌘⇧5) opens the recording toolbar ([`toolbar`]):
//! an area or a window through the same picker, or a whole display, with
//! the sound it keeps. It records as an Annotate capture, and pressing the
//! shortcut again stops; the recording then lands on the same card
//! ([`recording`]).

mod after_capture;
mod artifact;
mod dim;
mod direct;
mod freeze;
mod history;
pub(crate) mod hud;
pub(crate) mod hud_audio;
pub(crate) mod hud_effects;
pub(crate) mod narration;
mod ocr;
mod permission;
mod picker;
pub(crate) mod quiet;
pub(crate) mod recording;
mod resolution;
pub(crate) mod save;
mod shift;
pub(crate) mod system_shortcut;
mod take;
mod timer;
mod toolbar;
mod toolbar_level;
pub(crate) mod unified;
mod window;

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};

use crate::app_settings::RuntimeHotkey;
use crate::capture_host::{CaptureNeed, CaptureTarget};
use crate::rune_ui::capture_capsule::flow::{Action, Mode};
use crate::rune_ui::capture_capsule::picker::{
    FrozenDisplay, PickerKind, PickerOverlay, PickerRole,
};
use crate::rune_ui::screenshot_thumbnail::{CardKey, Thumbnail};
pub(crate) use history::append_words;

/// Marks the Capture intro as seen after a capture, saving it on the toolbar's
/// saver thread once.
pub(super) fn mark_intro_seen() {
    #[cfg(not(test))]
    if crate::app_settings::try_claim_capture_intro_seen() {
        crate::rune_ui::capture_capsule::toolbar::remember("capture intro", |settings| {
            settings.intro_seen = true;
        });
    }
}

struct Overlays {
    picker: PickerOverlay,
    thumbnail: Thumbnail,
}

static OVERLAYS: OnceLock<Overlays> = OnceLock::new();
/// Single owner of which Screenshots overlay (picker or recording toolbar) is
/// asking for permission, loading, or shown on screen.
static FRONT: Mutex<picker::Front> = Mutex::new(picker::Front::new());
/// The picker's window, left out of the shot; 0 before it's made.
static PICKER_WINDOW: AtomicU32 = AtomicU32::new(0);

fn front() -> std::sync::MutexGuard<'static, picker::Front> {
    FRONT.lock().unwrap_or_else(|error| error.into_inner())
}
/// The folder the last shot, recording, or editor save couldn't be written
/// to and why, which Labs › Screenshots' card names until a save works or
/// another folder is chosen. It keeps its own folder: the setting may have
/// changed since through `hex settings` or `settings.json`.
static SAVE_ERROR: Mutex<Option<(PathBuf, String)>> = Mutex::new(None);
/// How many times [`SAVE_ERROR`] was recorded or cleared. A window's poll
/// that reports nothing redraws nothing, so the card compares this count
/// with the one it last drew and reports the difference.
static SAVE_ERROR_CHANGES: AtomicU64 = AtomicU64::new(0);

/// The last failed save's folder and reason, for the card.
pub(crate) fn save_error() -> Option<(PathBuf, String)> {
    SAVE_ERROR
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .clone()
}

/// How many times the last failed save changed: a save recorded an error or
/// cleared one.
pub(crate) fn save_error_generation() -> u64 {
    SAVE_ERROR_CHANGES.load(Ordering::Relaxed)
}

/// Forgets the last failed save: a later one saved fine, or the folder
/// changed.
pub(crate) fn clear_save_error() {
    *SAVE_ERROR.lock().unwrap_or_else(|error| error.into_inner()) = None;
    SAVE_ERROR_CHANGES.fetch_add(1, Ordering::Relaxed);
}

/// Remembers a failed save of `folder` for the card, bounded so a long path
/// can't grow the note without limit.
pub(crate) fn record_save_error(folder: &Path, error: &anyhow::Error) {
    let bounded: String = error.to_string().chars().take(300).collect();
    *SAVE_ERROR.lock().unwrap_or_else(|error| error.into_inner()) =
        Some((folder.to_path_buf(), bounded));
    SAVE_ERROR_CHANGES.fetch_add(1, Ordering::Relaxed);
}

/// Adds the screenshot picker, thumbnail, and editor, hidden. They're made at
/// launch only while the Lab is on then.
pub(crate) fn install<S: 'static>(app: &mut rune::App<S>) {
    artifact::reconcile_startup();
    recording::cleanup_abandoned_startup();
    let picker = PickerOverlay::install_as(
        app,
        picked,
        PickerRole {
            kind: PickerKind::Screenshot,
            name: "Hex screenshot picker",
            screen_label: crate::desktop::i18n::tr("Full screen · Click to capture"),
            exclude_from_capture: !crate::capture_host::own_windows_recorded(),
            prewarm: crate::labs::capture(),
            created: |window| PICKER_WINDOW.store(window, Ordering::Release),
        },
    );
    let thumbnail = Thumbnail::install(app);
    toolbar::install(app);
    crate::rune_ui::screenshot_thumbnail::editor::install(app);
    crate::rune_ui::screenshot_pin::install(app);
    crate::rune_ui::screenshot_history::install(app);
    dim::install(app);
    timer::install(app);
    crate::screenshots::hud::install(app);
    let _ = OVERLAYS.set(Overlays { picker, thumbnail });
    warm_text();
    crate::capture_host::on_clip_written(recording::written);
}

/// Only warm inside a live app with Labs › Capture enabled, never for CLI reads.
fn warm_text() {
    if OVERLAYS.get().is_some() && crate::labs::capture() {
        if crate::audio::system_idle::session_locked() {
            tracing::debug!(
                target: "hex::screenshots",
                "deferring Vision OCR prewarm while session is locked"
            );
            return;
        }
        crate::screenshot_ocr::prewarm();
    }
}

/// Runs any Vision OCR prewarm deferred while the session was locked or asleep.
pub(crate) fn on_session_unlocked() {
    warm_text();
}

/// Follows `capture.show_overlays_in_recordings` on the screenshot picker.
pub(crate) fn show_in_recordings(shown: bool) {
    if let Some(overlays) = OVERLAYS.get() {
        overlays.picker.show_in_recordings(shown);
    }
}

/// Opens the picker on an area, unless one is open or Screen Recording is
/// missing (then Annotate's permission helper shows). Safe from any thread;
/// true when it opens.
pub(crate) fn begin() -> bool {
    open(false)
}

/// Minimum recording age before pressing the record shortcut stops it,
/// guarding against accidental key repeats right after starting.
const STOP_DEBOUNCE: std::time::Duration = std::time::Duration::from_millis(450);

/// The record shortcut: stops an active Screenshots recording, or opens the
/// recording toolbar. Stopping stays available even when recording was just
/// turned off, and for an active HUD recording after its Labs turn off.
/// Nothing while an Annotate capture records. Safe from any thread.
pub(crate) fn record() -> bool {
    record_inner(true)
}

/// The menu bar's Record Screen / Stop Screen Recording item: like [`record`],
/// but never debounced, so a click right after starting can stop at once.
pub(crate) fn record_from_menu() -> bool {
    record_inner(false)
}

fn record_inner(debounce: bool) -> bool {
    if hud::record_hotkey() {
        return true;
    }
    match crate::capture_host::snapshot().recording {
        Some(recording) if recording.clip => {
            let elapsed = crate::audio::CaptureInstant::now().duration_since(recording.since);
            if stop_is_debounced(debounce, elapsed) {
                return true;
            }
            let stop = crate::capture_host::CaptureControl::Scrawl(
                crate::control::ScrawlCaptureAction::Stop,
            );
            if let Err(error) = crate::capture_host::send_to_listener(stop) {
                tracing::warn!(%error, "could not stop the recording");
                return false;
            }
            true
        }
        Some(_) => false,
        None => open(true),
    }
}

/// Whether a stop launched `elapsed` after its recording began is ignored to
/// guard the shortcut against key repeat.
fn stop_is_debounced(debounce: bool, elapsed: std::time::Duration) -> bool {
    debounce && elapsed < STOP_DEBOUNCE
}

/// Opens the picker to shoot or, with `record`, reopens the recording toolbar
/// (or the unified picker when Labs › Unified capture is on).
/// The permission helper calls this again once its grant is made.
pub(crate) fn open(record: bool) -> bool {
    if !crate::labs::capture() {
        return false;
    }
    timer::abort();
    if record {
        if let Some(opened) = hud::resume_after_permission() {
            return opened;
        }
        if crate::rune_ui::capture_capsule::hud::enabled() {
            direct::invalidate();
            return hud::open(hud::HudEntry::PermissionResume, None);
        }
        if let Some(opened) = direct::resume_after_permission(direct::Resume::Recording) {
            return opened;
        }
        direct::invalidate();
        if !crate::app_settings::screen_recording_on() {
            false
        } else {
            // Fall back to the recording toolbar when the unified bar could not open.
            unified::open_record()
                || (crate::capture_host::snapshot().recording.is_none() && toolbar::open())
        }
    } else if let Some(opened) = direct::resume_after_permission(direct::Resume::Screenshot) {
        opened
    } else {
        open_as_verified(false, false, false)
    }
}

/// Opens the picker on an area, or with `window` on a window. When `verified`
/// is true (transitioning from the recording toolbar, which already verified
/// Screen Recording), opens immediately without a redundant helper check.
pub(super) fn open_as_verified(record: bool, window: bool, verified: bool) -> bool {
    let mode = if window {
        crate::app_settings::RecordKind::Window
    } else {
        crate::app_settings::RecordKind::Area
    };
    open_mode(record, mode, verified)
}

fn open_mode(record: bool, mode: crate::app_settings::RecordKind, verified: bool) -> bool {
    let purpose = if record {
        picker::Purpose::Record
    } else {
        picker::Purpose::Shot
    };
    open_picker(purpose, mode, verified, picker::Launch::Toolbar)
}

/// Opens the direct area screenshot picker without its toolbar. Safe from any
/// thread.
pub(crate) fn open_area() -> bool {
    direct::open_area()
}

/// Opens the direct window screenshot picker without its toolbar. Safe from
/// any thread.
pub(crate) fn open_window() -> bool {
    direct::open_window()
}

/// Captures the full display under the pointer immediately. Safe from any
/// thread.
pub(crate) fn capture_screen() -> bool {
    direct::capture_screen()
}

/// Toggles the private screenshot history overlay. Safe from any thread.
pub(crate) fn toggle_history() {
    direct::toggle_history();
}

/// Opens the configured screenshots/recordings folder in Finder, creating it
/// first when it does not yet exist.
pub(crate) fn open_folder() {
    let folder = crate::app_settings::screenshot_settings().folder();
    let _ = std::fs::create_dir_all(&folder);
    crate::meeting::open_folder(&folder);
}

pub(crate) fn open_text() -> bool {
    if !crate::labs::capture() {
        return false;
    }
    timer::abort();
    if ocr::recover_if_pending() {
        direct::invalidate();
        return true;
    }
    if let Some(opened) = direct::resume_after_permission(direct::Resume::Text) {
        return opened;
    }
    direct::open_text()
}

fn open_picker(
    purpose: picker::Purpose,
    mode: crate::app_settings::RecordKind,
    verified: bool,
    launch: picker::Launch,
) -> bool {
    let record = purpose == picker::Purpose::Record;
    let allowed = if record {
        crate::app_settings::screen_recording_on()
    } else {
        crate::labs::capture()
    };
    if !allowed || OVERLAYS.get().is_none() {
        return false;
    }
    direct::invalidate();
    let opened = std::time::Instant::now();
    let Some(id) = front().begin_picker_with(purpose, mode, launch) else {
        return false;
    };
    let complete = move |allowed: bool, fast_path: bool| {
        if !allowed {
            let Some((intent, launch)) = front().deny_picker_with(id) else {
                return;
            };
            tracing::info!("screenshot needs Screen Recording");
            // The helper returns here, to the picker, once it's granted:
            // never to Annotate's whole-screen recording.
            direct::await_permission(intent, launch);
            match intent.purpose {
                picker::Purpose::Text => crate::capture_host::report_text_permission(),
                picker::Purpose::Record => {
                    crate::capture_host::report_screenshot_permission(
                        CaptureNeed::ScreenRecording,
                        true,
                    );
                }
                picker::Purpose::Shot => {
                    crate::capture_host::report_screenshot_permission(
                        CaptureNeed::ScreenRecording,
                        false,
                    );
                }
            }
            return;
        }
        // Permission arrives after the person may have switched the pending
        // purpose or mode; use the latest intent, never the initial request.
        let Some(intent) = front().picker_asking_intent(id) else {
            return;
        };
        let record = intent.purpose == picker::Purpose::Record;
        // A unified session can switch from Record to a still at any time.
        let still = crate::app_settings::screenshot_settings().for_still();
        let unified = crate::labs::capture();
        let hide_desktop_icons =
            still.hide_desktop_icons && crate::labs::capture() && (!record || unified);
        let stage = move |opening| {
            unified::stage_session(id, opened, fast_path, still.timer_seconds, opening);
        };
        if still.freeze_screen && (unified || !record) {
            if front().begin_freeze(id) {
                freeze::open(id, hide_desktop_icons, stage);
            }
        } else {
            stage(freeze::Opening::Live);
        }
    };
    let opened = permission::open(
        verified,
        || scrawl_capture::capture::screen_capture_usable(false),
        complete,
        |complete| {
            // Only the fresh permission check may block, never the tap.
            std::thread::Builder::new()
                .name("hex-screenshot-open".into())
                .spawn(move || {
                    let allowed =
                        crate::capture_host::permission_state(CaptureNeed::ScreenRecording, true)
                            .is_none();
                    complete(allowed);
                })
                .is_ok()
        },
    );
    if !opened {
        front().picker_permission(id, false, false, false);
    }
    opened
}

/// Restore Last Capture: brings back the card closed last. Safe from any
/// thread.
pub(crate) fn restore_last() {
    if crate::labs::capture()
        && let Some(overlays) = OVERLAYS.get()
    {
        overlays.thumbnail.restore();
    }
}

/// Whether Restore Last Capture has a card to bring back.
pub(crate) fn can_restore() -> bool {
    crate::labs::capture() && crate::rune_ui::screenshot_thumbnail::restorable()
}

/// Stops work that must not outlive the Screenshots feature or process:
/// invalidates OCR recovery and any active text request.
pub(crate) fn shutdown() {
    ocr::cancel_pending();
    if crate::desktop::process_exit::quitting() {
        let _ = crate::screenshots::hud::shutdown();
    }
}

/// Closes the picker without a shot.
pub(crate) fn cancel() {
    timer::cancel();
    direct::invalidate();
    let _ = cancel_active();
}

/// Closes an active picker without a shot, returning `true` if one was open.
pub(super) fn cancel_active() -> bool {
    let mut state = front();
    shift::set_dragging(false);
    let was_unified = state.is_unified();
    if let Some(id) = state.cancel_picker() {
        if was_unified {
            unified::dock(None);
        }
        close_session(id);
        true
    } else {
        false
    }
}

/// Reconciles any open picker or recording toolbar when Labs, Annotate
/// settings, or active recording state change at runtime.
pub(crate) fn reconcile_settings() {
    crate::rune_ui::screenshot_thumbnail::reconcile_stack();
    if crate::screenshots::hud::is_open() && !crate::desktop::process_exit::quitting() {
        let _ = crate::screenshots::hud::settings_changed();
    }
    let screenshots = crate::labs::capture();
    if !screenshots || crate::desktop::process_exit::quitting() {
        shutdown();
    }
    let recording_on = crate::app_settings::screen_recording_on();
    let recording_available = recording_on && crate::capture_host::snapshot().recording.is_none();
    if !screenshots && !recording_on {
        cancel();
        toolbar::close();
        return;
    }
    if screenshots {
        warm_text();
    } else {
        timer::cancel();
        direct::invalidate();
    }
    let unified_on = crate::labs::capture();
    if !recording_available {
        toolbar::close();
    }
    let load_mics_for = {
        let mut state = front();
        if !screenshots
            && !state.is_unified()
            && let Some(id) = state.cancel_still_picker()
        {
            shift::set_dragging(false);
            close_session(id);
        }
        unified::reconcile_picker(&mut state, unified_on)
    };
    if let Some(id) = load_mics_for {
        unified::spawn_microphone_load(id);
    }
}

#[cfg(test)]
pub(crate) fn picker_dragging_for_test() -> bool {
    shift::is_dragging()
}

pub(super) fn normalized_flags() -> u64 {
    crate::app_settings::normalized_modifier_flags(
        scrawl_capture::capture::modifier_flags(),
        crate::suppression::physical_keys::snapshot(),
    )
}

fn shift_ready() -> bool {
    unified::annotate_ready()
        && !shift::is_dragging()
        && !crate::app_settings::shortcuts_suspended()
}

/// Modifier flags from Hex's session tap: arms or cancels the off-thread
/// Shift-to-Annotate hold timer while Labs › Capture is on.
pub(crate) fn modifiers(flags: u64) {
    if !crate::labs::capture() {
        return;
    }
    shift::watch_flags(flags, shift_ready());
}

/// Invoked on the `hex-shift-hold` worker thread once bare Shift stays held
/// past `shift::HOLD`.
fn on_shift_hold(token: u64) {
    if !crate::labs::capture() {
        return;
    }
    if shift::complete_hold(token, normalized_flags(), shift_ready()) {
        unified::annotate(true);
    }
}

/// Switches the open picker between an area and a window.
fn toggle() {
    let mut state = front();
    if let Some((id, mode)) = state.picker_toggle() {
        shift::set_dragging(false);
        show_mode(id, mode.into_mode());
    }
}

pub(super) fn show_mode(id: u64, mode: Mode) {
    if let Some(overlays) = OVERLAYS.get() {
        overlays
            .picker
            .set_session_mode_if(id, mode, move || front().picker_current(id));
    }
}

pub(super) fn close_session(id: u64) {
    if let Some(overlays) = OVERLAYS.get() {
        overlays.picker.close_session(id);
    }
}

/// The picker's pick, on the main thread: it closes, and the shot is taken
/// on its own thread, or the listener starts recording it.
fn picked(action: Action) {
    let Action::Start(target) = action else {
        return;
    };
    let (purpose, timing, frozen) = {
        let mut state = front();
        let was_unified = state.is_unified();
        let timing = state.timing();
        let display = OVERLAYS.get().and_then(|o| o.picker.display_target());
        let frozen = state.frozen_pick(target, display);
        let Some((id, purpose)) = state.picker_take() else {
            return;
        };
        shift::set_dragging(false);
        if was_unified {
            unified::dock(None);
        }
        close_session(id);
        (purpose, timing, frozen)
    };
    finish_pick(purpose, target, timing, frozen);
}

fn finish_pick(
    purpose: picker::Purpose,
    target: CaptureTarget,
    timing: picker::Timing,
    frozen: Option<FrozenDisplay>,
) {
    if timing == picker::Timing::Frozen
        && matches!(
            target,
            CaptureTarget::Area { .. } | CaptureTarget::Display { .. }
        )
        && frozen.is_none()
    {
        // A changed or unstaged display must never turn into a live shot.
        crate::feedback::play(crate::feedback::Tone::Error);
        return;
    }
    if purpose == picker::Purpose::Text {
        ocr::copy_text(target, frozen);
        return;
    }
    if purpose == picker::Purpose::Record {
        if crate::rune_ui::capture_capsule::hud::enabled() {
            if !hud::start_direct(target) {
                crate::feedback::play(crate::feedback::Tone::Error);
            }
            return;
        }
        if !crate::app_settings::screen_recording_on()
            || crate::capture_host::snapshot().recording.is_some()
        {
            crate::feedback::play(crate::feedback::Tone::Error);
            return;
        }
        dim::expect(target);
        let clip = crate::capture_host::CaptureControl::Command(
            crate::capture_host::CaptureCommand::Clip(target),
        );
        if let Err(error) = crate::capture_host::send_to_listener(clip) {
            dim::cancel();
            tracing::warn!(%error, "could not start a recording");
            crate::feedback::play(crate::feedback::Tone::Error);
        }
        return;
    }
    if let picker::Timing::Delayed(delay) = timing {
        timer::start(target, delay);
        return;
    }
    spawn_shoot(target, std::time::Instant::now(), frozen);
}

/// Shoots `target` on its own thread, logging a failure to start.
fn spawn_shoot(target: CaptureTarget, started: std::time::Instant, frozen: Option<FrozenDisplay>) {
    let spawned = std::thread::Builder::new()
        .name("hex-screenshot".into())
        .spawn(move || shoot_frame(target, started, frozen));
    if let Err(error) = spawned {
        tracing::warn!(%error, "could not start a screenshot");
    }
}

/// `hex screenshot`: the whole display under the pointer, at once.
pub(crate) fn shoot_display() -> anyhow::Result<Option<std::path::PathBuf>> {
    anyhow::ensure!(crate::labs::capture(), "Labs › Capture is off");
    let at = scrawl_capture::screens::pointer().unwrap_or_default();
    take::take(
        CaptureTarget::Display { at },
        std::time::Instant::now(),
        None,
    )
}

fn shoot(target: CaptureTarget, started: std::time::Instant) {
    shoot_frame(target, started, None);
}

fn shoot_frame(target: CaptureTarget, started: std::time::Instant, frozen: Option<FrozenDisplay>) {
    match take::take(target, started, frozen) {
        Ok(_) => {}
        Err(error) => {
            tracing::warn!(%error, "screenshot failed");
            crate::feedback::play(crate::feedback::Tone::Error);
        }
    }
}

/// The display under the pointer (its id and point size), where a recording's
/// card rests when the bundle's manifest names no display.
fn display_under_pointer() -> (Option<u32>, (f32, f32)) {
    use scrawl_capture::screens;
    let displays = screens::displays();
    screens::pointer()
        .and_then(|at| screens::index_at(&displays, at))
        .map(|i| {
            (
                Some(displays[i].id),
                (displays[i].frame[2] as f32, displays[i].frame[3] as f32),
            )
        })
        .unwrap_or((None, crate::rune_ui::screenshot_thumbnail::NOMINAL))
}

/// The thumbnail's long edge, in pixels.
const THUMB_PX: u32 = 480;
/// The long edge of the copy a card shows while it's still large, flying
/// in from where it was taken.
const SHARP_PX: u32 = 2560;

/// A copy of a shot `width` × `height` pixels for the first frames of its
/// card, at most [`SHARP_PX`] on its long edge; none when the thumbnail
/// is already the whole shot.
fn sharp(width: u32, height: u32, rgba: &[u8]) -> Option<(u32, u32, Vec<u8>)> {
    (width.max(height) > THUMB_PX).then(|| shrink(width, height, rgba, SHARP_PX))
}

/// `rgba` shrunk by whole-pixel box averages until its long edge is at
/// most `long_edge`; unchanged when it already is.
fn shrink(width: u32, height: u32, rgba: &[u8], long_edge: u32) -> (u32, u32, Vec<u8>) {
    let step = width.max(height).div_ceil(long_edge.max(1)).max(1);
    let (w, h) = (width / step, height / step);
    if step == 1 || w == 0 || h == 0 {
        return (width, height, rgba.to_vec());
    }
    let mut out = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            let mut sum = [0u32; 4];
            for dy in 0..step {
                let row = ((y * step + dy) * width + x * step) as usize * 4;
                for px in rgba[row..row + step as usize * 4].as_chunks::<4>().0 {
                    for (total, v) in sum.iter_mut().zip(px) {
                        *total += u32::from(*v);
                    }
                }
            }
            let n = step * step;
            out.extend(sum.map(|total| (total / n) as u8));
        }
    }
    (w, h, out)
}

/// What the session tap does with a key: lets it go, keeps it from the app
/// and the listener (Escape, so it cancels nothing else), or keeps it from
/// the app with the listener still seeing it, so a held modifier pressing
/// the shortcut stays a chord rather than a dictation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Take {
    No,
    Only,
    AfterListener,
}

/// What a key does here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Effect {
    None,
    /// The capture-toolbar shortcut: opens or switches the all-in-one picker
    /// with its toolbar preference.
    Begin,
    /// The direct area shortcut: opens or switches to an area picker without
    /// its toolbar.
    Area,
    /// The window shortcut: opens or switches to the highlighted window picker
    /// without its toolbar.
    Window,
    /// The full screen shortcut: shoots the display under the pointer directly.
    Screen,
    /// The history shortcut: toggles the screenshot history overlay.
    History,
    /// The Copy text shortcut: opens or switches to the direct text picker
    /// without its toolbar.
    Text,
    /// The record shortcut: opens the picker to record, or stops.
    Record,
    /// Labs › Unified capture, its picker open: the shortcut is the bar's
    /// own Screenshot or Record, and pressed again steps its scope on.
    Purpose(picker::Purpose),
    /// Tab with that picker open: its bar flips between the two.
    Flip,
    /// Return with that picker open: captures the full screen.
    FullScreen,
    /// Labs › Unified capture's ⌘⇧6: Annotate, from the open picker or
    /// from nothing.
    Annotate,
    Cancel,
    CancelTimer,
    Toggle,
    /// Escape, or the record shortcut, while the recording toolbar shows.
    CloseToolbar,
    /// Return while the recording toolbar shows: records what it shows.
    RecordNow,
    /// A key for the card under the pointer.
    Card(CardKey),
}

/// The shortcuts the tap matches: the capture toolbar, direct area, window,
/// full screen, history and text, a recording, and Annotate. `unified` is
/// whether the picker open or opening is Labs › Unified capture's, whose bar
/// takes the capture-toolbar, recording, and Annotate shortcuts, and Tab;
/// direct shortcuts work there too while hiding its toolbar.
#[derive(Clone, Copy, Debug, Default)]
struct Shortcuts {
    shot: Option<RuntimeHotkey>,
    area: Option<RuntimeHotkey>,
    window: Option<RuntimeHotkey>,
    screen: Option<RuntimeHotkey>,
    history: Option<RuntimeHotkey>,
    text: Option<RuntimeHotkey>,
    record: Option<RuntimeHotkey>,
    annotate: Option<RuntimeHotkey>,
    unified: bool,
    dragging: bool,
    countdown: bool,
}

const ESCAPE: u16 = 53;
const SPACE: u16 = 49;
const RETURN: u16 = 36;
const TAB: u16 = 48;
const KEY_C: u16 = 8;
const KEY_S: u16 = 1;
const KEY_E: u16 = 14;
const KEY_W: u16 = 13;
/// Command, Shift, Control, and Option in a key's flags.
const COMMAND: u64 = 0x10_0000;
const MODIFIERS: u64 = 0x1E_0000;

/// What a key does to the card under the pointer, as CleanShot's overlay
/// takes them: ⌘C, ⌘S, ⌘E, ⌘W, and Escape and Return alone.
fn card_key(code: u16, flags: u64) -> Option<CardKey> {
    match (code, flags & MODIFIERS) {
        (KEY_C, COMMAND) => Some(CardKey::Copy),
        (KEY_S, COMMAND) => Some(CardKey::Reveal),
        (KEY_E, COMMAND) => Some(CardKey::Edit),
        (KEY_W, COMMAND) | (ESCAPE, 0) => Some(CardKey::Close),
        (RETURN, 0) => Some(CardKey::Keep),
        _ => None,
    }
}

use picker::Open;

/// The keys this took the press of, so their releases go too.
#[derive(Default)]
struct Taken(u128);

impl Taken {
    fn decide(
        &mut self,
        key: Key,
        shortcuts: Shortcuts,
        open: Open,
        card: bool,
        suspended: bool,
    ) -> (Take, Effect) {
        let Some(bit) = 1u128.checked_shl(u32::from(key.code)) else {
            return (Take::No, Effect::None);
        };
        let take = if key.code == ESCAPE {
            Take::Only
        } else {
            Take::AfterListener
        };
        if !key.down {
            let ours = self.0 & bit != 0;
            self.0 &= !bit;
            return (if ours { take } else { Take::No }, Effect::None);
        }
        if key.repeat && self.0 & bit != 0 {
            return (take, Effect::None);
        }
        if suspended {
            return (Take::No, Effect::None);
        }
        let pressed = |hotkey: Option<RuntimeHotkey>| {
            hotkey.is_some_and(|h| h.matches_key_press(key.code, key.flags))
        };
        let (shot, area, record) = (
            pressed(shortcuts.shot),
            pressed(shortcuts.area),
            pressed(shortcuts.record),
        );
        let window = pressed(shortcuts.window);
        let screen = pressed(shortcuts.screen);
        let history = pressed(shortcuts.history);
        let annotate = pressed(shortcuts.annotate);
        let text = pressed(shortcuts.text);
        let alone = key.flags & MODIFIERS == 0;
        let picking = matches!(open, Open::PickerAsking | Open::Freezing | Open::Picker);
        let toolbar = matches!(
            open,
            Open::ToolbarLoading | Open::Toolbar | Open::ToolbarMenu
        );
        let effect = match key.code {
            // A fast Return must not submit a form before the picker appears.
            // The normal taken-key mask also consumes repeats and releases.
            SPACE | RETURN | TAB if open == Open::Freezing && alone => Effect::None,
            ESCAPE if alone && shortcuts.countdown && open == Open::Nothing => Effect::CancelTimer,
            // Direct area, window, text, and full screen shortcuts work while
            // a picker is open or waiting for permission; they switch the
            // picker to their own direct capture without its toolbar. The full
            // screen one closes it and shoots the display directly.
            _ if area && picking => Effect::Area,
            _ if window && picking => Effect::Window,
            _ if screen && picking => Effect::Screen,
            _ if text && picking => Effect::Text,
            // The capture-toolbar and record shortcuts keep the unified bar's
            // mode behavior. The Text shortcut is a direct capture above.
            _ if (shot || record || annotate) && shortcuts.unified && picking => {
                unified::shortcut_effect(shot, record)
            }
            _ if (shot || area || window || screen || record || annotate || text)
                && (picking || open == Open::PickerMenu) =>
            {
                Effect::None
            }
            _ if record && toolbar => Effect::CloseToolbar,
            _ if (shot || area || window || screen || history || annotate || text) && toolbar => {
                Effect::None
            }
            _ if history && open == Open::PickerMenu => Effect::None,
            _ if history => Effect::History,
            _ if shot => Effect::Begin,
            _ if area => Effect::Area,
            _ if window => Effect::Window,
            _ if screen => Effect::Screen,
            _ if text => Effect::Text,
            _ if record => Effect::Record,
            _ if annotate => Effect::Annotate,
            ESCAPE if picking && alone => Effect::Cancel,
            ESCAPE if matches!(open, Open::ToolbarLoading | Open::Toolbar) && alone => {
                Effect::CloseToolbar
            }
            RETURN if open == Open::Toolbar && alone => Effect::RecordNow,
            RETURN if open == Open::Picker && shortcuts.unified && alone => {
                if shortcuts.dragging {
                    Effect::None
                } else {
                    Effect::FullScreen
                }
            }
            SPACE if open == Open::Picker && alone => Effect::Toggle,
            // The unified bar's alone: the classic picker, a menu open on
            // the bar, and ⌘Tab and its like never give it up.
            TAB if open == Open::Picker && shortcuts.unified && alone => Effect::Flip,
            code if card && open == Open::Nothing => match card_key(code, key.flags) {
                Some(card) => Effect::Card(card),
                None => return (Take::No, Effect::None),
            },
            _ => return (Take::No, Effect::None),
        };
        self.0 |= bit;
        let effect = if key.repeat { Effect::None } else { effect };
        (take, effect)
    }
}

/// A key event as the session tap reads it.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Key {
    pub(crate) code: u16,
    pub(crate) down: bool,
    pub(crate) repeat: bool,
    pub(crate) flags: u64,
}

static TAKEN: std::sync::Mutex<Taken> = std::sync::Mutex::new(Taken(0));

/// Clears held-key and Shift-edge state when macOS temporarily disables the
/// session event tap, since releases during the gap never arrive.
pub(crate) fn reset_tap() {
    reset_tap_with(normalized_flags());
}

fn reset_tap_with(flags: u64) {
    TAKEN.lock().unwrap_or_else(|error| error.into_inner()).0 = 0;
    shift::arm(flags);
}

/// Whether the tap has nothing to consider: no held key, no picker or
/// recording, the Capture lab off and no HUD recording left to stop.
fn tap_inactive(
    taken: bool,
    open: Open,
    screenshots: bool,
    screen_recording: bool,
    hud_recording: bool,
) -> bool {
    !taken && open == Open::Nothing && !screenshots && !screen_recording && !hud_recording
}

/// The session tap's key, on its thread. Does nothing while the Lab is off
/// and no key it took is still down, except the stop-only record chord while
/// a HUD recording is still running.
pub(crate) fn key(key: Key) -> Take {
    if key.down {
        shift::note_key_down();
    }
    let live_escape = key.code == ESCAPE
        && key.down
        && !key.repeat
        && key.flags & MODIFIERS == 0
        && !crate::app_settings::shortcuts_suspended()
        && hud::live_escape();
    let mut taken = TAKEN.lock().unwrap_or_else(|error| error.into_inner());
    if live_escape {
        if let Some(bit) = 1u128.checked_shl(u32::from(key.code)) {
            taken.0 |= bit;
        }
        return Take::Only;
    }
    let lab = crate::labs::capture();
    let (open, unified) = {
        let state = front();
        (
            state.open(crate::rune_ui::capture_capsule::toolbar::menu_open),
            state.takes_bar_keys(lab),
        )
    };
    if tap_inactive(
        taken.0 != 0,
        open,
        lab,
        crate::app_settings::screen_recording_on(),
        hud::is_recording(),
    ) && crate::capture_host::snapshot().recording.is_none()
    {
        return Take::No;
    }
    let shortcuts = Shortcuts {
        shot: crate::app_settings::screenshot_hotkey(),
        area: crate::app_settings::screenshot_area_hotkey(),
        window: crate::app_settings::screenshot_window_hotkey(),
        screen: crate::app_settings::screenshot_screen_hotkey(),
        history: crate::app_settings::screenshot_history_hotkey(),
        text: crate::app_settings::screenshot_text_hotkey(),
        record: crate::app_settings::screenshot_record_hotkey(),
        annotate: crate::app_settings::screenshot_annotate_hotkey(),
        unified,
        dragging: shift::is_dragging(),
        countdown: key.code == ESCAPE && timer::active(),
    };
    let (take, effect) = taken.decide(
        key,
        shortcuts,
        open,
        crate::rune_ui::screenshot_thumbnail::hovered(),
        crate::app_settings::shortcuts_suspended(),
    );
    drop(taken);
    match effect {
        Effect::None => {}
        Effect::Begin => {
            begin();
        }
        Effect::Area => {
            direct::open_area();
        }
        Effect::Window => {
            direct::open_window();
        }
        Effect::Screen => {
            direct::capture_screen();
        }
        Effect::History => {
            direct::toggle_history();
        }
        Effect::Text => {
            open_text();
        }
        Effect::Record => {
            record();
        }
        Effect::Purpose(purpose) => unified::chord(purpose),
        Effect::Flip => unified::flip(),
        Effect::FullScreen => unified::capture_full_screen(),
        Effect::Annotate => unified::annotate_shortcut(),
        Effect::Cancel => unified::escape(),
        Effect::CancelTimer => {
            timer::cancel();
        }
        Effect::Toggle => toggle(),
        Effect::CloseToolbar => toolbar::close(),
        Effect::RecordNow => toolbar::record(),
        Effect::Card(card) => {
            if let Some(overlays) = OVERLAYS.get() {
                overlays.thumbnail.key(card);
            }
        }
    }
    take
}

/// Whether macOS's own screenshot shortcuts take one of Hex's now (area,
/// window, full screen, history, record, or text): they're matched in the
/// window server before any app's tap, so Hex never sees the press. Read
/// again at most every 2 s, since Settings draws it each frame.
pub(crate) fn system_takes_shortcut() -> bool {
    use std::time::{Duration, Instant};
    type Hotkeys = [Option<RuntimeHotkey>; 7];
    static LAST: std::sync::Mutex<Option<(Instant, Hotkeys, bool)>> = std::sync::Mutex::new(None);
    let hotkeys = [
        crate::app_settings::screenshot_hotkey(),
        crate::app_settings::screenshot_area_hotkey(),
        crate::app_settings::screenshot_window_hotkey(),
        crate::app_settings::screenshot_screen_hotkey(),
        crate::app_settings::screenshot_history_hotkey(),
        crate::app_settings::screenshot_record_hotkey(),
        crate::app_settings::screenshot_text_hotkey(),
    ];
    let mut last = LAST.lock().unwrap_or_else(|error| error.into_inner());
    if let Some((at, read_for, takes)) = *last
        && read_for == hotkeys
        && at.elapsed() < Duration::from_secs(2)
    {
        return takes;
    }
    let takes = system_shortcut::any_takes(hotkeys.into_iter().flatten());
    *last = Some((Instant::now(), hotkeys, takes));
    takes
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app_settings::HotkeyBinding;

    const COMMAND_SHIFT: u64 = 0x12_0000;

    fn press(code: u16, flags: u64) -> Key {
        Key {
            code,
            down: true,
            repeat: false,
            flags,
        }
    }

    fn release(code: u16) -> Key {
        Key {
            code,
            down: false,
            repeat: false,
            flags: 0,
        }
    }

    fn hotkey() -> Shortcuts {
        Shortcuts {
            shot: Some(HotkeyBinding::screenshot_stable_default().runtime()),
            record: None,
            ..Shortcuts::default()
        }
    }

    const FOUR: u16 = 21;
    const FIVE: u16 = 23;
    const SIX: u16 = 22;

    /// Labs › Unified capture on: ⌘⇧4, ⌘⇧5 and ⌘⇧6.
    fn unified() -> Shortcuts {
        let six = HotkeyBinding {
            key: Some(crate::app_settings::HotkeyKey {
                code: 22,
                label: "6".into(),
            }),
            ..HotkeyBinding::screenshot_stable_default()
        };
        Shortcuts {
            shot: Some(HotkeyBinding::screenshot_stable_default().runtime()),
            area: None,
            window: None,
            screen: None,
            history: None,
            record: Some(HotkeyBinding::screenshot_record_stable_default().runtime()),
            annotate: Some(six.runtime()),
            text: None,
            unified: true,
            dragging: false,
            countdown: false,
        }
    }

    /// What ⌘⇧`code` does with `open` in front.
    fn chord(shortcuts: Shortcuts, code: u16, open: Open) -> (Take, Effect) {
        Taken::default().decide(press(code, COMMAND_SHIFT), shortcuts, open, false, false)
    }

    #[test]
    fn text_shortcut_opens_or_switches_the_picker_without_starting_a_shot() {
        let two = HotkeyBinding {
            key: Some(crate::app_settings::HotkeyKey {
                code: 19,
                label: "2".into(),
            }),
            ..HotkeyBinding::screenshot_stable_default()
        };
        let shortcuts = Shortcuts {
            text: Some(two.runtime()),
            ..unified()
        };
        assert_eq!(
            chord(shortcuts, 19, Open::Nothing),
            (Take::AfterListener, Effect::Text)
        );
        for open in [Open::PickerAsking, Open::Picker] {
            assert_eq!(
                chord(shortcuts, 19, open),
                (Take::AfterListener, Effect::Text),
                "the copy-text shortcut always opens the direct picker"
            );
        }
        assert_eq!(
            chord(unified(), 19, Open::Nothing),
            (Take::No, Effect::None)
        );
    }

    #[test]
    fn the_unified_bars_three_shortcuts_switch_the_open_picker_between_its_modes() {
        const { assert!(FOUR == 21 && FIVE == 23 && SIX == 22) };
        // Open or still asking, every one of them is the bar's own mode,
        // whichever opened it: ⌘⇧4 → ⌘⇧5 → ⌘⇧6 and back again.
        for open in [Open::Picker, Open::PickerAsking] {
            for (code, effect) in [
                (FIVE, Effect::Purpose(picker::Purpose::Record)),
                (SIX, Effect::Annotate),
                (FOUR, Effect::Purpose(picker::Purpose::Shot)),
                (SIX, Effect::Annotate),
                (FIVE, Effect::Purpose(picker::Purpose::Record)),
                (FOUR, Effect::Purpose(picker::Purpose::Shot)),
            ] {
                assert_eq!(
                    chord(unified(), code, open),
                    (Take::AfterListener, effect),
                    "⌘⇧ key {code} with {open:?}"
                );
            }
        }
        // A menu of the bar's is open: the keys are taken and do nothing.
        for code in [FOUR, FIVE, SIX] {
            assert_eq!(
                chord(unified(), code, Open::PickerMenu),
                (Take::AfterListener, Effect::None)
            );
        }
        // From nothing each starts its own.
        assert_eq!(chord(unified(), FOUR, Open::Nothing).1, Effect::Begin);
        assert_eq!(chord(unified(), FIVE, Open::Nothing).1, Effect::Record);
        assert_eq!(chord(unified(), SIX, Open::Nothing).1, Effect::Annotate);
        // The recording toolbar keeps its own answers; ⌘⇧6 isn't one.
        assert_eq!(
            chord(unified(), SIX, Open::Toolbar),
            (Take::AfterListener, Effect::None)
        );
        assert_eq!(
            chord(unified(), FIVE, Open::Toolbar).1,
            Effect::CloseToolbar
        );
    }

    #[test]
    fn a_held_switch_switches_once_and_its_release_goes_with_it() {
        let mut taken = Taken::default();
        let mut key = press(FIVE, COMMAND_SHIFT);
        assert_eq!(
            taken.decide(key, unified(), Open::Picker, false, false).1,
            Effect::Purpose(picker::Purpose::Record)
        );
        key.repeat = true;
        assert_eq!(
            taken.decide(key, unified(), Open::Picker, false, false),
            (Take::AfterListener, Effect::None)
        );
        assert_eq!(
            taken.decide(release(FIVE), unified(), Open::Picker, false, false),
            (Take::AfterListener, Effect::None)
        );
        assert_eq!(taken.0, 0);
    }

    #[test]
    fn without_the_lab_the_open_picker_swallows_its_shortcuts_and_six_passes() {
        let plain = Shortcuts {
            annotate: None,
            unified: false,
            ..unified()
        };
        for code in [FOUR, FIVE] {
            for open in [Open::Picker, Open::PickerAsking, Open::PickerMenu] {
                assert_eq!(
                    chord(plain, code, open),
                    (Take::AfterListener, Effect::None)
                );
            }
        }
        // ⌘⇧6 is macOS's own, or whoever else's: never taken.
        for open in [Open::Nothing, Open::Picker, Open::Toolbar] {
            assert_eq!(chord(plain, SIX, open), (Take::No, Effect::None));
        }
    }
    #[test]
    fn the_shortcut_opens_the_picker_and_its_release_stays_with_it() {
        let mut taken = Taken::default();
        assert_eq!(
            taken.decide(
                press(21, COMMAND_SHIFT),
                hotkey(),
                Open::Nothing,
                false,
                false
            ),
            (Take::AfterListener, Effect::Begin)
        );
        assert_eq!(
            taken.decide(release(21), hotkey(), Open::Picker, false, false),
            (Take::AfterListener, Effect::None)
        );
        assert_eq!(taken.0, 0);
    }

    #[test]
    fn a_held_shortcut_opens_one_picker() {
        let mut taken = Taken::default();
        let mut repeat = press(21, COMMAND_SHIFT);
        repeat.repeat = true;
        taken.decide(
            press(21, COMMAND_SHIFT),
            hotkey(),
            Open::Nothing,
            false,
            false,
        );
        assert_eq!(
            taken.decide(repeat, hotkey(), Open::Picker, false, false),
            (Take::AfterListener, Effect::None)
        );
    }

    #[test]
    fn escape_cancels_a_countdown_before_dismissing_a_hovered_card() {
        let shortcuts = Shortcuts {
            countdown: true,
            ..hotkey()
        };
        let mut taken = Taken::default();
        assert_eq!(
            taken.decide(press(ESCAPE, 0), shortcuts, Open::Nothing, true, false),
            (Take::Only, Effect::CancelTimer)
        );
        assert_eq!(
            taken.decide(release(ESCAPE), hotkey(), Open::Nothing, false, false),
            (Take::Only, Effect::None)
        );
        assert_eq!(
            taken.decide(
                press(ESCAPE, COMMAND),
                shortcuts,
                Open::Nothing,
                false,
                false
            ),
            (Take::No, Effect::None)
        );
    }

    #[test]
    fn escape_and_space_belong_to_the_open_picker_only() {
        let mut taken = Taken::default();
        assert_eq!(
            taken.decide(press(ESCAPE, 0), hotkey(), Open::Nothing, false, false),
            (Take::No, Effect::None)
        );
        assert_eq!(
            taken.decide(press(SPACE, 0), hotkey(), Open::Picker, false, false),
            (Take::AfterListener, Effect::Toggle)
        );
        assert_eq!(
            taken.decide(press(ESCAPE, 0), hotkey(), Open::Picker, false, false),
            (Take::Only, Effect::Cancel)
        );
        // Escape's release goes with it even once the picker closed.
        assert_eq!(
            taken.decide(release(ESCAPE), hotkey(), Open::Nothing, false, false),
            (Take::Only, Effect::None)
        );
    }

    #[test]
    fn tab_flips_the_open_unified_picker_and_passes_everywhere_else() {
        const SHIFT: u64 = 0x2_0000;
        let mut taken = Taken::default();
        assert_eq!(
            taken.decide(press(TAB, 0), unified(), Open::Picker, false, false),
            (Take::AfterListener, Effect::Flip)
        );
        // Held, it flips once, and its release goes with it.
        let held = Key {
            repeat: true,
            ..press(TAB, 0)
        };
        assert_eq!(
            taken.decide(held, unified(), Open::Picker, false, false),
            (Take::AfterListener, Effect::None)
        );
        assert_eq!(
            taken.decide(release(TAB), unified(), Open::Nothing, false, false),
            (Take::AfterListener, Effect::None)
        );
        // The classic picker, a menu open on the bar, a picker still asking,
        // the recording toolbar and nothing at all leave Tab to the app.
        let pass = (Take::No, Effect::None);
        assert_eq!(
            taken.decide(press(TAB, 0), hotkey(), Open::Picker, false, false),
            pass
        );
        for open in [
            Open::PickerMenu,
            Open::PickerAsking,
            Open::Toolbar,
            Open::ToolbarMenu,
            Open::Nothing,
        ] {
            assert_eq!(
                taken.decide(press(TAB, 0), unified(), open, false, false),
                pass,
                "{open:?}"
            );
        }
        // ⌘Tab still switches apps, and Shift stays Annotate's.
        for flags in [COMMAND, SHIFT, COMMAND_SHIFT] {
            assert_eq!(
                taken.decide(press(TAB, flags), unified(), Open::Picker, false, false),
                pass
            );
        }
        // Shortcuts paused: Tab passes, as every key does.
        assert_eq!(
            taken.decide(press(TAB, 0), unified(), Open::Picker, false, true),
            pass
        );
        assert_eq!(taken.0, 0, "nothing left held");
    }

    #[test]
    fn return_captures_full_screen_in_open_unified_picker_and_passes_elsewhere() {
        const SHIFT: u64 = 0x2_0000;
        let mut taken = Taken::default();
        assert_eq!(
            taken.decide(press(RETURN, 0), unified(), Open::Picker, false, false),
            (Take::AfterListener, Effect::FullScreen)
        );
        let held = Key {
            repeat: true,
            ..press(RETURN, 0)
        };
        assert_eq!(
            taken.decide(held, unified(), Open::Picker, false, false),
            (Take::AfterListener, Effect::None)
        );
        assert_eq!(
            taken.decide(release(RETURN), unified(), Open::Nothing, false, false),
            (Take::AfterListener, Effect::None)
        );

        let pass = (Take::No, Effect::None);
        // Classic picker, open menu on bar, permission still asking, or modifiers pass Return.
        assert_eq!(
            taken.decide(press(RETURN, 0), hotkey(), Open::Picker, false, false),
            pass
        );
        for open in [Open::PickerMenu, Open::PickerAsking, Open::ToolbarMenu] {
            assert_eq!(
                taken.decide(press(RETURN, 0), unified(), open, false, false),
                pass,
                "{open:?}"
            );
        }
        for flags in [COMMAND, SHIFT, COMMAND_SHIFT] {
            assert_eq!(
                taken.decide(press(RETURN, flags), unified(), Open::Picker, false, false),
                pass
            );
        }
        assert_eq!(taken.0, 0);
    }

    #[test]
    fn other_keys_and_other_chords_pass() {
        let mut taken = Taken::default();
        assert_eq!(
            taken.decide(press(21, 0x10_0000), hotkey(), Open::Nothing, false, false),
            (Take::No, Effect::None)
        );
        assert_eq!(
            taken.decide(press(0, 0), hotkey(), Open::Picker, false, false),
            (Take::No, Effect::None)
        );
        assert_eq!(
            taken.decide(
                press(21, COMMAND_SHIFT),
                Shortcuts::default(),
                Open::Nothing,
                false,
                false
            ),
            (Take::No, Effect::None)
        );
    }

    #[test]
    fn the_record_shortcut_debounces_a_stop_but_the_menu_item_never_does() {
        let quick = std::time::Duration::from_millis(10);
        assert!(stop_is_debounced(true, quick));
        assert!(!stop_is_debounced(false, quick));
        assert!(!stop_is_debounced(true, STOP_DEBOUNCE));
        assert!(!stop_is_debounced(false, STOP_DEBOUNCE));
    }

    #[test]
    fn the_record_shortcut_records_and_never_while_the_picker_shows() {
        let mut taken = Taken::default();
        let shortcuts = Shortcuts {
            record: Some(HotkeyBinding::screenshot_stable_default().runtime()),
            shot: None,
            ..Shortcuts::default()
        };
        assert_eq!(
            taken.decide(
                press(21, COMMAND_SHIFT),
                shortcuts,
                Open::Nothing,
                false,
                false
            ),
            (Take::AfterListener, Effect::Record)
        );
        taken.decide(release(21), shortcuts, Open::Nothing, false, false);
        assert_eq!(
            taken.decide(
                press(21, COMMAND_SHIFT),
                shortcuts,
                Open::Picker,
                false,
                false
            ),
            (Take::AfterListener, Effect::None)
        );
    }

    #[test]
    fn stop_only_record_shortcut_masks_press_repeat_and_release_and_respects_suspension() {
        let shortcuts = Shortcuts {
            record: Some(HotkeyBinding::screenshot_record_stable_default().runtime()),
            ..Shortcuts::default()
        };
        let mut taken = Taken::default();
        assert_eq!(
            taken.decide(
                press(FIVE, COMMAND_SHIFT),
                shortcuts,
                Open::Nothing,
                false,
                false
            ),
            (Take::AfterListener, Effect::Record)
        );
        assert_ne!(taken.0, 0, "the stop press is masked while held");
        let held = Key {
            repeat: true,
            ..press(FIVE, COMMAND_SHIFT)
        };
        assert_eq!(
            taken.decide(held, shortcuts, Open::Nothing, false, false),
            (Take::AfterListener, Effect::None)
        );
        // Even after labs turn off and the runtime shortcut disappears, the
        // release of the swallowed press stays swallowed and clears the mask.
        assert_eq!(
            taken.decide(
                release(FIVE),
                Shortcuts::default(),
                Open::Nothing,
                false,
                false
            ),
            (Take::AfterListener, Effect::None)
        );
        assert_eq!(taken.0, 0, "the key mask clears on release");

        // Suspended shortcuts pass through even when the stop-only chord is
        // present, and no mask is set.
        let mut taken = Taken::default();
        assert_eq!(
            taken.decide(
                press(FIVE, COMMAND_SHIFT),
                shortcuts,
                Open::Nothing,
                false,
                true
            ),
            (Take::No, Effect::None)
        );
        assert_eq!(taken.0, 0, "a suspended press is not masked");
    }

    #[test]
    fn hud_recording_keeps_the_tap_live_after_the_capture_lab_turns_off() {
        assert!(tap_inactive(false, Open::Nothing, false, false, false));
        assert!(!tap_inactive(false, Open::Nothing, false, false, true));
        assert!(!tap_inactive(false, Open::Nothing, true, false, false));
        assert!(!tap_inactive(false, Open::Nothing, false, true, false));
        assert!(!tap_inactive(true, Open::Nothing, false, false, false));
        assert!(!tap_inactive(false, Open::Picker, false, false, false));
    }

    #[test]
    fn a_hovered_card_takes_its_keys_and_only_then() {
        let mut taken = Taken::default();
        let command = |code| press(code, COMMAND | 0x8);
        assert_eq!(
            taken.decide(command(KEY_C), hotkey(), Open::Nothing, true, false),
            (Take::AfterListener, Effect::Card(CardKey::Copy))
        );
        taken.decide(release(KEY_C), hotkey(), Open::Nothing, true, false);
        assert_eq!(
            taken.decide(command(KEY_W), hotkey(), Open::Nothing, true, false),
            (Take::AfterListener, Effect::Card(CardKey::Close))
        );
        assert_eq!(
            taken.decide(press(ESCAPE, 0), hotkey(), Open::Nothing, true, false),
            (Take::Only, Effect::Card(CardKey::Close))
        );
        assert_eq!(
            taken.decide(press(RETURN, 0), hotkey(), Open::Nothing, true, false),
            (Take::AfterListener, Effect::Card(CardKey::Keep))
        );
        // Off the cards, with another modifier, or while picking: not ours.
        let mut taken = Taken::default();
        assert_eq!(
            taken.decide(command(KEY_C), hotkey(), Open::Nothing, false, false),
            (Take::No, Effect::None)
        );
        assert_eq!(
            taken.decide(
                press(KEY_C, COMMAND_SHIFT),
                hotkey(),
                Open::Nothing,
                true,
                false
            ),
            (Take::No, Effect::None)
        );
        assert_eq!(
            taken.decide(press(ESCAPE, 0), hotkey(), Open::Picker, true, false),
            (Take::Only, Effect::Cancel)
        );
    }

    #[test]
    fn recording_a_shortcut_takes_nothing() {
        let mut taken = Taken::default();
        assert_eq!(
            taken.decide(
                press(21, COMMAND_SHIFT),
                hotkey(),
                Open::Nothing,
                false,
                true
            ),
            (Take::No, Effect::None)
        );
    }

    #[test]
    fn a_large_shot_shrinks_for_its_thumbnail() {
        let rgba = [10u8, 20, 30, 255].repeat(8 * 4);
        let (w, h, small) = shrink(8, 4, &rgba, 4);
        assert_eq!((w, h), (4, 2));
        assert_eq!(&small[..4], &[10, 20, 30, 255]);
        let (w, h, same) = shrink(8, 4, &rgba, 8);
        assert_eq!((w, h, same.len()), (8, 4, rgba.len()));
    }

    #[test]
    fn the_toolbar_takes_escape_return_and_its_shortcut_and_leaves_the_shot() {
        let mut taken = Taken::default();
        let shortcuts = Shortcuts {
            shot: Some(HotkeyBinding::screenshot_stable_default().runtime()),
            record: Some(HotkeyBinding::screenshot_record_stable_default().runtime()),
            ..Shortcuts::default()
        };
        // With one of its menus open, Escape and Return go to the menu.
        let menu = Open::ToolbarMenu;
        for code in [ESCAPE, RETURN] {
            assert_eq!(
                taken.decide(press(code, 0), shortcuts, menu, false, false),
                (Take::No, Effect::None)
            );
            taken.decide(release(code), shortcuts, menu, false, false);
        }
        let toolbar = Open::Toolbar;
        assert_eq!(
            taken.decide(press(ESCAPE, 0), shortcuts, toolbar, false, false),
            (Take::Only, Effect::CloseToolbar)
        );
        taken.decide(release(ESCAPE), shortcuts, toolbar, false, false);
        assert_eq!(
            taken.decide(press(RETURN, 0), shortcuts, toolbar, true, false),
            (Take::AfterListener, Effect::RecordNow)
        );
        taken.decide(release(RETURN), shortcuts, toolbar, false, false);
        assert_eq!(
            taken.decide(press(RETURN, COMMAND), shortcuts, toolbar, false, false),
            (Take::No, Effect::None)
        );
        assert_eq!(
            taken.decide(press(23, COMMAND_SHIFT), shortcuts, toolbar, false, false),
            (Take::AfterListener, Effect::CloseToolbar)
        );
        taken.decide(release(23), shortcuts, toolbar, false, false);
        assert_eq!(
            taken.decide(press(21, COMMAND_SHIFT), shortcuts, toolbar, false, false),
            (Take::AfterListener, Effect::None)
        );
        assert_eq!(
            taken.decide(
                press(23, COMMAND_SHIFT),
                shortcuts,
                Open::Nothing,
                false,
                false
            ),
            (Take::AfterListener, Effect::Record)
        );
    }

    #[test]
    fn a_granted_freeze_owns_keys_until_release_even_after_escape() {
        use crate::app_settings::RecordKind;
        for shortcuts in [hotkey(), unified()] {
            let mut front = picker::Front::new();
            let id = front
                .begin_picker(picker::Purpose::Shot, RecordKind::Area)
                .unwrap();
            let mut taken = Taken::default();
            let commands = [SPACE, RETURN, TAB];
            for code in commands {
                assert_eq!(
                    taken
                        .decide(
                            press(code, 0),
                            shortcuts,
                            front.open(|| false),
                            false,
                            false
                        )
                        .0,
                    Take::No
                );
            }
            assert!(front.begin_freeze(id));
            let open = front.open(|| false);
            assert_eq!(open, Open::Freezing);
            for code in commands {
                assert_eq!(
                    taken.decide(press(code, 0), shortcuts, open, false, false),
                    (Take::AfterListener, Effect::None)
                );
            }
            assert_eq!(
                taken.decide(press(ESCAPE, 0), shortcuts, open, false, false),
                (Take::Only, Effect::Cancel)
            );
            assert_eq!(front.cancel_picker(), Some(id));
            let closed = front.open(|| false);
            for code in commands {
                let mut held = press(code, 0);
                held.repeat = true;
                assert_eq!(
                    taken.decide(held, shortcuts, closed, false, false),
                    (Take::AfterListener, Effect::None)
                );
                assert_eq!(
                    taken
                        .decide(release(code), shortcuts, closed, false, false)
                        .0,
                    Take::AfterListener
                );
            }
            assert_eq!(
                taken
                    .decide(release(ESCAPE), shortcuts, closed, false, false)
                    .0,
                Take::Only
            );
            assert_eq!(taken.0, 0);
        }
    }

    #[test]
    fn loading_toolbar_refuses_return_and_asking_picker_refuses_space() {
        let mut taken = Taken::default();
        let shortcuts = Shortcuts {
            shot: Some(HotkeyBinding::screenshot_stable_default().runtime()),
            record: Some(HotkeyBinding::screenshot_record_stable_default().runtime()),
            ..Shortcuts::default()
        };

        // While the toolbar is still reading permission/devices, Return must
        // pass through rather than driving a stale overlay.
        assert_eq!(
            taken.decide(
                press(RETURN, 0),
                shortcuts,
                Open::ToolbarLoading,
                false,
                false
            ),
            (Take::No, Effect::None)
        );
        // Escape and the record shortcut still cancel the in-flight open.
        assert_eq!(
            taken.decide(
                press(ESCAPE, 0),
                shortcuts,
                Open::ToolbarLoading,
                false,
                false
            ),
            (Take::Only, Effect::CloseToolbar)
        );
        taken.decide(release(ESCAPE), shortcuts, Open::Nothing, false, false);
        assert_eq!(
            taken.decide(
                press(23, COMMAND_SHIFT),
                shortcuts,
                Open::ToolbarLoading,
                false,
                false
            ),
            (Take::AfterListener, Effect::CloseToolbar)
        );
        taken.decide(release(23), shortcuts, Open::Nothing, false, false);

        // While the picker is awaiting Screen Recording permission, Space
        // passes through instead of toggling an invisible picker; Escape cancels.
        assert_eq!(
            taken.decide(press(SPACE, 0), shortcuts, Open::PickerAsking, false, false),
            (Take::No, Effect::None)
        );
        assert_eq!(
            taken.decide(
                press(ESCAPE, 0),
                shortcuts,
                Open::PickerAsking,
                false,
                false
            ),
            (Take::Only, Effect::Cancel)
        );
    }

    #[test]
    fn picker_menu_lets_escape_and_space_through_and_swallows_shortcuts() {
        let mut taken = Taken::default();
        let shortcuts = Shortcuts {
            shot: Some(HotkeyBinding::screenshot_stable_default().runtime()),
            record: Some(HotkeyBinding::screenshot_record_stable_default().runtime()),
            ..Shortcuts::default()
        };
        for code in [ESCAPE, SPACE] {
            assert_eq!(
                taken.decide(press(code, 0), shortcuts, Open::PickerMenu, false, false),
                (Take::No, Effect::None)
            );
            taken.decide(release(code), shortcuts, Open::PickerMenu, false, false);
        }
        for code in [21, 23] {
            assert_eq!(
                taken.decide(
                    press(code, COMMAND_SHIFT),
                    shortcuts,
                    Open::PickerMenu,
                    false,
                    false
                ),
                (Take::AfterListener, Effect::None)
            );
            taken.decide(release(code), shortcuts, Open::PickerMenu, false, false);
        }
    }

    #[test]
    fn modified_space_and_escape_pass_through_and_return_is_blocked_mid_drag() {
        const CTRL: u64 = 0x4_0000;
        const OPT: u64 = 0x8_0000;
        let mut taken = Taken::default();

        // ⌘Space (Spotlight/Raycast), ⌃Space, and ⌥Space pass through when picker is open.
        for flags in [COMMAND, CTRL, OPT, COMMAND_SHIFT] {
            assert_eq!(
                taken.decide(press(SPACE, flags), unified(), Open::Picker, false, false),
                (Take::No, Effect::None),
                "Space with flags {flags:#x} must not be swallowed"
            );
        }
        // ⌘⌥Esc (Force Quit) passes through when picker or toolbar is open.
        for open in [
            Open::Picker,
            Open::PickerAsking,
            Open::Toolbar,
            Open::ToolbarLoading,
        ] {
            assert_eq!(
                taken.decide(press(ESCAPE, COMMAND | OPT), unified(), open, false, false),
                (Take::No, Effect::None),
                "⌘⌥Esc with {open:?} must not be swallowed"
            );
        }

        // Bare Return while an Area drag is active does not fire FullScreen.
        let dragging = Shortcuts {
            dragging: true,
            ..unified()
        };
        assert_eq!(
            taken.decide(press(RETURN, 0), dragging, Open::Picker, false, false),
            (Take::AfterListener, Effect::None)
        );
        assert_eq!(
            taken.decide(release(RETURN), dragging, Open::Picker, false, false),
            (Take::AfterListener, Effect::None)
        );
        assert_eq!(taken.0, 0);
    }

    fn shortcut(code: u16) -> RuntimeHotkey {
        HotkeyBinding {
            key: Some(crate::app_settings::HotkeyKey {
                code,
                label: format!("k{code}"),
            }),
            ..HotkeyBinding::screenshot_stable_default()
        }
        .runtime()
    }

    #[test]
    fn window_screen_and_history_shortcuts_have_their_own_effects() {
        const WINDOW: u16 = 24;
        const SCREEN: u16 = 27;
        const HISTORY: u16 = 29;
        let shortcuts = Shortcuts {
            window: Some(shortcut(WINDOW)),
            screen: Some(shortcut(SCREEN)),
            history: Some(shortcut(HISTORY)),
            ..Shortcuts::default()
        };
        let mut taken = Taken::default();
        for open in [
            Open::Nothing,
            Open::PickerAsking,
            Open::Freezing,
            Open::Picker,
        ] {
            assert_eq!(
                taken.decide(press(WINDOW, COMMAND_SHIFT), shortcuts, open, false, false),
                (Take::AfterListener, Effect::Window),
                "window with {open:?}"
            );
            taken.decide(release(WINDOW), shortcuts, open, false, false);
            assert_eq!(
                taken.decide(press(SCREEN, COMMAND_SHIFT), shortcuts, open, false, false),
                (Take::AfterListener, Effect::Screen),
                "screen with {open:?}"
            );
            taken.decide(release(SCREEN), shortcuts, open, false, false);
        }
        // A bar menu and the recording toolbar keep the screenshot keys.
        for open in [
            Open::PickerMenu,
            Open::Toolbar,
            Open::ToolbarLoading,
            Open::ToolbarMenu,
        ] {
            for code in [WINDOW, SCREEN, HISTORY] {
                assert_eq!(
                    taken.decide(press(code, COMMAND_SHIFT), shortcuts, open, false, false),
                    (Take::AfterListener, Effect::None),
                    "{code} with {open:?}"
                );
                taken.decide(release(code), shortcuts, open, false, false);
            }
        }
        // History toggles from idle or over a picker.
        for open in [Open::Nothing, Open::Picker] {
            assert_eq!(
                taken.decide(press(HISTORY, COMMAND_SHIFT), shortcuts, open, false, false),
                (Take::AfterListener, Effect::History),
                "history with {open:?}"
            );
            taken.decide(release(HISTORY), shortcuts, open, false, false);
        }
        assert_eq!(taken.0, 0);
    }

    #[test]
    fn new_shortcuts_ignore_key_repeats_until_release() {
        const WINDOW: u16 = 24;
        const SCREEN: u16 = 27;
        const HISTORY: u16 = 29;
        let shortcuts = Shortcuts {
            window: Some(shortcut(WINDOW)),
            screen: Some(shortcut(SCREEN)),
            history: Some(shortcut(HISTORY)),
            ..Shortcuts::default()
        };
        for (code, effect) in [
            (WINDOW, Effect::Window),
            (SCREEN, Effect::Screen),
            (HISTORY, Effect::History),
        ] {
            let mut taken = Taken::default();
            assert_eq!(
                taken.decide(
                    press(code, COMMAND_SHIFT),
                    shortcuts,
                    Open::Nothing,
                    false,
                    false
                ),
                (Take::AfterListener, effect)
            );
            let held = Key {
                repeat: true,
                ..press(code, COMMAND_SHIFT)
            };
            assert_eq!(
                taken.decide(held, shortcuts, Open::Nothing, false, false),
                (Take::AfterListener, Effect::None)
            );
            assert_eq!(
                taken.decide(release(code), shortcuts, Open::Nothing, false, false),
                (Take::AfterListener, Effect::None)
            );
            assert_eq!(taken.0, 0);
        }
    }

    #[test]
    fn unified_picker_dedicated_shortcuts_bypass_the_bar_while_area_still_cycles() {
        const WINDOW: u16 = 24;
        const SCREEN: u16 = 27;
        const HISTORY: u16 = 29;
        let shortcuts = Shortcuts {
            window: Some(shortcut(WINDOW)),
            screen: Some(shortcut(SCREEN)),
            history: Some(shortcut(HISTORY)),
            ..unified()
        };
        assert_eq!(
            chord(shortcuts, WINDOW, Open::Picker),
            (Take::AfterListener, Effect::Window)
        );
        assert_eq!(
            chord(shortcuts, SCREEN, Open::Picker),
            (Take::AfterListener, Effect::Screen)
        );
        assert_eq!(
            chord(shortcuts, HISTORY, Open::Picker),
            (Take::AfterListener, Effect::History)
        );
        // The area shortcut keeps its existing unified cycling behavior.
        assert_eq!(
            chord(shortcuts, FOUR, Open::Picker),
            (Take::AfterListener, Effect::Purpose(picker::Purpose::Shot))
        );
    }

    #[test]
    fn direct_area_shortcut_opens_or_switches_the_picker_once_per_press() {
        const AREA: u16 = 20;
        let shortcuts = Shortcuts {
            area: Some(shortcut(AREA)),
            ..unified()
        };
        assert_eq!(
            chord(shortcuts, AREA, Open::Nothing),
            (Take::AfterListener, Effect::Area)
        );
        for open in [Open::Picker, Open::PickerAsking, Open::Freezing] {
            assert_eq!(
                chord(shortcuts, AREA, open),
                (Take::AfterListener, Effect::Area),
                "area with {open:?}"
            );
        }
        // The classic picker switches to a direct area too.
        let classic = Shortcuts {
            area: Some(shortcut(AREA)),
            ..Shortcuts::default()
        };
        assert_eq!(
            chord(classic, AREA, Open::Picker),
            (Take::AfterListener, Effect::Area)
        );
        // A menu, the recording toolbar, and a held repeat do not fire it.
        for open in [
            Open::PickerMenu,
            Open::Toolbar,
            Open::ToolbarLoading,
            Open::ToolbarMenu,
        ] {
            assert_eq!(
                chord(shortcuts, AREA, open),
                (Take::AfterListener, Effect::None),
                "area with {open:?}"
            );
        }
        let mut taken = Taken::default();
        assert_eq!(
            taken.decide(
                press(AREA, COMMAND_SHIFT),
                shortcuts,
                Open::Nothing,
                false,
                false
            ),
            (Take::AfterListener, Effect::Area)
        );
        let held = Key {
            repeat: true,
            ..press(AREA, COMMAND_SHIFT)
        };
        assert_eq!(
            taken.decide(held, shortcuts, Open::Nothing, false, false),
            (Take::AfterListener, Effect::None)
        );
        assert_eq!(
            taken.decide(release(AREA), shortcuts, Open::Nothing, false, false),
            (Take::AfterListener, Effect::None)
        );
        assert_eq!(taken.0, 0);
    }

    #[test]
    fn reset_tap_clears_swallowed_keys_dropped_while_tap_was_disabled() {
        const SHIFT: u64 = 0x2_0000;
        TAKEN.lock().unwrap().0 = 1u128 << ESCAPE;
        reset_tap_with(SHIFT);
        assert_eq!(TAKEN.lock().unwrap().0, 0);
        shift::watch_flags(SHIFT, true);
        assert!(
            !shift::complete_hold(1, SHIFT, true),
            "Shift already held when tap re-enables does not false-trigger Annotate"
        );
        shift::arm(0);
        assert_eq!(
            key(release(ESCAPE)),
            Take::No,
            "stale Escape release is not swallowed after tap reset"
        );
    }
}
