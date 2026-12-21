//! macOS capture: NSWorkspace for the frontmost app, CoreGraphics modifier/pointer state and
//! synthetic paste, and ScreenCaptureKit for displays, windows and the recording.

use std::ffi::c_void;
use std::path::PathBuf;
use std::ptr;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use screencapturekit::prelude::*;
use screencapturekit::screenshot_manager::{CGImageExt, SCScreenshotManager};

use super::{
    CANDIDATE_EDGE, CANDIDATE_EDGE_NO_VIDEO, FRAME_SAMPLE_INTERVAL, Sampler, capture_size,
    clean_label, pick_display,
};
use crate::log::scrawl_log;
use crate::model::{CaptureMode, RgbaFrame, TargetInfo};

/// Recordings may hold up to twice a frame's size in points (Retina pixels).
pub const MAX_CAPTURE_SCALE: f64 = 2.0;

pub(crate) use super::macos_recording::FinishingMovie;
use super::macos_recording::{offset_ms, start_recording};
#[cfg(test)]
use super::macos_recording::{recording_long_edge, recording_plan, source_among};

#[path = "macos/private_windows.rs"]
mod private_windows;

use private_windows::{WindowExclusion, private_target_error};
pub use private_windows::{
    history_excluded_window, is_private_excluded, private_excluded_windows,
    set_history_excluded_window, set_private_excluded_windows,
};

pub fn main_display_id() -> u32 {
    unsafe { CGMainDisplayID() }
}

/// CGWindowList's windows, front to back, in an autorelease pool.
pub(super) fn raw_windows_now() -> Vec<crate::windows::RawWindow> {
    objc2::rc::autoreleasepool(|_| crate::windows::raw_windows())
}

/// Whether `pid` runs `scrawl-helper` (the iPhone mirror), going by its executable.
pub(super) fn is_helper_process(pid: i32) -> bool {
    static HELPERS: std::sync::OnceLock<Vec<PathBuf>> = std::sync::OnceLock::new();
    let helpers = HELPERS.get_or_init(|| {
        crate::helper::path()
            .ok()
            .map(|p| std::fs::canonicalize(&p).unwrap_or(p))
            .into_iter()
            .collect()
    });
    let Some(proc_path) = process_path(pid) else {
        return false;
    };
    helpers.contains(&proc_path)
}

fn process_path(pid: i32) -> Option<PathBuf> {
    use std::os::unix::ffi::OsStringExt;
    let mut buf = vec![0_u8; libc::PROC_PIDPATHINFO_MAXSIZE as usize];
    let len = unsafe { libc::proc_pidpath(pid, buf.as_mut_ptr().cast(), buf.len() as u32) };
    let len = usize::try_from(len).ok().filter(|&len| len > 0)?;
    buf.truncate(len);
    Some(PathBuf::from(std::ffi::OsString::from_vec(buf)))
}

type CfTypeRef = *const c_void;
type EventRef = *mut c_void;

const FLAG_SHIFT: u64 = 1 << 17;
const FLAG_CONTROL: u64 = 1 << 18;
const FLAG_ALTERNATE: u64 = 1 << 19;
const FLAG_COMMAND: u64 = 1 << 20;

pub const KEY_V: u16 = 9;

#[link(name = "Carbon", kind = "framework")]
unsafe extern "C" {
    fn TISCopyCurrentKeyboardLayoutInputSource() -> *const c_void;
    fn TISCopyCurrentASCIICapableKeyboardLayoutInputSource() -> *const c_void;
    static kTISPropertyUnicodeKeyLayoutData: *const c_void;
    fn TISGetInputSourceProperty(
        input_source: *const c_void,
        property_key: *const c_void,
    ) -> *const c_void;
    fn UCKeyTranslate(
        layout: *const u8,
        key_code: u16,
        key_action: u16,
        modifier_state: u32,
        keyboard_type: u32,
        options: isize,
        dead_key_state: *mut u32,
        max_length: isize,
        actual_length: *mut isize,
        output: *mut u16,
    ) -> i32;
    fn LMGetKbdType() -> u8;
}

#[repr(C)]
#[derive(Clone, Copy, Debug)]
struct CGPoint {
    x: f64,
    y: f64,
}

#[link(name = "ApplicationServices", kind = "framework")]
unsafe extern "C" {
    fn CGEventCreate(source: *const c_void) -> EventRef;
    fn CGEventCreateKeyboardEvent(
        source: *const c_void,
        virtual_key: u16,
        key_down: bool,
    ) -> EventRef;
    fn CGEventSetFlags(event: EventRef, flags: u64);
    fn CGEventPost(tap: u32, event: EventRef);
    fn CGEventSourceFlagsState(state_id: u32) -> u64;
    fn CGEventGetLocation(event: EventRef) -> CGPoint;
    fn CGMainDisplayID() -> u32;
    fn CGDisplayPixelsWide(display: u32) -> usize;
    fn CGDisplayPixelsHigh(display: u32) -> usize;
    fn CGPreflightScreenCaptureAccess() -> bool;
    fn CGRequestScreenCaptureAccess() -> bool;
    fn AXIsProcessTrusted() -> bool;
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFDataGetBytePtr(data: *const c_void) -> *const u8;
    fn CFRelease(value: CfTypeRef);
}

static LAYOUT_KEY_CODES: std::sync::OnceLock<std::collections::HashMap<char, u16>> =
    std::sync::OnceLock::new();

fn translate_keycode(layout: *const u8, key_code: u16) -> Option<char> {
    if layout.is_null() {
        return None;
    }
    let mut dead_key_state = 0_u32;
    let mut output = [0_u16; 4];
    let mut length = 0_isize;
    let status = unsafe {
        UCKeyTranslate(
            layout,
            key_code,
            3, // kUCKeyActionDisplay
            0,
            u32::from(LMGetKbdType()),
            0,
            &raw mut dead_key_state,
            output.len() as isize,
            &raw mut length,
            output.as_mut_ptr(),
        )
    };
    if status == 0 && length > 0 {
        String::from_utf16(&output[..length as usize])
            .ok()?
            .chars()
            .next()
            .map(|c| c.to_ascii_lowercase())
    } else {
        None
    }
}

/// Builds the active keyboard layout character -> virtual keycode map.
pub fn init_keyboard_layout_map() -> &'static std::collections::HashMap<char, u16> {
    LAYOUT_KEY_CODES.get_or_init(|| {
        let mut map = std::collections::HashMap::new();
        for source in unsafe {
            [
                TISCopyCurrentKeyboardLayoutInputSource(),
                TISCopyCurrentASCIICapableKeyboardLayoutInputSource(),
            ]
        } {
            if source.is_null() {
                continue;
            }
            let data =
                unsafe { TISGetInputSourceProperty(source, kTISPropertyUnicodeKeyLayoutData) };
            if !data.is_null() {
                let bytes = unsafe { CFDataGetBytePtr(data) };
                for code in 0..128_u16 {
                    if let Some(ch) = translate_keycode(bytes, code) {
                        map.entry(ch).or_insert(code);
                    }
                }
            }
            unsafe { CFRelease(source) };
        }
        map
    })
}

