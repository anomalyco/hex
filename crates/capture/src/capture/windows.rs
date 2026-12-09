//! Windows capture: foreground window, displays and windows, synthetic Ctrl+V paste, and the
//! Windows.Graphics.Capture recorder (`crate::win::media::Recorder`).
//!
//! Global coordinates are physical pixels with the primary display's top-left at the origin.
//! `TargetFrame` holds pixels too, so a recording is never upscaled (`MAX_CAPTURE_SCALE`).

use std::sync::Arc;
use std::sync::atomic::{AtomicIsize, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBD_EVENT_FLAGS, KEYBDINPUT,
    KEYEVENTF_KEYUP, SendInput, VIRTUAL_KEY, VK_CONTROL, VK_LWIN, VK_MENU, VK_RWIN, VK_SHIFT,
};
use windows::Win32::UI::WindowsAndMessaging::SetForegroundWindow;

use super::{Sampler, clean_label, pick_display};
use crate::log::scrawl_log;
use crate::model::{CaptureMode, TargetFrame, TargetInfo};
use crate::win;

/// Frames are pixels already: a recording keeps at most the screen's own resolution.
pub const MAX_CAPTURE_SCALE: f64 = 1.0;

pub const KEY_V: u16 = 0x56;

const FLAG_SHIFT: u64 = 1 << 17;
const FLAG_CONTROL: u64 = 1 << 18;
const FLAG_ALTERNATE: u64 = 1 << 19;
const FLAG_COMMAND: u64 = 1 << 20;

/// The primary display's index in `win::monitors()`.
pub fn main_display_id() -> u32 {
    0
}

/// Windows asks nobody for screen recording.
pub fn screen_capture_granted() -> bool {
    true
}

/// Screen capture always works on Windows: no grant to wait for, no relaunch.
pub fn screen_capture_usable(_probe: bool) -> bool {
    true
}

pub fn screen_capture_probe() -> Result<(u32, u32), String> {
    let monitor = win::primary_monitor().ok_or("no display")?;
    Ok((monitor.rect[2] as u32, monitor.rect[3] as u32))
}

pub fn request_screen_capture() {}

/// Sending Ctrl+V needs no permission on Windows (only an elevated app in front refuses it).
pub fn accessibility_granted() -> bool {
    true
}

fn key_down(vk: u16) -> bool {
    let state = unsafe { GetAsyncKeyState(i32::from(vk)) };
    state < 0
}

/// The Win, Ctrl, Alt and Shift keys held right now, typed.
pub fn held_modifiers() -> crate::hosted_input::Modifiers {
    crate::hosted_input::Modifiers {
        command: key_down(VK_LWIN.0) || key_down(VK_RWIN.0),
        control: key_down(VK_CONTROL.0),
        option: key_down(VK_MENU.0),
        shift: key_down(VK_SHIFT.0),
    }
}

/// The Win, Ctrl, Alt and Shift keys held right now, as CGEvent-compatible modifier flag bits.
pub fn modifier_flags() -> u64 {
    let m = held_modifiers();
    let mut bits = 0_u64;
    for (held, bit) in [
        (m.shift, FLAG_SHIFT),
        (m.control, FLAG_CONTROL),
        (m.option, FLAG_ALTERNATE),
        (m.command, FLAG_COMMAND),
    ] {
        if held {
            bits |= bit;
        }
    }
    bits
}

// MARK: The frontmost app

static LAST_EXTERNAL_WINDOW: AtomicIsize = AtomicIsize::new(0);

fn is_ours(pid: u32) -> bool {
    pid == std::process::id()
}

pub fn record_external_frontmost_app() {
    if let Some(front) = win::foreground_window()
        && !is_ours(front.pid)
    {
        LAST_EXTERNAL_WINDOW.store(front.hwnd, Ordering::Release);
    }
}

