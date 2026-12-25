//! Capture rows shared with unified History: the shots and recordings the
//! capture history saved in the last 30 days, and Annotate's annotations and
//! replays from the captures folder. A row opens in the editor on macOS and,
//! on Linux and Windows, its movie or picture in the default app; it carries
//! its file out on a drag, and offers Copy, Reveal, and Move to Trash.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use rune::{El, Icon};

use super::Ui;
use super::controls::Paint;
use super::list_detail as ld;
use crate::desktop::i18n::tr;
use crate::history::annotations::Annotation;
#[cfg(any(target_os = "macos", test))]
use crate::history::captures::CaptureWord;
use crate::history::captures::{self, CaptureEntry, CaptureKind};

pub(super) static FINDER_ICON: &Icon = &rune_theme_opencode::icons::FOLDER;

/// The row whose copy just reached the clipboard, set by the copying thread.
static COPIED: Mutex<Option<u64>> = Mutex::new(None);

/// One row: a shot or recording the Lab saved, or an Annotate capture.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) enum Listed {
    Saved(CaptureEntry),
    Annotated(Annotation),
}

impl Listed {
    pub(super) fn id(&self) -> u64 {
        match self {
            Self::Saved(entry) => entry.id,
            Self::Annotated(annotation) => annotation.id,
        }
    }

    pub(super) fn at_ms(&self) -> u64 {
        match self {
            Self::Saved(entry) => entry.at_ms,
            Self::Annotated(annotation) => annotation.at_ms,
        }
    }

    /// Its words, else a name.
    pub(super) fn title(&self) -> String {
        let words = match self {
            Self::Saved(entry) => &entry.words,
            Self::Annotated(annotation) => &annotation.words,
        };
        let words = words.split_whitespace().collect::<Vec<_>>().join(" ");
        if !words.is_empty() {
            return words;
        }
        match self {
            Self::Saved(entry) => entry.name(),
            Self::Annotated(annotation) => annotation.app.clone().unwrap_or_else(|| {
                annotation
                    .bundle
                    .file_stem()
                    .map(|stem| stem.to_string_lossy().into_owned())
                    .unwrap_or_default()
            }),
        }
    }

    /// What a drag carries out and Show in Finder points at: the saved
    /// file, or an annotation's movie, else its picture, else its bundle.
    pub(super) fn file(&self) -> &Path {
        match self {
            Self::Saved(entry) => &entry.file,
            Self::Annotated(annotation) => annotation
                .movie
                .as_deref()
                .or(annotation.picture.as_deref())
                .unwrap_or(&annotation.bundle),
        }
    }
}

#[derive(Default)]
pub(super) struct CapturesPane {
    pub(super) confirm_trash: Option<(u64, PathBuf)>,
    pub(super) entries: Vec<Listed>,
    /// Bumped whenever `entries` changes.
    pub(super) entries_version: u64,
    /// Decodes the pictures off the window's thread; the window sets it.
    cache: Option<rune::ImageCache>,
    /// Larger pictures for the unified History's detail, decoded from the
    /// files; a fixture fills them directly.
    #[cfg(hex_capture)]
    pictures: RefCell<HashMap<u64, rune::Image>>,
    /// The entry whose Copy was pressed last.
    copied: Option<u64>,
    /// A fixture: its entries and pictures are set, never read.
    pub(super) fixture: bool,
}

impl CapturesPane {
    pub(super) fn set_cache(&mut self, cache: rune::ImageCache) {
        self.cache = Some(cache);
    }

    /// Entry `entry`'s picture at `width` points, for unified History's
    /// detail.
    #[cfg(hex_capture)]
    pub(super) fn picture(&self, entry: &Listed, width: f32) -> Option<rune::Pixels> {
        if let Some(image) = self.pictures.borrow().get(&entry.id())
            && image.is_ready()
            && image.error().is_none()
        {
            return Some(image.pixels().clone());
        }
        let cache = self.cache.as_ref()?;
        let path = match entry {
            Listed::Saved(_) => captures::thumbnail(entry.id())?,
            Listed::Annotated(annotation) => annotation.picture.clone()?,
        };
        let image: rune::Image = cache.file(path, width, 2.0);
        (image.is_ready() && image.error().is_none()).then(|| image.pixels().clone())
    }

    /// Shows a copy that reached the clipboard.
    pub(super) fn poll(&mut self) -> bool {
        let copied = COPIED.lock().unwrap_or_else(|e| e.into_inner()).take();
        let changed = copied.is_some();
        if copied.is_some() {
            self.copied = copied;
        }
        changed
    }