pub fn key_code_for_char(ch: char) -> Option<u16> {
    init_keyboard_layout_map()
        .get(&ch.to_ascii_lowercase())
        .copied()
}

pub fn layout_v_keycode() -> u16 {
    key_code_for_char('v').unwrap_or(KEY_V)
}

/// Whether this running copy of Hex may record the screen, by `CGPreflightScreenCaptureAccess`.
pub fn screen_capture_granted() -> bool {
    unsafe { CGPreflightScreenCaptureAccess() }
}

/// A ScreenCaptureKit capture worked in this process (`screen_capture_probe`).
static SCREEN_PROBE_OK: AtomicBool = AtomicBool::new(false);
static SCREEN_PROBE_AT: Mutex<Option<Instant>> = Mutex::new(None);

pub fn screen_capture_usable(probe: bool) -> bool {
    if screen_capture_granted() || SCREEN_PROBE_OK.load(Ordering::Acquire) {
        return true;
    }
    if !probe {
        return false;
    }
    {
        let mut at = SCREEN_PROBE_AT
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if at.is_some_and(|t| t.elapsed() < Duration::from_secs(2)) {
            return false;
        }
        *at = Some(Instant::now());
    }
    let started = Instant::now();
    let result = screen_capture_probe();
    scrawl_log(format!(
        "screen probe after a grant, without relaunching: {} in {} ms",
        match &result {
            Ok((w, h)) => format!("captured {w}x{h}"),
            Err(error) => format!("failed ({error})"),
        },
        started.elapsed().as_millis()
    ));
    let ok = result.is_ok();
    if ok {
        SCREEN_PROBE_OK.store(true, Ordering::Release);
    }
    ok
}

pub fn screen_capture_probe() -> Result<(u32, u32), String> {
    objc2::rc::autoreleasepool(|_| {
        let content =
            SCShareableContent::get().map_err(|e| format!("SCShareableContent: {e:?}"))?;
        let display = content
            .displays()
            .into_iter()
            .next()
            .ok_or("SCShareableContent: no displays")?;
        let filter = SCContentFilter::create()
            .with_display(&display)
            .with_excluding_windows(&[] as &[&SCWindow])
            .build()
            .map_err(|e| format!("SCContentFilter: {e:?}"))?;
        let config = SCStreamConfiguration::new().with_width(64).with_height(40);
        let image = SCScreenshotManager::capture_image(&filter, &config)
            .map_err(|e| format!("SCScreenshotManager: {e:?}"))?;
        let (w, h) = (image.width() as u32, image.height() as u32);
        if w == 0 || h == 0 {
            return Err("SCScreenshotManager: empty image".into());
        }
        Ok((w, h))
    })
}

pub fn request_screen_capture() {
    unsafe {
        let _ = CGRequestScreenCaptureAccess();
    }
}

pub fn accessibility_granted() -> bool {
    unsafe { AXIsProcessTrusted() }
}

/// The ⌃⌥⇧⌘ modifier flags held right now (as `CGEventFlags` bits).
pub fn modifier_flags() -> u64 {
    let flags = unsafe { CGEventSourceFlagsState(0) | CGEventSourceFlagsState(1) };
    flags & (FLAG_COMMAND | FLAG_CONTROL | FLAG_ALTERNATE | FLAG_SHIFT)
}

/// The ⌃⌥⇧⌘ modifier flags held right now, typed.
pub fn held_modifiers() -> crate::hosted_input::Modifiers {
    let flags = modifier_flags();
    crate::hosted_input::Modifiers {
        command: (flags & FLAG_COMMAND) != 0,
        control: (flags & FLAG_CONTROL) != 0,
        option: (flags & FLAG_ALTERNATE) != 0,
        shift: (flags & FLAG_SHIFT) != 0,
    }
}

/// Discovers the current capture target (either a specific window/app or the main display).
pub fn discover_target(window_query: Option<&str>) -> TargetInfo {
    discover_target_at(window_query, current_mouse_location().map(|p| [p.x, p.y]))
}

/// One on-screen window's identity, from ScreenCaptureKit, for naming the display capture it
/// belongs to. Frames are in global top-left points, like the window server's.
#[derive(Clone, Debug, PartialEq)]
struct AppWindow {
    layer: i32,
    bounds: [f64; 4],
    app: String,
    bundle_id: Option<String>,
    title: Option<String>,
}

impl AppWindow {
    fn contains(&self, point: [f64; 2]) -> bool {
        let [x, y, width, height] = self.bounds;
        point[0] >= x && point[0] <= x + width && point[1] >= y && point[1] <= y + height
    }

    fn overlaps(&self, rect: [f64; 4]) -> bool {
        let [x, y, width, height] = self.bounds;
        let [rx, ry, rw, rh] = rect;
        x < rx + rw && x + width > rx && y < ry + rh && y + height > ry
    }

    /// A normal window, or a substantive floating panel (a picker, an accessory app's card), never
    /// a menu bar extra, a pop-up menu or a system overlay.
    fn names_an_app(&self) -> bool {
        let [_, _, width, height] = self.bounds;
        self.layer == 0
            || ((1..crate::windows::PANEL_LAYER_MAX).contains(&self.layer)
                && width >= 120.0
                && height >= 80.0)
    }
}

/// The app window a display capture is about: the topmost app window under `point` on `display`,
/// else the topmost normal window on that display, front to back (`windows` is in that order).
/// `None` when the display has no app window, so the caller can fall back to the frontmost app.
fn display_window<'a>(
    windows: &'a [AppWindow],
    point: Option<[f64; 2]>,
    display: [f64; 4],
) -> Option<&'a AppWindow> {
    let app_windows = || windows.iter().filter(|w| w.names_an_app());
    point
        .and_then(|point| app_windows().find(|w| w.contains(point)))
        .or_else(|| app_windows().find(|w| w.layer == 0 && w.overlaps(display)))
}

