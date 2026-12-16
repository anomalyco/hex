//! macOS screenshot archive. The nonactivating panel borrows the keyboard
//! only while visible; hiding it releases both focus and decoded pictures.

mod actions;
mod archive;
mod view;

#[cfg(test)]
mod tests;

use std::cell::RefCell;
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::OnceLock;
use std::sync::mpsc::{RecvTimeoutError, SyncSender, sync_channel};
use std::time::Duration;

use rune::{
    Image, ImageCache, Key, KeyEvent, KeyPolicy, Mods, OverlayHandle, OverlayInput, OverlayLevel,
    OverlayOptions, OverlayPlacement, OverlaySpec, Tx,
};
use scrawl_capture::screens;

use self::actions::Action;
use super::controls::METRICS;
use crate::desktop::{file_dialog, i18n::tr};

static PANEL: OnceLock<OverlayHandle<Panel>> = OnceLock::new();
const RAIL: &str = "screenshot-history-list";
const SIZE: (f32, f32) = (880., 560.);
const REFRESH: Duration = Duration::from_secs(1);

#[derive(Clone, Debug, PartialEq, Eq)]
struct Shot {
    id: u64,
    at_ms: u64,
    original: PathBuf,
    thumbnail: PathBuf,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
enum Listing {
    #[default]
    Loading,
    Disabled,
    Failed,
    Ready(Vec<Shot>),
}

impl Listing {
    fn rows(&self) -> &[Shot] {
        match self {
            Self::Ready(rows) => rows,
            _ => &[],
        }
    }
}

#[derive(Default)]
struct Panel {
    epoch: u64,
    open: bool,
    size: (f32, f32),
    listing: Listing,
    cursor: usize,
    images: Option<ImageCache>,
    thumbs: RefCell<VecDeque<(u64, Image)>>,
    preview: Option<Image>,
    confirm: bool,
    saving: Option<(u64, file_dialog::Pending)>,
    actions: Option<SyncSender<(u64, Action)>>,
    busy: bool,
    note: Option<&'static str>,
}

pub(crate) fn install<S: 'static>(app: &mut rune::App<S>) {
    let spec = OverlaySpec::new("Hex screenshot history", SIZE, view::panel)
        .options(OverlayOptions {
            keys: KeyPolicy::OnDemand,
            input: OverlayInput::All,
            level: OverlayLevel::AboveOverlays,
            exclude_from_capture: true,
            ..Default::default()
        })
        .release_gpu_when_hidden()
        .setup(|s: &mut Panel, wake| s.images = Some(ImageCache::new(wake)))
        .on_availability(|s, status, _| {
            if status == rune::Availability::Unavailable && s.open {
                s.close();
                super::live_text::show_notice(
                    tr("Couldn't open").to_owned(),
                    Duration::from_secs(2),
                );
            }
        })
        .on_key(on_key);
    let _ = PANEL.set(app.overlay(spec, Panel::default()));
}

fn frame([left, top, width, height]: screens::Rect) -> (f32, f32, OverlayPlacement) {
    let margin = 2. * METRICS.row_px;
    let w = SIZE.0.min((width as f32 - margin).max(1.));
    let h = SIZE.1.min((height as f32 - margin).max(1.));
    (
        w,
        h,
        OverlayPlacement::Rect {
            x: left as f32 + (width as f32 - w) / 2.,
            y: top as f32 + (height as f32 - h) / 2.,
            width: w,
            height: h,
        },
    )
}

/// Safe to call from the global shortcut handler. Serialize toggles on Rune.
pub(crate) fn toggle() {
    let Some(handle) = PANEL.get() else { return };
    handle.update(move |s, tx| {
        if s.open {
            s.close();
            return;
        }
        if !crate::labs::screenshots() {
            return;
        }
        let displays = screens::current();
        let pointer = screens::pointer().unwrap_or_default();
        let visible = screens::index_at(&displays, pointer)
            .map_or([0., 0., 800., 600.], |i| displays[i].visible);
        let (w, h, placement) = frame(visible);
        s.size = (w, h);
        s.open = true;
        s.actions = worker(handle, s.epoch);
        if s.actions.is_none() {
            s.listing = Listing::Failed;
        }
        tx.instant();
        tx.scroll_to_y(RAIL, 0.);
        handle.set_placement(Some(placement));
        handle.show();
        handle.request_keys();
    });
}

