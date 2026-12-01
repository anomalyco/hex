//! Silent macOS execution bridge:
//! - Session switches open opencode-rune://session?id=<ses_id> directly via
//!   NSWorkspace::openURL (no subprocess fork).
//! - Smooth cursor-free scrolling targets the timeline region of the visible
//!   OpenCode (Rune) window (or the frontmost external app window when Rune is
//!   not on screen) using pixel-unit CGEventCreateScrollWheelEvent2 events
//!   posted directly via CGEventPostToPid without moving the hardware pointer.

use super::grammar::ScrollDirection;

/// Opens an OpenCode (Rune) session deep link via NSWorkspace::openURL.
pub(crate) fn open_rune_session(session_id: &str) -> bool {
    if !super::sessions::is_valid_session_id(session_id) {
        return false;
    }
    #[cfg(target_os = "macos")]
    {
        imp::open_rune_session(session_id)
    }
    #[cfg(not(target_os = "macos"))]
    {
        false
    }
}

/// Posts a coalescing cursor-preserving smooth pixel scroll burst.
pub(crate) fn scroll(direction: ScrollDirection) -> bool {
    #[cfg(target_os = "macos")]
    {
        imp::scroll(direction)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = direction;
        false
    }
}

/// Pure eased 6-frame pixel deltas (positive moves content toward top,
/// negative moves viewport down toward newer messages).
pub(crate) const fn pixel_burst_frames(direction: ScrollDirection) -> [i32; 6] {
    match direction {
        ScrollDirection::Down => [-48, -84, -108, -84, -60, -36],
        ScrollDirection::Up => [48, 84, 108, 84, 60, 36],
        ScrollDirection::Bottom => [-4_000; 6],
        ScrollDirection::Top => [4_000; 6],
    }
}

#[cfg(target_os = "macos")]
pub(crate) mod imp {
    use std::ffi::c_void;
    use std::ptr;
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{Duration, Instant};

    use objc2::rc::autoreleasepool;
    use objc2_app_kit::{NSRunningApplication, NSWorkspace};
    use objc2_foundation::{NSString, NSURL};

    use super::{ScrollDirection, pixel_burst_frames};

    const RUNE_BUNDLE_ID: &str = "anomaly.opencode-rune";
    const SCROLL_UNIT_PIXEL: u32 = 0;
    const EVENT_SOURCE_USER_DATA: u32 = 42;
    #[cfg(test)]
    const SCROLL_WHEEL_IS_CONTINUOUS: u32 = 88;
    #[cfg(test)]
    const SCROLL_WHEEL_POINT_DELTA_AXIS_1: u32 = 96;
    const TARGET_TTL: Duration = Duration::from_secs(1);
    const FRAME_INTERVAL: Duration = Duration::from_millis(16);

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct CgPoint {
        x: f64,
        y: f64,
    }

