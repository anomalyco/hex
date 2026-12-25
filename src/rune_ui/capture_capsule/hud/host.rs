//! One Rune window from setup through recording and discard. The controller
//! owns sessions and all capture decisions; this host owns presentation only.
//! Losing or hiding this window never issues a recording command.

mod bridge;
mod camera;
pub(super) use camera::preview_rect as camera_rect;
mod drawing;
#[cfg(target_os = "macos")]
mod effects;
#[cfg(target_os = "macos")]
mod input;
#[cfg(test)]
mod tests;

use std::cell::Cell;
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::sync::{Arc, Mutex};

use rune::{
    Anim, Availability, Cx, El, Key, KeyEvent, OverlayHandle, OverlayInput, OverlayOptions,
    OverlayPlacement, OverlaySpec, Tx, el,
};

use super::contract::{HudAction, HudError, HudPhase, HudSnapshot, HudWindow};
use super::live::{self, LiveHost, LiveState};
use super::menus::{Menu, MenuHost};
use super::placement;
use super::selection;
use super::setup::{self, SetupHost, SetupState};
use super::{live_view, setup_view};
use crate::rune_ui::controls::Paint;
pub(crate) use bridge::{Body, Event, Overlay};
use bridge::{Inbox, Registration, Scene};
pub(crate) use drawing::Stroke;

const QUEUE: usize = 32;
const LEVEL: isize = 201; // Same as the Screenshots picker, above help windows.

struct Desktop {
    handle: OverlayHandle<Host>,
    registration: Arc<Registration>,
    out: SyncSender<Event>,
    wake: Box<dyn Fn() + Send + Sync>,
}

impl Desktop {
    fn acknowledged(&self) -> Option<u32> {
        self.registration
            .current()
            .filter(|id| self.handle.window_number() == Some(*id))
    }
}

#[derive(Default)]
pub(crate) struct Host {
    desktop: Option<Desktop>,
    scene: Option<Scene>,
    setup: SetupState,
    live: LiveState,
    menu: Option<Menu>,
    drawing: drawing::Drawing,
    camera: camera::Preview,
    #[cfg(target_os = "macos")]
    effects: effects::Preview,
    #[cfg(target_os = "macos")]
    input_state: Option<input::Input>,
    // The runtime reports this on Cx, while the live motion clock advances
    // in poll, which only receives Tx.
    reduced: Cell<bool>,
    fixture_ns: u64,
    shown: bool,
    presented: bool,
    reveal: u64,
    failed: bool,
    busy: Option<HudSnapshot>,
}

/// Register once in Hex's Rune builder. The caller owns the existing
/// Screenshots gate. Installing does not allocate a native window or GPU
/// surface. The first setup publication creates it before Start is possible.
/// `register(Some(id))` acknowledges private exclusion synchronously;
/// `register(None)` releases it. `wake` must only signal the controller:
/// drain the bounded receiver off this callback, in order, without blocking.
pub(crate) fn install<S: 'static>(
    app: &mut rune::App<S>,
    register: impl Fn(Option<u32>) -> bool + Send + Sync + 'static,
    wake: impl Fn() + Send + Sync + 'static,
) -> (Overlay, Receiver<Event>) {
    let registration = Arc::new(Registration::new(register));
    let created = registration.clone();
    let (out, receiver) = sync_channel(QUEUE);
    let spec = OverlaySpec::new("Hex recording controls", (1440.0, 900.0), view)
        .options(options())
        .macos_level(LEVEL)
        .release_gpu_when_hidden()
        .on_created(move |c| {
            created.created(c.window_number);
        })
        .on_availability(availability)
        .on_key(on_key)
        .poll(poll);
    #[cfg(target_os = "macos")]
    let spec = spec.on_focus(input::focus);
    let handle = app.overlay(spec, Host::default());
    let desktop = Desktop {
        handle: handle.clone(),
        registration: registration.clone(),
        out,
        wake: Box::new(wake),
    };
    handle.update_if(move |host, _| {
        #[cfg(target_os = "macos")]
        {
            host.input_state = Some(input::Input::new(crate::screenshots::hud::hud_input()));
        }
        host.desktop = Some(desktop);
        false
    });
    (
        Overlay {
            handle,
            registration,
            inbox: Arc::new(Mutex::new(Inbox::default())),
        },
        receiver,
    )
}

