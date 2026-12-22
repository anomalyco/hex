//! Labs › Screenshots: the editor a click on the thumbnail opens, a native
//! panel window centered on the display under the pointer. It shows the
//! shot with editable marks and a crop. The edited shot goes to the
//! clipboard, a file, or an OpenCode session.
//! Escape, ✕, or the native close control closes it; until then it stays,
//! and the window moves by its titlebar.
//!
//! The words said over a shot show under it and go with it to a session
//! (`screenshots::narration`).
//!
//! A Screenshots recording opens here too, to trim ([`clip`]); its marks
//! tools stay hidden.

pub(crate) mod clip;
mod effects;
mod export;
pub(super) mod image_layer;
mod input;
mod layers;
#[cfg(target_os = "macos")]
mod mac_drop;
pub(crate) mod marks;
mod model;
mod narration;
mod notes;
#[cfg(any(target_os = "macos", all(test, target_os = "linux")))]
mod recording;
mod render;
mod shortcuts;
mod stack;
mod style;
mod text;
mod toolbar;
mod topbar;
mod view;
mod zoom;

use std::borrow::Cow;
use std::path::PathBuf;
#[cfg(target_os = "macos")]
use std::sync::atomic::AtomicU32;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use rune::tok::space;
use rune::{AppHandle, Phase, Tx, WindowHandle};
#[cfg(test)]
use rune::{Key, KeyEvent};

use self::clip::Clip;
use self::export::{Export, ExportGuard, deliver, load_sessions};
use self::marks::{Ink, Mark, Rect, Tool};
use self::shortcuts::on_key;
#[cfg(test)]
use self::style::Style;
use crate::app_settings::{ExportSize, ScreenshotFormat};
use crate::desktop::file_dialog;
use crate::desktop::i18n::{tr, tr_fill};
use crate::rune_ui::capture_capsule::surface::CHIP_H;
#[cfg(target_os = "macos")]
pub(crate) use clip::open_recording_progressive;
pub(crate) use clip::update_recording_words;
pub(crate) use narration::Narration;
use narration::{GENERATION, OPEN};
#[cfg(target_os = "macos")]
pub(crate) use narration::{can_claim, heard, listen, narration};
pub(crate) use zoom::From;

/// Around the shot and the toolbar, inside the panel.
const PAD: f32 = space::S2;
/// Between the toolbar and the shot.
const GAP: f32 = space::S2;
/// Wide enough for the toolbar whatever the shot.
const MIN_W: f32 = 560.0;
const TOOLS_H: f32 = crate::rune_ui::controls::METRICS.row_h;
const OPTIONS_H: f32 = crate::rune_ui::controls::METRICS.row_h_compact;
/// Leave room for the widest tool set without resizing small shots on each pick.
const MARKUP_W: f32 = 1088.0;
const LEGACY_TOOLS: [Tool; 6] = [
    Tool::Pen,
    Tool::Arrow,
    Tool::Box,
    Tool::Text,
    Tool::Redact,
    Tool::Crop,
];
/// Kept clear around the panel on the display.
const MARGIN: f32 = 48.0;
/// The most sessions the Send to… list shows.
const LIST_ROWS: usize = 8;
/// How long a note such as "Copied" stays.
const NOTE_S: f64 = 2.0;
/// How long a close takes, before the overlay hides.
const LEAVE_S: f64 = 0.21;
/// How often the playhead moves while a recording plays.
const PLAY_STEP: Duration = Duration::from_millis(33);

/// The shot being edited.
pub(crate) struct Shot {
    pub(crate) image: rune::Image,
    pub(crate) rgba: Arc<Vec<u8>>,
    /// Its size in pixels.
    pub(crate) size: [u32; 2],
    /// Its pixels per point.
    pub(crate) scale: f32,
}

/// An OpenCode session the shot can go to.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Dest {
    pub(crate) session: String,
    pub(crate) name: String,
    pub(crate) folder: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
enum Sessions {
    Loading,
    Ready(Vec<Dest>),
    Failed,
}

/// The open Send to… list.
#[derive(Clone, Debug, PartialEq)]
struct SendList {
    query: String,
    sessions: Sessions,
    selected: usize,
}

/// Where an edited shot goes.
#[derive(Clone, Debug)]
enum Out {
    Copy,
    /// To the file the save panel chose.
    Save(PathBuf),
    Send(Dest),
    /// Open in Preview (macOS) or the system's default viewer.
    Preview,
}

/// The toolbar button an export was pressed on, which shows its progress.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Pressed {
    Copy,
    Save,
    Send,
}

impl Out {
    fn pressed(&self) -> Pressed {
        match self {
            Self::Copy => Pressed::Copy,
            Self::Save(_) | Self::Preview => Pressed::Save,
            Self::Send(_) => Pressed::Send,
        }
    }
}

/// A dictation talking over the shot, or none.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) enum Listen {
    #[default]
    Idle,
    Recording,
    Transcribing,
}

#[derive(Default)]
pub(crate) struct Editor {
    shot: Option<Shot>,
    /// A full-resolution shot decoded while the card's preview still flies;
    /// it swaps in once the flight lands so its upload never stalls a
    /// moving frame.
    pending_shot: Option<Shot>,
    /// The shot's saved file, whose Captures entry keeps the words said
    /// over it.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    file: Option<PathBuf>,
    /// A recording open to trim, in place of a shot.
    clip: Option<Clip>,
    #[cfg(any(target_os = "macos", all(test, target_os = "linux")))]
    recording: Option<recording::Recording>,
    /// The size a recording exports at, `screenshots.export_size`.
    export_size: ExportSize,
    /// A recording's export under way: the button pressed and the share
    /// done. Another waits until it's over.
    exporting: Option<(Pressed, f32)>,
    /// An export is running, including one whose button shows no progress.
    export_in_flight: bool,
    /// The macOS display ID the editor is currently pinned to.
    display_id: Option<u32>,
    /// The display's size in points.
    screen: [f32; 2],
    /// The panel's top-left, once it's been moved.
    pos: Option<[f32; 2]>,
    /// Where it was when a move began.
    grab: [f32; 2],
    tool: Tool,
    #[cfg(test)]
    v11_override: Option<bool>,
    /// Last applied tool set, so a live Lab change can dismiss hidden fields.
    markup_active: bool,
    /// Keep the last idle canvas geometry while selection changes on pointer down.
    idle_layout: std::cell::Cell<Option<Layout>>,
    model: model::Model,
    gesture: Option<input::Gesture>,
    select_click: Option<input::SelectClick>,
    format: toolbar::Format,
    notes: notes::Notes,
    writing: text::Writing,
    raster: render::Raster,
    marks: Vec<Mark>,
    /// The mark a drag is making.
    draft: Option<Mark>,
    crop: Option<Rect>,
    /// A crop drag's corners.
    cropping: Option<([f32; 2], [f32; 2])>,
    /// Text being typed: its top-left and what's typed.
    typing: Option<([f32; 2], String)>,
    /// Currently selected stacked image layer, if any.
    selected_image: Option<u64>,
    /// Active move or corner-resize drag on an image layer.
    image_drag: Option<image_layer::ImageDrag>,
    /// Potential click-to-select on an unselected image layer.
    pending_image_click: Option<(u64, [f32; 2])>,
    /// Next unique ID for a pasted or dropped image layer.
    next_image_id: u64,
    /// Whether a file drag carrying images is hovering over the editor.
    drop_hover: bool,
    /// Undo and redo snapshots for marks, crop, and image layers.
    undo_stack: Vec<image_layer::Snapshot>,
    redo_stack: Vec<image_layer::Snapshot>,
    send: Option<SendList>,
    /// What was said over the shot, every dictation's words joined.
    words: String,
    listen: Listen,
    generation: u64,
    narration: Option<Arc<Narration>>,
    /// A send picked while a dictation was still going: it goes once the
    /// words land, and never if Escape cancels them.
    waiting: Option<Dest>,
    /// A short note and the animation seconds it appeared.
    note: Option<(String, f64)>,
    /// An export that failed: its note stays beside Retry until the next
    /// export.
    failed: Option<Out>,
    /// The native save panel, until it answers.
    saving: Option<file_dialog::Pending>,
    on: bool,
    leaving: Option<f64>,
    /// The shot flying from its card and back, when a card opened it.
    zoom: Option<zoom::Zoom>,
    now: f64,
    app: Option<AppHandle<Editor>>,
    window: Option<WindowHandle>,
    images: Option<Arc<rune::ImageCache>>,
    window_size: std::cell::Cell<Option<[f32; 2]>>,
    chrome_insets: std::cell::Cell<Option<rune::ChromeInsets>>,
}