    fn entry(&self, id: u64) -> Option<&Listed> {
        self.entries.iter().find(|entry| entry.id() == id)
    }

    /// Four captures, one a recording and one an annotation with words said
    /// over them, with drawn thumbnails, for scenes.
    pub(super) fn fixture() -> Self {
        let now = crate::history::now_ms();
        let entry = |id: u64, minutes: u64, kind, name: &str, words: &str| CaptureEntry {
            id,
            at_ms: now - minutes * 60_000 - 30_000,
            kind,
            file: PathBuf::from(format!("/Users/alex/Pictures/Hex/{name}")),
            size: [2880, 1800],
            duration_ms: if kind == CaptureKind::Recording {
                42_000
            } else {
                0
            },
            words: words.into(),
            timed: Vec::new(),
        };
        let bundle =
            PathBuf::from("/Users/alex/Library/Application Support/Scrawl/captures/1.scrawl");
        let annotation = Annotation {
            id: 4,
            manifest_id: "1".into(),
            movie: Some(bundle.join("recording.mp4")),
            bundle,
            at_ms: now - 20 * 60_000,
            duration_ms: 18_000,
            app: Some("Brave Browser".into()),
            words: "The send button overlaps the counter once the list scrolls.".into(),
            timed: Vec::new(),
            sent_to: Some("Hex".into()),
            expired: false,
            picture: None,
        };
        let pane = Self {
            entries: vec![
                Listed::Saved(entry(
                    3,
                    2,
                    CaptureKind::Shot,
                    "Hex Screenshot 2026-11-08 at 14.03.22.png",
                    "",
                )),
                Listed::Annotated(annotation),
                Listed::Saved(entry(
                    2,
                    48,
                    CaptureKind::Recording,
                    "Hex Recording 2026-11-08 at 13.17.05.mp4",
                    "Here the deploy button stays grey after the build finishes, even though the logs say it passed.",
                )),
                Listed::Saved(entry(
                    1,
                    26 * 60,
                    CaptureKind::Shot,
                    "Hex Screenshot 2026-11-07 at 11.40.51.png",
                    "The settings sheet clips its last row on a small display.",
                )),
            ],
            fixture: true,
            ..Self::default()
        };
        let cache = rune::ImageCache::new(std::sync::Arc::new(|| {}));
        for (id, hue) in [
            (3, [40, 90, 180]),
            (4, [190, 110, 50]),
            (2, [120, 80, 190]),
            (1, [40, 150, 110]),
        ] {
            #[cfg(hex_capture)]
            pane.pictures
                .borrow_mut()
                .insert(id, cache.rgba(720, 450, fixture_thumbnail(720, 450, hue)));
        }
        Self {
            cache: Some(cache),
            ..pane
        }
    }

    /// No captures yet, for scenes.
    pub(super) fn fixture_empty() -> Self {
        Self {
            fixture: true,
            ..Self::default()
        }
    }
}

/// A desktop-ish thumbnail: a light window on a backdrop of `rgb`.
fn fixture_thumbnail(w: u32, h: u32, [r, g, b]: [u8; 3]) -> Vec<u8> {
    let mut rgba = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            let window = x > w / 6 && x < w * 5 / 6 && y > h / 5 && y < h * 4 / 5;
            let bar = window && y < h / 5 + h / 14;
            rgba.extend(match (window, bar) {
                (true, true) => [222, 222, 226, 255],
                (true, false) => [250, 250, 250, 255],
                _ => [r, g.saturating_add((40 * y / h) as u8), b, 255],
            });
        }
    }
    rgba
}

/// What a row says under its title: the kind, and a recording's length or
/// a shot's size, or that an annotation's movie has expired.
pub(super) fn meta(entry: &Listed) -> String {
    let duration = super::screenshot_thumbnail::editor::clip::duration_label;
    match entry {
        Listed::Saved(entry) => {
            let detail = match entry.kind {
                CaptureKind::Recording => duration(entry.duration_ms),
                CaptureKind::Shot => format!("{} × {}", entry.size[0], entry.size[1]),
            };
            format!("{} · {detail}", tr(entry.kind.label()))
        }
        Listed::Annotated(annotation) if annotation.expired => {
            format!("{} · {}", tr("Annotation"), tr("Video expired"))
        }
        Listed::Annotated(annotation) if annotation.duration_ms > 0 => {
            format!(
                "{} · {}",
                tr("Annotation"),
                duration(annotation.duration_ms)
            )
        }
        Listed::Annotated(_) => tr("Annotation").to_owned(),
    }
}

