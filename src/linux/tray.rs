//! The Linux tray icon, a Rune tray (StatusNotifierItem). A click shows the
//! window; the menu is the one `tray_menu` builds for Linux and Windows. A
//! desktop without a tray host (GNOME without an extension, i3bar) shows
//! nothing, and Hex runs on as before.
//!
//! Beside the IconPixmap, the item names Hex's symbolic icon when hicolor has
//! it, so a host that follows the panel's text color (Plasma 6, GNOME's
//! AppIndicator extension, Waybar) draws a mark that stays visible on any
//! panel. Hosts that don't know the name keep using the pixmap.

use std::future::Future;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::SyncSender;
use std::sync::{Arc, Weak};
use std::time::Duration;

use futures_util::StreamExt;
use tokio::runtime::Runtime;
use tokio::time::error::Elapsed;
use zbus::{Connection, MatchRule, MessageStream, OwnedVariant, Variant, message};

use crate::app_settings::AppSettings;
use crate::desktop::host::DesktopAction;
use crate::desktop::tray_icon;
use crate::desktop::tray_menu::{ScreenRecordingTray, TrayCommand, TrayView};
use crate::linux::app::{HostHandle, HostRequest, HostSnapshot};
use crate::linux::input::ShortcutCommand;
use crate::linux::service::{Activation, Control, Published};

/// How long the tray waits to reach the session bus when it is created.
const SESSION_BUS_TIMEOUT: Duration = Duration::from_millis(250);
/// How long it then waits for the desktop's color scheme.
const COLOR_SCHEME_TIMEOUT: Duration = Duration::from_millis(250);
/// How long it waits for KIconLoader's reload broadcast to leave.
const RELOAD_TIMEOUT: Duration = Duration::from_millis(250);
/// How long the live appearance watcher waits to register its D-Bus match rule.
const APPEARANCE_SUBSCRIBE_TIMEOUT: Duration = Duration::from_secs(5);
/// How often the live appearance watcher checks for shutdown or tray drop.
const APPEARANCE_POLL_INTERVAL: Duration = Duration::from_secs(1);
const PORTAL_DESKTOP: &str = "org.freedesktop.portal.Desktop";
const PORTAL_PATH: &str = "/org/freedesktop/portal/desktop";
const PORTAL_SETTINGS: &str = "org.freedesktop.portal.Settings";
const SETTING_CHANGED: &str = "SettingChanged";
const APPEARANCE: &str = "org.freedesktop.appearance";
const COLOR_SCHEME: &str = "color-scheme";
const ICON_LOADER_PATH: &str = "/KIconLoader";
const ICON_LOADER_INTERFACE: &str = "org.kde.KIconLoader";