/// Puts the last app that was in front (before Hex's own window took focus) back in front,
/// so a paste lands in it.
pub fn ensure_external_app_active() {
    if let Some(front) = win::foreground_window()
        && !is_ours(front.pid)
    {
        LAST_EXTERNAL_WINDOW.store(front.hwnd, Ordering::Release);
        return;
    }
    let target = LAST_EXTERNAL_WINDOW.load(Ordering::Acquire);
    if target == 0 {
        return;
    }
    let _ = unsafe { SetForegroundWindow(win::hwnd(target)) };
    let deadline = Instant::now() + Duration::from_millis(220);
    while Instant::now() < deadline {
        if win::foreground_window().is_some_and(|w| w.hwnd == target) {
            break;
        }
        thread::sleep(Duration::from_millis(10));
    }
    thread::sleep(Duration::from_millis(25));
}

fn external_front_window() -> Option<win::WindowInfo> {
    if let Some(front) = win::foreground_window()
        && !is_ours(front.pid)
    {
        LAST_EXTERNAL_WINDOW.store(front.hwnd, Ordering::Release);
        return Some(front);
    }
    match LAST_EXTERNAL_WINDOW.load(Ordering::Acquire) {
        0 => None,
        id => win::window_info(id),
    }
}

/// The frontmost app's pid, or the last external one while Hex itself is in front.
pub fn frontmost_external_pid() -> Option<i32> {
    external_front_window().map(|w| w.pid as i32)
}

/// The frontmost app (pid, name, executable as its identifier), or the last one before Hex.
pub fn frontmost_app_info() -> Option<(i32, String, Option<String>)> {
    let front = external_front_window()?;
    let (name, id) = win::app_identity(front.pid)?;
    Some((front.pid as i32, name, Some(id)))
}

pub fn current_mouse_screen() -> Option<[f32; 2]> {
    win::cursor_position().map(|(x, y)| [x as f32, y as f32])
}

// MARK: Displays and windows

fn frame_of(rect: [f64; 4], scale: f64) -> TargetFrame {
    TargetFrame {
        x: rect[0],
        y: rect[1],
        width: rect[2].max(1.0),
        height: rect[3].max(1.0),
        scale,
    }
}

/// Selectable app windows (not Hex's), front to back, with their app names.
fn app_windows() -> Vec<(win::WindowInfo, String, String)> {
    let mut names: std::collections::HashMap<u32, Option<(String, String)>> =
        std::collections::HashMap::new();
    win::top_level_windows()
        .into_iter()
        .filter(|w| w.on_screen() && w.is_app_window() && !is_ours(w.pid))
        .filter_map(|w| {
            let identity = names
                .entry(w.pid)
                .or_insert_with(|| win::app_identity(w.pid))
                .clone()?;
            Some((w, identity.0, identity.1))
        })
        .collect()
}

fn window_target(window: &win::WindowInfo, app: &str, id: &str) -> TargetInfo {
    let monitor = win::monitor_at(
        window.rect[0] + window.rect[2] / 2.0,
        window.rect[1] + window.rect[3] / 2.0,
    );
    TargetInfo {
        mode: CaptureMode::Window,
        app: Some(clean_label(app)).filter(|s| !s.is_empty()),
        bundle_id: Some(id.to_owned()),
        window_title: Some(clean_label(&window.title)).filter(|t| !t.is_empty()),
        window_id: Some((window.hwnd as usize) as u32),
        display_id: display_index(monitor.as_ref()),
        frame: frame_of(window.rect, monitor.map_or(1.0, |m| m.scale)),
    }
}

fn display_index(monitor: Option<&win::Monitor>) -> u32 {
    let Some(monitor) = monitor else {
        return 0;
    };
    win::monitors()
        .iter()
        .position(|m| m.handle == monitor.handle)
        .unwrap_or(0) as u32
}

pub fn discover_target(window_query: Option<&str>) -> TargetInfo {
    discover_target_at(window_query, win::cursor_position().map(|(x, y)| [x, y]))
}