/// The panel in display points; all other rectangles relative to the panel.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Layout {
    panel: [f32; 4],
    bar_h: f32,
    bar_left: f32,
    bar_right: f32,
    crop_pad: f32,
    actions: Rect,
    show_history: bool,
    show_narrate: bool,
    compact_copy: bool,
    options: [f32; 4],
    /// Visible portion of the shot inside the panel.
    image: [f32; 4],
    /// A recording's play button and time, then its filmstrip, under its
    /// picture; empty for a shot.
    transport: [f32; 4],
    strip: [f32; 4],
    /// The row under the shot: the microphone and the words.
    words: [f32; 4],
    /// Points per shot pixel.
    fit: f32,
}

/// The most lines of words under the shot; more end in "…" there, and all
/// of them are sent.
const WORDS_LINES: usize = 3;

/// How tall the words row is for `words` in a row `width` points wide: a
/// chip's height, or taller for up to [`WORDS_LINES`] lines. Lines are
/// estimated from an average glyph width so the panel sizes before layout;
/// the text itself clamps to the same count.
fn words_height(words: &str, width: f32) -> f32 {
    let style = crate::rune_ui::capture_capsule::surface::medium();
    let per_line = (width.max(1.0) / (style.size * 0.55)).max(1.0);
    let lines = (words.chars().count() as f32 / per_line)
        .ceil()
        .clamp(1.0, WORDS_LINES as f32);
    CHIP_H.max(lines * style.line_height + 2.0 * space::S1)
}

impl Editor {
    /// Visible rectangle in original shot pixels. Crop always edits the full source.
    fn viewport(&self) -> Rect {
        if self.v11()
            && self.tool != Tool::Crop
            && let Some(crop) = self.crop
        {
            return crop;
        }
        let [w, h] = self.picture().map_or([1, 1], |shot| shot.size);
        [0.0, 0.0, w.max(1) as f32, h.max(1) as f32]
    }

    /// Annotate can open a still even when the Screenshots Lab is off.
    /// Gate the editing controls, never the picture or its existing masks.
    fn v11(&self) -> bool {
        if self.shot.is_none() || self.clip.is_some() {
            return false;
        }
        #[cfg(test)]
        {
            self.v11_override.unwrap_or(true)
        }
        #[cfg(not(test))]
        crate::labs::screenshots()
    }