/// Shows the tray icon until the returned tray drops.
pub(crate) fn start(
    host: HostHandle,
    published: Arc<Published>,
    control: SyncSender<Control>,
    shutdown: &'static AtomicBool,
) -> Option<Arc<rune::Tray>> {
    let view = TrayView::default();
    // One runtime for the initial read, reload, and live theme watcher: zbus's
    // connection keeps its tasks on the runtime that created it, so a second
    // runtime could not drive the first one's connection.
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .ok();
    let (light, bus) = match &runtime {
        Some(runtime) => appearance(runtime),
        None => (false, None),
    };
    // Before the tray exists: Plasma reads the name when the item registers.
    let symbolic = crate::linux::icons::install_tray_symbolic(light)
        .inspect_err(|error| tracing::warn!(%error, "could not install Hex's symbolic tray icon"))
        .unwrap_or_default();
    if symbolic.wrote
        && let (Some(runtime), Some(bus)) = (runtime.as_ref(), bus.as_ref())
    {
        reload_icons(runtime, bus);
    }
    let icon = rune::TrayIcon::rgba(tray_icon::SIZE, tray_icon::SIZE, tray_icon::pixels(light));
    let mut spec = rune::TraySpec::new("hex", "Hex", icon)
        .tooltip(view.tooltip())
        .menu(view.menu());
    if symbolic.present {
        spec = spec.icon_name(crate::linux::icons::TRAY_ICON);
    }
    let show_control = control.clone();
    let show = move |token| {
        let activation = Activation {
            token,
            startup_id: None,
        };
        let _ = control.try_send(Control::Activate(activation));
    };
    let tray = rune::Tray::new(spec, move |event| match event {
        rune::TrayEvent::Activate { token } => show(token),
        rune::TrayEvent::Menu(id) => match TrayCommand::from_id(&id) {
            Some(TrayCommand::Show) => show(None),
            Some(TrayCommand::OpenRemoteDictation) => {
                let _ = show_control.try_send(Control::ShowRemoteDictation);
            }
            // As the window's Quit Hex: drains accepted work, then exits.
            Some(TrayCommand::Quit) => shutdown.store(true, Ordering::Release),
            Some(command) => perform(&host, &published, command),
            None => {}
        },
        _ => {}
    });
    let tray = tray
        .inspect_err(|error| tracing::warn!(%error, "Hex has no tray icon"))
        .ok()
        .map(Arc::new)?;
    if let (Some(runtime), Some(bus)) = (runtime, bus) {
        spawn_appearance_watcher(runtime, bus, light, Arc::downgrade(&tray), shutdown);
    }
    Some(tray)
}

/// Follows `org.freedesktop.portal.Settings` `SettingChanged` for
/// `org.freedesktop.appearance` / `color-scheme` on the tray's session bus
/// so switching between light and dark desktop themes re-tints the tray icon
/// live without restarting Hex.
fn spawn_appearance_watcher(
    runtime: Runtime,
    bus: Connection,
    initial_light: bool,
    tray: Weak<rune::Tray>,
    shutdown: &'static AtomicBool,
) {
    if let Err(error) = std::thread::Builder::new()
        .name("tray-theme".into())
        .spawn(move || {
            runtime.block_on(watch_appearance(bus, initial_light, tray, shutdown));
        })
    {
        tracing::warn!(%error, "could not start tray theme watcher");
    }
}

async fn watch_appearance(
    bus: Connection,
    mut light: bool,
    tray: Weak<rune::Tray>,
    shutdown: &'static AtomicBool,
) {
    let Ok(rule) = MatchRule::builder()
        .msg_type(message::Type::Signal)
        .sender(PORTAL_DESKTOP)
        .path(PORTAL_PATH)
        .interface(PORTAL_SETTINGS)
        .member(SETTING_CHANGED)
        .build()
    else {
        return;
    };
    let Ok(Ok(mut stream)) = tokio::time::timeout(
        APPEARANCE_SUBSCRIBE_TIMEOUT,
        MessageStream::for_match_rule(rule, &bus, None),
    )
    .await
    else {
        return;
    };
    // Catch a theme switch that landed between the startup read and subscribing.
    if let Ok(Some(current)) = tokio::time::timeout(COLOR_SCHEME_TIMEOUT, scheme(&bus)).await
        && current != light
    {
        light = current;
        if !apply_appearance(&bus, &tray, light).await {
            return;
        }
    }
    loop {
        if shutdown.load(Ordering::Acquire) || tray.strong_count() == 0 {
            break;
        }
        let message = match tokio::time::timeout(APPEARANCE_POLL_INTERVAL, stream.next()).await {
            Ok(Some(Ok(message))) => message,
            Ok(Some(Err(_))) => continue,
            Ok(None) => break,
            Err(_) => continue,
        };
        let Ok((namespace, key, value)) = message
            .body()
            .deserialize::<(String, String, OwnedVariant)>()
        else {
            continue;
        };
        let Some(next_light) = color_scheme_change(&namespace, &key, &value) else {
            continue;
        };
        if next_light == light {
            continue;
        }
        light = next_light;
        if !apply_appearance(&bus, &tray, light).await {
            break;
        }
    }
}