/// Like `discover_target`, recording the display under `point` (see `pick_display`).
pub fn discover_target_at(window_query: Option<&str>, point: Option<[f64; 2]>) -> TargetInfo {
    objc2::rc::autoreleasepool(|_| {
        let frontmost = frontmost_app_info();
        let screens = crate::screens::displays();

        let private_excluded = private_excluded_windows();
        let history_excluded = history_excluded_window();
        if let Ok(content) = SCShareableContent::get() {
            if let Some(query) = window_query {
                let q = query.to_lowercase();
                if let Some(win) = content.windows().into_iter().find(|w| {
                    !private_excluded.contains(&w.window_id())
                        && history_excluded != Some(w.window_id())
                        && w.is_on_screen()
                        && w.window_layer() == 0
                        && (w
                            .title()
                            .as_deref()
                            .is_some_and(|t| t.to_lowercase().contains(&q))
                            || w.owning_application()
                                .as_ref()
                                .is_some_and(|a| a.application_name().to_lowercase().contains(&q)))
                }) {
                    let f = win.frame();
                    let rect = [f.origin.x, f.origin.y, f.size.width, f.size.height];
                    let owner = win.owning_application();
                    let (display_id, scale) = display_of(&screens, rect);
                    return TargetInfo {
                        mode: CaptureMode::Window,
                        app: owner.as_ref().map(|a| a.application_name()),
                        bundle_id: owner.as_ref().map(|a| a.bundle_identifier()),
                        window_title: win.title(),
                        window_id: Some(win.window_id()),
                        display_id,
                        frame: crate::screens::with_scale(rect, scale),
                    };
                }
            }

            let displays = content.displays();
            let front_window = frontmost.as_ref().and_then(|(pid, _, _)| {
                let own: Vec<_> = content
                    .windows()
                    .into_iter()
                    .filter(|w| {
                        !private_excluded.contains(&w.window_id())
                            && history_excluded != Some(w.window_id())
                            && w.is_on_screen()
                            && (0..=101).contains(&w.window_layer())
                            && w.owning_application()
                                .as_ref()
                                .is_some_and(|a| a.process_id() == *pid)
                    })
                    .collect();
                let own = crate::windows::in_z_order(own, &raw_windows_now(), |w| w.window_id());
                let first = own.iter().position(|w| w.window_layer() == 0).unwrap_or(0);
                own.into_iter().nth(first)
            });
            // Every app window on screen, front to back, without the host's chrome, helpers and
            // the system's own overlays: what a display capture can be about.
            let our_pid = std::process::id() as i32;
            let windows: Vec<AppWindow> =
                crate::windows::in_z_order(content.windows(), &raw_windows_now(), |w| {
                    w.window_id()
                })
                .into_iter()
                .filter(|w| w.is_on_screen())
                .filter_map(|w| {
                    let owner = w.owning_application()?;
                    let pid = owner.process_id();
                    let app = owner.application_name();
                    if app.is_empty()
                        || pid == our_pid
                        || is_helper_process(pid)
                        || crate::windows::is_passive_system_owner(&app)
                        || crate::windows::is_system_prompt_owner(&app)
                    {
                        return None;
                    }
                    let f = w.frame();
                    let bundle_id = owner.bundle_identifier();
                    Some(AppWindow {
                        layer: w.window_layer(),
                        bounds: [f.origin.x, f.origin.y, f.size.width, f.size.height],
                        app,
                        bundle_id: (!bundle_id.is_empty()).then_some(bundle_id),
                        title: w.title(),
                    })
                })
                .collect();
            let rects: Vec<[f64; 4]> = displays
                .iter()
                .map(|d| {
                    let f = d.frame();
                    [f.origin.x, f.origin.y, f.size.width, f.size.height]
                })
                .collect();
            let focused = front_window.as_ref().map(|w| {
                let f = w.frame();
                [f.origin.x, f.origin.y, f.size.width, f.size.height]
            });
            if let Some(display) = displays.get(pick_display(&rects, point, focused)) {
                let f = display.frame();
                let rect = [f.origin.x, f.origin.y, f.size.width, f.size.height];
                // The window under the pointer on the recorded display names the app, even when
                // another display's window (or none) is frontmost; only a display with no app
                // window falls back to the global frontmost app.
                let window = display_window(&windows, point, rect);
                let (app, bundle_id, window_title) = match window {
                    Some(window) => (
                        Some(window.app.clone()),
                        window.bundle_id.clone(),
                        window.title.clone(),
                    ),
                    None => (
                        frontmost.as_ref().map(|(_, name, _)| name.clone()),
                        frontmost.as_ref().and_then(|(_, _, bid)| bid.clone()),
                        front_window.as_ref().and_then(|w| w.title()),
                    ),
                };
                let scale = screens
                    .iter()
                    .find(|s| s.id == display.display_id())
                    .map_or_else(|| display_of(&screens, rect).1, |s| s.scale);
                return TargetInfo {
                    mode: CaptureMode::Display,
                    app,
                    bundle_id,
                    window_title,
                    window_id: None,
                    display_id: display.display_id(),
                    frame: crate::screens::with_scale(rect, scale),
                };
            }
        }

        let rects: Vec<[f64; 4]> = screens.iter().map(|s| s.frame).collect();
        let (display_id, frame) = screens.get(pick_display(&rects, point, None)).map_or_else(
            || {
                let id = unsafe { CGMainDisplayID() };
                let w = (unsafe { CGDisplayPixelsWide(id) } as f64).max(1440.0);
                let h = (unsafe { CGDisplayPixelsHigh(id) } as f64).max(900.0);
                (id, crate::screens::with_scale([0.0, 0.0, w, h], 2.0))
            },
            |s| (s.id, crate::screens::with_scale(s.frame, s.scale)),
        );
        TargetInfo {
            mode: CaptureMode::Display,
            app: frontmost.as_ref().map(|(_, name, _)| name.clone()),
            bundle_id: frontmost.and_then(|(_, _, bid)| bid),
            window_title: None,
            window_id: None,
            display_id,
            frame,
        }
    })
}

fn display_of(screens: &[crate::screens::Screen], rect: [f64; 4]) -> (u32, f64) {
    crate::screens::index_for_rect(screens, rect).map_or_else(
        || (unsafe { CGMainDisplayID() }, 2.0),
        |i| (screens[i].id, screens[i].scale),
    )
}

fn selectable_window(
    id: u32,
    layer: i32,
    size: (f64, f64),
    on_screen: bool,
    owner: Option<(i32, &str)>,
    our_pid: i32,
    allowed_own_window: Option<u32>,
) -> bool {
    let (width, height) = size;
    let normal = layer == 0 && width >= 80.0 && height >= 80.0;
    // Hex's own floating chrome (the full-display picker overlay, HUD, capsules)
    // is never a target, matching what the display path excludes, except for one
    // exact own panel explicitly allowed for still window picks.
    let panel = (1..crate::windows::PANEL_LAYER_MAX).contains(&layer)
        && width >= 120.0
        && height >= 80.0
        && owner.is_some_and(|(pid, app)| {
            (pid != our_pid || allowed_own_window == Some(id))
                && !crate::windows::is_passive_system_owner(app)
                && !crate::windows::is_system_prompt_owner(app)
        });
    on_screen && (normal || panel) && owner.is_some()
}

