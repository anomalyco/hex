//! The focus-free Paste Last picker, centred on the display under the
//! pointer: a split inspector, recent rows beside the selected row whole,
//! under a search bar that what's typed filters. A row returns its frozen
//! owner identity; the output worker, not the view, resolves what will be
//! inserted. While open it covers that display, so a click outside the card
//! closes it without reaching the app.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

use super::controls::Paint;
use crate::paste::browse::{self, Scope, View};
use crate::paste::recent::{Entry, Id};
use rune::{El, Tx};
use view::{Act, Shown, Size};

mod fixture;
mod view;
mod wheel;

/// A calm appear and a quicker leave; the card never moves or scales.
const FADE_IN: Duration = Duration::from_millis(120);
const FADE_OUT: Duration = Duration::from_millis(100);

/// What the picker last showed, and its captures' pictures.
#[derive(Default)]
struct Panel {
    view: View,
    images: Option<rune::ImageCache>,
    /// Decoded for one invocation, and dropped when the next one opens.
    pictures: Mutex<HashMap<(PathBuf, Size), rune::Image>>,
}

impl Panel {
    /// A capture's picture, asked for the first time it shows; none while
    /// it decodes.
    fn pixels(&self, path: &Path, size: Size) -> Option<rune::Pixels> {
        let mut pictures = self
            .pictures
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let key = (path.to_owned(), size);
        if !pictures.contains_key(&key) {
            let image = self.images.as_ref()?.file(path, size.width(), 2.0);
            pictures.insert(key.clone(), image);
        }
        let image = &pictures[&key];
        (image.is_ready() && image.error().is_none()).then(|| image.pixels().clone())
    }
}

static PASTE_PICKER: std::sync::OnceLock<rune::OverlayHandle<Panel>> = std::sync::OnceLock::new();

/// Follows `capture.show_overlays_in_recordings` on the Paste Last picker overlay.
#[cfg(hex_capture)]
pub(crate) fn show_in_recordings(shown: bool) {
    if let Some(panel) = PASTE_PICKER.get() {
        panel.set_exclude_from_capture(!shown);
    }
}

pub(crate) fn install<S: 'static>(app: &mut rune::App<S>) {
    use rune::{
        DisplayTarget, KeyPolicy, OverlayInput, OverlayLevel, OverlayOptions, OverlayPlacement,
        OverlaySpec,
    };
    // Installed at launch, hidden until a picker opens.
    let spec = OverlaySpec::new("Hex Paste Last", (view::CARD_W, 560.0), panel)
        .options(OverlayOptions {
            placement: Some(OverlayPlacement::FullScreen),
            input: OverlayInput::Regions,
            keys: KeyPolicy::None,
            display: DisplayTarget::UnderPointer,
            level: OverlayLevel::AboveOverlays,
            exclude_from_capture: {
                #[cfg(hex_capture)]
                {
                    !crate::capture_host::own_windows_recorded()
                }
                #[cfg(not(hex_capture))]
                {
                    true
                }
            },
            ..Default::default()
        })
        .release_gpu_when_hidden()
        // A decoded picture wakes the picker to draw it.
        .setup(|s: &mut Panel, waker| s.images = Some(rune::ImageCache::new(waker)));
    let panel = app.overlay(spec, Panel::default());
    let _ = PASTE_PICKER.set(panel.clone());
    browse::install(Box::new(move |next| {
        let handle = panel.clone();
        panel.update(move |s, tx| {
            if next.revision <= s.view.revision {
                return;
            }
            let was = s.view.open;
            let cursor = s.view.cursor;
            // Typing or a scope changes the list: it starts again from the top.
            let refiltered = was && (next.query != s.view.query || next.scope != s.view.scope);
            // ⌘C closed it: copy what it showed before it fades.
            if was && next.copied && !next.open {
                copy(&s.view, s.view.cursor, tx);
            }
            if next.open {
                if !was {
                    s.pictures
                        .lock()
                        .unwrap_or_else(|error| error.into_inner())
                        .clear();
                }
                s.view = next;
            } else {
                // The fade out keeps the rows and selection it closed on.
                s.view.revision = next.revision;
                s.view.epoch = next.epoch;
                s.view.open = false;
            }
            tx.instant();
            if s.view.open {
                let opened = !was || refiltered;
                let reveal = view::reveal(opened, cursor, s.view.cursor, s.view.rows.len());
                view::follow(tx, reveal);
            }
            if s.view.open && !was {
                handle.fade_in(FADE_IN);
            } else if !s.view.open && was {
                handle.fade_out(FADE_OUT);
            }
        });
    }));
}

fn panel(s: &Panel, cx: &mut rune::Cx<Panel>) -> El {
    let p = super::glass::paint(cx.system_dark(), cx.env().scale);
    let epoch = s.view.epoch;
    let trigger = crate::app_settings::paste_last_keycaps();
    view::stage(
        &Shown {
            view: &s.view,
            now: crate::history::now_ms(),
            trigger: &trigger,
        },
        s,
        p,
        |s: &Panel, path: &Path, size| s.pixels(path, size),
        move |s: &mut Panel, act, tx| perform(s, epoch, act, tx),
    )
}