async fn apply_appearance(bus: &Connection, tray: &Weak<rune::Tray>, light: bool) -> bool {
    let Some(tray) = tray.upgrade() else {
        return false;
    };
    let symbolic = crate::linux::icons::install_tray_symbolic(light)
        .inspect_err(|error| tracing::warn!(%error, "could not update Hex's symbolic tray icon"))
        .unwrap_or_default();
    if symbolic.wrote {
        log_reload_result(tokio::time::timeout(RELOAD_TIMEOUT, emit_icon_changed(bus)).await);
    }
    let icon = rune::TrayIcon::rgba(tray_icon::SIZE, tray_icon::SIZE, tray_icon::pixels(light));
    if let Err(error) = tray.set_icon(icon) {
        tracing::warn!(%error, "could not update Hex's tray icon");
    }
    true
}

/// The desktop's initial color-scheme preference and the session bus it was
/// read on; the bus is kept for `spawn_appearance_watcher` so later switches
/// update the symbolic icon and pixmap live. It picks both the pixmap's mark
/// and the default color of the symbolic icon, so a host that does not recolor
/// shows the same mark. Only an explicit light preference gets the dark mark:
/// GNOME reports no preference while its top bar stays dark. Keeps the
/// connection when only the portal does not answer, so a reload can still use
/// it.
fn appearance(runtime: &Runtime) -> (bool, Option<Connection>) {
    runtime.block_on(async {
        let Ok(Ok(bus)) = tokio::time::timeout(SESSION_BUS_TIMEOUT, Connection::session()).await
        else {
            return (false, None);
        };
        let light = tokio::time::timeout(COLOR_SCHEME_TIMEOUT, scheme(&bus))
            .await
            .ok()
            .flatten()
            .unwrap_or(false);
        (light, Some(bus))
    })
}

/// Whether the portal's `color-scheme` prefers light, or `None` when the
/// portal does not answer.
async fn scheme(bus: &Connection) -> Option<bool> {
    let value = match color_scheme(bus, "ReadOne").await {
        Some(value) => value,
        // Older portals have no ReadOne; Read wraps the same value in one
        // more variant.
        None => color_scheme(bus, "Read").await?,
    };
    Some(prefers_light(&value))
}

/// Tells a running Plasma to reload its icons. KIconLoader lists the hicolor
/// folders that exist when the session starts, so it never looks in the
/// scalable folder Hex just created; without the broadcast its IconName draws
/// nothing until the next login. Emits on the connection's own runtime;
/// best-effort, so a failure must not unset the name.
fn reload_icons(runtime: &Runtime, bus: &Connection) {
    log_reload_result(with_timeout(
        runtime,
        RELOAD_TIMEOUT,
        emit_icon_changed(bus),
    ));
}

async fn emit_icon_changed(bus: &Connection) -> zbus::Result<()> {
    bus.emit_signal(
        None::<&str>,
        ICON_LOADER_PATH,
        ICON_LOADER_INTERFACE,
        "iconChanged",
        &(0i32,),
    )
    .await
}

fn log_reload_result(sent: Result<zbus::Result<()>, Elapsed>) {
    match sent {
        Ok(Ok(())) => {}
        Ok(Err(error)) => tracing::warn!(%error, "could not ask the desktop to reload icons"),
        Err(_) => tracing::warn!("the desktop did not take the icon reload in time"),
    }
}

/// Runs `future` on `runtime` under `timeout`. The timeout is built inside the
/// runtime: `tokio::time::timeout` creates a `Sleep` on the calling thread, so
/// one built before `block_on` sees no reactor and panics.
fn with_timeout<F>(runtime: &Runtime, timeout: Duration, future: F) -> Result<F::Output, Elapsed>
where
    F: Future,
{
    runtime.block_on(async { tokio::time::timeout(timeout, future).await })
}

