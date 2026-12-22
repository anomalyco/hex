//! macOS capture history. The secondary window starts windowless and
//! releases its GPU and decoded pictures whenever it closes.

mod actions;
mod archive;
mod card;
mod collection;
mod inspector;
mod layout;
mod model;
mod playback;
mod recordings;
mod removal;
mod view;
mod window;

#[cfg(test)]
mod fixtures;
#[cfg(test)]
mod tests;

use std::cell::RefCell;
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Arc;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{RecvTimeoutError, SyncSender, sync_channel};
use std::time::Duration;

use rune::{
    App, AppHandle, AppSpec, Chrome, Image, ImageCache, Key, KeyEvent, MacWindowOptions, Mods, Tx,
    WindowGeometry, WindowHandle, WindowOptions, WindowSpec,
};
use scrawl_capture::screens;

use self::model::{Action, CaptureKey, Command, FileStamp, Filter, Identity, Listing, Shot};
use super::controls::METRICS;
use crate::desktop::{file_dialog, i18n::tr};

struct Handle {
    app: AppHandle<Panel>,
    window: WindowHandle,
}

static PANEL: OnceLock<Handle> = OnceLock::new();
static OPEN: AtomicBool = AtomicBool::new(false);
const RAIL: &str = "screenshot-history-list";
const SIZE: (f32, f32) = (1140., 760.);
const REFRESH: Duration = Duration::from_secs(1);
pub(super) const TRAFFIC_LIGHTS: (f32, f32) =
    (METRICS.row_px, (METRICS.row_h - Chrome::TRAFFIC_LIGHT) / 2.);

#[derive(Default)]
struct Panel {
    epoch: u64,
    open: bool,
    refined: bool,
    pending_close: u64,
    size: (f32, f32),
    listing: Listing,
    filter: Filter,
    rows: Arc<[Shot]>,
    revision: u64,
    cursor: usize,
    inspecting: bool,
    hovered: Option<CaptureKey>,
    focused: Option<CaptureKey>,
    menu: Option<CaptureKey>,
    playback: playback::Playback,
    undo: Option<Identity>,
    restoring: Option<(Identity, bool)>,
    image_wake: Option<rune::Waker>,
    images: Option<ImageCache>,
    thumbs: RefCell<VecDeque<(CaptureKey, Image)>>,
    preview: Option<Image>,
    saving: Option<(Identity, file_dialog::Pending)>,
    actions: Option<SyncSender<(Shot, Action)>>,
    busy: bool,
    note: Option<&'static str>,
}

fn setup(s: &mut Panel, wake: rune::Waker) {
    s.image_wake = Some(wake.clone());
    s.images = Some(ImageCache::new(wake));
}

fn poll(s: &mut Panel, _: f64, tx: &mut Tx) -> bool {
    if !s.open {
        return false;
    }
    let redraw = s.inspecting && s.playback.poll(tx);
    if let Some(target) = &s.undo {
        if !removal::undoable(target) {
            s.undo = None;
            return true;
        }
        // The archive refresh can lag the in-memory deadline by a second.
        tx.wake_after(Duration::from_millis(100));
    }
    redraw
}

fn on_open_failed(s: &mut Panel, reason: &str, _: &mut Tx) {
    tracing::warn!("capture history window failed to open: {reason}");
    if s.open {
        s.reset_closed();
        super::live_text::show_notice(tr("Couldn't open").to_owned(), Duration::from_secs(2));
    }
}

fn on_close(s: &mut Panel, _: &mut Tx) {
    if s.pending_close > 0 {
        s.pending_close -= 1;
        return;
    }
    s.reset_closed();
}

fn on_window_geometry(s: &mut Panel, geometry: WindowGeometry, _: &mut Tx) -> bool {
    if !s.open
        || geometry.scale_factor <= 0.
        || geometry.physical_size.0 == 0
        || geometry.physical_size.1 == 0
    {
        return false;
    }
    let size = (
        (geometry.physical_size.0 as f64 / geometry.scale_factor) as f32,
        (geometry.physical_size.1 as f64 / geometry.scale_factor) as f32,
    );
    if s.size == size {
        return false;
    }
    s.size = size;
    true
}