fn perform(s: &mut Panel, epoch: u64, act: Act, tx: &mut Tx) {
    match act {
        Act::Select(id) => browse::select(epoch, id),
        Act::Paste(id) => browse::click(epoch, id),
        Act::Open(id) => browse::open_capture(epoch, id),
        Act::Copy(at) => {
            copy(&s.view, at, tx);
            browse::dismiss(epoch);
        }
        Act::Scope(scope) => browse::scope(epoch, scope),
        Act::Raw(on) => browse::raw(epoch, on),
        Act::Dismiss => {
            browse::dismiss(epoch);
        }
        Act::History => {
            if browse::dismiss(epoch) {
                crate::macos_rune::open_paste_history();
            }
        }
    }
}

/// Copies row `at` as the inspector shows it: a dictation's text (its raw
/// transcript in the Raw view), or a capture as Annotate copies it.
fn copy(view: &View, at: usize, tx: &mut Tx) {
    let Some(entry) = view.rows.get(at) else {
        return;
    };
    match &entry.row.id {
        Id::Dictation(_) => tx.copy(shown_text(view, entry).to_owned()),
        Id::Capture(id) => copy_capture(id.bundle().to_owned()),
    }
}

/// The text the inspector shows for `entry`.
fn shown_text<'a>(view: &View, entry: &'a Entry) -> &'a str {
    match &entry.detail.raw_text {
        Some(raw) if view.raw => raw,
        _ => &entry.detail.text,
    }
}

/// Copies a capture as Annotate does, off the panel's thread.
fn copy_capture(bundle: PathBuf) {
    let spawned = std::thread::Builder::new()
        .name("hex-paste-copy".into())
        .spawn(move || {
            let copied = objc2::rc::autoreleasepool(|_| {
                scrawl_capture::handoff::copy_bundle_to_clipboard(&bundle)
            });
            if let Err(error) = copied {
                tracing::warn!(error = format!("{error:#}"), "could not copy the capture");
                crate::feedback::play(crate::feedback::Tone::Error);
            }
        });
    if let Err(error) = spawned {
        tracing::warn!(%error, "could not copy the capture");
    }
}

/// Opens the capture in `bundle` in the editor, as History's Open in Editor
/// does: its movie to trim, or its picture once the movie has expired.
pub(crate) fn open_in_editor(bundle: &Path) {
    if let Some(annotation) = crate::history::annotations::read(bundle) {
        super::captures::open_annotation(&annotation);
    }
}

/// A scene's picker over the window: its fixture rows as the picker would
/// show them after what's typed, the scope, and the selection. A press on a
/// row selects it, and the scopes and Raw switch, so Playground can try the
/// card without a paste.
#[derive(Default)]
pub(super) struct Preview {
    view: Option<View>,
}

impl Preview {
    /// The newest row selected: a capture, its picture in the inspector.
    pub(super) fn capture() -> Self {
        Self::on(0, "", Scope::All, false)
    }

    /// A dictation selected, its whole text in the inspector.
    pub(super) fn dictation() -> Self {
        Self::on(1, "", Scope::All, false)
    }

    /// A long dictation that was cleaned up, shown on Raw.
    pub(super) fn raw() -> Self {
        Self::on(1, "", Scope::All, true)
    }

    /// Words typed over the list: only the rows that hold them.
    pub(super) fn search() -> Self {
        Self::on(0, "launch", Scope::All, false)
    }

    /// The Cancelled scope: words a cancel kept, never pasted.
    pub(super) fn cancelled() -> Self {
        Self::on(0, "", Scope::Cancelled, false)
    }

    /// Words typed that no row holds.
    pub(super) fn empty() -> Self {
        Self::on(0, "quarterly", Scope::All, false)
    }

    fn on(cursor: usize, query: &str, scope: Scope, raw: bool) -> Self {
        let mut view = View {
            open: true,
            query: query.into(),
            raw,
            ..View::default()
        };
        Self::filter(&mut view, scope);
        view.cursor = cursor.min(view.rows.len().saturating_sub(1));
        Self { view: Some(view) }
    }

    fn filter(view: &mut View, scope: Scope) {
        use browse::filter;
        let all = fixture::rows();
        view.scope = scope;
        view.scopes = filter::scopes(&all);
        view.total = all.len();
        view.rows = filter::keep(&all, scope, &view.query).into();
        view.cursor = 0;
    }

    fn perform(&mut self, act: Act) {
        let Some(view) = self.view.as_mut() else {
            return;
        };
        match act {
            Act::Select(id) => {
                let at = view.rows.iter().position(|entry| entry.row.id == id);
                view.cursor = at.unwrap_or(view.cursor);
            }
            Act::Scope(scope) => Self::filter(view, scope),
            Act::Raw(on) => view.raw = on,
            _ => {}
        }
    }
}

/// The picker over the window for the `mac-paste-picker` scenes, on fixed
/// rows that resolve to nothing.
pub(super) fn preview(ui: &super::Ui, p: Paint) -> Option<El> {
    let view = ui.paste_preview.view.as_ref()?;
    // Glass is dark whatever the window's appearance.
    let p = super::glass::paint(p.k.dark, 1.0 / p.hair);
    let trigger = ["⌥", "⇧", "V"].map(str::to_owned);
    Some(
        view::stage(
            &Shown {
                view,
                now: fixture::NOW,
                trigger: &trigger,
            },
            ui,
            p,
            |_: &super::Ui, path: &Path, size| fixture::pixels(path, size),
            |ui: &mut super::Ui, act, _| ui.paste_preview.perform(act),
        )
        .absolute(0.0, 0.0),
    )
}

#[cfg(test)]
mod proof;
#[cfg(test)]
mod tests;