/// Opens entry `id` in the editor: a shot with the words said over it, a
/// recording or an annotation's movie to trim, or the picture of an
/// annotation whose movie expired. Linux and Windows open the same file in
/// its default app.
pub(super) fn open(ui: &mut Ui, id: u64) {
    let Some(entry) = ui.captures.entry(id) else {
        return;
    };
    #[cfg(target_os = "macos")]
    match entry {
        Listed::Saved(entry) => {
            use super::screenshot_thumbnail::editor;
            match entry.kind {
                CaptureKind::Shot => editor::open_with(entry.file.clone(), entry.words.clone()),
                CaptureKind::Recording => editor::open_recording(
                    entry.file.clone(),
                    editor_words(&entry.words, &entry.timed, entry.duration_ms),
                ),
            }
        }
        Listed::Annotated(annotation) => open_annotation(annotation),
    }
    // Linux and Windows have no editor yet, so the row opens its movie or
    // picture in the default app rather than doing nothing.
    #[cfg(not(target_os = "macos"))]
    {
        if let Some(path) = open_target(entry)
            && let Err(error) = rune::open_path(path)
        {
            tracing::warn!(%error, "could not open the capture");
            crate::feedback::play(crate::feedback::Tone::Error);
        }
    }
}

/// What a click opens where there is no editor: a saved shot or recording's
/// file, or an annotation's movie, else its picture once the movie expired.
/// An annotation with neither opens nothing rather than its package folder.
#[cfg(any(not(target_os = "macos"), test))]
pub(super) fn open_target(entry: &Listed) -> Option<&Path> {
    match entry {
        Listed::Saved(saved) => Some(saved.file.as_path()),
        Listed::Annotated(annotation) => annotation
            .movie
            .as_deref()
            .or(annotation.picture.as_deref()),
    }
}

/// Opens an annotation in the editor: its movie to trim, or its picture
/// once the movie has expired. Safe from any thread.
#[cfg(target_os = "macos")]
pub(super) fn open_annotation(annotation: &Annotation) {
    use super::screenshot_thumbnail::editor;
    if let Some(movie) = &annotation.movie {
        editor::open_recording(
            movie.clone(),
            editor_words(&annotation.words, &annotation.timed, annotation.duration_ms),
        );
    } else if let Some(picture) = &annotation.picture {
        editor::open_with(picture.clone(), annotation.words.clone());
    }
}

#[cfg(target_os = "macos")]
fn editor_words(
    text: &str,
    timed: &[CaptureWord],
    duration_ms: u64,
) -> Vec<super::screenshot_thumbnail::editor::clip::Word> {
    words_for_editor(text, timed, duration_ms)
        .into_iter()
        .map(|word| super::screenshot_thumbnail::editor::clip::Word {
            t0: word.t0,
            t1: word.t1,
            text: word.text,
        })
        .collect()
}

/// An entry's words for the editor: its own when the model timed them, else
/// its text spread over its length as estimated times, the way the words path
/// fills them for a model that gives none (GigaAM v3). A capture already
/// written without times still opens with its words instead of reading
/// "Nothing was said".
#[cfg(any(target_os = "macos", test))]
fn words_for_editor(text: &str, timed: &[CaptureWord], duration_ms: u64) -> Vec<CaptureWord> {
    if !timed.is_empty() {
        return timed.to_vec();
    }
    scrawl_capture::transcribe::spread_words(text, 0, duration_ms)
        .1
        .into_iter()
        .map(|word| CaptureWord {
            t0: word.t0,
            t1: word.t1,
            text: word.text,
        })
        .collect()
}

/// Copies entry `id` as its card or Annotate would; its Copy shows a check
/// once the clipboard has it.
pub(super) fn copy(ui: &mut Ui, id: u64) {
    let Some(entry) = ui.captures.entry(id).cloned() else {
        return;
    };
    ui.captures.copied = None;
    let spawned = std::thread::Builder::new()
        .name("hex-capture-copy".into())
        .spawn(move || {
            #[cfg(target_os = "macos")]
            let outcome = objc2::rc::autoreleasepool(|_| copy_entry(&entry));
            #[cfg(not(target_os = "macos"))]
            let outcome = copy_entry(&entry);
            match outcome {
                Ok(()) => *COPIED.lock().unwrap_or_else(|e| e.into_inner()) = Some(id),
                Err(error) => {
                    tracing::warn!(error = format!("{error:#}"), "could not copy the capture");
                    crate::feedback::play(crate::feedback::Tone::Error);
                }
            }
        });
    if let Err(error) = spawned {
        tracing::warn!(%error, "could not copy the capture");
    }
}