/// The portal's `color-scheme` value, read with `method`.
async fn color_scheme(bus: &Connection, method: &str) -> Option<OwnedVariant> {
    let reply = bus
        .call_method(
            Some(PORTAL_DESKTOP),
            PORTAL_PATH,
            Some(PORTAL_SETTINGS),
            method,
            &(APPEARANCE, COLOR_SCHEME),
        )
        .await
        .ok()?;
    reply.body().deserialize().ok()
}

/// Whether a portal `color-scheme` value prefers light: 2 is light, and 0 (no
/// preference) and 1 (prefer dark) keep the white mark. The deprecated `Read`
/// wraps the same value in one more variant.
fn color_scheme_change(namespace: &str, key: &str, value: &Variant<'_>) -> Option<bool> {
    (namespace == APPEARANCE && key == COLOR_SCHEME).then(|| prefers_light(value))
}

fn prefers_light(value: &Variant<'_>) -> bool {
    fn scheme(value: &Variant<'_>) -> Option<u32> {
        match value {
            Variant::U32(scheme) => Some(*scheme),
            Variant::Variant(inner) => scheme(inner),
            _ => None,
        }
    }
    scheme(value) == Some(2)
}

fn perform(host: &HostHandle, published: &Published, command: TrayCommand) {
    let snapshot = host.snapshot();
    let result = match command {
        TrayCommand::PasteLast => {
            let route = published.shortcuts.lock().unwrap().clone();
            crate::linux::service::route_shortcut(route.as_ref(), ShortcutCommand::PasteLast)
        }
        TrayCommand::CopyLastDictationAudio => {
            if !crate::labs::copy_dictation_audio() {
                return;
            }
            crate::history::recordings::copy_newest(host.history().as_ref())
                .map_err(|error| color_eyre::eyre::eyre!("{error:#}"))
        }
        TrayCommand::UseModel(model) => host.request(HostRequest::ChooseModel {
            model,
            language: snapshot.settings.transcription_for_model(model).language,
        }),
        TrayCommand::Update => {
            match crate::desktop::tray_menu::update_action(&snapshot.desktop.update_status) {
                Some(action) => host.request(HostRequest::Desktop(action)),
                None => Ok(()),
            }
        }
        TrayCommand::ToggleListening => {
            host.request(HostRequest::Desktop(if snapshot.desktop.listener.running {
                DesktopAction::StopListening
            } else {
                DesktopAction::StartListening
            }))
        }
        TrayCommand::RecordMeeting => {
            crate::meeting::runtime::request(crate::meeting::MeetingRequest::Start { title: None })
                .map_err(|error| color_eyre::eyre::eyre!(error))
        }
        TrayCommand::StopMeeting => {
            crate::meeting::runtime::request(crate::meeting::MeetingRequest::Stop)
                .map_err(|error| color_eyre::eyre::eyre!(error))
        }
        TrayCommand::CopyLastMeeting => crate::meeting::runtime::copy_last_transcript()
            .map_err(|error| color_eyre::eyre::eyre!(error)),
        TrayCommand::RecordScreen => {
            #[cfg(hex_capture)]
            {
                let already_recording = crate::capture_host::snapshot()
                    .recording
                    .is_some_and(|recording| recording.clip);
                if !already_recording
                    && snapshot.settings.screen_recording_on()
                    && !crate::capture_host::toggle_screen_recording()
                {
                    Err(color_eyre::eyre::eyre!("screen recording could not start"))
                } else {
                    Ok(())
                }
            }
            #[cfg(not(hex_capture))]
            Ok(())
        }
        TrayCommand::StopScreenRecording => {
            #[cfg(hex_capture)]
            {
                let recording = crate::capture_host::snapshot()
                    .recording
                    .is_some_and(|recording| recording.clip);
                if recording && !crate::capture_host::toggle_screen_recording() {
                    Err(color_eyre::eyre::eyre!("screen recording could not stop"))
                } else {
                    Ok(())
                }
            }
            #[cfg(not(hex_capture))]
            Ok(())
        }
        TrayCommand::OpenRecordingsFolder => {
            crate::desktop::tray_menu::open_recordings_folder();
            Ok(())
        }
        TrayCommand::Show | TrayCommand::Quit | TrayCommand::OpenRemoteDictation => Ok(()),
    };
    if let Err(error) = result {
        tracing::warn!(
            error = format!("{error:#}"),
            ?command,
            "the tray action failed"
        );
    }
}

