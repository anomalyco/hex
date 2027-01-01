//! Labs › Compositor shortcuts: on a Wayland compositor that offers the
//! wayland-protocols `xx-hotkey-v1` protocol (Hyprland 0.57 and newer), Hex
//! asks the compositor for exactly the keys Settings records, and the
//! compositor answers each with `bound` or `denied` and then reports its
//! presses and releases. Unlike the portal, it can bind a mouse's side
//! buttons. Without the lab, or on a compositor without the
//! protocol, the listener uses the shortcuts portal as before.
//!
//! The protocol keeps nothing: every binding lives as long as its object and
//! this connection, so stopping the listener releases every key.

use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use color_eyre::eyre::{Result, WrapErr, eyre};
use wayland_client::backend::WaylandError;
use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::wl_registry;
use wayland_client::{Connection, Dispatch, EventQueue, QueueHandle, WEnum};

use self::protocol::xx_hotkey_manager_v1::{self, Modifiers, XxHotkeyManagerV1};
use self::protocol::xx_hotkey_v1::{self, DenyReason, XxHotkeyV1};
use super::{Backend, Dispatcher, HotkeyOptions, Input, LinuxHotkey, PORTAL_WAIT, Shortcut};
use crate::app_settings::HotkeyKey;
use crate::desktop::host::{DesktopGrantedShortcut, DesktopShortcuts};

mod protocol {
    //! `xx-hotkey-v1.xml`, vendored from wayland-protocols' experimental
    //! directory (MIT, see the file's copyright header).

    #![allow(
        dead_code,
        non_camel_case_types,
        non_upper_case_globals,
        non_snake_case,
        unused_imports,
        unused_variables
    )]

    // The generated interfaces reach this through `super::wayland_client`.
    #[allow(clippy::single_component_path_imports)]
    use wayland_client;
    use wayland_client::protocol::*;

    pub mod __interfaces {
        use wayland_client::protocol::__interfaces::*;
        wayland_scanner::generate_interfaces!("src/linux/protocols/xx-hotkey-v1.xml");
    }
    use self::__interfaces::*;

    wayland_scanner::generate_client_code!("src/linux/protocols/xx-hotkey-v1.xml");
}

/// The global a compositor advertises when it offers the protocol.
const MANAGER: &str = "xx_hotkey_manager_v1";
/// How long startup waits for the compositor to answer every shortcut; a
/// later answer still updates Settings.
const ANSWER_TIMEOUT: Duration = Duration::from_secs(5);

/// Whether this Wayland compositor offers `xx-hotkey-v1`.
pub(super) fn offered() -> bool {
    crate::linux::paste::wayland_offers(MANAGER)
}

/// The compositor's answer for one shortcut.
#[derive(Clone, Debug, PartialEq)]
enum Answer {
    Bound,
    /// Denied, revoked, or never asked for (a key the protocol can't name).
    Refused,
}

/// What the compositor has told this connection.
#[derive(Default)]
struct Hotkeys {
    answers: [Option<Answer>; Shortcut::ALL.len()],
    held: [bool; Shortcut::ALL.len()],
    inputs: Vec<Input>,
}

impl Hotkeys {
    fn answered(&self, requested: &[Option<(Shortcut, &LinuxHotkey)>]) -> bool {
        requested
            .iter()
            .flatten()
            .all(|(shortcut, _)| self.answers[shortcut.index()].is_some())
    }

    /// What Settings shows for each requested shortcut, in request order.
    fn granted(
        &self,
        requested: &[Option<(Shortcut, &LinuxHotkey)>],
    ) -> Vec<DesktopGrantedShortcut> {
        requested
            .iter()
            .flatten()
            .map(|(shortcut, key)| {
                let answer = &self.answers[shortcut.index()];
                DesktopGrantedShortcut {
                    name: shortcut.portal_id().1.into(),
                    trigger: (answer == &Some(Answer::Bound)).then(|| key.label()),
                    unconfirmed: answer.is_none(),
                }
            })
            .collect()
    }
}

/// What a shortcut asks the compositor to watch.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Trigger {
    Keysym(u32),
    /// A `wl_pointer.button` code.
    Button(u32),
}