pub(crate) fn install<S: 'static>(app: &mut rune::App<S>) {
    let spec = AppSpec {
        title: tr("Capture history").into(),
        size: SIZE,
        min_size: Some(window::MIN_SIZE),
        init: Panel::default,
        view: view::panel,
        scenes: &[],
        fonts: rune_theme_opencode::FONTS,
        families: rune_theme_opencode::FAMILIES,
        setup: Some(setup),
        poll: Some(poll),
        on_key: Some(on_key),
    };
    let secondary = App::new(spec)
        .windowless()
        .on_close(on_close)
        .on_window_geometry(on_window_geometry);
    let window = WindowSpec::from_app("capture-history", secondary)
        // `options` resets `MacWindowOptions`, so apply it before `macos_window`.
        .options(
            WindowOptions::default()
                .visible(false)
                .min_size(window::MIN_SIZE)
                .resizable(true),
        )
        .macos_window(
            MacWindowOptions::default()
                .collection_behavior(objc2_app_kit::NSWindowCollectionBehavior::MoveToActiveSpace.0)
                .exclude_from_capture(false),
        )
        .chrome(Chrome {
            traffic_lights: Some(TRAFFIC_LIGHTS),
            ..Chrome::DEFAULT
        })
        .release_gpu_when_closed()
        .on_open_failed(on_open_failed)
        .on_window(|h| {
            OPEN.store(true, Ordering::Release);
            crate::capture_host::set_history_window(h.window_number());
        })
        .on_window_released(|_| {
            OPEN.store(false, Ordering::Release);
            crate::capture_host::set_history_window(None);
        });
    let (app_handle, window_handle) = app.window(window);
    let _ = PANEL.set(Handle {
        app: app_handle,
        window: window_handle,
    });
}

pub(crate) fn is_open() -> bool {
    OPEN.load(Ordering::Acquire)
}

fn key_history_window() -> Option<(
    &'static Handle,
    objc2::rc::Retained<objc2_app_kit::NSWindow>,
)> {
    let panel = PANEL.get()?;
    let number = panel.window.window_number()?;
    let mtm = objc2::MainThreadMarker::new()?;
    let window = objc2_app_kit::NSApplication::sharedApplication(mtm).keyWindow()?;
    let key_number = u32::try_from(window.windowNumber())
        .ok()
        .filter(|&n| n != 0)?;
    (key_number == number).then_some((panel, window))
}

fn is_front_key_window() -> bool {
    let Some(mtm) = objc2::MainThreadMarker::new() else {
        return false;
    };
    objc2_app_kit::NSApplication::sharedApplication(mtm).isActive()
        && key_history_window().is_some()
}

pub(crate) fn close_if_key_window() -> bool {
    let Some((panel, _)) = key_history_window() else {
        return false;
    };
    panel.window.close();
    true
}

pub(crate) fn minimize_if_key_window() -> bool {
    let Some((_, window)) = key_history_window() else {
        return false;
    };
    window.miniaturize(None);
    true
}

fn frame([left, top, width, height]: screens::Rect) -> ((f64, f64), (f32, f32)) {
    let margin = 2. * METRICS.row_px;
    let w = SIZE.0.min((width as f32 - margin).max(1.));
    let h = SIZE.1.min((height as f32 - margin).max(1.));
    let x = left + (width - f64::from(w)) / 2.;
    let y = top + (height - f64::from(h)) / 2.;
    ((x, y), (w, h))
}

/// Safe to call from the global shortcut handler. Serialize toggles on Rune.
pub(crate) fn toggle() {
    let Some(handle) = PANEL.get() else { return };
    handle.app.update(move |s, tx| {
        if s.open {
            if is_front_key_window() && handle.window.is_minimized() != Some(true) {
                s.close();
            } else {
                handle.window.open();
            }
            return;
        }
        if !crate::labs::screenshots() {
            return;
        }
        let displays = screens::current();
        let pointer = screens::pointer().unwrap_or_default();
        let visible = screens::index_at(&displays, pointer)
            .map_or([0., 0., 800., 600.], |i| displays[i].visible);
        let (position, size) = frame(visible);
        s.size = size;
        s.refined =
            crate::labs::refined_navigation(&crate::app_settings::AppSettings::saved_labs());
        s.open = true;
        OPEN.store(true, Ordering::Release);
        s.actions = worker(handle, s.epoch);
        if s.actions.is_none() {
            s.listing = Listing::Failed;
        }
        tx.set_title(tr("Capture history"));
        tx.instant();
        tx.scroll_to_y(RAIL, 0.);
        handle.window.set_outer_frame(position, size);
        handle.window.open();
    });
}