/// A shot's picture and file, a recording's file, or an annotation's
/// summary on the clipboard, as the Mac's cards and Annotate copy them.
#[cfg(target_os = "macos")]
fn copy_entry(entry: &Listed) -> anyhow::Result<()> {
    match entry {
        Listed::Saved(saved) => {
            crate::screenshots::save::copy_saved(&saved.file, saved.kind == CaptureKind::Recording)
        }
        Listed::Annotated(annotation) => objc2::rc::autoreleasepool(|_| {
            scrawl_capture::handoff::copy_bundle_to_clipboard(&annotation.bundle)
        }),
    }
}

/// A saved shot or recording as a file (a file drop on Windows, a file URI
/// on Linux), or an annotation's summary as Annotate's own Copy puts it.
#[cfg(not(target_os = "macos"))]
fn copy_entry(entry: &Listed) -> anyhow::Result<()> {
    match entry {
        Listed::Saved(saved) => crate::history::recordings::copy_to_clipboard(&saved.file),
        Listed::Annotated(annotation) => crate::capture_host::copy_to_clipboard(&annotation.bundle),
    }
}

/// What the reveal action reads: Finder on macOS, the file manager's
/// folder (Explorer with the item selected, or its folder on Linux)
/// elsewhere.
pub(super) fn reveal_label() -> &'static str {
    if cfg!(target_os = "macos") {
        tr("Show in Finder")
    } else {
        tr("Show in folder")
    }
}

/// Shows entry `id`'s file selected in Finder or Explorer, or opens its
/// folder on Linux.
pub(super) fn reveal(ui: &mut Ui, id: u64) {
    if let Some(entry) = ui.captures.entry(id) {
        crate::meeting::reveal(entry.file());
    }
}

/// Whether moving a capture to the Trash asks for a second confirming click.
/// On macOS it follows `screenshots.confirm_delete`; elsewhere moving to the
/// Trash always asks for confirmation.
pub(super) fn confirm_delete(ui: &Ui) -> bool {
    #[cfg(all(target_os = "macos", hex_capture))]
    {
        if ui.settings.labs.capture {
            ui.settings.screenshots.confirm_delete
        } else {
            true
        }
    }
    #[cfg(not(all(target_os = "macos", hex_capture)))]
    {
        let _ = ui;
        true
    }
}

/// With delete confirmation enabled, arms two-step confirmation on the first
/// click and moves entry `id`'s file or annotation bundle to the Trash on the
/// confirming click. Otherwise moves it to the Trash immediately.
pub(super) fn trash(ui: &mut Ui, id: u64) {
    let Some(at) = ui
        .captures
        .entries
        .iter()
        .position(|entry| entry.id() == id)
    else {
        return;
    };
    let entry = &ui.captures.entries[at];
    let target = (
        id,
        match entry {
            Listed::Annotated(a) => a.bundle.clone(),
            Listed::Saved(e) => e.file.clone(),
        },
    );
    if confirm_delete(ui) {
        if ui.captures.confirm_trash.take().as_ref() != Some(&target) {
            ui.captures.confirm_trash = Some(target);
            return;
        }
    } else {
        ui.captures.confirm_trash = None;
    }
    let path = match ui.captures.entries.remove(at) {
        Listed::Saved(entry) => entry.file,
        Listed::Annotated(annotation) => annotation.bundle,
    };
    ui.captures.entries_version = ui.captures.entries_version.wrapping_add(1);
    if !ui.captures.fixture {
        super::screenshot_thumbnail::files::trash(path);
    }
}