/// The `wl_pointer.button` code of a mouse's side buttons, the only ones
/// Hex asks for: the others click, paste, or open menus in every app.
fn side_button(key: &str) -> Option<u32> {
    const BTN_SIDE: u32 = 0x113;
    const BTN_EXTRA: u32 = 0x114;
    match HotkeyKey::mouse_number(key)? {
        4 => Some(BTN_SIDE),
        5 => Some(BTN_EXTRA),
        _ => None,
    }
}

impl LinuxHotkey {
    /// Whether Wayland can bind this shortcut: what the portal accepts, and
    /// a side button while Labs › Compositor shortcuts is on (`lab`) and the
    /// compositor offers the protocol.
    pub(crate) fn check_wayland(&self, lab: bool) -> Result<()> {
        if lab && side_button(&self.key).is_some() && offered() {
            return Ok(());
        }
        self.portal_trigger().map(drop)
    }
}

/// The trigger and modifiers `key` asks the compositor for: a side button,
/// or a key the shortcuts portal accepts, so Escape and the other mouse
/// buttons stay unbound.
fn trigger(key: &LinuxHotkey) -> Result<(Trigger, Modifiers)> {
    let trigger = match side_button(&key.key) {
        Some(button) => Trigger::Button(button),
        None => {
            key.portal_trigger()?;
            Trigger::Keysym(key.keysym()?.value)
        }
    };
    let mut modifiers = Modifiers::empty();
    for (held, modifier) in [
        (key.shift, Modifiers::Shift),
        (key.control, Modifiers::Ctrl),
        (key.alt, Modifiers::Alt),
        (key.super_key, Modifiers::Super),
    ] {
        if held {
            modifiers |= modifier;
        }
    }
    Ok((trigger, modifiers))
}

fn has_modifiers(key: &LinuxHotkey) -> bool {
    key.control || key.alt || key.shift || key.super_key
}

impl Backend {
    /// Binds every shortcut through `xx-hotkey-v1` and runs the listener on
    /// the compositor's presses and releases until it stops.
    pub(super) fn run_compositor_hotkeys(
        self,
        mut dispatcher: Dispatcher,
        binding: LinuxHotkey,
        options: HotkeyOptions,
    ) -> Result<()> {
        let connection =
            Connection::connect_to_env().wrap_err("there is no Wayland display to reach")?;
        let (globals, mut queue) = registry_queue_init::<Hotkeys>(&connection)
            .wrap_err("the Wayland registry could not be read")?;
        let handle = queue.handle();
        let manager: XxHotkeyManagerV1 = globals
            .bind(&handle, 1..=1, ())
            .wrap_err("this compositor offers no xx_hotkey_manager_v1")?;
        manager.set_app_id(crate::linux::portal::APP_ID.into());
        let requested = Shortcut::requested(&binding, &options);
        let mut state = Hotkeys::default();
        let mut hotkeys = Vec::new();
        for (shortcut, key) in requested.iter().flatten() {
            match trigger(key) {
                Ok((trigger, modifiers)) => {
                    let hotkey = manager.create_hotkey(&handle, *shortcut);
                    hotkey.set_description(shortcut.portal_id().1.into());
                    match trigger {
                        Trigger::Keysym(keysym) => hotkey.set_key_trigger(keysym, modifiers),
                        Trigger::Button(button) => hotkey.set_button_trigger(button, modifiers),
                    }
                    hotkey.commit();
                    hotkeys.push(hotkey);
                }
                Err(error) => {
                    tracing::warn!(
                        name = shortcut.portal_id().1,
                        error = format!("{error:#}"),
                        "the compositor can't bind this Hex shortcut"
                    );
                    state.answers[shortcut.index()] = Some(Answer::Refused);
                }
            }
        }
        let deadline = Instant::now() + ANSWER_TIMEOUT;
        while !state.answered(&requested) && !self.stopping() {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break;
            }
            wait(&connection, &mut queue, &mut state, left.min(PORTAL_WAIT))?;
        }
        let mut shown = state.granted(&requested);
        // The status outlives a re-registration: a portal that ran before
        // may have offered the desktop's shortcut dialog, which nothing
        // serves here.
        self.status.configurable.store(false, Ordering::Release);
        self.status.configure.store(false, Ordering::Release);
        self.mark_ready(DesktopShortcuts::Portal(shown.clone()));
        let with_modifiers = Shortcut::ALL.map(|shortcut| {
            requested
                .iter()
                .flatten()
                .any(|(requested, key)| *requested == shortcut && has_modifiers(key))
        });
        while !self.stopping() {
            if let Err(error) = wait(&connection, &mut queue, &mut state, PORTAL_WAIT) {
                dispatcher.keys.released_all();
                dispatcher.input(Input::Lost);
                let _ = dispatcher.flush();
                return Err(error);
            }
            for input in std::mem::take(&mut state.inputs) {
                match input {
                    Input::Pressed(shortcut) if with_modifiers[shortcut.index()] => {
                        dispatcher.keys.pressed(shortcut);
                    }
                    Input::Released(shortcut) if with_modifiers[shortcut.index()] => {
                        dispatcher.keys.released(shortcut);
                    }
                    _ => {}
                }
                dispatcher.input(input);
            }
            let granted = state.granted(&requested);
            if granted != shown {
                self.status
                    .set_shortcuts(DesktopShortcuts::Portal(granted.clone()));
                shown = granted;
            }
            dispatcher.expire();
            dispatcher.commands();
            if !dispatcher.flush()? {
                break;
            }
        }
        for hotkey in hotkeys {
            hotkey.destroy();
        }
        manager.destroy();
        let _ = connection.flush();
        Ok(())
    }
}