    #[link(name = "ApplicationServices", kind = "framework")]
    unsafe extern "C" {
        fn CGEventCreateScrollWheelEvent2(
            source: *const c_void,
            units: u32,
            wheel_count: u32,
            wheel1: i32,
            wheel2: i32,
            wheel3: i32,
        ) -> *mut c_void;
        fn CGEventSetLocation(event: *mut c_void, location: CgPoint);
        fn CGEventSetIntegerValueField(event: *mut c_void, field: u32, value: i64);
        #[cfg(test)]
        fn CGEventGetLocation(event: *mut c_void) -> CgPoint;
        #[cfg(test)]
        fn CGEventGetIntegerValueField(event: *mut c_void, field: u32) -> i64;
        fn CGEventPostToPid(pid: i32, event: *mut c_void);
    }

    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        fn CFRelease(cf: *const c_void);
    }

    #[derive(Clone, Copy)]
    struct ScrollTarget {
        pid: i32,
        x: f64,
        y: f64,
    }

    static CACHED_TARGET: Mutex<Option<(Instant, ScrollTarget)>> = Mutex::new(None);
    static SCROLL_GENERATION: AtomicU64 = AtomicU64::new(0);

    pub(super) fn open_rune_session(session_id: &str) -> bool {
        let deep_link = format!("opencode-rune://session?id={session_id}");
        autoreleasepool(|_| {
            let raw = NSString::from_str(&deep_link);
            let Some(url) = NSURL::URLWithString(&raw) else {
                return false;
            };
            NSWorkspace::sharedWorkspace().openURL(&url)
        })
    }

    pub(super) fn scroll(direction: ScrollDirection) -> bool {
        let Some(target) = current_scroll_target() else {
            return false;
        };
        let frames = pixel_burst_frames(direction);
        let generation = SCROLL_GENERATION.fetch_add(1, Ordering::AcqRel) + 1;
        if !post_pixel_scroll(target.pid, target.x, target.y, frames[0]) {
            return false;
        }
        let _ = std::thread::Builder::new()
            .name("hex-voice-remote-scroll".into())
            .spawn(move || {
                for delta in &frames[1..] {
                    std::thread::sleep(FRAME_INTERVAL);
                    if SCROLL_GENERATION.load(Ordering::Acquire) != generation {
                        return;
                    }
                    if !post_pixel_scroll(target.pid, target.x, target.y, *delta) {
                        return;
                    }
                }
            });
        true
    }

    fn current_scroll_target() -> Option<ScrollTarget> {
        {
            let guard = CACHED_TARGET.lock().unwrap_or_else(|e| e.into_inner());
            if let Some((at, target)) = *guard
                && at.elapsed() < TARGET_TTL
            {
                return Some(target);
            }
        }
        let resolved = resolve_scroll_target()?;
        *CACHED_TARGET.lock().unwrap_or_else(|e| e.into_inner()) = Some((Instant::now(), resolved));
        Some(resolved)
    }

    fn resolve_scroll_target() -> Option<ScrollTarget> {
        let own_pid = std::process::id() as i32;
        let (rune_pids, front_pid) = autoreleasepool(|_| {
            let rune_apps = NSRunningApplication::runningApplicationsWithBundleIdentifier(
                &NSString::from_str(RUNE_BUNDLE_ID),
            );
            let pids: Vec<i32> = rune_apps
                .iter()
                .map(|app| app.processIdentifier())
                .filter(|pid| *pid > 0 && *pid != own_pid)
                .collect();
            let front = NSWorkspace::sharedWorkspace()
                .frontmostApplication()
                .map(|app| app.processIdentifier())
                .filter(|pid| *pid > 0 && *pid != own_pid);
            (pids, front)
        });

        let windows = scrawl_capture::window_log::raw_windows();
        let usable = |w: &scrawl_capture::window_log::RawWindow| {
            w.layer == 0 && w.alpha > 0.01 && w.bounds[2] >= 200.0 && w.bounds[3] >= 120.0
        };

        // If another external app is frontmost and has a normal window, scroll
        // it directly; if OpenCode (Rune) is frontmost (or Hex is frontmost over
        // Rune), target Rune's timeline at (mid_x, y + 0.58 * h).
        if let Some(front) = front_pid
            && !rune_pids.contains(&front)
            && let Some(win) = windows.iter().find(|w| w.pid == front && usable(w))
        {
            return Some(timeline_point(win.pid, win.bounds));
        }
        if let Some(win) = windows
            .iter()
            .find(|w| rune_pids.contains(&w.pid) && usable(w))
        {
            return Some(timeline_point(win.pid, win.bounds));
        }
        if let Some(front) = front_pid
            && let Some(win) = windows.iter().find(|w| w.pid == front && usable(w))
        {
            return Some(timeline_point(win.pid, win.bounds));
        }
        None
    }

    fn timeline_point(pid: i32, [x, y, w, h]: [f64; 4]) -> ScrollTarget {
        ScrollTarget {
            pid,
            x: x + 0.50 * w,
            y: y + 0.58 * h,
        }
    }

    fn create_pixel_scroll_event(x: f64, y: f64, dy_pixels: i32) -> *mut c_void {
        // SAFETY: Fixed 6-argument C API in ApplicationServices; returns an
        // owned CGEventRef or null.
        let event = unsafe {
            CGEventCreateScrollWheelEvent2(ptr::null(), SCROLL_UNIT_PIXEL, 1, dy_pixels, 0, 0)
        };
        if event.is_null() {
            return ptr::null_mut();
        }
        // SAFETY: event was just created and is non-null.
        unsafe {
            CGEventSetLocation(event, CgPoint { x, y });
            CGEventSetIntegerValueField(
                event,
                EVENT_SOURCE_USER_DATA,
                crate::keyboard::SYNTHETIC_EVENT_MARKER,
            );
        }
        event
    }

    fn post_pixel_scroll(pid: i32, x: f64, y: f64, dy_pixels: i32) -> bool {
        let event = create_pixel_scroll_event(x, y, dy_pixels);
        if event.is_null() {
            return false;
        }
        // SAFETY: event is a valid owned CGEventRef; released immediately after post.
        unsafe {
            CGEventPostToPid(pid, event);
            CFRelease(event.cast_const());
        }
        true
    }

    /// Builds and inspects a pixel scroll event in memory without posting it.
    #[cfg(test)]
    pub(crate) fn create_scroll_event_for_test(
        x: f64,
        y: f64,
        dy_pixels: i32,
    ) -> Option<(f64, f64, i64, i64)> {
        let event = create_pixel_scroll_event(x, y, dy_pixels);
        if event.is_null() {
            return None;
        }
        // SAFETY: event is valid and released before returning.
        unsafe {
            let point = CGEventGetLocation(event);
            let continuous = CGEventGetIntegerValueField(event, SCROLL_WHEEL_IS_CONTINUOUS);
            let delta = CGEventGetIntegerValueField(event, SCROLL_WHEEL_POINT_DELTA_AXIS_1);
            let marker = CGEventGetIntegerValueField(event, EVENT_SOURCE_USER_DATA);
            CFRelease(event.cast_const());
            if continuous != 1 {
                return None;
            }
            Some((point.x, point.y, delta, marker))
        }
    }
}