// One worker per open panel. Closing drops the sender, interrupting the
// timeout. No storage, clipboard, or original file reads on the UI thread.
fn worker(handle: &'static OverlayHandle<Panel>, epoch: u64) -> Option<SyncSender<(u64, Action)>> {
    let (send, receive) = sync_channel::<(u64, Action)>(1);
    std::thread::Builder::new()
        .name("hex-screenshot-history".into())
        .spawn(move || {
            let mut previous = Listing::Loading;
            loop {
                if !crate::labs::screenshots() {
                    handle.update(move |s, _| {
                        if s.epoch == epoch {
                            s.close();
                        }
                    });
                    break;
                }
                let listing = archive::list();
                if listing != previous {
                    previous = listing.clone();
                    handle.update(move |s, tx| {
                        if s.replace(epoch, listing) {
                            tx.instant();
                            s.reveal(tx);
                        }
                    });
                }
                match receive.recv_timeout(REFRESH) {
                    Ok((id, action)) => {
                        let outcome = objc2::rc::autoreleasepool(|_| action.run(id));
                        handle.update(move |s, _| {
                            if s.epoch != epoch {
                                return;
                            }
                            s.busy = false;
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

impl Panel {
    fn close(&mut self) {
        *self = Self {
            epoch: self.epoch.wrapping_add(1),
            images: self.images.take(),
            ..Self::default()
        };
        if let Some(handle) = PANEL.get() {
            handle.hide();
        }
    }

    fn selected(&self) -> Option<&Shot> {
        self.listing.rows().get(self.cursor)
    }

    fn replace(&mut self, epoch: u64, listing: Listing) -> bool {
        if self.epoch != epoch || !self.open {
            return false;
        }
        let old = self.selected().cloned();
        let rows = listing.rows();
        let at = rows
            .iter()
            .position(|row| Some(row) == old.as_ref())
            .unwrap_or_else(|| self.cursor.min(rows.len().saturating_sub(1)));
        self.thumbs.get_mut().retain(|(id, _)| {
            rows.iter()
                .any(|row| row.id == *id && self.listing.rows().contains(row))
        });
        self.listing = listing;
        if self.listing.rows().get(at) != old.as_ref() {
            self.select(at);
        } else {
            self.cursor = at;
        }
        true
    }

    fn select(&mut self, at: usize) {
        self.cursor = at;
        self.note = None;
        self.confirm = false;
        self.saving = None;
        // Only the selected original gets a scaled decode. Drop the last
        // handle before requesting the next, including on expiry.
        self.preview = None;
        if let (Some(shot), Some(cache)) = (self.selected(), &self.images) {
            self.preview = Some(
                cache.file_scaled_with_limits(
                    &shot.original,
                    SIZE.0,
                    2.,
                    rune::ImageLimits::new()
                        .with_first_frame_only(true)
                        .with_mips(false),
                ),
            );
        }
    }

    fn reveal(&self, tx: &mut Tx) {
        if self.cursor == 0 {
            tx.scroll_to_y(RAIL, 0.);
        } else if let Some(shot) = self.selected() {
            tx.scroll_into_view_in(RAIL, view::key(shot.id));
        }
    }

    fn step(&mut self, delta: isize) {
        let end = self.listing.rows().len().saturating_sub(1);
        let next = self.cursor.saturating_add_signed(delta).min(end);
        if next != self.cursor {
            self.select(next);
        }
    }
}

fn on_key(s: &mut Panel, event: &KeyEvent, tx: &mut Tx) -> bool {
    if !s.open || s.saving.is_some() {
        return false;
    }
    if event.key == Key::Escape || event.is_command('w') {
        s.close();
        return true;
    }
    if s.busy || s.confirm || s.selected().is_none() {
        return false;
    }
    if event.is_command('c') || event.is_command('s') {
        if !tx.key_repeat() {
            if event.is_command('c') {
                s.dispatch(Action::Copy);
            } else {
                s.save_as();
            }
        }
        return true;
    }
    if event.mods != Mods::NONE {
        return false;
    }
    match event.key {
        Key::Up | Key::Left => s.step(-1),
        Key::Down | Key::Right => s.step(1),
        Key::Enter => {
            if !tx.key_repeat() {
                s.dispatch(Action::Annotate);
            }
            return true;
        }
        _ => return false,
    }
    tx.instant();
    s.reveal(tx);
    true
}