fn options() -> OverlayOptions {
    OverlayOptions {
        placement: Some(OverlayPlacement::FullScreen),
        display: rune::DisplayTarget::Primary,
        level: rune::OverlayLevel::AboveStatus,
        exclude_from_capture: true,
        input: OverlayInput::None,
        keys: rune::KeyPolicy::OnDemand,
        ..Default::default()
    }
}

impl Host {
    /// Offscreen fixtures use exactly the production view, with no overlay,
    /// callbacks, permissions or model activity. `host_ns` is deterministic.
    #[cfg(test)]
    pub(crate) fn fixture(hud: HudSnapshot, host_ns: u64) -> Self {
        let mut host = Self {
            fixture_ns: host_ns,
            ..Self::default()
        };
        host.apply(Some(Scene::new(hud, 0, Arc::from([]))), &mut Tx::default());
        host
    }

    fn host_ns(&self) -> u64 {
        #[cfg(target_os = "macos")]
        if self.desktop.is_some() {
            return capture_core::HostTime::now().as_nanos();
        }
        self.fixture_ns
    }

    fn apply(&mut self, next: Option<Scene>, tx: &mut Tx) -> bool {
        let Some(scene) = next else {
            self.hide(tx);
            return true;
        };
        drawing::release(self, &scene, tx);
        let hud = &scene.hud;
        let display = hud.selection.display;
        let prior = self.scene.as_ref();
        let first = !self.shown || prior.is_none_or(|prev| prev.hud.session_id != hud.session_id);
        let moved = first || prior.is_none_or(|prev| prev.hud.selection.display != display);
        let phase = first || prior.is_none_or(|prev| prev.hud.phase != hud.phase);
        // The live bar and Processing pill share one placement across their
        // transition, including a Finish-error revert back to Recording.
        let keeps_live = !first
            && !moved
            && matches!(hud.phase, HudPhase::Recording | HudPhase::Processing)
            && prior.is_some_and(|prev| {
                matches!(prev.hud.phase, HudPhase::Recording | HudPhase::Processing)
            });
        if hud.phase == HudPhase::Setup
            && prior.is_some_and(|prev| {
                prev.hud.selection != hud.selection || prev.generation != scene.generation
            })
        {
            self.setup.drag = None;
            self.setup.released = None;
            tx.instant();
        }
        let keys = phase
            || prior.is_none_or(|prev| {
                prev.hud.confirming_discard != hud.confirming_discard
                    || prev.hud.effects.draw != hud.effects.draw
            });
        if phase
            || moved
            || !hud.devices.camera_on
            || prior.is_some_and(|prev| {
                prev.generation != scene.generation || prev.hud.devices.camera != hud.devices.camera
            })
        {
            self.camera.clear();
        }
        if phase || moved {
            #[cfg(target_os = "macos")]
            self.effects.clear();
            self.menu = None;
            self.setup = SetupState::default();
            if !keeps_live {
                self.live = LiveState::default();
            }
            self.drawing = drawing::Drawing::default();
            self.busy = None;
            tx.blur();
            tx.instant();
        } else if !hud.devices.camera_available
            && self
                .menu
                .is_some_and(|menu| menu.kind == setup::SetupMenu::Camera)
        {
            self.menu = None;
            // The chooser's trigger disappears with it. Keep keyboard focus
            // on a setup control that survives the device change.
            tx.return_focus("hud-options", tx.focus_visible());
        }
        if !hud.effects.draw && !scene.shift
            || hud.confirming_discard
            || hud.phase == HudPhase::Processing
        {
            self.drawing.cancel();
        }
        if first {
            self.failed = false;
        }
        if moved || prior.is_none_or(|prev| !Arc::ptr_eq(&prev.hud, hud)) {
            self.setup.sync(hud);
        }
        let [x, y, width, height] = display.frame;
        let setup = hud.phase == HudPhase::Setup;
        let needs_keys = setup
            || (hud.phase == HudPhase::Recording && (hud.confirming_discard || hud.effects.draw));
        if let Some(busy) = &mut self.busy {
            let status = busy.status.take();
            busy.clone_from(hud);
            busy.status = status;
        }
        self.scene = Some(scene);
        if self.failed {
            return false;
        }
        if ![x, y, width, height].iter().all(|v| v.is_finite()) || width <= 0.0 || height <= 0.0 {
            self.unavailable(tx);
            return true;
        }
        if let Some(desktop) = &self.desktop {
            let handle = &desktop.handle;
            if moved {
                // Primary + global rect works for negative origins and
                // displays with different scales, like picker::placement.
                handle.set_placement(Some(OverlayPlacement::Rect {
                    x,
                    y,
                    width,
                    height,
                }));
                handle.resize((width, height));
            }
            if first && !self.presented {
                self.reveal = self.reveal.wrapping_add(1);
                let reveal = self.reveal;
                handle.show();
                handle.after_presented(move |host, outcome, tx| {
                    if !host.shown || host.failed || host.reveal != reveal {
                        return;
                    }
                    if outcome.is_presented() && host.window().is_some() {
                        host.presented = true;
                        #[cfg(all(target_os = "macos", hex_capture))]
                        if host.snapshot().devices.camera_on {
                            tx.wake_after(std::time::Duration::ZERO);
                        }
                        #[cfg(target_os = "macos")]
                        host.publish_input();
                        host.input();
                        if let Some(desktop) = &host.desktop {
                            desktop.handle.update(|_, tx| tx.instant());
                        }
                    } else {
                        host.unavailable(tx);
                    }
                });
            }
            if keys {
                if needs_keys {
                    handle.request_keys();
                } else {
                    handle.release_keys();
                }
            }
        } else {
            self.presented = true;
        }
        self.shown = true;
        self.tick(tx);
        #[cfg(target_os = "macos")]
        self.publish_input();
        if phase && self.presented {
            self.input();
        }
        true
    }