    /// `shot` open on a display `screen` points large, as a still.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn still(shot: Shot, screen: [f32; 2]) -> Self {
        let mut editor = Self::default();
        editor.load(shot, screen);
        editor
    }

    /// A replacement can arrive while the previous recording is still
    /// playing or flying back. Release both before resetting the editor.
    fn release_previous(&mut self) {
        if let Some(clip) = &mut self.clip {
            clip.pause();
        }
        self.give_back();
    }

    fn load(&mut self, shot: Shot, screen: [f32; 2]) {
        self.release_previous();
        #[cfg(test)]
        let v11_override = self.v11_override;
        let app = self.app.take();
        let window = self.window.take();
        let images = self.images.take();
        let chrome_insets = self.chrome_insets.get();
        let now = self.now;
        *self = Self {
            #[cfg(test)]
            v11_override,
            shot: Some(shot),
            screen,
            on: true,
            now,
            app,
            window,
            images,
            chrome_insets: std::cell::Cell::new(chrome_insets),
            ..Self::default()
        };
        self.markup_active = self.v11();
        self.tool = if self.markup_active {
            Tool::Arrow
        } else {
            Tool::Pen
        };
    }

    fn load_clip(&mut self, clip: Clip, screen: [f32; 2]) {
        self.release_previous();
        let app = self.app.take();
        let window = self.window.take();
        let images = self.images.take();
        let chrome_insets = self.chrome_insets.get();
        let now = self.now;
        *self = Self {
            clip: Some(clip),
            export_size: crate::app_settings::screenshot_settings().export_size,
            screen,
            on: true,
            now,
            app,
            window,
            images,
            chrome_insets: std::cell::Cell::new(chrome_insets),
            // An export of the recording shown before reports to nothing.
            generation: GENERATION.fetch_add(1, Ordering::Relaxed),
            ..Self::default()
        };
    }

    fn attach_player(&mut self) {
        if let Some(clip) = &mut self.clip {
            let player = rune::Player::file(clip.movie.clone());
            player.set_muted(false);
            player.preload();
            clip.player = Some(player);
            clip.live = true;
            #[cfg(target_os = "macos")]
            if crate::labs::screenshots() && crate::app_settings::screen_recording_on() {
                self.start_recording_editor();
            }
        }
    }

    /// The picture shown: the shot, or the recording's frame.
    fn picture(&self) -> Option<&Shot> {
        match &self.clip {
            Some(clip) => clip.picture(),
            None => self.shot.as_ref(),
        }
    }

    /// The words under the picture: what was said over the shot, or inside
    /// the recording's span kept.
    fn words(&self) -> Cow<'_, str> {
        match &self.clip {
            Some(clip) => Cow::Owned(clip.words_in_trim()),
            None => Cow::Borrowed(&self.words),
        }
    }

    /// Whether the row under the shot has anything to show: words said,
    /// a dictation in progress, or a recording, which says when it had none.
    fn shows_words(&self) -> bool {
        self.clip.is_some() || !self.words.is_empty() || self.listen != Listen::Idle
    }

    fn close(&mut self, tx: &mut Tx) {
        if self.on {
            clear_self_annotate();
            *OPEN.lock().unwrap_or_else(|e| e.into_inner()) = None;
            if let Some(clip) = &mut self.clip {
                clip.pause();
            }
            self.on = false;
            self.send = None;
            self.waiting = None;
            self.pending_shot = None;
            #[cfg(target_os = "macos")]
            if let (Some(recording), Some(clip)) = (&self.recording, &self.clip)
                && !recording.picture_current(clip)
            {
                // Never fly an outdated poster back over a changed picture.
                self.give_back();
            }
            tx.animated();
            let _ = self.zoom_out();
            self.leaving = Some(self.now);
            tx.wake_after(Duration::from_secs_f64(LEAVE_S));
        }
    }

    fn finish_close(&mut self) {
        self.leaving = None;
        self.give_back();
        self.shot = None;
        self.pending_shot = None;
        self.clip = None;
        #[cfg(any(target_os = "macos", all(test, target_os = "linux")))]
        {
            self.recording = None;
        }
        self.on = false;
        self.finish_export();
    }

    /// Whether an export, save panel, or dictation the window must not cut
    /// short is still running.
    fn busy_closing(&self) -> bool {
        self.listen != Listen::Idle || self.export_busy()
    }

    fn keys(&self) {
        if let Some(window) = &self.window {
            window.focus();
        }
    }

    /// The shared per-editor image cache, wired to the editor window's waker.
    pub(super) fn image_cache(&self) -> Option<&rune::ImageCache> {
        self.images.as_deref()
    }

    /// Whether the editor owns a native window.
    pub(super) fn has_window(&self) -> bool {
        self.window.is_some()
    }

    fn pick(&mut self, tool: Tool) {
        if self.clip.is_some()
            || self.gesture.is_some()
            || self.image_drag.is_some()
            || (!self.v11() && !LEGACY_TOOLS.contains(&tool))
        {
            return;
        }
        self.finish_fields();
        self.send = None;
        self.select_mark(None);
        self.select_click = None;
        self.tool = tool;
        self.keys();
    }

    fn finish_fields(&mut self) {
        if self.clip.is_none() {
            self.close_format();
            self.close_note(true);
            self.finish_typing();
        }
    }

    fn scale(&self) -> f32 {
        self.shot.as_ref().map_or(1.0, |shot| shot.scale)
    }

    fn note(&mut self, note: String, tx: &mut Tx) {
        self.note = Some((note, self.now));
        tx.wake_after(Duration::from_secs_f64(NOTE_S));
    }

    /// Only the legacy toolbar has a Retry action to keep the failure visible.
    fn failed(&mut self, note: String, out: Out, tx: &mut Tx) {
        #[cfg(any(target_os = "macos", all(test, target_os = "linux")))]
        if self.recording.is_some() {
            self.failed = None;
            self.note(note, tx);
            tx.animated();
            return;
        }
        self.note = Some((note, self.now));
        self.failed = Some(out);
        tx.animated();
    }

    /// The export that failed, again.
    fn retry(&mut self, tx: &mut Tx) {
        if let Some(out) = self.failed.clone() {
            self.deliver(out, tx);
        }
    }

    /// A drag on the shot, at `at` in its pixels.
    #[cfg_attr(not(test), allow(dead_code))]
    fn draw(&mut self, phase: Phase, at: [f32; 2]) {
        let fit = self.layout().fit;
        self.handle_canvas_drag(phase, at, fit);
    }

    /// Starts a live Hex Annotate capture scoped to the screenshot canvas so
    /// the user can draw and narrate over the image as a separate annotation.
    fn annotate(&mut self, tx: &mut Tx) {
        self.finish_fields();
        self.send = None;
        if !self.on || self.clip.is_some() || self.picture().is_none() {
            return;
        }
        #[cfg(target_os = "macos")]
        {
            if !crate::app_settings::capture_on_now() {
                return;
            }
            let layout = self.layout();
            let [px, py, ..] = layout.panel;
            let [ix, iy, iw, ih] = layout.image;
            let origin = display_origin(self.display_id);
            let rect = [
                f64::from(origin[0] + px + ix),
                f64::from(origin[1] + py + iy),
                f64::from(iw),
                f64::from(ih),
            ];
            ANNOTATING_SELF.store(true, Ordering::Release);
            if let Some(editor) = EDITOR.get() {
                editor.window.set_exclude_from_capture(false);
            }
            let win = EDITOR_WINDOW.load(Ordering::Acquire);
            if win != 0 {
                crate::capture_host::allow_own_window_in_capture(Some(win));
            }
            crate::rune_ui::capture_capsule::feed::start_target(
                crate::capture_host::CaptureTarget::Area { rect },
            );
            tx.animated();
        }
        #[cfg(not(target_os = "macos"))]
        let _ = tx;
    }

    fn open_send(&mut self) {
        self.finish_fields();
        if self.send.take().is_some() {
            return;
        }
        self.keys();
        self.send = Some(SendList {
            query: String::new(),
            sessions: Sessions::Loading,
            selected: 0,
        });
        load_sessions(self.app.clone());
    }

    /// A dictation over the shot is now `listen`. Leaving it idle keeps the
    /// words already heard.
    fn listen(&mut self, listen: Listen, tx: &mut Tx) {
        if !self.on {
            return;
        }
        self.listen = listen;
        if listen == Listen::Idle
            && let Some(dest) = self.waiting.take()
        {
            self.deliver(Out::Send(dest), tx);
        }
    }

    /// A dictation's words, or none when it had none; only while one is
    /// being transcribed, so words Escape cancelled never land.
    fn heard(&mut self, words: Option<String>, tx: &mut Tx) {
        if self.listen != Listen::Transcribing {
            return;
        }
        if let Some(words) = words.as_deref().map(str::trim).filter(|w| !w.is_empty()) {
            if !self.words.is_empty() {
                self.words.push(' ');
            }
            self.words.push_str(words);
        }
        self.listen(Listen::Idle, tx);
    }

    /// Escape while a dictation talks over the shot: its words never land,
    /// and a send waiting for them never goes.
    fn cancel_listening(&mut self) -> bool {
        if self.listen == Listen::Idle {
            return false;
        }
        self.listen = Listen::Idle;
        if let Some(request) = self.narration.take() {
            request.cancelled.store(true, Ordering::Release);
        }
        self.waiting = None;
        true
    }

    /// The file the editor opened: the shot's, or the recording's movie.
    fn source(&self) -> Option<&std::path::Path> {
        match &self.clip {
            Some(clip) => Some(&clip.movie),
            None => self.file.as_deref(),
        }
    }

    /// The canvas menu and ⌘S suggest the opened file’s name in the last
    /// export folder, falling back to the screenshots folder. A still’s
    /// filter and extension follow the format it will be written as.
    fn save_dialog(&self) -> file_dialog::Dialog {
        let settings = crate::app_settings::screenshot_settings();
        let recording = self.clip.is_some();
        let (label, extensions): (&str, &'static [&'static str]) = if recording {
            ("MPEG-4 movie", &["mp4"])
        } else {
            match settings.for_still().format {
                ScreenshotFormat::Png => ("PNG image", &["png"]),
                ScreenshotFormat::Jpeg => ("JPEG image", &["jpg"]),
            }
        };
        let extension = extensions[0];
        let file_name = self
            .source()
            .and_then(std::path::Path::file_name)
            .map_or_else(
                || unsaved_name(&settings.folder(), extension),
                |name| {
                    std::path::Path::new(name)
                        .with_extension(extension)
                        .to_string_lossy()
                        .into_owned()
                },
            );
        #[cfg(any(target_os = "macos", all(test, target_os = "linux")))]
        let file_name = self
            .recording
            .as_ref()
            .filter(|_| recording)
            .map_or(file_name, |r| r.filename());
        file_dialog::Dialog {
            title: tr(if recording { "Export" } else { "Save" }).to_owned(),
            target: file_dialog::Target::Save {
                filters: vec![file_dialog::Filter {
                    label: label.to_owned(),
                    extensions,
                }],
                file_name,
            },
            directory: Some(settings.export_folder()),
        }
    }

    /// Save: asks where with the native save panel, above the editor.
    /// Nothing is written, and the button shows no progress, until a path
    /// is chosen; a panel already open stays the one.
    fn choose_save(&mut self, tx: &mut Tx) {
        self.finish_fields();
        self.send = None;
        tx.animated();
        if !self.on || self.saving.is_some() || self.export_busy() {
            return;
        }
        if self.picture().is_none() {
            return;
        }
        let dialog = self.save_dialog();
        if let Some(directory) = &dialog.directory {
            let _ = std::fs::create_dir_all(directory);
        }
        let app = self.app.clone();
        self.saving = Some(file_dialog::open_over_overlays(dialog, move || {
            if let Some(app) = &app {
                app.update(Editor::save_answered);
            }
        }));
    }

    /// The save panel closed: takes its answer back to the editor.
    fn save_answered(&mut self, tx: &mut Tx) {
        let Some(choice) = self.saving.as_ref().and_then(file_dialog::Pending::poll) else {
            return;
        };
        self.saving = None;
        self.keys();
        self.save_to(choice, tx);
    }

    /// The panel's answer: a path gets the edited shot or the span kept;
    /// a cancel leaves everything as it was.
    fn save_to(&mut self, choice: file_dialog::Choice, tx: &mut Tx) {
        if !self.on {
            return;
        }
        match choice {
            Ok(Some(path)) => self.deliver(Out::Save(path), tx),
            Ok(None) => {}
            Err(error) => {
                tracing::warn!(%error, "could not open the save panel");
                self.note(tr("Couldn't save").to_owned(), tx);
            }
        }
    }

    /// A copy or deferred send mid-drag must include the visible mask.
    fn export_marks(&self) -> Vec<Mark> {
        let mut marks = self.marks.clone();
        if let Some(
            redaction @ Mark::Ink(Ink {
                tool: Tool::Redact, ..
            }),
        ) = &self.draft
        {
            marks.push(redaction.clone());
        }
        for mark in &mut marks {
            if let Mark::Ink(ink) = mark {
                ink.comment = String::new();
            }
        }
        marks
    }

    /// The edited shot, to `out`, on its own thread. A send waits for a
    /// dictation still going.
    fn deliver(&mut self, out: Out, tx: &mut Tx) {
        self.finish_fields();
        self.send = None;
        if self.failed.take().is_some() {
            self.note = None;
        }
        if let Out::Send(dest) = &out
            && self.listen != Listen::Idle
        {
            self.note(
                tr_fill("Sending to {} once your words are in…", &dest.name),
                tx,
            );
            self.waiting = Some(dest.clone());
            return;
        }
        if self.clip.is_some() {
            #[cfg(any(target_os = "macos", all(test, target_os = "linux")))]
            if self.recording.is_some() {
                return self.deliver_recording(out, tx);
            }
            self.deliver_clip(out, tx);
            return;
        }
        let Some(shot) = &self.shot else {
            return;
        };
        // Only write to the path the user confirmed, even if the preferred
        // format changed while the native save panel was open.
        let jpeg = matches!(&out, Out::Save(path) if path.extension().is_some_and(|ext|
            ext.eq_ignore_ascii_case("jpg") || ext.eq_ignore_ascii_case("jpeg")));
        let job = Export {
            image: shot.image.clone(),
            rgba: shot.rgba.clone(),
            size: shot.size,
            scale: shot.scale,
            marks: self.export_marks(),
            dim: self.model.dim,
            crop: self.crop,
        };
        let source_file = self.file.clone();
        if let Out::Send(dest) = &out {
            self.note(tr_fill("Sending to {}…", &dest.name), tx);
        }
        let words = self.words.trim().to_owned();
        let generation = self.generation;
        let app = self.app.clone();
        let cache = self.images.clone();
        let spawned = std::thread::Builder::new()
            .name("hex-screenshot-export".into())
            .spawn(move || {
                let result = (|| {
                    let mut job = job;
                    if job.rgba.is_empty()
                        && let Some(file) = source_file.as_deref()
                    {
                        let bytes = std::fs::read(file)?;
                        let decoded = export::decode_bytes_with_cache(&bytes, cache.as_deref())?;
                        job.image = decoded.image;
                        job.rgba = decoded.rgba;
                        job.size = decoded.size;
                        job.scale = decoded.scale;
                    }
                    let bytes = if jpeg {
                        job.jpeg(crate::app_settings::screenshot_settings().for_still().jpeg_quality)?
                    } else {
                        job.png()?
                    };
                    deliver(&out, &bytes, &words)
                })();
                let Some(app) = app else {
                    return;
                };
                match result {
                    Ok(()) => {
                        let note = match &out {
                            Out::Copy => tr("Copied").to_owned(),
                            Out::Save(path) => return saved(&app, path, Some(generation), false),
                            Out::Send(dest) => tr_fill("Sent to {}", &dest.name),
                            Out::Preview => return,
                        };
                        app.update(move |s, tx| s.note_if(generation, note, tx));
                    }
                    Err(error) => {
                        tracing::warn!(error = %format!("{error:#}"), "could not export the edited screenshot");
                        let note = export_failure(&error, &out);
                        app.update(move |s, tx| s.failed_if(generation, note, out, tx));
                    }
                }
            });
        if let Err(error) = spawned {
            tracing::warn!(%error, "could not start a screenshot export");
        }
    }
}