// One worker per open panel. Closing drops the sender, interrupting the
// timeout. No storage, clipboard, or original file reads on the UI thread.
fn worker(handle: &'static Handle, epoch: u64) -> Option<SyncSender<(Shot, Action)>> {
    let (send, receive) = sync_channel::<(Shot, Action)>(1);
    std::thread::Builder::new()
        .name("hex-screenshot-history".into())
        .spawn(move || {
            let mut previous = None;
            loop {
                if !crate::labs::screenshots() {
                    handle.app.update(move |s, _| {
                        if s.epoch == epoch {
                            s.close();
                        }
                    });
                    break;
                }
                let generation = removal::generation();
                let mut listing = archive::list();
                let mut undo = None;
                if let Listing::Ready(rows) | Listing::RecordingsOnly(rows) = &mut listing {
                    rows.retain(|shot| !removal::hidden(&shot.identity()));
                    undo = removal::pending();
                }
                // Deduplicate only within a generation: a commit between enqueue
                // and delivery invalidates even an otherwise identical snapshot.
                let snapshot = (generation, listing, undo);
                if generation == removal::generation() && previous.as_ref() != Some(&snapshot) {
                    previous = Some(snapshot.clone());
                    let (_, listing, undo) = snapshot;
                    handle.app.update(move |s, tx| {
                        if generation == removal::generation() {
                            s.refresh(epoch, listing, undo, tx);
                        }
                    });
                }
                match receive.recv_timeout(REFRESH) {
                    Ok((shot, action)) => {
                        let target = shot.identity();
                        let outcome = objc2::rc::autoreleasepool(|_| action.run(shot));
                        handle.app.update(move |s, _| {
                            if !s.open || s.epoch != epoch {
                                return;
                            }
                            s.busy = false;
                            if !s.selected().is_some_and(|row| row.matches(&target)) {
                                return;
                            }
                            if let Some(note) = outcome {
                                s.note = Some(note);
                            } else {
                                s.close();
                            }
                        });
                    }
                    Err(RecvTimeoutError::Timeout) => {}
                    Err(RecvTimeoutError::Disconnected) => break,
                }
            }
        })
        .ok()?;
    Some(send)
}

// A pin can be closed independently while the panel is showing other cards.
fn refresh_pins() {
    if let Some(handle) = PANEL.get() {
        handle.app.update(|_, _| {});
    }
}

impl Panel {
    fn reset_closed(&mut self) {
        if !self.open {
            return;
        }
        OPEN.store(false, Ordering::Release);
        self.playback.stop();
        *self = Self {
            epoch: self.epoch.wrapping_add(1),
            pending_close: self.pending_close,
            images: self.image_wake.clone().map(ImageCache::new),
            image_wake: self.image_wake.take(),
            ..Self::default()
        };
    }

    fn close(&mut self) {
        if !self.open {
            return;
        }
        self.reset_closed();
        if let Some(panel) = PANEL.get() {
            self.pending_close += 1;
            panel.window.close();
        }
    }

    fn selected(&self) -> Option<&Shot> {
        self.rows.get(self.cursor)
    }

    fn blocked(&self) -> bool {
        !self.open || self.busy || self.saving.is_some() || self.menu.is_some()
    }

    fn filtered(&self) -> Arc<[Shot]> {
        self.listing
            .rows()
            .iter()
            .filter(|row| self.filter.includes(row))
            .cloned()
            .collect()
    }