    fn input(&self) {
        if let Some(desktop) = &self.desktop {
            desktop
                .handle
                .set_input(if self.snapshot().phase == HudPhase::Setup {
                    OverlayInput::All
                } else {
                    // live_view marks the bar controls; drawing marks only the
                    // selection while armed. Dim and labels pass through.
                    OverlayInput::Regions
                });
        }
    }

    fn hide(&mut self, tx: &mut Tx) {
        self.camera.clear();
        #[cfg(target_os = "macos")]
        self.clear_input();
        #[cfg(target_os = "macos")]
        self.effects.clear();
        self.menu = None;
        self.setup = SetupState::default();
        self.live = LiveState::default();
        self.drawing = drawing::Drawing::default();
        self.shown = false;
        self.presented = false;
        self.failed = false;
        self.busy = None;
        tx.blur();
        tx.instant();
        // Keep the snapshot until the old fields' focus-loss callbacks have
        // run. Drop the eligible-window list immediately.
        if let Some(scene) = &mut self.scene {
            scene.windows = Arc::from([]);
        }
        if let Some(desktop) = &self.desktop {
            desktop.handle.set_input(OverlayInput::None);
            desktop.handle.release_keys();
            desktop.handle.hide();
            let reveal = self.reveal;
            desktop.handle.after_hidden(move |host, _| {
                if host.shown || host.reveal != reveal {
                    return;
                }
                if let Some(desktop) = &host.desktop {
                    desktop.registration.release();
                }
                host.scene = None;
            });
        } else {
            self.scene = None;
        }
    }

    fn window(&self) -> Option<u32> {
        self.desktop.as_ref()?.acknowledged()
    }

    fn unavailable(&mut self, tx: &mut Tx) {
        if self.failed {
            return;
        }
        self.failed = true;
        self.camera.clear();
        #[cfg(target_os = "macos")]
        self.clear_input();
        #[cfg(target_os = "macos")]
        self.effects.clear();
        self.presented = false;
        self.menu = None;
        self.setup.tooltip.hide();
        self.live.tooltip.hide();
        self.drawing.cancel();
        tx.blur();
        if let Some(desktop) = &self.desktop {
            desktop.handle.set_input(OverlayInput::None);
            desktop.handle.release_keys();
            desktop.handle.hide();
        }
        self.emit(Body::Unavailable);
    }