impl Editor {
    /// The recording's span kept, to `out`, on its own thread, at the
    /// export size: the movie file on the clipboard, saved in the
    /// screenshots folder, or sent as a contact sheet with its words and
    /// the movie's path. A shrink shows its progress on the button pressed.
    fn deliver_clip(&mut self, out: Out, tx: &mut Tx) {
        let Some(clip) = &self.clip else {
            return;
        };
        if self.export_busy() {
            return;
        }
        let settings = crate::app_settings::screenshot_settings();
        let shrink = clip::Shrink::of(self.export_size, &settings);
        let job = export::ClipExport::new(clip, shrink);
        self.run_export(out, shrink.is_some(), false, tx, move |out, progress| {
            job.deliver(out, progress)
        });
    }

    fn run_export(
        &mut self,
        out: Out,
        progress: bool,
        close_recording: bool,
        tx: &mut Tx,
        deliver: impl FnOnce(&Out, &mut dyn FnMut(f64)) -> anyhow::Result<()> + Send + 'static,
    ) {
        if self.export_busy() {
            return;
        }
        let pressed = out.pressed();
        if progress {
            self.exporting = Some((pressed, 0.0));
            tx.animated();
        } else if let Out::Send(dest) = &out {
            self.note(tr_fill("Sending to {}…", &dest.name), tx);
        }
        self.export_in_flight = true;
        let app = self.app.clone();
        let generation = self.generation;
        let spawned = std::thread::Builder::new()
            .name("hex-recording-export".into())
            .spawn(move || {
                let guard = ExportGuard::new(app.clone(), generation);
                let mut shown = 0u8;
                let mut progress = |share: f64| {
                    let percent = (share * 100.0).floor().clamp(0.0, 99.0) as u8;
                    if percent <= shown {
                        return;
                    }
                    shown = percent;
                    if let Some(app) = &app {
                        app.update(move |s, tx| {
                            if s.generation != generation {
                                return;
                            }
                            if let Some((_, done)) = &mut s.exporting {
                                *done = f32::from(percent) / 100.0;
                                tx.animated();
                            }
                        });
                    }
                };
                let result = deliver(&out, &mut progress);
                guard.done();
                let Some(app) = app else {
                    return;
                };
                match result {
                    Ok(()) => {
                        if let Out::Save(path) = &out {
                            return saved(
                                &app,
                                path,
                                Some(generation),
                                close_recording,
                            );
                        }
                        let out = out.clone();
                        app.update(move |s, tx| {
                            if s.generation != generation {
                                return;
                            }
                            s.export_succeeded(&out, close_recording, tx);
                        });
                    }
                    Err(error) => {
                        tracing::warn!(error = %format!("{error:#}"), "could not export the recording");
                        let note = export_failure(&error, &out);
                        app.update(move |s, tx| {
                            if s.generation == generation {
                                s.export_failed(note, out, tx);
                            }
                        });
                    }
                }
            });
        if let Err(error) = spawned {
            tracing::warn!(%error, "could not start a recording export");
            self.finish_export();
        }
    }