    fn refresh(&mut self, epoch: u64, listing: Listing, undo: Option<Identity>, tx: &mut Tx) {
        if self.epoch != epoch || !self.open {
            return;
        }
        let follow = self.inspecting || self.focused.is_some();
        let revision = self.revision;
        let was_inspecting = self.inspecting;
        let removed = self
            .selected()
            .is_some_and(|shot| undo.as_ref().is_some_and(|target| shot.matches(target)));
        let restoring = self.restoring.as_ref().map(|(target, _)| target.clone());
        self.replace(epoch, listing);
        self.undo = undo.filter(|target| Some(target) != restoring.as_ref());
        tx.instant();
        if restoring.is_some() && self.restoring.is_none() && self.selected().is_some() {
            if self.inspecting {
                tx.focus("history-back", true);
            } else {
                self.reveal(tx);
            }
        } else if removed && was_inspecting && self.selected().is_some() {
            // Keep inspecting the nearest remaining capture after a removal.
            self.inspecting = true;
            self.select(self.cursor);
            tx.focus("history-back", true);
        } else if self.inspecting {
            self.repair_inspector_focus(tx);
        } else if follow && revision != self.revision && !self.blocked() {
            self.reveal(tx);
        }
    }

    // Rune keys scaled file loads by path and size. The outgoing view can
    // still hold the previous decode after its deque entry has been dropped.
    fn reconcile_images(&mut self, incoming: &[Shot]) {
        let mut previous = HashMap::new();
        let mut paths = HashSet::new();
        for row in self.listing.rows() {
            previous.insert(row.key, row);
            for path in [&row.original, &row.thumbnail] {
                if !path.as_os_str().is_empty() {
                    paths.insert(path);
                }
            }
        }
        let replaced = incoming.iter().any(|row| match previous.get(&row.key) {
            Some(old) => !old.same_images(row),
            None => paths.contains(&row.original) || paths.contains(&row.thumbnail),
        });
        if replaced && self.images.is_some() {
            let wake = self.image_wake.clone().unwrap_or_else(|| Arc::new(|| {}));
            self.images = Some(ImageCache::new(wake));
        }
        self.thumbs.get_mut().retain(|(key, _)| {
            previous
                .get(key)
                .is_some_and(|prior| incoming.iter().any(|row| row.same_images(prior)))
        });
    }

    fn replace(&mut self, epoch: u64, listing: Listing) -> bool {
        if self.epoch != epoch || !self.open {
            return false;
        }
        let old = self
            .selected()
            .map(|shot| (shot.identity(), shot.thumbnail.clone()));
        if let Some((target, _)) = &self.restoring
            && let Some(row) = listing.rows().iter().find(|row| row.matches(target))
            && !self.filter.includes(row)
        {
            self.filter = Filter::All;
        }
        if matches!(listing, Listing::Disabled) {
            self.restoring = None;
        }
        if listing.rows().is_empty() {
            self.filter = Filter::All;
            self.undo = None;
        }
        if listing != self.listing {
            self.reconcile_images(listing.rows());
        }
        self.listing = listing;
        let rows = self.filtered();
        if self.rows != rows {
            self.revision = self.revision.wrapping_add(1);
            self.hovered = None;
            self.rows = rows;
        }
        if let Some((target, inspect)) = &self.restoring
            && let Some(at) = self.rows.iter().position(|row| row.matches(target))
        {
            self.inspecting = *inspect;
            self.restoring = None;
            self.focused = None;
            self.select(at);
        } else if let Some((prior, thumbnail)) = old
            && let Some(at) = self.rows.iter().position(|row| row.matches(&prior))
        {
            self.cursor = at;
            if self.inspecting && thumbnail != self.rows[at].thumbnail {
                self.load_preview();
            }
        } else {
            self.inspecting = false;
            self.focused = None;
            self.select(self.cursor.min(self.rows.len().saturating_sub(1)));
        }
        true
    }

    fn set_filter(&mut self, filter: Filter, tx: &mut Tx) {
        if self.blocked() || self.filter == filter {
            return;
        }
        self.filter = filter;
        self.inspecting = false;
        self.hovered = None;
        self.focused = None;
        self.rows = self.filtered();
        self.revision = self.revision.wrapping_add(1);
        self.thumbs.get_mut().clear();
        self.select(0);
        tx.instant();
        tx.scroll_to_y(RAIL, 0.);
    }