#[allow(clippy::too_many_arguments)]
fn selectable_window_excluding(
    id: u32,
    layer: i32,
    size: (f64, f64),
    on_screen: bool,
    owner: Option<(i32, &str)>,
    our_pid: i32,
    allowed_own_window: Option<u32>,
    private_excluded: &[u32],
    history_excluded: Option<u32>,
) -> bool {
    !private_excluded.contains(&id)
        && (history_excluded != Some(id) || allowed_own_window == Some(id))
        && selectable_window(
            id,
            layer,
            size,
            on_screen,
            owner,
            our_pid,
            allowed_own_window,
        )
}

/// Lists all on-screen normal (`window_layer == 0`) windows, and substantive floating panels (a
/// picker, an accessory app's card), in front-to-back order for the Window picker.
pub fn list_selectable_windows() -> Vec<TargetInfo> {
    list_selectable_windows_with_allowed_own(None)
}

/// [`list_selectable_windows`], also admitting the exact own-process window
/// `allowed_own_window` when it meets the same layer, bounds and owner rules. Capture History
/// stays out unless it is that exact allowance; every other own-process floating panel stays
/// unavailable.
pub fn list_selectable_windows_with_allowed_own(
    allowed_own_window: Option<u32>,
) -> Vec<TargetInfo> {
    objc2::rc::autoreleasepool(|_| {
        let Ok(content) = SCShareableContent::get() else {
            return Vec::new();
        };
        let screens = crate::screens::displays();
        let our_pid = std::process::id() as i32;

        let private_excluded = private_excluded_windows();
        let history_excluded = history_excluded_window();

        crate::windows::in_z_order(content.windows(), &raw_windows_now(), |w| w.window_id())
            .into_iter()
            .filter(|w| {
                let f = w.frame();
                let owner = w.owning_application();
                let app = owner
                    .as_ref()
                    .map(|a| a.application_name())
                    .unwrap_or_default();
                let fact = owner.as_ref().map(|a| (a.process_id(), app.as_str()));
                selectable_window_excluding(
                    w.window_id(),
                    w.window_layer(),
                    (f.size.width, f.size.height),
                    w.is_on_screen(),
                    fact,
                    our_pid,
                    allowed_own_window,
                    &private_excluded,
                    history_excluded,
                )
            })
            .map(|w| {
                let f = w.frame();
                let rect = [f.origin.x, f.origin.y, f.size.width, f.size.height];
                let (display_id, scale) = display_of(&screens, rect);
                let owner = w.owning_application();
                TargetInfo {
                    mode: CaptureMode::Window,
                    app: owner
                        .as_ref()
                        .map(|a| clean_label(&a.application_name()))
                        .filter(|s| !s.is_empty()),
                    bundle_id: owner.as_ref().map(|a| a.bundle_identifier()),
                    window_title: w.title().map(|t| clean_label(&t)).filter(|t| !t.is_empty()),
                    window_id: Some(w.window_id()),
                    display_id,
                    frame: crate::screens::with_scale(rect, scale),
                }
            })
            .collect()
    })
}

static LAST_EXTERNAL_APP_PID: AtomicI32 = AtomicI32::new(0);

pub fn record_external_frontmost_app() {
    objc2::rc::autoreleasepool(|_| {
        use objc2_app_kit::NSWorkspace;
        let workspace = NSWorkspace::sharedWorkspace();
        if let Some(app) = workspace.frontmostApplication() {
            let pid = app.processIdentifier();
            if pid > 0 && pid != std::process::id() as i32 {
                LAST_EXTERNAL_APP_PID.store(pid, Ordering::Release);
            }
        }
    })
}

pub fn ensure_external_app_active() {
    objc2::rc::autoreleasepool(|_| {
        use objc2_app_kit::{NSApplicationActivationOptions, NSRunningApplication, NSWorkspace};
        let our_pid = std::process::id() as i32;
        let workspace = NSWorkspace::sharedWorkspace();
        let front_pid = workspace
            .frontmostApplication()
            .map_or(0, |a| a.processIdentifier());
        let Some(target_pid) = paste_app(
            front_pid,
            our_pid,
            LAST_EXTERNAL_APP_PID.load(Ordering::Acquire),
        ) else {
            return;
        };
        if target_pid == front_pid {
            LAST_EXTERNAL_APP_PID.store(front_pid, Ordering::Release);
            return;
        }
        if let Some(target_app) =
            NSRunningApplication::runningApplicationWithProcessIdentifier(target_pid)
        {
            #[allow(deprecated)]
            let _ = target_app
                .activateWithOptions(NSApplicationActivationOptions::ActivateIgnoringOtherApps);
            let deadline = Instant::now() + Duration::from_millis(220);
            while Instant::now() < deadline {
                if objc2::rc::autoreleasepool(|_| workspace.frontmostApplication())
                    .is_some_and(|a| a.processIdentifier() == target_pid)
                {
                    break;
                }
                thread::sleep(Duration::from_millis(10));
            }
            thread::sleep(Duration::from_millis(25));
        }
    })
}

fn paste_app(front_pid: i32, our_pid: i32, last_external: i32) -> Option<i32> {
    if front_pid > 0 && front_pid != our_pid {
        return Some(front_pid);
    }
    (last_external > 0 && last_external != our_pid).then_some(last_external)
}

fn key_panel_pid(front: i32) -> Option<i32> {
    let focused = crate::ax::focused_app_pid().filter(|pid| *pid != front)?;
    let raw = raw_windows_now();
    crate::windows::panel_front(&raw, Some(front), Some(focused), std::process::id() as i32)
}

fn counts_as_front(pid: i32, our_pid: i32) -> bool {
    pid > 0 && (pid != our_pid || crate::windows::own_window_in_front(&raw_windows_now(), our_pid))
}

pub fn frontmost_external_pid() -> Option<i32> {
    objc2::rc::autoreleasepool(|_| {
        use objc2_app_kit::NSWorkspace;
        let our_pid = std::process::id() as i32;
        let pid = NSWorkspace::sharedWorkspace()
            .frontmostApplication()
            .map_or(0, |a| a.processIdentifier());
        if counts_as_front(pid, our_pid) {
            return Some(key_panel_pid(pid).unwrap_or(pid));
        }
        let fallback = LAST_EXTERNAL_APP_PID.load(Ordering::Acquire);
        (fallback > 0 && fallback != our_pid).then_some(fallback)
    })
}

pub fn frontmost_app_info() -> Option<(i32, String, Option<String>)> {
    objc2::rc::autoreleasepool(|_| {
        use objc2_app_kit::{NSRunningApplication, NSWorkspace};
        let our_pid = std::process::id() as i32;
        let workspace = NSWorkspace::sharedWorkspace();
        if let Some(app) = workspace.frontmostApplication() {
            let pid = app.processIdentifier();
            if counts_as_front(pid, our_pid) {
                if pid != our_pid {
                    LAST_EXTERNAL_APP_PID.store(pid, Ordering::Release);
                }
                let app = key_panel_pid(pid)
                    .and_then(NSRunningApplication::runningApplicationWithProcessIdentifier)
                    .unwrap_or(app);
                let pid = app.processIdentifier();
                let name = app.localizedName()?.to_string();
                let bundle_id = app.bundleIdentifier().map(|b| b.to_string());
                return Some((pid, name, bundle_id));
            }
        }
        let fallback_pid = LAST_EXTERNAL_APP_PID.load(Ordering::Acquire);
        if fallback_pid > 0 && fallback_pid != our_pid {
            let app = NSRunningApplication::runningApplicationWithProcessIdentifier(fallback_pid)?;
            let name = app.localizedName()?.to_string();
            let bundle_id = app.bundleIdentifier().map(|b| b.to_string());
            return Some((fallback_pid, name, bundle_id));
        }
        None
    })
}