/// The Copy action a unified History row shows in its hover, in the age's
/// place: a capture's file or bundle goes on the clipboard.
#[cfg(hex_capture)]
pub(super) fn copy_action(ui: &Ui, p: Paint, id: u64, in_row: bool) -> El {
    let copied = ui.captures.copied == Some(id);
    ld::row_action(
        p,
        if in_row { "row-copy" } else { "detail-copy" },
        if copied {
            p.k.glyph.check_small
        } else {
            ld::COPY_ICON
        },
        if copied { tr("Copied") } else { tr("Copy") },
        move |ui: &mut Ui, _| copy(ui, id),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A capture whose model gave no word times still opens in the editor
    /// with its words spread over its length, rather than "Nothing was said".
    #[test]
    fn an_untimed_capture_gets_its_words_spread_over_its_length() {
        let spread = words_for_editor("make it blue", &[], 4_000);
        assert_eq!(
            spread
                .iter()
                .map(|word| word.text.as_str())
                .collect::<Vec<_>>(),
            ["make", "it", "blue"]
        );
        assert_eq!((spread[0].t0, spread[2].t1), (0, 4_000));

        assert!(words_for_editor("   ", &[], 4_000).is_empty(), "silence");

        let timed = vec![CaptureWord {
            t0: 100,
            t1: 300,
            text: "make".into(),
        }];
        assert_eq!(
            words_for_editor("make it blue", &timed, 4_000),
            timed,
            "a model's own times stay"
        );
    }

    /// Without an editor, a click opens an annotation's movie, else its
    /// picture, and never its package folder.
    #[test]
    fn a_click_opens_the_movie_then_the_picture_never_the_package() {
        let pane = CapturesPane::fixture();
        let Some(Listed::Annotated(annotation)) = pane
            .entries
            .iter()
            .find(|entry| matches!(entry, Listed::Annotated(_)))
            .cloned()
        else {
            panic!("the fixture lists an annotation");
        };
        let movie = annotation.movie.clone().expect("fixture movie");
        let mut entry = Listed::Annotated(annotation);
        assert_eq!(open_target(&entry), Some(movie.as_path()));

        let Listed::Annotated(annotation) = &mut entry else {
            unreachable!()
        };
        annotation.movie = None;
        annotation.expired = true;
        let picture = annotation.bundle.join("frames/frame-01.png");
        annotation.picture = Some(picture.clone());
        assert_eq!(open_target(&entry), Some(picture.as_path()));

        let Listed::Annotated(annotation) = &mut entry else {
            unreachable!()
        };
        annotation.picture = None;
        assert_eq!(open_target(&entry), None, "no package folder");

        let saved = pane
            .entries
            .iter()
            .find(|entry| matches!(entry, Listed::Saved(_)))
            .expect("the fixture lists a saved shot");
        assert_eq!(open_target(saved), Some(saved.file()));
    }

    #[test]
    fn deleting_a_capture_only_requires_confirmation_when_enabled() {
        let mut ui = super::super::scenes::portal_fixture();
        ui.captures = CapturesPane::fixture();
        assert!(!ui.settings.screenshots.confirm_delete, "off by default");

        // 1. With the Capture lab off, macOS still always requires
        // confirmation. With it on and confirmation off, macOS deletes on the
        // first click; every other build always requires confirmation.
        #[cfg(all(target_os = "macos", hex_capture))]
        {
            assert!(confirm_delete(&ui), "Capture lab off confirms");
            ui.settings.labs.capture = true;
            assert!(!confirm_delete(&ui));
            let before = ui.captures.entries.len();
            let id = ui.captures.entries[0].id();
            trash(&mut ui, id);
            assert_eq!(ui.captures.entries.len(), before - 1);
            assert!(ui.captures.confirm_trash.is_none());
        }
        #[cfg(not(all(target_os = "macos", hex_capture)))]
        {
            assert!(confirm_delete(&ui));
            let before = ui.captures.entries.len();
            let id = ui.captures.entries[0].id();
            trash(&mut ui, id);
            assert_eq!(ui.captures.entries.len(), before);
            assert_eq!(
                ui.captures.confirm_trash.as_ref().map(|(a, _)| *a),
                Some(id)
            );
            trash(&mut ui, id);
            assert_eq!(ui.captures.entries.len(), before - 1);
            assert!(ui.captures.confirm_trash.is_none());
        }

        // 2. Confirmation on: first click arms and keeps the row; second
        // click removes it and disarms.
        ui.settings.screenshots.confirm_delete = true;
        assert!(confirm_delete(&ui));
        let before = ui.captures.entries.len();
        let id = ui.captures.entries[0].id();
        trash(&mut ui, id);
        assert_eq!(ui.captures.entries.len(), before);
        assert_eq!(
            ui.captures.confirm_trash.as_ref().map(|(a, _)| *a),
            Some(id)
        );
        trash(&mut ui, id);
        assert_eq!(ui.captures.entries.len(), before - 1);
        assert!(ui.captures.confirm_trash.is_none());
    }
}