    fn select(&mut self, at: usize) {
        self.cursor = at;
        self.note = None;
        self.menu = None;
        self.saving = None;
        self.playback.stop();
        self.preview = None;
        if !self.inspecting {
            return;
        }
        let Some(shot) = self.rows.get(at) else {
            return;
        };
        if shot.is_recording() {
            self.playback = playback::Playback::new(shot.original.clone(), shot.duration_ms);
        }
        self.load_preview();
    }

    fn load_preview(&mut self) {
        let Some(shot) = self.rows.get(self.cursor) else {
            return;
        };
        let source = if shot.is_recording() {
            &shot.thumbnail
        } else {
            &shot.original
        };
        if let Some(cache) = &self.images {
            self.preview = Some(
                cache.file_scaled_with_limits(
                    source,
                    self.size.0,
                    2.,
                    rune::ImageLimits::new()
                        .with_first_frame_only(true)
                        .with_mips(false),
                ),
            );
        }
    }

    fn reveal(&self, tx: &mut Tx) {
        let Some(shot) = self.selected() else { return };
        if self.cursor == 0 {
            tx.scroll_to_y(RAIL, 0.);
        } else {
            tx.scroll_into_view_in(RAIL, self.plan().row_key(self.cursor).to_owned());
        }
        tx.focus_when_shown_in(RAIL, view::key(shot.key), true);
    }

    fn plan(&self) -> layout::Plan {
        layout::plan(&self.rows, self.size.0)
    }

    // The virtual list mounts overscan rows, so the first mounted card can
    // be above the viewport. Read both rects in the same pre-commit frame.
    fn enter_rail(&self, tx: &mut Tx) {
        let top = std::rc::Rc::new(std::cell::Cell::new(0.));
        let viewport = top.clone();
        let epoch = self.epoch;
        let revision = self.revision;
        tx.read_layout(RAIL, move |_: &mut Panel, rect, _| {
            if let Some([_, y, _, _]) = rect {
                viewport.set(y);
            }
        });
        tx.read_layout("history-lines", move |s: &mut Panel, rect, tx| {
            if s.epoch != epoch || s.revision != revision || s.inspecting || s.blocked() {
                return;
            }
            let offset = rect.map_or(0., |[_, y, _, _]| (top.get() - y).max(0.));
            let plan = s.plan();
            let mut y = 0.;
            let mut sticky = 0.;
            for line in &plan.lines {
                match &line.kind {
                    layout::Kind::Day { .. } => sticky = line.height,
                    layout::Kind::Cards { range, first, .. } => {
                        let label = if plan.compact && *first { 32. } else { 0. };
                        if y + label + plan.tile_h > offset + sticky {
                            s.go(range.start, tx);
                            return;
                        }
                    }
                }
                y += line.height;
            }
            s.go(s.rows.len().saturating_sub(1), tx);
        });
    }

    fn back(&mut self, tx: &mut Tx) {
        if self.blocked() {
            return;
        }
        self.inspecting = false;
        self.select(self.cursor);
        tx.instant();
        self.reveal(tx);
    }

    fn navigate(&mut self, delta: isize, tx: &mut Tx) {
        let end = self.rows.len().saturating_sub(1);
        self.go(self.cursor.saturating_add_signed(delta).min(end), tx);
    }

    fn go(&mut self, at: usize, tx: &mut Tx) {
        if self.blocked() || at >= self.rows.len() {
            return;
        }
        if self.cursor != at {
            self.select(at);
        }
        tx.instant();
        if self.inspecting {
            self.repair_inspector_focus(tx);
        } else {
            self.reveal(tx);
        }
    }

    fn repair_inspector_focus(&self, tx: &mut Tx) {
        let Some(shot) = self.selected() else { return };
        let unavailable = (self.cursor == 0 && tx.focus_within("history-prev"))
            || (self.cursor + 1 == self.rows.len() && tx.focus_within("history-next"))
            || (!shot.is_recording()
                && (tx.focus_within("history-transport") || tx.focus_within("history-reveal")))
            || (!shot.has_audio
                && (tx.focus_within("history-volume") || tx.focus_within("history-mute")))
            || (shot.is_recording()
                && (tx.focus_within("history-pin") || tx.focus_within("history-more")));
        if unavailable {
            tx.focus("history-back", true);
        }
    }