    fn emit(&mut self, body: Body) -> bool {
        let (Some(desktop), Some(scene)) = (&self.desktop, &self.scene) else {
            return false;
        };
        let event = Event {
            session_id: scene.hud.session_id,
            generation: scene.generation,
            window: desktop.acknowledged(),
            body,
        };
        let sent = desktop.out.try_send(event).is_ok();
        self.busy = (!sent).then(|| {
            let mut hud = (*scene.hud).clone();
            hud.status = Some(HudError::new(
                "hud_busy",
                "Could not update recording controls",
            ));
            hud
        });
        (desktop.wake)();
        sent
    }

    fn actions(&mut self, actions: Vec<HudAction>, tx: &mut Tx) {
        if !self.shown || !self.presented || self.failed || actions.is_empty() {
            return;
        }
        if actions.contains(&HudAction::Start) {
            if !self.setup.can_start(self.snapshot()) || self.menu.is_some() {
                return;
            }
            if self.desktop.is_some() && self.window().is_none() {
                self.unavailable(tx);
                return;
            }
        }
        self.emit(Body::Actions(actions));
    }

    fn tick(&mut self, tx: &mut Tx) -> bool {
        if !self.shown || self.failed {
            return false;
        }
        if self.presented && self.desktop.is_some() && self.window().is_none() {
            self.unavailable(tx);
            return true;
        }
        let hud = self.scene.as_ref().expect("shown HUD").hud.clone();
        let reduced = self.reduced.get();
        let host_ns = self.host_ns();
        let mut dirty = self.setup.tooltip.poll(tx.clock());
        if self.setup.expire_release(tx.clock()) {
            tx.instant();
            dirty = true;
        } else if let Some((_, deadline)) = self.setup.released {
            tx.wake_after(std::time::Duration::from_secs_f64(deadline - tx.clock()));
        }
        dirty |= live::poll(self, &hud, host_ns, reduced, tx);
        dirty |= self.drawing.expire(host_ns, tx);
        #[cfg(all(target_os = "macos", hex_capture))]
        if self.desktop.is_some() && self.presented && hud.phase != HudPhase::Processing {
            let scene = self.scene.as_ref().expect("shown HUD");
            dirty |= self.camera.poll(scene, host_ns, tx);
        }
        #[cfg(target_os = "macos")]
        if self.desktop.is_some() && hud.phase == HudPhase::Recording {
            dirty |= self.effects.poll(&hud, host_ns, reduced, tx);
        }
        dirty
    }
}

impl SetupHost for Host {
    fn snapshot(&self) -> &HudSnapshot {
        self.busy
            .as_ref()
            .unwrap_or_else(|| &self.scene.as_ref().expect("mounted HUD").hud)
    }
    fn setup(&self) -> &SetupState {
        &self.setup
    }
    fn setup_mut(&mut self) -> &mut SetupState {
        &mut self.setup
    }
    fn windows(&self) -> &[HudWindow] {
        self.scene.as_ref().map_or(&[], |s| &s.windows)
    }
    fn dispatch(&mut self, action: HudAction, tx: &mut Tx) {
        self.actions(vec![action], tx);
        if self.busy.is_some() {
            self.setup.released = None;
        }
    }
    fn active_menu(&self) -> Option<&Menu> {
        self.menu.as_ref()
    }
}

impl LiveHost for Host {
    fn live_state(&mut self) -> &mut LiveState {
        &mut self.live
    }
    fn send(&mut self, action: HudAction, tx: &mut Tx) {
        #[cfg(target_os = "macos")]
        if matches!(action, HudAction::MoveBar { .. }) {
            self.publish_input();
        }
        self.dispatch(action, tx);
    }
}