    /// Applies a completed recording export to the open panel. Successful
    /// v15 Save, Copy and Send close through the normal leave lifecycle once
    /// delivery has finished; Preview never closes, and legacy clips keep
    /// their notes and source-only save close rule.
    fn export_succeeded(&mut self, out: &Out, close_recording: bool, tx: &mut Tx) {
        self.finish_export();
        match out {
            Out::Save(path) => {
                if close_recording || self.source() == Some(path.as_path()) {
                    self.close(tx);
                } else {
                    self.note(tr("Saved").to_owned(), tx);
                }
            }
            Out::Copy if close_recording => self.close(tx),
            Out::Copy => self.note(tr("Movie copied").to_owned(), tx),
            Out::Send(_) if close_recording => self.close(tx),
            Out::Send(dest) => self.note(tr_fill("Sent to {}", &dest.name), tx),
            Out::Preview => {}
        }
    }

    fn export_failed(&mut self, note: String, out: Out, tx: &mut Tx) {
        self.finish_export();
        self.failed(note, out, tx);
    }

    /// A recording now exports at `size`, remembered as
    /// `screenshots.export_size`.
    fn pick_export_size(&mut self, size: ExportSize) {
        if self.export_size == size {
            return;
        }
        self.export_size = size;
        #[cfg(target_os = "macos")]
        crate::rune_ui::capture_capsule::toolbar::remember("export size", move |settings| {
            settings.export_size = size;
        });
    }

    /// About how large the recording's span kept is, exported at `size`.
    fn estimate(&self, size: ExportSize) -> Option<u64> {
        let clip = self.clip.as_ref()?;
        let settings = crate::app_settings::screenshot_settings();
        Some(clip.estimate(size, settings.quality, settings.fps()))
    }
}

/// A save to `path` is written: the panel starts in its folder next time.
/// A v15 recording export closes once delivery succeeds; older saves show
/// their note, except when saved over the file the editor opened, since that
/// file now holds what the editor shows. A recording's `generation` drops
/// the answer once another is open.
fn saved(
    app: &AppHandle<Editor>,
    path: &std::path::Path,
    generation: Option<u64>,
    close_recording: bool,
) {
    #[cfg(target_os = "macos")]
    if let Some(folder) = path.parent().map(std::path::Path::to_path_buf) {
        crate::rune_ui::capture_capsule::toolbar::remember("export folder", move |settings| {
            settings.export_folder = Some(folder.clone());
        });
    }
    let path = path.to_path_buf();
    app.update(move |s, tx| {
        if generation.is_some_and(|generation| generation != s.generation) {
            return;
        }
        s.export_succeeded(&Out::Save(path), close_recording, tx);
    });
}

/// The name a shot with no file of its own is offered under, in the
/// extension the still will be written as.
fn unsaved_name(folder: &std::path::Path, extension: &str) -> String {
    #[cfg(target_os = "macos")]
    let path = crate::screenshots::save::free_path(
        folder,
        crate::screenshots::save::Stamp::now(),
        extension,
    );
    #[cfg(not(target_os = "macos"))]
    let path = folder.join(format!("Hex Screenshot.{extension}"));
    path.file_name()
        .map_or_else(String::new, |name| name.to_string_lossy().into_owned())
}

/// What the editor says when an export to `out` failed with `error`.
fn export_failure(error: &anyhow::Error, out: &Out) -> String {
    if error.downcast_ref::<export::MarksNotDrawn>().is_some() {
        return tr("Couldn't draw your marks").to_owned();
    }
    match out {
        Out::Copy => tr("Couldn't copy").to_owned(),
        Out::Save(_) => tr("Couldn't save").to_owned(),
        Out::Send(_) => tr("Couldn't send").to_owned(),
        Out::Preview => tr("Couldn't open").to_owned(),
    }
}

/// `pos` moved so the panel stays on the display.
fn clamp_panel(pos: [f32; 2], size: [f32; 2], screen: [f32; 2]) -> [f32; 2] {
    [
        pos[0].clamp(0.0, (screen[0] - size[0]).max(0.0)).round(),
        pos[1].clamp(0.0, (screen[1] - size[1]).max(0.0)).round(),
    ]
}

/// The first [`LIST_ROWS`] sessions matching every word of `query` in their
/// title, folder, or id, title matches first, as the capsule's search.
fn matching<'a>(dests: &'a [Dest], query: &str) -> Vec<&'a Dest> {
    let query = query.to_lowercase();
    let words: Vec<&str> = query.split_whitespace().collect();
    let mut found: Vec<(bool, &Dest)> = dests
        .iter()
        .filter_map(|dest| {
            let title = dest.name.to_lowercase();
            let folder = dest.folder.as_deref().unwrap_or_default().to_lowercase();
            let id = dest.session.to_lowercase();
            let in_title = words.iter().all(|word| title.contains(word));
            let found = in_title
                || words
                    .iter()
                    .all(|word| [&title, &folder, &id].iter().any(|t| t.contains(word)));
            found.then_some((in_title, dest))
        })
        .collect();
    found.sort_by_key(|(in_title, _)| !in_title);
    found.truncate(LIST_ROWS);
    found.into_iter().map(|(_, dest)| dest).collect()
}

// ─── Keys and timers ─────────────────────────────────────────────────────────

fn poll(s: &mut Editor, now: f64, tx: &mut Tx) -> bool {
    s.now = now;
    let mut moved = s.step_zoom(now, tx);
    moved |= s.settle_shot();
    let markup = s.v11();
    if s.on
        && s.shot.is_some()
        && s.markup_active != markup
        && s.gesture.is_none()
        && s.image_drag.is_none()
        && s.draft.is_none()
        && s.cropping.is_none()
    {
        // Let in-flight masks land. Switching tools must never discard ink.
        s.markup_active = markup;
        s.finish_fields();
        if s.selected_image.is_none() {
            s.select_mark(None);
        }
        s.tool = if markup { Tool::Arrow } else { Tool::Pen };
        moved = true;
    }
    if let Some(at) = s.leaving {
        if now - at >= LEAVE_S {
            s.finish_close();
            if let Some(window) = &s.window {
                window.close();
            }
            return true;
        }
        tx.wake_after(Duration::from_secs_f64(at + LEAVE_S - now));
        return moved;
    }
    if s.zooming_out() {
        return moved;
    }
    match &mut s.clip {
        #[cfg(any(target_os = "macos", all(test, target_os = "linux")))]
        None => s.recording = None,
        #[cfg(any(target_os = "macos", all(test, target_os = "linux")))]
        Some(_) if s.recording.is_some() => moved |= s.poll_recording(tx),
        Some(clip) if clip.playing => {
            moved |= clip.tick(now);
            tx.wake_after(PLAY_STEP);
        }
        _ => {}
    }
    if let Some((_, at)) = &s.note
        && s.failed.is_none()
    {
        let left = at + NOTE_S - now;
        if left <= 0.0 {
            s.note = None;
            return true;
        }
        tx.wake_after(Duration::from_secs_f64(left));
    }
    moved
}

// ─── Opening, exporting, sending ─────────────────────────────────────────────

#[derive(Clone)]
struct EditorHandles {
    app: AppHandle<Editor>,
    window: WindowHandle,
    images: Arc<rune::ImageCache>,
}

impl EditorHandles {
    fn update(&self, f: impl FnOnce(&mut Editor, &mut Tx) + Send + 'static) {
        self.app.update(f);
    }
}

static EDITOR: OnceLock<EditorHandles> = OnceLock::new();
#[cfg(target_os = "macos")]
static EDITOR_WINDOW: AtomicU32 = AtomicU32::new(0);
static ANNOTATING_SELF: AtomicBool = AtomicBool::new(false);

fn clear_self_annotate() {
    if ANNOTATING_SELF.swap(false, Ordering::AcqRel) {
        crate::capture_host::allow_own_window_in_capture(None);
        if let Some(editor) = EDITOR.get() {
            editor
                .window
                .set_exclude_from_capture(!crate::capture_host::own_windows_recorded());
        }
    }
}

