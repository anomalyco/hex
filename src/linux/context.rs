//! The focused application and web page on Linux, for dictation modes.
//! X11 reports the active window's process and title. On Wayland the
//! compositor's foreign-toplevel list (wlroots compositors, niri,
//! Hyprland) reports the activated window's app ID and title; desktops
//! without it (GNOME, KDE) report no focused window, and modes fall back to
//! the global settings. AT-SPI then finds that window's page address.

use std::collections::HashMap;
use std::sync::mpsc;
use std::time::Duration;

use wayland_client::backend::ObjectId;
use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::wl_registry::{self, WlRegistry};
use wayland_client::{Connection, Dispatch, Proxy, QueueHandle, event_created_child};
use wayland_protocols_wlr::foreign_toplevel::v1::client::zwlr_foreign_toplevel_handle_v1::{
    self, ZwlrForeignToplevelHandleV1,
};
use wayland_protocols_wlr::foreign_toplevel::v1::client::zwlr_foreign_toplevel_manager_v1::{
    self, EVT_TOPLEVEL_OPCODE, ZwlrForeignToplevelManagerV1,
};
use x11rb::connection::Connection as _;
use x11rb::protocol::xproto::{AtomEnum, ConnectionExt, Window};

use crate::dictation::attachment::{ContextPart, ImageAttachment, SCREENSHOT_LONG_EDGE};
use crate::dictation::context::ContextSnapshot;
use crate::linux::atspi::WindowHint;

/// The focused window as the display server reports it.
#[derive(Debug, Default)]
struct FocusedWindow {
    pid: Option<u32>,
    app_id: Option<String>,
    title: Option<String>,
}

/// The focused window's application, and its page when `read_page` says
/// processing uses it (`ModeRuntime::reads_page`). AT-SPI is asked only for
/// the page, or for the process of a window the display server names no
/// other way; its walk runs before the paste, for up to its deadline.
pub(crate) fn capture(read_page: bool) -> ContextSnapshot {
    begin_capture(read_page).finish()
}