impl MenuHost for Host {
    fn hud_menu(&mut self) -> &mut Option<Menu> {
        &mut self.menu
    }
    fn hud_menu_actions(&mut self, actions: Vec<HudAction>, tx: &mut Tx) {
        self.actions(actions, tx);
    }
}

fn availability(host: &mut Host, status: Availability, tx: &mut Tx) {
    if host.shown && status == Availability::Unavailable {
        host.unavailable(tx);
    }
}

fn poll(host: &mut Host, _now: f64, tx: &mut Tx) -> bool {
    host.tick(tx)
}

fn on_key(host: &mut Host, event: &KeyEvent, tx: &mut Tx) -> bool {
    if !host.shown || !host.presented || host.failed || host.menu.is_some() {
        // Rune's modal handles Escape and restores the trigger.
        return false;
    }
    let select_screen = host.snapshot().selection.is_empty_area()
        && event.mods == rune::Mods::default()
        && matches!(&event.key, Key::Text(text) if text == " ");
    if !select_screen && !matches!(event.key, Key::Escape | Key::Enter) {
        return false;
    }
    if tx.key_repeat() {
        return true;
    }
    let hud = host.scene.as_ref().expect("shown HUD").hud.clone();
    if hud.phase == HudPhase::Processing {
        return false;
    }
    if hud.phase == HudPhase::Recording {
        return event.key == Key::Escape && live::escape(host, &hud, tx);
    }
    if setup::key(host, &event.key, tx) {
        return true;
    }
    if event.key == Key::Escape && setup::editable(&hud) {
        host.emit(Body::CancelSetup);
        return true;
    }
    false
}

pub(crate) fn view(host: &Host, cx: &mut Cx<Host>) -> El {
    // IME changes rebuild the editor without a controller publication.
    #[cfg(target_os = "macos")]
    host.publish_keyboard();
    let p = Paint::new(cx.system_dark(), cx.env().scale);
    render(host, p, cx.is_reduced_motion())
}

/// Shared scene builder for the installed overlay and fixture renderers.
pub(crate) fn render(host: &Host, p: Paint, reduced: bool) -> El {
    host.reduced.set(reduced);
    let Some(scene) = host
        .scene
        .as_ref()
        .filter(|_| host.shown && host.presented && !host.failed)
    else {
        return el();
    };
    let hud = host.snapshot();
    let display = hud.selection.display;
    let [dx, dy, w, h] = display.frame;
    let root = el()
        .key("recording-hud")
        .size(w, h)
        .hover_motion_within(Anim::INSTANT, Anim::INSTANT);
    match hud.phase {
        HudPhase::Processing => root.child(live_view::view::<Host>(p, hud, &host.live)),
        HudPhase::Setup => {
            if hud.selection.is_empty_area() {
                return root.child(selection::view(p, host, None, reduced));
            }
            // Anchor to the committed frame so the panel stays steady mid-drag.
            let target = (hud.target != crate::app_settings::RecordKind::Screen)
                .then(|| placement::local_target(display, hud.selection.frame))
                .flatten();
            let [fx, fy, fw, fh] = hud.selection.frame;
            let local_frame = [fx - dx, fy - dy, fw, fh];
            let top_tag =
                target.and_then(|_| selection::external_tag(p, hud, &host.setup, local_frame));
            let panel = setup_view::placement(display, target, top_tag, camera::preview_rect(hud));
            let root = root.child(selection::view(p, host, Some(panel), reduced));
            let root = if host.setup.crop || host.setup.dragging() {
                root
            } else {
                host.camera.view(root, p, hud)
            };
            let bounds = placement::local_visible(display);
            let mut root = root.child(setup_view::view(p, host, [panel[0], panel[1]], reduced));
            if let Some(menu) = &host.menu {
                root = root.child(menu.view::<Host>(
                    p,
                    hud,
                    bounds,
                    panel,
                    panel[1] + host.setup.menu_anchor_y,
                ));
            }
            root
        }
        HudPhase::Recording => {
            let root = root.child(selection::view(p, host, None, reduced));
            host.camera
                .view(root.child(drawing::view(p, host, scene)), p, hud)
                .child(live_view::view::<Host>(p, hud, &host.live))
        }
    }
}