pub(super) fn run_sampler(sampler: Sampler) -> Option<super::Movie> {
    let Sampler {
        target: sampler_target,
        video_output_path,
        movie_quality,
        portal_token: _,
        excluded_window_ids,
        always_excluded,
        own_windows_recorded,
        started_at,
        started_host,
        stopping: thread_stopping,
        urgent: thread_urgent,
        frames: thread_frames,
        failure,
        sample_candidates,
    } = sampler;
    let record_failure = |message: String| {
        let mut slot = failure
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if slot.is_none() {
            *slot = Some(message);
        }
    };
    let hidden = |shown: bool| {
        if shown {
            Vec::new()
        } else {
            excluded_window_ids
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .clone()
        }
    };
    let always = || {
        always_excluded
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    };
    let mut last_shown = own_windows_recorded.load(Ordering::Acquire);
    let mut last_allowed = crate::ALLOWED_OWN_WINDOW.load(Ordering::Acquire);
    let initial_excluded = hidden(last_shown);
    let initial_always_excluded = always();

    let initial_private_excluded = private_excluded_windows();
    let blocked_private_target = private_target_error(&sampler_target, &initial_private_excluded);
    let (mut recording, mut filter_and_config, shot_edge) = objc2::rc::autoreleasepool(|_| {
        let content = shareable_content();
        let recording = match (content.as_ref(), video_output_path) {
            (Some(content), Some(path)) => {
                if let Some(error) = blocked_private_target {
                    record_failure(error.to_owned());
                    None
                } else {
                    let exclude = exclusions(
                        content,
                        &initial_excluded,
                        &initial_always_excluded,
                        !last_shown,
                        last_allowed,
                    );
                    match start_recording(
                        content,
                        &sampler_target,
                        region_rect(&sampler_target),
                        path,
                        exclude,
                        movie_quality,
                    ) {
                        Ok(started) => Some(started),
                        Err(error) => {
                            record_failure(error);
                            None
                        }
                    }
                }
            }
            (None, Some(_)) => {
                record_failure(super::no_screen_reason(None));
                None
            }
            (_, None) => None,
        };
        crate::log::start_metric("sck_ready_ms", started_at);
        let shot_edge = if recording.is_some() {
            CANDIDATE_EDGE
        } else {
            CANDIDATE_EDGE_NO_VIDEO
        };
        let filter_and_config = sample_candidates
            .then_some(())
            .and_then(|()| content.as_ref())
            .and_then(|content| {
                screenshot_filter(
                    content,
                    &sampler_target,
                    &initial_excluded,
                    &initial_always_excluded,
                    !last_shown,
                    last_allowed,
                )
            })
            .map(|filter| (filter, sck_config(&sampler_target, shot_edge)));
        (recording, filter_and_config, shot_edge)
    });
    let mut last_sample = Instant::now()
        .checked_sub(FRAME_SAMPLE_INTERVAL)
        .unwrap_or_else(Instant::now);
    let mut last_excluded = initial_excluded.clone();
    let mut last_always_excluded = initial_always_excluded.clone();
    let mut last_private_excluded = initial_private_excluded;

    let mut prompts = SystemPrompts::new(&sampler_target);
    while !thread_stopping.load(Ordering::Acquire) {
        if let Some((ref mut rec, _)) = recording
            && let Err(error) = rec.health()
        {
            let message = format!("The screen recording stopped: {error}");
            scrawl_log(&message);
            record_failure(message);
            break;
        }
        objc2::rc::autoreleasepool(|_| {
            let shown = own_windows_recorded.load(Ordering::Acquire);
            let allowed = crate::ALLOWED_OWN_WINDOW.load(Ordering::Acquire);
            let cur_always_excluded = always();
            let cur_private_excluded = private_excluded_windows();
            let mut cur_excluded = hidden(shown);
            if prompts.check(started_at) && sample_candidates {
                thread_frames
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .drop_since(prompts.clear_until_ms);
            }
            cur_excluded.extend(&prompts.ids);
            if cur_excluded != last_excluded
                || cur_always_excluded != last_always_excluded
                || cur_private_excluded != last_private_excluded
                || shown != last_shown
                || allowed != last_allowed
            {
                last_excluded.clone_from(&cur_excluded);
                last_always_excluded.clone_from(&cur_always_excluded);
                last_private_excluded = cur_private_excluded;
                last_shown = shown;
                last_allowed = allowed;
                prompts.hidden = sck_lists_windows(&prompts.ids);
                if let Some(content) = shareable_content() {
                    if let Some((ref recording, _)) = recording
                        && let Err(error) = recording.set_exclusions(&exclusions(
                            &content,
                            &cur_excluded,
                            &cur_always_excluded,
                            !shown,
                            allowed,
                        ))
                    {
                        scrawl_log(format!("Recording filter update failed: {error}"));
                    }
                    if sample_candidates
                        && let Some(new_filter) = screenshot_filter(
                            &content,
                            &sampler_target,
                            &cur_excluded,
                            &cur_always_excluded,
                            !shown,
                            allowed,
                        )
                    {
                        filter_and_config =
                            Some((new_filter, sck_config(&sampler_target, shot_edge)));
                    }
                }
            }
            if !sample_candidates {
                return;
            }
            let urgent = thread_urgent.swap(false, Ordering::AcqRel);
            let interval = thread_frames
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .interval();
            if prompts.showing() {
                return;
            }
            if urgent || last_sample.elapsed() >= interval {
                last_sample = Instant::now();
                let t_ms = started_at.elapsed().as_millis() as u64;
                let frame = filter_and_config
                    .as_ref()
                    .and_then(|(filter, config)| capture_sck_frame(filter, config, t_ms));
                if let Some(frame) = frame {
                    thread_frames
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner)
                        .push(frame, urgent);
                }
            }
        });
        thread::park_timeout(Duration::from_millis(30));
    }
    objc2::rc::autoreleasepool(|_| {
        drop(filter_and_config);
        recording.map(|(recording, path)| {
            let hint_ms = offset_ms(started_host, recording.anchor().as_nanos());
            super::Movie::finishing(
                path,
                FinishingMovie {
                    finishing: recording.stop(),
                    started_host,
                    hint_ms,
                },
            )
        })
    })
}