/// One opt-in focused-window image, captured without a portal, picker, file,
/// clipboard, or full-screen fallback. GNOME and unknown Wayland desktops are
/// deliberately Unsupported; the other backends fail closed with the same
/// attachment status used by every other platform.
pub(crate) fn automatic_window_screenshot() -> ContextPart<ImageAttachment> {
    use crate::linux::window_capture::{gnome, kde, sway, x11};

    let desktops = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();
    match window_capture_backend(crate::linux::session::LinuxSession::detect(), &desktops) {
        WindowCaptureBackend::X11 => match x11::capture_focused_window(SCREENSHOT_LONG_EDGE) {
            Ok(image) => ContextPart::Captured(image),
            Err(error) => map_x11_error(error),
        },
        WindowCaptureBackend::Wlroots => match sway::capture(SCREENSHOT_LONG_EDGE) {
            Ok(image) => ContextPart::Captured(image),
            Err(error) => map_wlroots_error(error),
        },
        WindowCaptureBackend::Kde => kde::capture_active_window(SCREENSHOT_LONG_EDGE),
        WindowCaptureBackend::Gnome => gnome::capture_active_window(SCREENSHOT_LONG_EDGE),
        WindowCaptureBackend::Unsupported => ContextPart::Unsupported,
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum WindowCaptureBackend {
    X11,
    Wlroots,
    Kde,
    Gnome,
    Unsupported,
}

fn window_capture_backend(
    session: crate::linux::session::LinuxSession,
    desktops: &str,
) -> WindowCaptureBackend {
    use crate::linux::session::LinuxSession;

    if session == LinuxSession::X11 {
        return WindowCaptureBackend::X11;
    }
    // The last recognized entry is the actual desktop in vendor-prefixed
    // lists such as ubuntu:GNOME. Unknown desktops get no capture attempt.
    for desktop in desktops.split(':').rev() {
        if desktop.eq_ignore_ascii_case("GNOME") {
            return WindowCaptureBackend::Gnome;
        }
        if desktop.eq_ignore_ascii_case("KDE") {
            return WindowCaptureBackend::Kde;
        }
        // Only measured wlroots-family compositors may claim the wlroots
        // backend. Hyprland and niri are not wlroots and were never verified
        // on this path, so they stay on the unknown-desktop result.
        if ["sway", "river", "wayfire", "labwc"]
            .iter()
            .any(|known| desktop.eq_ignore_ascii_case(known))
        {
            return WindowCaptureBackend::Wlroots;
        }
    }
    WindowCaptureBackend::Unsupported
}

/// Whether silent focused-window screenshots can run on this Linux desktop.
/// Wlroots needs every global `sway::capture` binds up front (including
/// `zwlr_foreign_toplevel_manager_v1` for focused-window correlation); Sway
/// 1.11 and compositors missing any of them stay hidden.
pub(crate) fn automatic_window_screenshot_supported() -> bool {
    let desktops = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();
    let backend = window_capture_backend(crate::linux::session::LinuxSession::detect(), &desktops);
    let wlroots_globals = backend == WindowCaptureBackend::Wlroots
        && crate::linux::paste::wayland_offers_all(&[
            "ext_foreign_toplevel_list_v1",
            "zwlr_foreign_toplevel_manager_v1",
            "ext_foreign_toplevel_image_capture_source_manager_v1",
            "ext_image_copy_capture_manager_v1",
            "wl_shm",
        ]);
    backend_is_supported(backend, wlroots_globals)
}

fn backend_is_supported(backend: WindowCaptureBackend, wlroots_globals: bool) -> bool {
    match backend {
        WindowCaptureBackend::X11 | WindowCaptureBackend::Kde => true,
        WindowCaptureBackend::Wlroots => wlroots_globals,
        WindowCaptureBackend::Gnome | WindowCaptureBackend::Unsupported => false,
    }
}

fn map_x11_error(
    error: crate::linux::window_capture::x11::CaptureError,
) -> ContextPart<ImageAttachment> {
    use crate::linux::window_capture::x11::CaptureError;

    match error {
        CaptureError::Empty => ContextPart::Empty,
        CaptureError::Unsupported => ContextPart::Unsupported,
        CaptureError::Failed => ContextPart::Failed,
    }
}

fn map_wlroots_error(
    error: crate::linux::window_capture::sway::CaptureError,
) -> ContextPart<ImageAttachment> {
    use crate::linux::window_capture::sway::CaptureError;

    match error {
        CaptureError::Empty => ContextPart::Empty,
        CaptureError::Unsupported => ContextPart::Unsupported,
        CaptureError::PermissionDenied => ContextPart::PermissionDenied,
        CaptureError::TimedOut => ContextPart::TimedOut,
        CaptureError::Failed => ContextPart::Failed,
    }
}

#[derive(Default)]
pub(crate) struct PendingContext {
    snapshot: ContextSnapshot,
    accessible: Option<mpsc::Receiver<Option<crate::linux::atspi::AccessibleWindow>>>,
    read_page: bool,
    needs_process: bool,
}

impl PendingContext {
    pub(crate) fn finish(self) -> ContextSnapshot {
        let accessible = self.accessible.and_then(|receiver| {
            receiver
                .recv_timeout(Duration::from_millis(500))
                .ok()
                .flatten()
        });
        ContextSnapshot {
            application: self
                .needs_process
                .then(|| {
                    accessible
                        .as_ref()
                        .and_then(|window| window.pid)
                        .and_then(process_name)
                })
                .flatten()
                .or(self.snapshot.application),
            browser_url: accessible
                .filter(|_| self.read_page)
                .and_then(|window| window.url),
            ..self.snapshot
        }
    }
}

/// Pin the window at stop; its bounded accessibility read overlaps inference
/// and never looks up a later foreground window from the output queue.
pub(crate) fn begin_capture(read_page: bool) -> PendingContext {
    let window = if crate::linux::session::LinuxSession::detect().is_wayland() {
        wayland_focused_window()
    } else {
        x11_focused_window()
    };
    let Some(window) = window else {
        return PendingContext::default();
    };
    let desktop_name = window
        .app_id
        .as_deref()
        .and_then(crate::application_catalog::desktop_application_name);
    let needs_process = desktop_name.is_none() && window.pid.is_none();
    let accessible = (read_page || needs_process)
        .then(|| {
            let hint = WindowHint {
                pid: window.pid,
                title: window.title.clone(),
            };
            let (sender, receiver) = mpsc::channel();
            std::thread::Builder::new()
                .name("linux-atspi-context".into())
                .spawn(move || {
                    let _ = sender.send(crate::linux::atspi::focused_window(&hint));
                })
                .ok()
                .map(|_| receiver)
        })
        .flatten();
    let application = desktop_name.or_else(|| fallback_application(&window));
    PendingContext {
        snapshot: ContextSnapshot {
            application,
            window_title: window.title,
            ..Default::default()
        },
        accessible,
        read_page,
        needs_process,
    }
}

/// The focused application for choosing a capture's active mode vocabulary
/// at the shortcut press, without an Accessibility page read or any Words on
/// screen reader. Linux has no Words on screen support, so screen terms stay
/// empty.
pub(crate) fn hotword_context() -> ContextSnapshot {
    let window = if crate::linux::session::LinuxSession::detect().is_wayland() {
        wayland_focused_window()
    } else {
        x11_focused_window()
    };
    let Some(window) = window else {
        return ContextSnapshot::default();
    };
    let desktop_name = window
        .app_id
        .as_deref()
        .and_then(crate::application_catalog::desktop_application_name);
    let application = desktop_name.or_else(|| fallback_application(&window));
    ContextSnapshot {
        application,
        window_title: window.title,
        ..Default::default()
    }
}

fn fallback_application(window: &FocusedWindow) -> Option<String> {
    window
        .pid
        .and_then(process_name)
        .or_else(|| window.app_id.as_deref().map(str::to_lowercase))
}

fn x11_focused_window() -> Option<FocusedWindow> {
    let (connection, screen) = x11rb::connect(None).ok()?;
    let root = connection.setup().roots.get(screen)?.root;
    let active = intern(&connection, b"_NET_ACTIVE_WINDOW")?;
    let pid = intern(&connection, b"_NET_WM_PID")?;
    let name = intern(&connection, b"_NET_WM_NAME")?;
    let utf8 = intern(&connection, b"UTF8_STRING")?;
    let window = property(&connection, root, active, AtomEnum::WINDOW.into())?;
    if window == 0 {
        return None;
    }
    Some(FocusedWindow {
        pid: property(&connection, window, pid, AtomEnum::CARDINAL.into()),
        app_id: None,
        title: text_property(&connection, window, name, utf8),
    })
}

fn intern(connection: &impl x11rb::connection::Connection, name: &[u8]) -> Option<u32> {
    Some(connection.intern_atom(true, name).ok()?.reply().ok()?.atom)
}

fn property(
    connection: &impl x11rb::connection::Connection,
    window: Window,
    property: u32,
    kind: u32,
) -> Option<u32> {
    connection
        .get_property(false, window, property, kind, 0, 1)
        .ok()?
        .reply()
        .ok()?
        .value32()?
        .next()
}

fn text_property(
    connection: &impl x11rb::connection::Connection,
    window: Window,
    property: u32,
    kind: u32,
) -> Option<String> {
    let reply = connection
        .get_property(false, window, property, kind, 0, 1024)
        .ok()?
        .reply()
        .ok()?;
    String::from_utf8(reply.value)
        .ok()
        .filter(|title| !title.is_empty())
}

#[derive(Default)]
struct Toplevel {
    app_id: Option<String>,
    title: Option<String>,
    activated: bool,
}

#[derive(Default)]
struct Toplevels(HashMap<ObjectId, Toplevel>);

impl Dispatch<WlRegistry, GlobalListContents> for Toplevels {
    fn event(
        _: &mut Self,
        _: &WlRegistry,
        _: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<ZwlrForeignToplevelManagerV1, ()> for Toplevels {
    fn event(
        _: &mut Self,
        _: &ZwlrForeignToplevelManagerV1,
        _: zwlr_foreign_toplevel_manager_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }

    event_created_child!(Toplevels, ZwlrForeignToplevelManagerV1, [
        EVT_TOPLEVEL_OPCODE => (ZwlrForeignToplevelHandleV1, ()),
    ]);
}

impl Dispatch<ZwlrForeignToplevelHandleV1, ()> for Toplevels {
    fn event(
        toplevels: &mut Self,
        handle: &ZwlrForeignToplevelHandleV1,
        event: zwlr_foreign_toplevel_handle_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let toplevel = toplevels.0.entry(handle.id()).or_default();
        match event {
            zwlr_foreign_toplevel_handle_v1::Event::AppId { app_id } => {
                toplevel.app_id = Some(app_id);
            }
            zwlr_foreign_toplevel_handle_v1::Event::Title { title } => {
                toplevel.title = Some(title);
            }
            zwlr_foreign_toplevel_handle_v1::Event::State { state } => {
                toplevel.activated = state
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .map(|bytes| u32::from_ne_bytes(*bytes))
                    .any(|state| state == zwlr_foreign_toplevel_handle_v1::State::Activated as u32);
            }
            zwlr_foreign_toplevel_handle_v1::Event::Closed => {
                toplevels.0.remove(&handle.id());
                handle.destroy();
            }
            _ => {}
        }
    }
}

/// The activated toplevel from `zwlr_foreign_toplevel_manager_v1`, or
/// `None` when the compositor doesn't offer it.
fn wayland_focused_window() -> Option<FocusedWindow> {
    let connection = Connection::connect_to_env().ok()?;
    let (globals, mut queue) = registry_queue_init::<Toplevels>(&connection).ok()?;
    let manager: ZwlrForeignToplevelManagerV1 = globals.bind(&queue.handle(), 1..=3, ()).ok()?;
    let mut toplevels = Toplevels::default();
    // The first roundtrip announces each toplevel, the second delivers
    // their app IDs, titles, and states.
    queue.roundtrip(&mut toplevels).ok()?;
    queue.roundtrip(&mut toplevels).ok()?;
    manager.stop();
    let focused = toplevels
        .0
        .into_values()
        .find(|toplevel| toplevel.activated)?;
    Some(FocusedWindow {
        pid: None,
        app_id: focused.app_id.filter(|app_id| !app_id.is_empty()),
        title: focused.title.filter(|title| !title.is_empty()),
    })
}

/// The process's executable name, lowercased, as the application catalog
/// names applications ("code", "firefox").
fn process_name(pid: u32) -> Option<String> {
    let executable = std::fs::read_link(format!("/proc/{pid}/exe")).ok();
    executable
        .as_deref()
        .and_then(|path| path.file_name())
        .and_then(|name| name.to_str())
        .map(str::to_owned)
        .or_else(|| std::fs::read_to_string(format!("/proc/{pid}/comm")).ok())
        .map(|name| name.trim().to_lowercase())
        .filter(|name| !name.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn queued_context_keeps_the_stopped_window_and_its_page() {
        let (sender, receiver) = mpsc::channel();
        let pending = PendingContext {
            snapshot: ContextSnapshot {
                application: Some("editor".into()),
                window_title: Some("Draft".into()),
                ..Default::default()
            },
            accessible: Some(receiver),
            read_page: true,
            needs_process: false,
        };
        sender
            .send(Some(crate::linux::atspi::AccessibleWindow {
                pid: None,
                url: Some(url::Url::parse("https://example.com/draft").unwrap()),
            }))
            .unwrap();
        let context = pending.finish();
        assert_eq!(context.application.as_deref(), Some("editor"));
        assert_eq!(context.window_title.as_deref(), Some("Draft"));
        assert_eq!(context.browser_host(), Some("example.com"));
    }

    #[test]
    fn a_failed_page_read_keeps_the_stopped_application() {
        let (sender, receiver) = mpsc::channel();
        drop(sender);
        let pending = PendingContext {
            snapshot: ContextSnapshot {
                application: Some("editor".into()),
                ..Default::default()
            },
            accessible: Some(receiver),
            read_page: true,
            needs_process: false,
        };
        let context = pending.finish();
        assert_eq!(context.application.as_deref(), Some("editor"));
        assert_eq!(context.browser_host(), None);
    }

    #[test]
    fn screenshot_dispatch_is_explicit_and_never_falls_back_to_the_screen() {
        use crate::linux::session::LinuxSession;

        assert_eq!(
            window_capture_backend(LinuxSession::X11, "GNOME"),
            WindowCaptureBackend::X11
        );
        for desktops in ["sway", "river", "wayfire", "labwc"] {
            assert_eq!(
                window_capture_backend(LinuxSession::Wayland, desktops),
                WindowCaptureBackend::Wlroots,
                "{desktops}"
            );
        }
        // Not wlroots, and not verified for this capture path: no attempt.
        for desktops in ["Hyprland", "niri"] {
            assert_eq!(
                window_capture_backend(LinuxSession::Wayland, desktops),
                WindowCaptureBackend::Unsupported,
                "{desktops}"
            );
        }
        assert_eq!(
            window_capture_backend(LinuxSession::Wayland, "KDE"),
            WindowCaptureBackend::Kde
        );
        assert_eq!(
            window_capture_backend(LinuxSession::Wayland, "GNOME:KDE"),
            WindowCaptureBackend::Kde
        );
        assert_eq!(
            window_capture_backend(LinuxSession::Wayland, "ubuntu:GNOME"),
            WindowCaptureBackend::Gnome
        );
        assert_eq!(
            window_capture_backend(LinuxSession::Wayland, "KDE:GNOME"),
            WindowCaptureBackend::Gnome
        );
        for desktops in ["", "unknown", "ubuntu"] {
            assert_eq!(
                window_capture_backend(LinuxSession::Wayland, desktops),
                WindowCaptureBackend::Unsupported,
                "{desktops}"
            );
        }
    }

    #[test]
    fn screenshot_errors_keep_their_privacy_safe_attachment_status() {
        use crate::linux::window_capture::{sway, x11};

        assert_eq!(map_x11_error(x11::CaptureError::Empty), ContextPart::Empty);
        assert_eq!(
            map_x11_error(x11::CaptureError::Unsupported),
            ContextPart::Unsupported
        );
        assert_eq!(
            map_x11_error(x11::CaptureError::Failed),
            ContextPart::Failed
        );
        for (error, expected) in [
            (sway::CaptureError::Empty, ContextPart::Empty),
            (sway::CaptureError::Unsupported, ContextPart::Unsupported),
            (
                sway::CaptureError::PermissionDenied,
                ContextPart::PermissionDenied,
            ),
            (sway::CaptureError::TimedOut, ContextPart::TimedOut),
            (sway::CaptureError::Failed, ContextPart::Failed),
        ] {
            assert_eq!(map_wlroots_error(error), expected);
        }
    }

    #[test]
    fn the_current_process_has_a_name() {
        assert!(super::process_name(std::process::id()).is_some());
    }

    /// Manual probe: `cargo test linux_context_reads_the_focused_window --
    /// --ignored --nocapture` prints what modes would see right now.
    #[test]
    #[ignore]
    fn linux_context_reads_the_focused_window() {
        let started = std::time::Instant::now();
        println!("{:?} in {:?}", super::capture(true), started.elapsed());
    }
}