/// Follows `capture.show_overlays_in_recordings` on the editor window.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) fn show_in_recordings(shown: bool) {
    if let Some(editor) = EDITOR.get()
        && !ANNOTATING_SELF.load(Ordering::Acquire)
    {
        editor.window.set_exclude_from_capture(!shown);
    }
}

#[cfg(target_os = "macos")]
fn display_origin(display_id: Option<u32>) -> [f32; 2] {
    use scrawl_capture::screens;
    let displays = screens::displays();
    let found = display_id
        .and_then(|id| displays.iter().find(|d| d.id == id))
        .or_else(|| {
            screens::pointer()
                .and_then(|at| screens::index_at(&displays, at))
                .map(|i| &displays[i])
        });
    found.map_or([0.0, 0.0], |d| [d.frame[0] as f32, d.frame[1] as f32])
}

/// Escape while a dictation talks over the shot: cancel it, so nothing is
/// transcribed or sent.
fn cancel_talking() {
    #[cfg(target_os = "macos")]
    crate::screenshots::narration::cancel();
}

/// Adds the editor's native window, closed (and holding no GPU surface) until a shot or recording opens.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) fn install<S: 'static>(app: &mut rune::App<S>) {
    use rune::{App, AppSpec, Chrome, CloseResponse, Titlebar, WindowOptions, WindowSpec};
    let spec = AppSpec {
        poll: Some(poll),
        on_key: Some(on_key),
        min_size: Some((1.0, 1.0)),
        ..AppSpec::new("Hex", (MIN_W, 360.0), Editor::default, view::view)
    };
    let secondary = App::new(spec).windowless();
    // `options` resets `MacWindowOptions`, so apply it before `macos_window`.
    let spec = WindowSpec::from_app("screenshot-editor", secondary)
        .options(WindowOptions::default().visible(false).resizable(false));
    #[cfg(target_os = "macos")]
    let spec = spec.macos_window(
        rune::MacWindowOptions::default()
            .collection_behavior(
                (objc2_app_kit::NSWindowCollectionBehavior::MoveToActiveSpace
                    | objc2_app_kit::NSWindowCollectionBehavior::FullScreenAuxiliary)
                    .0,
            )
            .exclude_from_capture(!crate::capture_host::own_windows_recorded()),
    );
    #[cfg(not(target_os = "macos"))]
    let spec = spec.exclude_from_capture(!crate::capture_host::own_windows_recorded());
    let spec = spec
        .titlebar(Titlebar::new(TOOLS_H).controls(true).own_frame(true))
        .chrome(Chrome {
            full_size_content: true,
            traffic_lights: Some((14.0, 15.0)),
            drag_regions: true,
        })
        .modifier_keys()
        .release_gpu_when_closed()
        .on_close_request(|s, tx| {
            if !s.on {
                s.finish_close();
                return CloseResponse::Close;
            }
            if !s.busy_closing() {
                s.close(tx);
            }
            CloseResponse::Defer
        })
        .on_open_failed(|s, _, _| s.finish_close())
        .on_window(|window| {
            #[cfg(target_os = "macos")]
            {
                let number = window.window_number();
                if let Some(number) = number {
                    EDITOR_WINDOW.store(number, Ordering::Release);
                }
                mac_drop::attach(number);
            }
            #[cfg(not(target_os = "macos"))]
            let _ = window;
        })
        .on_window_released(|_| {
            #[cfg(target_os = "macos")]
            EDITOR_WINDOW.store(0, Ordering::Release);
        });
    let (app_handle, window) = app.window(spec);
    let wake = app_handle.clone();
    let waker: rune::Waker = std::sync::Arc::new(move || {
        wake.update_if(|_, tx| {
            tx.request_poll();
            false
        });
    });
    let images = Arc::new(rune::ImageCache::new(waker));
    let state_app = app_handle.clone();
    let state_window = window.clone();
    let state_images = images.clone();
    app_handle.update(move |s, _| {
        s.app = Some(state_app);
        s.window = Some(state_window);
        s.images = Some(state_images);
    });
    let _ = EDITOR.set(EditorHandles {
        app: app_handle,
        window,
        images,
    });
}

/// The already-decoded picture and display geometry a thumbnail card hands
/// to the editor so the zoom flight starts on the next frame with zero disk
/// decode wait; the full-resolution PNG or recording filmstrip upgrades it in
/// the background.
pub(crate) struct CardPreview {
    pub(crate) image: rune::Image,
    /// Full-resolution picture dimensions in pixels so the editor computes the
    /// exact destination panel rect before disk decode finishes.
    pub(crate) size: [u32; 2],
    pub(crate) scale: f32,
    pub(crate) display_id: Option<u32>,
    pub(crate) screen: [f32; 2],
}

/// Opens the Screenshots recording `movie`, with the `words` said over it,
/// to trim, in place of anything open. Safe from any thread; reads its
/// frames on its own.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) fn open_recording(movie: PathBuf, words: Vec<clip::Word>) {
    open_movie(movie, words, None, clip::shared_presented(None));
}

fn open_movie(
    movie: PathBuf,
    words: Vec<clip::Word>,
    guard: Option<Arc<dyn Send + Sync>>,
    presented: clip::Presented,
) {
    let Some(editor) = EDITOR.get().cloned() else {
        clip::finish_presented(
            &presented,
            Err("the screenshot editor is unavailable".into()),
        );
        return;
    };
    if editor.window.is_closed() {
        clip::finish_presented(&presented, Err("the screenshot editor is closed".into()));
        return;
    }
    let app = editor.app;
    let images = editor.images;
    let worker_presented = Arc::clone(&presented);
    let spawned = std::thread::Builder::new()
        .name("hex-recording-editor".into())
        .spawn(move || {
            let Ok(clip) = Clip::decode_with_guard(guard, || {
                clip::load_with_cache(movie, words, Some(images.as_ref()))
            }) else {
                tracing::warn!("could not open the recording");
                clip::finish_presented(
                    &worker_presented,
                    Err("could not open the recording".into()),
                );
                return;
            };
            let screen = export::screen_under_pointer();
            let ui_presented = Arc::clone(&worker_presented);
            app.update(move |s, tx| {
                // Dictation stays dictation: nothing talks over a recording.
                *OPEN.lock().unwrap_or_else(|e| e.into_inner()) = None;
                s.load_clip(clip, screen);
                s.attach_player();
                s.show_window();
                clip::finish_presented(&ui_presented, Ok(()));
                tx.animated();
                tx.wake_after(Duration::ZERO);
            });
        });
    if let Err(error) = spawned {
        tracing::warn!(%error, "could not open the recording editor");
        clip::finish_presented(
            &presented,
            Err("could not start the recording editor".into()),
        );
    }
}