fn shareable_content() -> Option<SCShareableContent> {
    SCShareableContent::get()
        .inspect_err(|err| {
            scrawl_log(format!(
                "SCShareableContent::get() failed: {err:?} (screen recording granted: {})",
                screen_capture_granted()
            ));
        })
        .ok()
}

fn excluded_windows(
    content: &SCShareableContent,
    excluded_window_ids: &[u32],
    always_excluded: &[u32],
    own_chrome: bool,
    allowed_own_window: u32,
) -> Vec<SCWindow> {
    let our_pid = std::process::id() as i32;

    let private_excluded = private_excluded_windows();
    let rules = WindowExclusion {
        our_pid,
        excluded_ids: excluded_window_ids,
        always_excluded,
        private_excluded: &private_excluded,
        own_chrome,
        allowed_own_window,
    };
    content
        .windows()
        .into_iter()
        .filter(|w| {
            rules.excludes(
                w.window_id(),
                || w.owning_application().map(|app| app.process_id()),
                w.window_layer(),
            )
        })
        .collect()
}

fn exclusions(
    content: &SCShareableContent,
    excluded_window_ids: &[u32],
    always_excluded: &[u32],
    own_chrome: bool,
    allowed_own_window: u32,
) -> capture_core::Exclusions {
    capture_core::Exclusions {
        windows: excluded_windows(
            content,
            excluded_window_ids,
            always_excluded,
            own_chrome,
            allowed_own_window,
        )
        .iter()
        .map(SCWindow::window_id)
        .collect(),
        apps: Vec::new(),
    }
}

fn screenshot_filter(
    content: &SCShareableContent,
    target: &TargetInfo,
    excluded_window_ids: &[u32],
    always_excluded: &[u32],
    own_chrome: bool,
    allowed_own_window: u32,
) -> Option<SCContentFilter> {
    if private_target_error(target, &private_excluded_windows()).is_some() {
        return None;
    }
    if let Some(window_id) = target.window_id
        && let Some(window) = content
            .windows()
            .into_iter()
            .find(|w| w.window_id() == window_id)
    {
        SCContentFilter::create().with_window(&window).build().ok()
    } else if let Some(display) = content
        .displays()
        .into_iter()
        .find(|d| d.display_id() == target.display_id)
        .or_else(|| content.displays().into_iter().next())
    {
        let excluded_overlays = excluded_windows(
            content,
            excluded_window_ids,
            always_excluded,
            own_chrome,
            allowed_own_window,
        );
        let excluded_refs: Vec<&SCWindow> = excluded_overlays.iter().collect();
        SCContentFilter::create()
            .with_display(&display)
            .with_excluding_windows(&excluded_refs)
            .build()
            .ok()
    } else {
        None
    }
}

fn region_rect(target: &TargetInfo) -> [f64; 4] {
    let b = core_graphics::display::CGDisplay::new(target.display_id).bounds();
    let display = [b.origin.x, b.origin.y, b.size.width, b.size.height];
    let area = [
        target.frame.x,
        target.frame.y,
        target.frame.width,
        target.frame.height,
    ];
    if display[2] > 0.0 && display[3] > 0.0 {
        crate::screens::source_rect(area, display)
    } else {
        area
    }
}

fn sck_config(target: &TargetInfo, long_edge: f64) -> SCStreamConfiguration {
    let (width, height) = capture_size(target, long_edge);
    let mut config = SCStreamConfiguration::new()
        .with_width(width)
        .with_height(height)
        .with_shows_cursor(true);
    if target.mode == CaptureMode::Region {
        let [x, y, w, h] = region_rect(target);
        config.set_source_rect(CGRect::new(x, y, w, h));
    }
    config
}

fn capture_sck_frame(
    filter: &SCContentFilter,
    config: &SCStreamConfiguration,
    t_ms: u64,
) -> Option<RgbaFrame> {
    let image = SCScreenshotManager::capture_image(filter, config).ok()?;
    let width = u32::try_from(image.width()).ok()?;
    let height = u32::try_from(image.height()).ok()?;
    if width == 0 || height == 0 {
        return None;
    }
    let rgba = image.rgba_data().ok()?;
    if rgba.len() != (width as usize) * (height as usize) * 4 {
        return None;
    }
    Some(RgbaFrame::new(t_ms, width, height, rgba))
}

struct SystemPrompts {
    frame: Option<crate::model::TargetFrame>,
    ids: Vec<u32>,
    hidden: Vec<u32>,
    checked: Option<Instant>,
    clear_until_ms: u64,
}

impl SystemPrompts {
    fn new(target: &TargetInfo) -> Self {
        Self {
            frame: target.window_id.is_none().then_some(target.frame),
            ids: Vec::new(),
            hidden: Vec::new(),
            checked: None,
            clear_until_ms: 0,
        }
    }

    fn check(&mut self, started_at: Instant) -> bool {
        let Some(frame) = self.frame else {
            return false;
        };
        let elapsed = started_at.elapsed();
        let every = if elapsed < Duration::from_secs(10) {
            Duration::from_millis(250)
        } else {
            Duration::from_secs(1)
        };
        if self.checked.is_some_and(|at| at.elapsed() < every) {
            return false;
        }
        self.checked = Some(Instant::now());
        let raw = objc2::rc::autoreleasepool(|_| crate::windows::raw_windows());
        let ids = crate::windows::system_prompts_over(&raw, frame);
        let appeared = ids.iter().any(|id| !self.ids.contains(id));
        if appeared {
            scrawl_log(format!("system prompt over the capture: windows {ids:?}"));
        } else {
            self.clear_until_ms = elapsed.as_millis() as u64;
        }
        self.ids = ids;
        appeared
    }

    fn showing(&self) -> bool {
        self.ids.iter().any(|id| !self.hidden.contains(id))
    }
}

fn sck_lists_windows(ids: &[u32]) -> Vec<u32> {
    if ids.is_empty() {
        return Vec::new();
    }
    SCShareableContent::get()
        .map(|content| {
            content
                .windows()
                .into_iter()
                .map(|w| w.window_id())
                .filter(|id| ids.contains(id))
                .collect()
        })
        .unwrap_or_default()
}

fn current_mouse_location() -> Option<CGPoint> {
    let ev = unsafe { CGEventCreate(ptr::null()) };
    if ev.is_null() {
        return None;
    }
    let loc = unsafe { CGEventGetLocation(ev) };
    unsafe { CFRelease(ev.cast()) };
    Some(loc)
}

pub fn current_mouse_screen() -> Option<[f32; 2]> {
    current_mouse_location().map(|p| [p.x as f32, p.y as f32])
}

pub fn wait_for_modifiers_released(max_wait_ms: u64) {
    let deadline = Instant::now() + Duration::from_millis(max_wait_ms);
    while Instant::now() < deadline {
        if modifier_flags() == 0 {
            break;
        }
        thread::sleep(Duration::from_millis(10));
    }
}