    fn command(&mut self, target: &Identity, command: Command, tx: &mut Tx) {
        if self.blocked() {
            return;
        }
        let Some(at) = self.rows.iter().position(|row| row.matches(target)) else {
            return;
        };
        if self.inspecting && self.cursor != at {
            return;
        }
        if self.cursor != at {
            self.select(at);
        }
        let movie = target.key.is_recording();
        match command {
            Command::Inspect if !self.inspecting => {
                self.inspecting = true;
                self.hovered = None;
                self.focused = None;
                self.select(at);
                tx.instant();
                tx.focus("history-back", tx.focus_visible());
            }
            Command::More => view::menu(self, target.clone(), tx),
            Command::Copy => self.dispatch(Action::Copy),
            Command::Pin if !movie => self.dispatch(Action::Pin),
            Command::Annotate if !movie => self.dispatch(Action::Annotate),
            Command::SaveAs if !movie => self.save_as(),
            Command::EditRecording if movie => self.dispatch(Action::EditRecording),
            Command::Reveal if movie => self.dispatch(Action::Reveal),
            Command::Remove => {
                if self.playback.playing {
                    self.playback.toggle_play(tx);
                }
                self.dispatch(Action::Remove);
            }
            _ => {}
        }
    }

    fn restore(&mut self, target: &Identity) {
        if self.blocked() || self.undo.as_ref() != Some(target) {
            return;
        }
        self.undo = None;
        if removal::undoable(target) && removal::undo(target) {
            self.restoring = Some((target.clone(), self.inspecting));
            self.note = None;
        } else {
            self.note = Some(tr("Unavailable"));
        }
    }
}

fn on_key(s: &mut Panel, event: &KeyEvent, tx: &mut Tx) -> bool {
    if !s.open || s.saving.is_some() {
        return false;
    }
    if event.is_command('w') {
        s.close();
        return true;
    }
    if s.menu.is_some() {
        return false;
    }
    if event.key == Key::Escape {
        if !tx.key_repeat() {
            if s.inspecting {
                s.back(tx);
            } else {
                s.close();
            }
        }
        return true;
    }
    if s.blocked() {
        return false;
    }
    if event.is_command('z')
        && let Some(target) = s.undo.clone()
    {
        if !tx.key_repeat() {
            s.restore(&target);
        }
        return true;
    }
    let Some(shot) = s.selected() else {
        return false;
    };
    let command = if event.is_command('c') {
        Some(Command::Copy)
    } else if event.is_command('s') && !shot.is_recording() {
        Some(Command::SaveAs)
    } else if event.key == Key::Function(10) && event.mods == Mods::SHIFT {
        Some(Command::More)
    } else if event.key == Key::Enter
        && event.mods == Mods::NONE
        && !s.inspecting
        && tx.focused().is_none_or(|key| key == view::key(shot.key))
    {
        Some(Command::Inspect)
    } else {
        None
    };
    if let Some(command) = command {
        if !tx.key_repeat() {
            s.command(&shot.identity(), command, tx);
        }
        return true;
    }
    if event.mods != Mods::NONE
        || tx.focus_within("history-seek")
        || tx.focus_within("history-volume")
        || tx.focus_within("history-filters")
    {
        return false;
    }
    match event.key {
        Key::Home => s.go(0, tx),
        Key::End => s.go(s.rows.len() - 1, tx),
        Key::Up | Key::Down | Key::Left | Key::Right if !s.inspecting && s.focused.is_none() => {
            s.enter_rail(tx);
        }
        Key::Up | Key::Down if !s.inspecting => {
            let delta = if event.key == Key::Up { -1 } else { 1 };
            s.go(s.plan().vertical(s.cursor, delta), tx);
        }
        Key::Up | Key::Left => s.navigate(-1, tx),
        Key::Down | Key::Right => s.navigate(1, tx),
        _ => return false,
    }
    true
}