/// Like `discover_target`, recording the display under `point` (see `pick_display`).
pub fn discover_target_at(window_query: Option<&str>, point: Option<[f64; 2]>) -> TargetInfo {
    let frontmost = frontmost_app_info();
    if let Some(query) = window_query {
        let q = query.to_lowercase();
        if let Some((window, app, id)) = app_windows().into_iter().find(|(w, app, _)| {
            w.title.to_lowercase().contains(&q) || app.to_lowercase().contains(&q)
        }) {
            return window_target(&window, &app, &id);
        }
    }
    let monitors = win::monitors();
    let front = external_front_window();
    let rects: Vec<[f64; 4]> = monitors.iter().map(|m| m.rect).collect();
    let index = pick_display(&rects, point, front.as_ref().map(|w| w.rect));
    let (rect, scale) = monitors
        .get(index)
        .map_or(([0.0, 0.0, 1920.0, 1080.0], 1.0), |m| (m.rect, m.scale));
    TargetInfo {
        mode: CaptureMode::Display,
        app: frontmost.as_ref().map(|(_, name, _)| name.clone()),
        bundle_id: frontmost.and_then(|(_, _, id)| id),
        window_title: front
            .map(|w| clean_label(&w.title))
            .filter(|t| !t.is_empty()),
        window_id: None,
        display_id: index as u32,
        frame: frame_of(rect, scale),
    }
}

/// All on-screen app windows at least 80 px each way, front to back, for the Window picker.
pub fn list_selectable_windows() -> Vec<TargetInfo> {
    app_windows()
        .into_iter()
        .filter(|(w, _, _)| w.rect[2] >= 80.0 && w.rect[3] >= 80.0)
        .map(|(w, app, id)| window_target(&w, &app, &id))
        .collect()
}

pub(super) fn raw_windows_now() -> Vec<crate::windows::RawWindow> {
    crate::windows::raw_windows()
}

pub(super) fn is_helper_process(_pid: i32) -> bool {
    false
}

// MARK: Synthetic input

fn keyboard_input(vk: u16, flags: KEYBD_EVENT_FLAGS) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: VIRTUAL_KEY(vk),
                wScan: 0,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    }
}

fn send(inputs: &[INPUT]) -> bool {
    let sent = unsafe { SendInput(inputs, std::mem::size_of::<INPUT>() as i32) };
    sent as usize == inputs.len()
}

pub fn wait_for_modifiers_released(max_wait_ms: u64) {
    let deadline = Instant::now() + Duration::from_millis(max_wait_ms);
    while Instant::now() < deadline {
        let m = held_modifiers();
        if !(m.command || m.control || m.option || m.shift) {
            break;
        }
        thread::sleep(Duration::from_millis(10));
    }
}

/// Ctrl+V into the app in front. A Ctrl the user still holds is left alone.
pub fn post_synthetic_cmd_v() {
    let held = key_down(VK_CONTROL.0);
    let mut inputs = Vec::with_capacity(4);
    if !held {
        inputs.push(keyboard_input(VK_CONTROL.0, KEYBD_EVENT_FLAGS(0)));
    }
    inputs.push(keyboard_input(KEY_V, KEYBD_EVENT_FLAGS(0)));
    inputs.push(keyboard_input(KEY_V, KEYEVENTF_KEYUP));
    if !held {
        inputs.push(keyboard_input(VK_CONTROL.0, KEYEVENTF_KEYUP));
    }
    if !send(&inputs) {
        scrawl_log("Ctrl+V was refused (an elevated app in front ignores Hex's input)");
    }
}

// MARK: Recording

/// The recorder writes its movie before it returns, so the movie is never left finishing.
pub(super) fn run_sampler(sampler: Sampler) -> Option<super::Movie> {
    let offset = Arc::clone(&sampler.video_offset_ms);
    crate::win::media::run_sampler(sampler)
        .filter(|path| path.metadata().is_ok_and(|m| m.len() > 0))
        .map(|path| super::Movie::written(path, offset.load(Ordering::Acquire)))
}