pub fn post_synthetic_cmd_v() {
    let v_code = layout_v_keycode();
    unsafe {
        let down = CGEventCreateKeyboardEvent(ptr::null(), v_code, true);
        if !down.is_null() {
            CGEventSetFlags(down, FLAG_COMMAND);
            CGEventPost(0, down);
            CFRelease(down.cast());
        }
        thread::sleep(Duration::from_millis(12));
        let up = CGEventCreateKeyboardEvent(ptr::null(), v_code, false);
        if !up.is_null() {
            CGEventSetFlags(up, FLAG_COMMAND);
            CGEventPost(0, up);
            CFRelease(up.cast());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_movie_starts_where_its_first_frame_falls_on_the_frames_clock() {
        let started = capture_core::HostTime::now();
        let zero = started.as_nanos();
        assert_eq!(offset_ms(started, zero), 0);
        assert_eq!(offset_ms(started, zero + 249_400_000), 249);
        assert_eq!(offset_ms(started, zero + 249_600_000), 250);
        assert_eq!(
            offset_ms(started, zero.saturating_sub(5_000_000)),
            0,
            "never before"
        );
    }

    #[test]
    fn displays_record_at_2560_and_windows_and_regions_at_1280() {
        assert_eq!(recording_long_edge(CaptureMode::Display), 2560);
        assert_eq!(recording_long_edge(CaptureMode::Window), 1280);
        assert_eq!(recording_long_edge(CaptureMode::Region), 1280);
    }

    #[test]
    fn a_full_quality_movie_records_the_codec_and_size_asked() {
        use super::super::{MovieCodec, MovieQuality, MovieSize};
        let source = capture_core::Source::Display(1);
        let points = (2560.0, 1440.0);
        let (compact, fps) =
            recording_plan(source, CaptureMode::Region, points, MovieQuality::Compact);
        assert_eq!(
            (compact.long_edge, compact.encoder, fps),
            (Some(1280), capture_core::Encoder::System, 60)
        );
        let every_pixel = MovieQuality::Full(MovieSize::default());
        let (full, fps) = recording_plan(source, CaptureMode::Region, points, every_pixel);
        assert_eq!(
            (full.long_edge, full.encoder, full.quality, fps),
            (None, capture_core::Encoder::H264, 0.7, 60)
        );
        let small = MovieQuality::Full(MovieSize {
            one_x: true,
            long_edge: None,
            fps: 30,
            quality: 55,
            codec: MovieCodec::Hevc,
            system_audio: false,
        });
        let (one_x, fps) = recording_plan(source, CaptureMode::Display, points, small);
        assert_eq!(
            (one_x.long_edge, one_x.encoder, one_x.quality, fps),
            (Some(2560), capture_core::Encoder::Hevc, 0.55, 30)
        );
    }

    #[test]
    fn a_window_that_closed_fails_the_recording_instead_of_filming_its_display() {
        let target = |mode, window_id| TargetInfo {
            mode,
            app: Some("Terminal".into()),
            bundle_id: None,
            window_title: Some("notes".into()),
            window_id,
            display_id: 2,
            frame: crate::screens::with_scale([0.0, 0.0, 800.0, 600.0], 2.0),
        };
        let rect = [10.0, 20.0, 300.0, 200.0];
        let window = target(CaptureMode::Window, Some(41));
        assert_eq!(
            source_among(&window, rect, &[7, 41], &[1, 2]),
            Ok(capture_core::Source::Window(41))
        );
        let closed = source_among(&window, rect, &[7], &[1, 2]).unwrap_err();
        assert_eq!(
            closed,
            "The window closed before the recording started, so nothing was recorded"
        );
        // A display or an area has no window to lose; a display that left falls to the first.
        assert_eq!(
            source_among(&target(CaptureMode::Display, None), rect, &[], &[1, 2]),
            Ok(capture_core::Source::Display(2))
        );
        assert_eq!(
            source_among(&target(CaptureMode::Display, None), rect, &[], &[1]),
            Ok(capture_core::Source::Display(1))
        );
        assert_eq!(
            source_among(&target(CaptureMode::Region, None), rect, &[], &[1, 2]),
            Ok(capture_core::Source::Region {
                display: 2,
                rect: capture_core::Rect {
                    x: 10.0,
                    y: 20.0,
                    width: 300.0,
                    height: 200.0,
                },
            })
        );
        assert!(source_among(&target(CaptureMode::Display, None), rect, &[], &[]).is_err());
    }

    #[test]
    fn one_x_and_a_long_edge_take_the_smaller() {
        use super::super::MovieSize;
        let size = |one_x, long_edge| MovieSize {
            one_x,
            long_edge,
            ..MovieSize::default()
        };
        assert_eq!(size(true, None).long_edge_for((800.0, 400.0)), Some(800));
        assert_eq!(
            size(true, Some(1920)).long_edge_for((2560.0, 1440.0)),
            Some(1920)
        );
        assert_eq!(
            size(true, Some(1920)).long_edge_for((800.0, 400.0)),
            Some(800)
        );
        assert_eq!(
            size(false, Some(1280)).long_edge_for((800.0, 400.0)),
            Some(1280)
        );
        assert_eq!(size(false, None).long_edge_for((800.0, 400.0)), None);
    }

    #[test]
    fn a_paste_goes_to_an_external_app_never_the_host() {
        assert_eq!(paste_app(42, 9, 7), Some(42), "the app in front");
        assert_eq!(paste_app(9, 9, 7), Some(7), "the host in front");
        assert_eq!(paste_app(9, 9, 9), None);
        assert_eq!(paste_app(0, 9, 0), None);
    }

    fn window(layer: i32, bounds: [f64; 4], app: &str) -> AppWindow {
        AppWindow {
            layer,
            bounds,
            app: app.into(),
            bundle_id: Some(format!("com.example.{}", app.to_lowercase())),
            title: Some(format!("{app} window")),
        }
    }

    #[test]
    fn a_display_capture_names_the_window_under_the_pointer_on_its_display() {
        let display = [0.0, 0.0, 1000.0, 500.0];
        // Front to back: Deadbolt's accessory card over OpenCode, a pop-up menu above both on
        // another spot, and Safari on a second display.
        let windows = vec![
            window(26, [520.0, 120.0, 450.0, 340.0], "Deadbolt"),
            window(101, [100.0, 100.0, 200.0, 120.0], "Menu"),
            window(0, [0.0, 0.0, 1000.0, 500.0], "OpenCode"),
            window(0, [1200.0, 0.0, 1000.0, 500.0], "Safari"),
        ];
        let under_card = display_window(&windows, Some([600.0, 200.0]), display).unwrap();
        assert_eq!(
            under_card.app, "Deadbolt",
            "an accessory app's card under the pointer, not the app behind it"
        );
        assert_eq!(
            under_card.bundle_id.as_deref(),
            Some("com.example.deadbolt")
        );
        // Outside the card: the normal window behind it.
        assert_eq!(
            display_window(&windows, Some([100.0, 400.0]), display)
                .unwrap()
                .app,
            "OpenCode"
        );
        // The pointer on a pop-up menu doesn't make the menu the capture's app.
        assert_eq!(
            display_window(&windows, Some([150.0, 150.0]), display)
                .unwrap()
                .app,
            "OpenCode"
        );
        // With no pointer, the topmost normal window on the display.
        assert_eq!(
            display_window(&windows, None, display).unwrap().app,
            "OpenCode"
        );
        // The second display names its own window, not the frontmost app on the first.
        assert_eq!(
            display_window(
                &windows,
                Some([1500.0, 100.0]),
                [1200.0, 0.0, 1000.0, 500.0]
            )
            .unwrap()
            .app,
            "Safari"
        );
        // A display with only chrome has no app window: the caller falls back to the frontmost.
        let chrome = [window(25, [0.0, 0.0, 100.0, 40.0], "Control Center")];
        assert_eq!(display_window(&chrome, Some([10.0, 10.0]), display), None);
    }

    #[test]
    fn selectable_windows_allow_only_the_exact_permitted_own_panel() {
        let hex = 9;
        let own = Some((hex, "Hex"));
        // A normal own window (Hex's Settings) stays selectable.
        assert!(selectable_window(
            1,
            0,
            (800.0, 600.0),
            true,
            own,
            hex,
            None
        ));
        // Hex's own floating panels stay excluded without an exact allowance.
        assert!(!selectable_window(
            2,
            27,
            (1140.0, 760.0),
            true,
            own,
            hex,
            None
        ));
        // The exact permitted Capture History panel is admitted.
        assert!(selectable_window(
            2,
            27,
            (1140.0, 760.0),
            true,
            own,
            hex,
            Some(2)
        ));
        // Any other own panel, layer ceiling, bounds, on-screen and owner still apply.
        assert!(!selectable_window(
            3,
            27,
            (1140.0, 760.0),
            true,
            own,
            hex,
            Some(2)
        ));
        assert!(!selectable_window(
            2,
            101,
            (1140.0, 760.0),
            true,
            own,
            hex,
            Some(2)
        ));
        assert!(!selectable_window(
            2,
            27,
            (119.0, 760.0),
            true,
            own,
            hex,
            Some(2)
        ));
        assert!(!selectable_window(
            2,
            27,
            (1140.0, 79.0),
            true,
            own,
            hex,
            Some(2)
        ));
        assert!(!selectable_window(
            2,
            27,
            (1140.0, 760.0),
            false,
            own,
            hex,
            Some(2)
        ));
        assert!(!selectable_window(
            2,
            27,
            (1140.0, 760.0),
            true,
            None,
            hex,
            Some(2)
        ));
        // Another app's substantive panel still passes; passive system owners do not.
        assert!(selectable_window(
            4,
            25,
            (300.0, 200.0),
            true,
            Some((42, "Deadbolt")),
            hex,
            Some(2)
        ));
        assert!(!selectable_window(
            5,
            25,
            (300.0, 200.0),
            true,
            Some((42, "Dock")),
            hex,
            Some(2)
        ));
    }

    #[test]
    fn hud_windows_are_never_selectable_window_targets() {
        let hex = 9;
        let own = Some((hex, "Hex"));
        let (hud, history) = (40, 41);

        assert!(!selectable_window_excluding(
            hud,
            27,
            (1140.0, 760.0),
            true,
            own,
            hex,
            Some(hud),
            &[hud],
            None
        ));
        assert!(!selectable_window_excluding(
            hud,
            0,
            (800.0, 600.0),
            true,
            own,
            hex,
            None,
            &[hud],
            Some(history)
        ));
        assert!(
            !selectable_window_excluding(
                hud,
                0,
                (800.0, 600.0),
                true,
                own,
                hex,
                Some(hud),
                &[hud],
                Some(hud)
            ),
            "the HUD stays out even as an allowed own window and history candidate"
        );
        assert!(selectable_window_excluding(
            history,
            27,
            (1140.0, 760.0),
            true,
            own,
            hex,
            Some(history),
            &[hud],
            Some(history)
        ));
        assert!(selectable_window_excluding(
            42,
            0,
            (800.0, 600.0),
            true,
            Some((42, "Notes")),
            hex,
            None,
            &[hud],
            Some(history)
        ));
    }

    #[test]
    fn layer_zero_capture_history_is_selectable_only_for_still_window_picks() {
        let hex = 9;
        let own = Some((hex, "Hex"));
        let (history, settings) = (41, 1);

        // Recording and Annotate pickers pass no own-window allowance: a
        // layer-0 Capture History window stays out, while Hex's normal
        // layer-0 Settings window remains selectable.
        assert!(!selectable_window_excluding(
            history,
            0,
            (1140.0, 760.0),
            true,
            own,
            hex,
            None,
            &[],
            Some(history)
        ));
        assert!(selectable_window_excluding(
            settings,
            0,
            (800.0, 600.0),
            true,
            own,
            hex,
            None,
            &[],
            Some(history)
        ));
        // A still-screenshot picker names Capture History's exact ID.
        assert!(selectable_window_excluding(
            history,
            0,
            (1140.0, 760.0),
            true,
            own,
            hex,
            Some(history),
            &[],
            Some(history)
        ));
        // An allowance for a different own window does not admit History.
        assert!(!selectable_window_excluding(
            history,
            0,
            (1140.0, 760.0),
            true,
            own,
            hex,
            Some(settings),
            &[],
            Some(history)
        ));
        // Without a Capture History registration, another Hex layer-0 window
        // is unchanged, as is a foreign app's normal window.
        assert!(selectable_window_excluding(
            settings,
            0,
            (800.0, 600.0),
            true,
            own,
            hex,
            None,
            &[],
            None
        ));
        assert!(selectable_window_excluding(
            42,
            0,
            (800.0, 600.0),
            true,
            Some((42, "Notes")),
            hex,
            None,
            &[],
            Some(history)
        ));
    }

    #[test]
    fn helper_processes_are_known_by_their_executable() {
        let own = std::process::id() as i32;
        let exe = std::fs::canonicalize(std::env::current_exe().unwrap()).unwrap();
        assert_eq!(process_path(own), Some(exe));
        assert!(!is_helper_process(own));
        assert!(!is_helper_process(1), "launchd");
        assert_eq!(process_path(-1), None);
        let mut child = std::process::Command::new("/bin/sleep")
            .arg("30")
            .spawn()
            .unwrap();
        let path = process_path(child.id() as i32);
        let _ = child.kill();
        let _ = child.wait();
        assert_eq!(path, Some(PathBuf::from("/bin/sleep")));
    }
}