/// Applies the compositor's events, waiting up to `timeout` for some.
fn wait(
    connection: &Connection,
    queue: &mut EventQueue<Hotkeys>,
    state: &mut Hotkeys,
    timeout: Duration,
) -> Result<()> {
    let lost = |error: WaylandError| eyre!("the compositor closed Hex's shortcuts: {error}");
    queue
        .dispatch_pending(state)
        .map_err(|error| eyre!("{error}"))?;
    match connection.flush() {
        Err(WaylandError::Io(error)) if error.kind() == std::io::ErrorKind::WouldBlock => {}
        result => result.map_err(lost)?,
    }
    if let Some(guard) = queue.prepare_read()
        && crate::linux::remote_desktop::wayland_readable(
            guard.connection_fd(),
            Instant::now() + timeout,
        )
    {
        match guard.read() {
            Err(WaylandError::Io(error)) if error.kind() == std::io::ErrorKind::WouldBlock => {}
            result => {
                result.map_err(lost)?;
            }
        }
    }
    queue
        .dispatch_pending(state)
        .map_err(|error| eyre!("{error}"))?;
    Ok(())
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for Hotkeys {
    fn event(
        _: &mut Self,
        _: &wl_registry::WlRegistry,
        _: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<XxHotkeyManagerV1, ()> for Hotkeys {
    fn event(
        _: &mut Self,
        _: &XxHotkeyManagerV1,
        _: xx_hotkey_manager_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<XxHotkeyV1, Shortcut> for Hotkeys {
    fn event(
        state: &mut Self,
        hotkey: &XxHotkeyV1,
        event: xx_hotkey_v1::Event,
        shortcut: &Shortcut,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        // A revoked binding's object is spent: the protocol asks the client
        // to destroy it and never commit the same trigger again on its own.
        // Shutdown's later destroy of the same object sends nothing.
        let revoked = matches!(event, xx_hotkey_v1::Event::Revoked { .. });
        state.apply(*shortcut, event);
        if revoked {
            hotkey.destroy();
        }
    }
}

impl Hotkeys {
    fn apply(&mut self, shortcut: Shortcut, event: xx_hotkey_v1::Event) {
        let index = shortcut.index();
        let name = shortcut.portal_id().1;
        match event {
            xx_hotkey_v1::Event::Bound => self.answers[index] = Some(Answer::Bound),
            xx_hotkey_v1::Event::Denied { reason, message } => {
                let reason = match reason {
                    WEnum::Value(DenyReason::AlreadyBound) => "another shortcut holds this key",
                    _ => "the compositor does not allow this key",
                };
                tracing::warn!(
                    name,
                    reason,
                    message,
                    "the compositor refused a Hex shortcut"
                );
                self.answers[index] = Some(Answer::Refused);
            }
            xx_hotkey_v1::Event::Revoked { message } => {
                tracing::warn!(name, message, "the compositor withdrew a Hex shortcut");
                self.answers[index] = Some(Answer::Refused);
                self.release(shortcut);
            }
            xx_hotkey_v1::Event::Triggered { .. } => {
                self.held[index] = true;
                self.inputs.push(Input::Pressed(shortcut));
            }
            xx_hotkey_v1::Event::Released { .. } => self.release(shortcut),
        }
    }

    fn release(&mut self, shortcut: Shortcut) {
        if std::mem::take(&mut self.held[shortcut.index()]) {
            self.inputs.push(Input::Released(shortcut));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(control: bool, shift: bool, key: &str) -> LinuxHotkey {
        LinuxHotkey {
            control,
            alt: false,
            shift,
            super_key: false,
            key: key.into(),
        }
    }

    /// The compositor gets the unshifted keysym and the exact modifiers
    /// Settings recorded, and the keys the portal refuses stay unbound.
    #[test]
    fn triggers_name_the_recorded_key_exactly() {
        let (asked, modifiers) = trigger(&LinuxHotkey::default()).unwrap();
        assert_eq!((asked, modifiers), (Trigger::Keysym(0x20), Modifiers::Alt));
        let (asked, modifiers) = trigger(&key(true, true, "Q")).unwrap();
        assert_eq!(
            (asked, modifiers),
            (
                Trigger::Keysym(u32::from('q')),
                Modifiers::Ctrl | Modifiers::Shift
            )
        );
        let (asked, modifiers) = trigger(&key(false, false, "f9")).unwrap();
        assert_eq!(
            (asked, modifiers),
            (Trigger::Keysym(0xffc6), Modifiers::empty())
        );
        assert!(trigger(&key(false, false, "escape")).is_err());
    }

    /// Side buttons go out as pointer button codes, which the portal can't
    /// name; every other mouse button stays unbound.
    #[test]
    fn side_buttons_are_button_triggers() {
        assert_eq!(
            trigger(&key(false, false, "mouse4")).unwrap(),
            (Trigger::Button(0x113), Modifiers::empty())
        );
        assert_eq!(
            trigger(&key(true, false, "mouse5")).unwrap(),
            (Trigger::Button(0x114), Modifiers::Ctrl)
        );
        for other in ["mouse1", "mouse2", "mouse3", "mouse6"] {
            assert!(trigger(&key(true, false, other)).is_err(), "{other}");
        }
        // With the lab off, Wayland refuses side buttons as before.
        assert!(key(false, false, "mouse4").check_wayland(false).is_err());
    }

    /// Settings shows what the compositor answered: the key when bound, a
    /// refusal when denied or revoked, and an unconfirmed key before any
    /// answer. A press revoked while held is released.
    #[test]
    fn answers_become_what_settings_shows() {
        let dictation = LinuxHotkey::default();
        let paste = key(true, false, "v");
        let requested = [
            Some((Shortcut::Dictation, &dictation)),
            Some((Shortcut::PasteLast, &paste)),
        ];
        let mut state = Hotkeys::default();
        assert!(!state.answered(&requested));
        assert!(
            state
                .granted(&requested)
                .iter()
                .all(|shown| shown.unconfirmed)
        );

        state.apply(Shortcut::Dictation, xx_hotkey_v1::Event::Bound);
        state.apply(
            Shortcut::PasteLast,
            xx_hotkey_v1::Event::Denied {
                reason: WEnum::Value(DenyReason::AlreadyBound),
                message: String::new(),
            },
        );
        assert!(state.answered(&requested));
        let shown = state.granted(&requested);
        assert_eq!(
            shown[0].trigger.as_deref(),
            Some(dictation.label().as_str())
        );
        assert!(!shown[0].unconfirmed);
        assert_eq!(shown[1].trigger, None);
        assert!(!shown[1].unconfirmed);

        state.apply(
            Shortcut::Dictation,
            xx_hotkey_v1::Event::Triggered { serial: 1, time: 1 },
        );
        state.apply(
            Shortcut::Dictation,
            xx_hotkey_v1::Event::Revoked {
                message: String::new(),
            },
        );
        assert_eq!(
            state.inputs,
            [
                Input::Pressed(Shortcut::Dictation),
                Input::Released(Shortcut::Dictation)
            ]
        );
        assert_eq!(state.granted(&requested)[0].trigger, None);
    }
}