/// The screen recording state the tray shows for `settings`: Recording while
/// a standalone clip records, Idle while the Lab is on, and `None` otherwise.
pub(crate) fn screen_recording(settings: &AppSettings) -> Option<ScreenRecordingTray> {
    #[cfg(hex_capture)]
    {
        if crate::capture_host::snapshot()
            .recording
            .is_some_and(|recording| recording.clip)
        {
            Some(ScreenRecordingTray::Recording)
        } else if settings.screen_recording_on() {
            Some(ScreenRecordingTray::Idle)
        } else {
            None
        }
    }
    #[cfg(not(hex_capture))]
    {
        let _ = settings;
        None
    }
}

/// What the tray shows for `snapshot`.
pub(crate) fn view(snapshot: &HostSnapshot, dictation_audio: Option<bool>) -> TrayView {
    let desktop = &snapshot.desktop;
    TrayView {
        remote: crate::desktop::tray_menu::remote_menu_entry_for(&snapshot.settings),
        meetings: crate::meeting::runtime::tray_state(),
        dictation_audio,
        screen_recording: screen_recording(&snapshot.settings),
        ..TrayView::new(
            desktop.listener.running,
            desktop.activity.state,
            &desktop.update_status,
            crate::desktop::tray_menu::model_menu_entries(
                &snapshot.settings,
                desktop.transcription.preparing.is_some(),
                crate::transcription::models::is_installed,
            ),
        )
    }
}

/// Shows `view` in `tray`.
pub(crate) fn show(tray: &rune::Tray, view: &TrayView) {
    tray.set_tooltip(view.tooltip());
    tray.set_menu(view.menu());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_an_explicit_light_color_scheme_gets_the_dark_mark() {
        assert!(prefers_light(&Variant::from(2u32)));
        assert!(!prefers_light(&Variant::from(0u32)));
        assert!(!prefers_light(&Variant::from(1u32)));
        assert!(!prefers_light(&Variant::from(3u32)));
        assert!(!prefers_light(&Variant::Bool(true)));
        // The deprecated Read wraps the same value in one more variant.
        assert!(prefers_light(&Variant::Variant(Box::new(Variant::from(
            2u32
        )))));
        assert_eq!(
            color_scheme_change(APPEARANCE, COLOR_SCHEME, &Variant::from(2u32)),
            Some(true)
        );
        assert_eq!(
            color_scheme_change(APPEARANCE, COLOR_SCHEME, &Variant::from(1u32)),
            Some(false)
        );
        assert_eq!(
            color_scheme_change(
                "org.gnome.desktop.interface",
                COLOR_SCHEME,
                &Variant::from(2u32)
            ),
            None
        );
        assert_eq!(
            color_scheme_change(APPEARANCE, "accent-color", &Variant::from(2u32)),
            None
        );
    }

    /// `start` runs on the host thread, which has no ambient tokio context, and
    /// the tray's own runtime has the time driver on. A timeout built before
    /// `block_on` panicked there with "there is no reactor running".
    #[test]
    fn the_reload_timeout_is_built_inside_its_runtime() {
        assert!(tokio::runtime::Handle::try_current().is_err());
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let sent = with_timeout(&runtime, RELOAD_TIMEOUT, async { Ok::<(), ()>(()) });
        assert!(matches!(sent, Ok(Ok(()))), "a ready future completes");
        let stalled = with_timeout(
            &runtime,
            Duration::from_millis(1),
            std::future::pending::<()>(),
        );
        assert!(stalled.is_err(), "the deadline needs the time driver");
    }
}