/// Opens a recording card immediately using its in-memory first frame so the
/// zoom flight starts with zero probe/filmstrip wait, then upgrades the
/// filmstrip and high-res poster in place once `clip::load_with_cache` finishes.
pub(crate) fn open_recording_from_card(
    movie: PathBuf,
    duration_ms: u64,
    words: Vec<clip::Word>,
    preview: CardPreview,
    from: From,
    guard: Option<Arc<dyn Send + Sync>>,
) {
    let Some(editor) = EDITOR.get().cloned() else {
        zoom::unopened(Some(from));
        return;
    };
    if editor.window.is_closed() {
        zoom::unopened(Some(from));
        return;
    }
    let app = editor.app;
    let images = editor.images;
    let generation = GENERATION.fetch_add(1, Ordering::Relaxed);
    let preview_shot = Shot {
        image: preview.image.clone(),
        rgba: Arc::new(Vec::new()),
        size: preview.size,
        scale: preview.scale,
    };
    let mut initial_clip = Clip::new(
        movie.clone(),
        duration_ms.max(1),
        vec![(
            0,
            Shot {
                image: preview.image,
                rgba: Arc::new(Vec::new()),
                size: preview.size,
                scale: preview.scale,
            },
        )],
        words.clone(),
    );
    initial_clip.guard = guard.clone();
    initial_clip.poster = Some(preview_shot);
    initial_clip.pixels = preview.size;
    app.update(move |s, tx| {
        *OPEN.lock().unwrap_or_else(|e| e.into_inner()) = None;
        s.load_clip(initial_clip, preview.screen);
        s.display_id = preview.display_id;
        s.generation = generation;
        s.zoom = Some(zoom::Zoom::new(from));
        s.attach_player();
        s.show_window();
        tx.animated();
        tx.wake_after(Duration::ZERO);
    });
    let bg_app = app.clone();
    let spawned = std::thread::Builder::new()
        .name("hex-recording-editor".into())
        .spawn(move || {
            let Ok(loaded) = Clip::decode_with_guard(guard, || {
                clip::load_with_cache(movie, words, Some(images.as_ref()))
            }) else {
                tracing::warn!("could not load recording filmstrip");
                return;
            };
            bg_app.update(move |s, tx| {
                if !s.on || s.generation != generation {
                    return;
                }
                if let Some(existing) = &mut s.clip {
                    existing.upgrade(loaded);
                    tx.wake_after(Duration::ZERO);
                }
            });
        });
    if let Err(error) = spawned {
        tracing::warn!(%error, "could not spawn recording filmstrip loader");
    }
}

/// Opens the shot at `path` in the editor with `words` already said over
/// it, in place of anything open. Safe from any thread; reads the file on
/// its own.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) fn open_with(path: PathBuf, words: String) {
    let images = EDITOR.get().map(|editor| editor.images.clone());
    let spawned = std::thread::Builder::new()
        .name("hex-screenshot-editor".into())
        .spawn(move || {
            let decoded = std::fs::read(&path)
                .map_err(anyhow::Error::from)
                .and_then(|bytes| export::decode_bytes_with_cache(&bytes, images.as_deref()))
                .and_then(|shot| present_still(shot, Some(path), words));
            if decoded.is_err() {
                tracing::warn!("could not open the screenshot");
            }
        });
    if let Err(error) = spawned {
        tracing::warn!(%error, "could not open the screenshot editor");
    }
}

/// Opens a screenshot card immediately using its in-memory preview image so
/// the zoom flight starts on the next frame with zero PNG decode wait, then
/// swaps in the full-resolution decoded PNG in place.
pub(crate) fn open_from_card(path: PathBuf, preview: CardPreview, from: From) {
    let Some(editor) = EDITOR.get().cloned() else {
        zoom::unopened(Some(from));
        return;
    };
    if editor.window.is_closed() {
        zoom::unopened(Some(from));
        return;
    }
    let app = editor.app;
    let images = editor.images;
    let generation = GENERATION.fetch_add(1, Ordering::Relaxed);
    let preview_shot = Shot {
        image: preview.image,
        rgba: Arc::new(Vec::new()),
        size: preview.size,
        scale: preview.scale,
    };
    let file_for_ui = path.clone();
    app.update(move |s, tx| {
        s.load(preview_shot, preview.screen);
        s.display_id = preview.display_id;
        s.zoom = Some(zoom::Zoom::new(from));
        s.file = Some(file_for_ui.clone());
        s.words.clear();
        s.listen = Listen::Idle;
        s.waiting = None;
        s.generation = generation;
        *OPEN.lock().unwrap_or_else(|e| e.into_inner()) = Some((generation, file_for_ui));
        s.show_window();
        tx.animated();
        tx.wake_after(Duration::ZERO);
    });
    let bg_app = app.clone();
    let spawned = std::thread::Builder::new()
        .name("hex-screenshot-editor".into())
        .spawn(move || {
            let bytes = match std::fs::read(&path) {
                Ok(bytes) => bytes,
                Err(error) => {
                    tracing::warn!(%error, path = %path.display(), "could not read full screenshot");
                    return;
                }
            };
            let shot = match export::decode_bytes_with_cache(&bytes, Some(images.as_ref())) {
                Ok(shot) => shot,
                Err(error) => {
                    tracing::warn!(%error, path = %path.display(), "could not decode full screenshot");
                    return;
                }
            };
            bg_app.update(move |s, tx| {
                if !s.on || s.generation != generation {
                    return;
                }
                s.stage_shot(shot);
                tx.wake_after(Duration::ZERO);
            });
        });
    if let Err(error) = spawned {
        tracing::warn!(%error, "could not spawn full screenshot decoder");
    }
}

/// Open a finalized PNG or JPEG from delivery or private history. Call on a
/// worker: decode finishes before return, so the caller can release its lease.
/// No card, file path, or dictation target is required.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) fn open_markup(bytes: &[u8]) -> anyhow::Result<()> {
    let images = EDITOR.get().map(|editor| editor.images.clone());
    present_still(
        export::decode_bytes_with_cache(bytes, images.as_deref())?,
        None,
        String::new(),
    )
}

fn present_still(shot: Shot, file: Option<PathBuf>, words: String) -> anyhow::Result<()> {
    let editor = EDITOR
        .get()
        .ok_or_else(|| anyhow::anyhow!("screenshot editor unavailable"))?;
    let app = editor.app.clone();
    let screen = export::screen_under_pointer();
    app.update(move |s, tx| {
        s.load(shot, screen);
        s.generation = GENERATION.fetch_add(1, Ordering::Relaxed);
        s.file = file;
        s.words = words;
        *OPEN.lock().unwrap_or_else(|e| e.into_inner()) =
            s.file.clone().map(|path| (s.generation, path));
        s.show_window();
        tx.animated();
        tx.wake_after(Duration::ZERO);
    });
    Ok(())
}

#[cfg(test)]
mod image_layer_tests;
#[cfg(test)]
mod lease_tests;
#[cfg(test)]
mod tests;

#[cfg(test)]
mod integration_tests {
    use super::tests::shot;
    use super::*;

    #[test]
    fn escape_restores_image_position_before_deselecting_in_both_tool_sets() {
        for enabled in [false, true] {
            let mut s = Editor {
                v11_override: Some(enabled),
                ..Editor::default()
            };
            s.load(shot([400, 300], 1.0), [960.0, 640.0]);
            let image = image_layer::DecodedImage {
                width: 80,
                height: 60,
                rgba: vec![255; 80 * 60 * 4],
            };
            let id = s.insert_decoded_image(image, None).unwrap();
            let rect = s.image_mark(id).unwrap().rect;
            let center = [rect[0] + rect[2] * 0.5, rect[1] + rect[3] * 0.5];
            s.draw(Phase::Down, center);
            s.draw(Phase::Move, [center[0] + 16.0, center[1]]);
            assert_ne!(s.image_mark(id).unwrap().rect, rect);
            let escape = KeyEvent {
                key: Key::Escape,
                mods: rune::Mods::NONE,
            };
            assert!(on_key(&mut s, &escape, &mut Tx::default()));
            assert_eq!(s.image_mark(id).unwrap().rect, rect);
            assert!(s.on && s.image_drag.is_none() && s.selected_index().is_none());
            assert!(s.pending_image_click.is_none());
        }
    }

    #[test]
    fn lab_off_still_opens_with_the_original_tools() {
        let mut editor = Editor {
            v11_override: Some(false),
            ..Editor::default()
        };
        editor.load(shot([64, 48], 1.0), [960.0, 640.0]);
        assert!(editor.on && !editor.v11());
        assert_eq!(editor.tool, Tool::Pen);
        editor.pick(Tool::Spotlight);
        assert_eq!(editor.tool, Tool::Pen);
        for tool in LEGACY_TOOLS {
            editor.pick(tool);
            assert_eq!(editor.tool, tool);
        }
        let layout = editor.layout();
        assert_eq!(layout.options[3], 0.0);
        assert_eq!(layout.image[1], PAD + CHIP_H + GAP);
    }

    #[test]
    fn markup_rows_bound_the_canvas_and_narration_on_both_toolbar_layouts() {
        for width in [640.0, 1440.0] {
            let mut editor = Editor::still(shot([1024, 256], 1.0), [width, 640.0]);
            editor.words = "Annotation ".repeat(32);
            let l = editor.layout();
            let rows = topbar::rows(&editor, l.panel[2], rune::ChromeInsets::default());
            let options_w = toolbar::options_width(&editor);
            assert!(options_w > 0.0, "updated Arrow toggle has width");
            assert_eq!(l.bar_h, rows.height);
            assert_eq!(l.bar_left, rows.left);
            assert_eq!(l.bar_right, rows.right);
            assert_eq!(l.options, rows.options);
            assert_eq!(l.actions, rows.actions);
            assert_eq!(l.show_history, rows.show_history);
            assert_eq!(l.show_narrate, rows.show_narrate);
            assert_eq!(l.compact_copy, rows.compact_copy);
            assert_eq!(l.options[2], options_w);
            assert_eq!(l.options[3], OPTIONS_H);
            assert_eq!(l.image[1], l.bar_h + GAP);
            assert_eq!(l.panel[3], l.words[1] + l.words[3] + PAD);
            assert!(l.panel[3] <= editor.screen[1] - 2.0 * MARGIN);
        }
    }

    #[test]
    fn small_shots_keep_a_stable_panel_and_centered_image_across_tools() {
        let mut s = Editor::still(shot([80, 40], 1.0), [1440.0, 900.0]);
        for tool in Tool::ALL {
            s.pick(tool);
            let l = s.layout();
            assert_eq!(l.panel[2], MARKUP_W);
            assert_eq!(
                2.0 * l.image[0] + l.image[2],
                l.panel[2],
                "image stays centered for {tool:?}"
            );
            assert_eq!(l.bar_h, TOOLS_H, "{tool:?}");
            assert_eq!(l.actions[1], 0.0);
            assert_eq!(l.options[2], toolbar::options_width(&s));
            if tool == Tool::Crop {
                assert!(l.crop_pad > 0.0, "crop reserves room for its handles");
                assert!(l.options[2] > 0.0, "crop shows Reset and Done");
            } else {
                assert_eq!(l.crop_pad, 0.0, "{tool:?}");
            }
            if l.options[2] == 0.0 {
                assert_eq!(l.options[3], 0.0);
                assert_eq!(l.actions[0], l.options[0]);
            } else {
                assert_eq!(l.actions[0], l.options[0] + l.options[2]);
            }
        }
    }

    #[test]
    fn highlight_stays_single_row_and_overflows_actions_at_minimum_width() {
        for width in [MIN_W, 680.0] {
            let mut s = Editor::still(shot([120, 80], 1.0), [width, 640.0]);
            s.pick(Tool::Highlight);
            let l = s.layout();
            assert_eq!(l.bar_h, TOOLS_H, "strictly one row at {width}");
            assert_eq!(l.actions[1], 0.0);
            assert_eq!(l.options[1], (TOOLS_H - OPTIONS_H) * 0.5);
            assert!(l.options[0] > l.bar_left + topbar::TOOLS_W);
            assert_eq!(l.options[2], toolbar::options_width(&s));
            assert_eq!(l.actions[0], l.options[0] + l.options[2]);
            assert!(l.compact_copy && !l.show_history, "narrow right-side tier");
        }
    }

    #[test]
    fn crop_uses_the_full_source_until_release_and_when_reopened() {
        let mut s = Editor::still(shot([800, 600], 1.0), [1200.0, 900.0]);
        s.pick(Tool::Crop);
        let full = s.layout();
        assert_eq!(full.options[2], toolbar::options_width(&s));
        assert_eq!(full.options[3], OPTIONS_H);
        assert!(full.crop_pad > 0.0);
        assert_eq!(s.effective_crop(), [0.0, 0.0, 800.0, 600.0]);
        s.draw(Phase::Down, [800.0, 600.0]);
        s.draw(Phase::Move, [500.0, 280.0]);
        assert_eq!(s.layout(), full);
        assert_eq!(s.viewport(), [0.0, 0.0, 800.0, 600.0]);
        s.draw(Phase::Up, [500.0, 280.0]);
        let crop = [0.0, 0.0, 500.0, 280.0];
        assert_eq!(s.tool, Tool::Crop, "releasing stays in Crop");
        assert_eq!(s.crop, Some(crop));
        assert_eq!(s.layout(), full);
        assert_eq!(s.viewport(), [0.0, 0.0, 800.0, 600.0]);
        s.apply_crop();
        assert_eq!(s.tool, Tool::Select);
        assert_eq!(s.viewport(), crop);
        let applied = s.layout();
        assert_eq!(applied.options[3], 0.0);
        assert_eq!(applied.crop_pad, 0.0);
        assert_eq!(&applied.image[2..], &[500.0, 280.0]);
        s.pick(Tool::Crop);
        assert_eq!(s.layout(), full);
        assert_eq!(s.crop, Some(crop));
        assert_eq!(s.viewport(), [0.0, 0.0, 800.0, 600.0]);
        s.pick(Tool::Pen);
        s.v11_override = Some(false);
        assert_eq!(s.viewport(), [0.0, 0.0, 800.0, 600.0]);
        assert_eq!(s.crop, Some(crop));
    }

    #[test]
    fn selecting_ink_defers_its_options_until_drag_release() {
        let mut s = Editor::still(shot([800, 600], 1.0), [900.0, 540.0]);
        let mut ink = Ink::new(Tool::Arrow, [80.0, 40.0], Style::default());
        ink.points = vec![[80.0, 40.0], [160.0, 40.0]];
        s.marks.push(Mark::Ink(ink));
        s.pick(Tool::Select);
        let idle = s.layout();
        assert_eq!(idle.options[3], 0.0);
        s.draw(Phase::Down, [100.0, 40.0]);
        s.draw(Phase::Move, [110.0, 50.0]);
        assert_eq!(s.selected_index(), Some(0));
        assert_eq!(s.layout(), idle);
        s.draw(Phase::Up, [110.0, 50.0]);
        assert_eq!(s.layout().options[3], OPTIONS_H);
    }

    #[test]
    fn disabling_markup_keeps_masks_and_strips_comments_only_from_export() {
        let mut editor = Editor::still(shot([64, 48], 1.0), [960.0, 640.0]);
        assert_eq!(editor.tool, Tool::Arrow);
        let mut arrow = Ink::new(Tool::Arrow, [1.0, 2.0], Style::default());
        arrow.comment = "Private review".into();
        editor.marks.push(Mark::Ink(arrow));
        let mut mask = Ink::new(Tool::Redact, [2.0, 3.0], Style::default());
        mask.points = vec![[2.0, 3.0], [26.0, 17.0]];
        editor.marks.push(Mark::Ink(mask.clone()));
        editor.v11_override = Some(false);
        poll(&mut editor, 0.0, &mut Tx::default());
        assert_eq!(editor.tool, Tool::Pen);
        editor.draft = Some(Mark::Ink(mask));
        let exported = editor.export_marks();
        assert_eq!(exported.len(), 3);
        assert!(exported[1..].iter().all(|m| m.redaction().is_some()));
        assert!(matches!(&exported[0], Mark::Ink(ink) if ink.comment.is_empty()));
        assert!(matches!(&editor.marks[0], Mark::Ink(ink) if ink.comment == "Private review"));
    }
}
