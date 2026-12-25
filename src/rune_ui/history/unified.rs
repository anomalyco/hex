//! Unified History: dictations and captures in one list. On macOS it is
//! always available; on Linux and Windows it sits behind Refined navigation.
//! Row actions stay with their existing owners; paste receipts exist only on
//! macOS.
use super::*;
#[cfg(target_os = "macos")]
use crate::capture_host::paste_source::Id as Receipt;
#[cfg(target_os = "macos")]
use crate::capture_host::paste_source::Scope;
#[cfg(target_os = "macos")]
use crate::history::timeline::{self, Owner, PasteId, Row};
use crate::history::{annotations, captures as saved};
use crate::rune_ui::{
    Pane as Destination,
    captures::{self, Listed},
};
use rune::el;
use std::collections::BTreeMap;
#[cfg(target_os = "macos")]
use std::collections::HashMap;
use std::path::PathBuf;
#[cfg(target_os = "macos")]
use std::time::SystemTime;
use std::time::{Duration, Instant};

/// A capture's picture in the detail: as wide as the card, and this tall at
/// most.
const PICTURE_W: f32 = 720.0;
const PICTURE_H: f32 = 300.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(in crate::rune_ui) enum Filter {
    #[default]
    All,
    Dictations,
    Annotations,
    Screenshots,
    Recordings,
}
impl Filter {
    fn key(self) -> &'static str {
        match self {
            Self::All => "history-tab-all",
            Self::Dictations => "history-tab-dictations",
            Self::Annotations => "history-tab-annotations",
            Self::Screenshots => "history-tab-screenshots",
            Self::Recordings => "history-tab-recordings",
        }
    }
    fn label(self) -> &'static str {
        match self {
            Self::All => tr("All"),
            Self::Dictations => tr("Dictations"),
            Self::Annotations => tr("Annotations"),
            Self::Screenshots => tr("Screenshots"),
            Self::Recordings => tr("Recordings"),
        }
    }
    fn accepts(self, kind: Self) -> bool {
        self == Self::All || self == kind
    }
}

#[derive(Clone, Copy, Default)]
struct Counts {
    all: usize,
    dictations: usize,
    screenshots: usize,
    recordings: usize,
    annotations: usize,
}
impl Counts {
    fn get(self, kind: Filter) -> usize {
        match kind {
            Filter::All => self.all,
            Filter::Dictations => self.dictations,
            Filter::Screenshots => self.screenshots,
            Filter::Recordings => self.recordings,
            Filter::Annotations => self.annotations,
        }
    }
}
#[derive(Clone, PartialEq, Eq)]
struct Sources {
    library: bool,
    recordings: bool,
    annotate: bool,
    roots: Vec<PathBuf>,
    days: Option<u32>,
}

fn kind_visible(ui: &Ui, kind: Filter) -> bool {
    match kind {
        Filter::All | Filter::Dictations => true,
        Filter::Screenshots => cfg!(target_os = "macos") && ui.settings.capture_lab_on(),
        Filter::Recordings => ui.settings.capture_lab_on(),
        Filter::Annotations => {
            ui.settings.capture.enabled
                || (cfg!(target_os = "macos") && ui.settings.capture_lab_on())
        }
    }
}

fn active_filter(ui: &Ui) -> Filter {
    let current = ui.history.unified.filter;
    if kind_visible(ui, current) {
        current
    } else {
        Filter::All
    }
}

/// Merge on manifest identity without promoting an unmarked copy to a
/// pasteable receipt. On macOS, a library annotation and a ready Hex receipt
/// for the same manifest produce one row with the completion timestamp.
#[cfg(target_os = "macos")]
type Receipts = BTreeMap<PathBuf, Receipt>;
#[cfg(not(target_os = "macos"))]
type Receipts = ();
type FileRows = (Vec<Listed>, Receipts);
#[cfg(target_os = "macos")]
type MarkedCache = HashMap<
    PathBuf,
    (
        SystemTime,
        Option<PathBuf>,
        Receipt,
        annotations::Annotation,
    ),
>;
#[cfg(not(target_os = "macos"))]
#[derive(Default)]
struct MarkedCache;

fn capture_rows(s: &Sources, now: u64, cache: &mut MarkedCache) -> FileRows {
    let files = if s.library || s.recordings {
        saved::list("")
    } else {
        Vec::new()
    };
    capture_rows_cached(s, now, files, cache)
}

#[cfg(test)]
fn capture_rows_from(s: &Sources, now: u64, indexed: Vec<saved::CaptureEntry>) -> FileRows {
    capture_rows_cached(s, now, indexed, &mut MarkedCache::default())
}

fn capture_rows_cached(
    s: &Sources,
    now: u64,
    indexed: Vec<saved::CaptureEntry>,
    cache: &mut MarkedCache,
) -> FileRows {
    let mut bundles = BTreeMap::new();
    #[cfg(target_os = "macos")]
    let mut receipts = BTreeMap::new();
    #[cfg(not(target_os = "macos"))]
    let receipts = ();
    // Off macOS there is no capture library or ready receipts, so Annotate's
    // bundles come straight from its folders.
    if s.library || (s.annotate && cfg!(not(target_os = "macos"))) {
        for a in annotations::in_folders(&s.roots, now) {
            bundles.insert(a.manifest_id.clone(), a);
        }
    }
    #[cfg(target_os = "macos")]
    {
        if s.annotate {
            let scope = Scope::in_roots(&s.roots, s.days);
            let mut next = MarkedCache::new();
            for ready in timeline::marked(&scope, timeline::MAX_MARKED, now) {
                let Owner::Paste(PasteId::Capture(id)) = ready.id else {
                    continue;
                };
                let dir = id.bundle().to_path_buf();
                let mtime = scrawl_capture::bundle::manifest_name(&dir)
                    .and_then(|name| std::fs::symlink_metadata(dir.join(name)).ok())
                    .and_then(|meta| meta.modified().ok());
                let resolved = match (mtime, cache.remove(&dir)) {
                    (Some(m), Some((at, movie_path, cached_id, mut a)))
                        if at == m && cached_id == id =>
                    {
                        if let Some(movie) = &movie_path {
                            let present = movie.is_file();
                            a.movie = present.then(|| movie.clone());
                            a.expired = !present;
                        }
                        a.at_ms = ready.ready_at;
                        Some((m, movie_path, a))
                    }
                    (m, _) => scope.resolve(&id, now).map(|(resolved_dir, manifest)| {
                        let movie_path = manifest.video.as_ref().map(|v| resolved_dir.join(v));
                        let mut a = annotations::from_manifest(&resolved_dir, manifest);
                        a.at_ms = ready.ready_at;
                        (m.unwrap_or(SystemTime::UNIX_EPOCH), movie_path, a)
                    }),
                };
                let Some((m, movie_path, a)) = resolved else {
                    continue;
                };
                if mtime.is_some() {
                    next.insert(dir, (m, movie_path, id.clone(), a.clone()));
                }
                receipts.insert(a.bundle.clone(), id);
                bundles.insert(a.manifest_id.clone(), a);
            }
            *cache = next;
        } else {
            cache.clear();
        }
    }
    #[cfg(not(target_os = "macos"))]
    let _ = cache;
    let mut files = BTreeMap::new();
    if s.library || s.recordings {
        for e in indexed {
            if !s.library && e.kind != saved::CaptureKind::Recording {
                continue;
            }
            files.entry(e.file.clone()).or_insert(e);
        }
    }
    let mut result = Vec::new();
    for a in bundles.into_values() {
        let row = Listed::Annotated(a);
        files.remove(row.file());
        result.push(row);
    }
    result.extend(files.into_values().map(Listed::Saved));
    (result, receipts)
}

#[cfg(test)]
mod proof;
mod rail;

#[derive(Default)]
pub(in crate::rune_ui) struct Pane {
    pub(in crate::rune_ui) enabled: bool,
    filter: Filter,
    /// The capture or annotation row whose detail shows (`Listed::key`).
    /// Choosing a dictation clears it; it is never a file to paste.
    pub(in crate::rune_ui) picked: Option<PathBuf>,
    source: Option<Sources>,
    last_read: Option<Instant>,
    revision: u64,
    receipts: Receipts,
    marked_cache: MarkedCache,
    reader: Option<Receiver<(FileRows, MarkedCache)>>,
}
impl Pane {
    /// The type filter the pane draws, for scenes and tests.
    #[cfg_attr(any(not(test), not(target_os = "macos")), allow(dead_code))]
    pub(in crate::rune_ui) fn set_filter(&mut self, value: Filter) {
        self.filter = value;
    }

    pub(super) fn live() -> Self {
        Self {
            enabled: true,
            ..Default::default()
        }
    }
}

pub(in crate::rune_ui) fn poll(ui: &mut Ui) -> bool {
    if !super::dispatch::should_poll(ui)
        || ui.pane != Destination::History
        || ui.labs_open
        || ui.captures.fixture
        || ui.window.as_ref().is_some_and(|w| !w.is_visible())
    {
        return false;
    }
    let settings = &ui.settings.capture;
    let sources = Sources {
        library: cfg!(target_os = "macos") && ui.settings.capture_lab_on(),
        recordings: ui.settings.capture_lab_on(),
        annotate: settings.enabled,
        roots: settings.annotation_roots(),
        days: settings.bundle_days,
    };
    let state = &mut ui.history.unified;
    let mut changed = false;
    if state.source.as_ref() != Some(&sources) {
        state.reader = None;
        state.last_read = None;
        ui.captures.entries.clear();
        ui.captures.entries_version = ui.captures.entries_version.wrapping_add(1);
        state.receipts = Default::default();
        state.marked_cache = Default::default();
        state.source = Some(sources.clone());
        changed = true;
    }
    if let Some(rx) = &state.reader {
        match rx.try_recv() {
            Ok(((rows, receipts), cache)) => {
                let entries_changed = rows != ui.captures.entries;
                changed |= entries_changed || merge_receipts(receipts, &mut state.receipts);
                state.marked_cache = cache;
                if entries_changed {
                    ui.captures.entries_version = ui.captures.entries_version.wrapping_add(1);
                }
                ui.captures.entries = rows;
                state.reader = None;
            }
            Err(TryRecvError::Empty) => return changed,
            Err(TryRecvError::Disconnected) => state.reader = None,
        }
    }
    let revision = saved::revision();
    if (sources.library || sources.recordings || sources.annotate)
        && (state.revision != revision
            || state
                .last_read
                .is_none_or(|when| when.elapsed() >= Duration::from_secs(5)))
    {
        state.last_read = Some(Instant::now());
        state.revision = revision;
        let mut cache = std::mem::take(&mut state.marked_cache);
        let (tx, rx) = channel();
        if std::thread::Builder::new()
            .name("history-captures".into())
            .spawn(move || {
                let rows = capture_rows(&sources, crate::history::now_ms(), &mut cache);
                let _ = tx.send((rows, cache));
            })
            .is_ok()
        {
            state.reader = Some(rx);
        }
    }
    changed
}

fn filter(ui: &mut Ui, value: Filter) {
    ui.captures.confirm_trash = None;
    ui.open = None;
    ui.history.unified.filter = value;
    ui.history.unified.picked = None;
    ui.history.selected = None;
    ui.history.selection.clear();
    ui.history.delete_armed = None;
    ui.history.clear_armed = false;
}

/// Opens the whole History from the picker's Show all row.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) fn show_all_history(ui: &mut Ui, tx: &mut Tx) {
    show_all(ui);
    super::super::show(ui, super::super::Destination::History, tx);
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) fn show_all(ui: &mut Ui) {
    filter(ui, Filter::All);
    ui.history.search = TextEdit::default();
    ui.history.reload(ui.settings.labs.history_stats);
}

#[derive(Clone, Copy)]
enum Entry<'a> {
    Words(&'a HistoryEntry),
    File(&'a Listed),
}
impl Entry<'_> {
    fn kind(self) -> Filter {
        match self {
            Self::Words(_) => Filter::Dictations,
            Self::File(Listed::Annotated(_)) => Filter::Annotations,
            Self::File(Listed::Saved(e)) => match e.kind {
                saved::CaptureKind::Shot => Filter::Screenshots,
                saved::CaptureKind::Recording => Filter::Recordings,
            },
        }
    }
    #[cfg(target_os = "macos")]
    fn projected(self, ui: &Ui) -> Row<Owner> {
        match self {
            Self::Words(e) => Row::words(
                e,
                !ui.settings.history_retention.is_off()
                    && matches!(
                        e.kind,
                        HistoryKind::Dictation | HistoryKind::Send | HistoryKind::Raw
                    )
                    && !e.final_text.trim().is_empty(),
            ),
            Self::File(Listed::Annotated(a)) => Row::file(
                a.at_ms,
                &a.bundle,
                ui.history.unified.receipts.get(&a.bundle),
            ),
            Self::File(Listed::Saved(e)) => Row::file(e.at_ms, &e.file, None),
        }
    }
    #[cfg(not(target_os = "macos"))]
    fn at_ms(self) -> u64 {
        match self {
            Self::Words(e) => e.timestamp_ms,
            Self::File(e) => e.at_ms(),
        }
    }
    fn matches(self, terms: &[String]) -> bool {
        match self {
            Self::Words(_) => true,
            Self::File(e) => {
                let fields = match e {
                    Listed::Saved(e) => format!("{} {} {}", e.words, e.name(), e.kind.label()),
                    Listed::Annotated(a) => format!(
                        "{} {} {} annotation",
                        a.words,
                        a.app.as_deref().unwrap_or(""),
                        a.sent_to.as_deref().unwrap_or("")
                    ),
                };
                let fields = fields.to_lowercase();
                terms.iter().all(|s| fields.contains(s))
            }
        }
    }
}
/// A capture row's identity in the list: the saved file, or an
/// annotation's bundle.
fn listed_key(entry: &Listed) -> PathBuf {
    match entry {
        Listed::Saved(e) => e.file.clone(),
        Listed::Annotated(a) => a.bundle.clone(),
    }
}

/// Chooses a capture row: its detail shows beside the list, and no
/// dictation stays selected.
fn pick(ui: &mut Ui, key: PathBuf) {
    ui.captures.confirm_trash = None;
    ui.history.selected = None;
    ui.history.selection.clear();
    ui.history.delete_armed = None;
    ui.history.unified.picked = Some(key);
}

/// The chosen capture, while it is one of the rows the filter and search
/// leave showing.
fn picked<'a>(ui: &'a Ui, rows: &[Entry<'a>]) -> Option<&'a Listed> {
    let key = ui.history.unified.picked.as_ref()?;
    rows.iter().find_map(|row| match row {
        Entry::File(entry) if &listed_key(entry) == key => Some(*entry),
        _ => None,
    })
}

/// The whole pane's empty state: nothing retained and nothing captured.
fn empty(ui: &Ui, p: Paint) -> El {
    let retention = ui.settings.history_retention;
    if retention.is_off() {
        ld::empty_state(
            p,
            "history-empty",
            ld::HISTORY_ICON,
            tr("History is off"),
            Some(tr("Choose how long to keep dictations to see them here.")),
        )
    } else {
        ld::empty_state(
            p,
            "history-empty",
            ld::HISTORY_ICON,
            tr("Nothing here yet"),
            Some(tr("Dictations, annotations, and captures show here.")),
        )
    }
}

fn rows_with_counts<'a>(ui: &'a Ui) -> (Vec<Entry<'a>>, Counts) {
    let query: Vec<_> = ui
        .history
        .search
        .text
        .split_whitespace()
        .map(str::to_lowercase)
        .collect();
    let mut counts = Counts {
        dictations: ui.history.entries.len(),
        ..Default::default()
    };
    let active = active_filter(ui);
    let mut matched: Vec<_> = ui
        .history
        .entries
        .iter()
        .map(Entry::Words)
        .filter(|r| active.accepts(r.kind()))
        .collect();
    for entry in &ui.captures.entries {
        let row = Entry::File(entry);
        if !row.matches(&query) {
            continue;
        }
        let kind = row.kind();
        if !kind_visible(ui, kind) {
            continue;
        }
        match kind {
            Filter::Screenshots => counts.screenshots += 1,
            Filter::Recordings => counts.recordings += 1,
            Filter::Annotations => counts.annotations += 1,
            Filter::All | Filter::Dictations => {}
        }
        if active.accepts(kind) {
            matched.push(row);
        }
    }
    counts.all = counts.dictations + counts.screenshots + counts.recordings + counts.annotations;
    #[cfg(target_os = "macos")]
    matched.sort_by_cached_key(|e| {
        let r = e.projected(ui);
        std::cmp::Reverse((r.ready_at, r.id))
    });
    #[cfg(not(target_os = "macos"))]
    matched.sort_by_cached_key(|e| {
        let tie = match *e {
            Entry::Words(entry) => Tie::Words(entry.id),
            Entry::File(entry) => Tie::File(listed_key(entry)),
        };
        std::cmp::Reverse((e.at_ms(), tie))
    });
    (matched, counts)
}

/// Tie-break like `timeline::Owner`: dictations before files, each descending.
#[cfg(not(target_os = "macos"))]
#[derive(Eq, Ord, PartialEq, PartialOrd)]
enum Tie {
    File(PathBuf),
    Words(u64),
}

#[cfg(target_os = "macos")]
fn merge_receipts(receipts: Receipts, state: &mut Receipts) -> bool {
    let changed = receipts != *state;
    *state = receipts;
    changed
}

#[cfg(not(target_os = "macos"))]
fn merge_receipts(_receipts: Receipts, _state: &mut Receipts) -> bool {
    false
}

#[cfg(test)]
fn rows<'a>(ui: &'a Ui) -> Vec<Entry<'a>> {
    rows_with_counts(ui).0
}
/// A capture row's card: its kind, its picture, its words, and how it was
/// made, with the actions its file has (Open in Editor on macOS, Open on Linux
/// and Windows, Copy, Show in Finder, Move to Trash — confirming when
/// `confirm_delete` is on).
fn file_detail(ui: &Ui, p: Paint, entry: &Listed) -> El {
    use crate::rune_ui::list_detail as ld;
    let id = entry.id();
    let at = entry.at_ms();
    let confirm_delete = captures::confirm_delete(ui);
    let armed = confirm_delete
        && ui
            .captures
            .confirm_trash
            .as_ref()
            .is_some_and(|(armed, _)| *armed == id);
    let mut actions = Vec::new();
    if !armed {
        #[cfg(target_os = "macos")]
        if matches!(entry, Listed::Annotated(_)) {
            actions.push(ld::ghost_icon(
                p,
                "file-open",
                ld::EDIT_ICON,
                tr("Open in Editor"),
                move |ui: &mut Ui, _| captures::open(ui, id),
            ));
        }
        #[cfg(not(target_os = "macos"))]
        if captures::open_target(entry).is_some() {
            actions.push(ld::ghost_icon(
                p,
                "file-open",
                ld::EDIT_ICON,
                tr("Open"),
                move |ui: &mut Ui, _| captures::open(ui, id),
            ));
        }
        actions.push(captures::copy_action(ui, p, id, false));
        actions.push(ld::ghost_icon(
            p,
            "file-reveal",
            captures::FINDER_ICON,
            captures::reveal_label(),
            move |ui: &mut Ui, _| captures::reveal(ui, id),
        ));
        actions.push(ld::ghost_icon(
            p,
            "file-trash",
            ld::TRASH_ICON,
            if confirm_delete {
                tr("Move to Trash…")
            } else {
                tr("Move to Trash")
            },
            move |ui: &mut Ui, _| captures::trash(ui, id),
        ));
    }
    let confirm = armed.then(|| {
        row()
            .key("trash-confirm")
            .gap(8.0)
            .pt(14.0)
            .child(button(
                p,
                "file-confirm-trash",
                tr("Move to Trash"),
                ButtonKind::Danger,
                move |ui: &mut Ui, _| captures::trash(ui, id),
            ))
            .child(button(
                p,
                "file-cancel-trash",
                tr("Cancel"),
                ButtonKind::Secondary,
                |ui: &mut Ui, _| ui.captures.confirm_trash = None,
            ))
    });
    let mut body = col().key("detail-body").gap(20.0);
    if let Some(pixels) = ui.captures.picture(entry, PICTURE_W) {
        let (width, height) = pixels.size();
        body = body.child(
            el().key("picture")
                .aspect_fit(width as f32 / height.max(1) as f32)
                .max_h(PICTURE_H)
                .radius(p.k.radius.sm)
                .fill(p.k.c.layer_02)
                .clip_soft(0.0)
                .pixels_fit(&pixels, rune::SurfaceFit::Fill)
                .child(
                    el().absolute(0.0, 0.0)
                        .w_full()
                        .h_full()
                        .radius(p.k.radius.sm)
                        .border(p.hair, p.k.c.border_weak),
                ),
        );
    }
    let title = entry.title();
    if !title.trim().is_empty() && title != entry_kind_label(entry) {
        body = body.child(
            text(title)
                .key("words")
                .font(p.k.ty.body)
                .color(p.text())
                .wrap(),
        );
    }
    let mut facts = Vec::new();
    if let Listed::Annotated(annotation) = entry {
        if let Some(app) = &annotation.app {
            facts.push((tr("Application"), app.clone(), None));
        }
        if let Some(sent) = &annotation.sent_to {
            facts.push((tr("Sent to"), sent.clone(), None));
        }
    }
    body = body.child(ld::facts(p, facts));
    col()
        .key("file-detail")
        .grow(1.0)
        .shrink()
        .child(ld::card_header(
            ld::card_title(p, entry_kind_label(entry)),
            vec![ld::meta_text(p, &event_age(at))],
            actions,
        ))
        .children(confirm)
        .child(ld::card_scroll(p, "detail-scroll", body))
}

/// The kind a capture row's card titles itself with, as the list's meta
/// leads with it.
fn entry_kind_label(entry: &Listed) -> &'static str {
    match entry {
        Listed::Annotated(_) => tr("Annotation"),
        Listed::Saved(e) => tr(e.kind.label()),
    }
}

pub(super) fn view(ui: &Ui, p: Paint, layer: &mut Vec<El>) -> (Vec<El>, El) {
    let actions = header_actions(ui, p);
    let (all_rows, counts) = rows_with_counts(ui);
    let n = all_rows.len();
    let searching = !ui.history.search.text.trim().is_empty();
    let mut list = col().key("history-list").label(tr("History"));
    for (i, r) in all_rows.iter().copied().enumerate() {
        // One row shape for every kind: the title over its kind and
        // application (or length, or size), the age on the right, and Copy
        // where the age was while the pointer is over it.
        let el = match r {
            Entry::File(e) => {
                let key = std::rc::Rc::new(listed_key(e));
                let picked = ui.history.unified.picked.as_ref() == Some(&*key);
                let id = e.id();
                ld::item_with_press(
                    p,
                    Item {
                        key: format!("history-file{id}"),
                        title: e.title(),
                        meta: captures::meta(e),
                        meta_ink: None,
                        time: event_age(e.at_ms()),
                        hover: vec![captures::copy_action(ui, p, id, true)],
                        selected: picked,
                    },
                    move |el| {
                        super::super::lists::select_at_once(el, picked, {
                            let key = key.clone();
                            move |ui: &mut Ui| pick(ui, (*key).clone())
                        })
                    },
                )
            }
            Entry::Words(e) => {
                let id = e.id;
                let primary = ui.history.selected == Some(id);
                ld::item_with_press(
                    p,
                    Item {
                        key: format!("history-entry{id}"),
                        title: e.final_text.replace('\n', " "),
                        meta: if e.cancelled {
                            format!("{} · {}", tr(e.kind.label()), tr("Cancelled"))
                        } else {
                            e.application.as_ref().map_or_else(
                                || tr(e.kind.label()).to_owned(),
                                |app| format!("{} · {app}", tr(e.kind.label())),
                            )
                        },
                        meta_ink: None,
                        time: event_age(e.timestamp_ms),
                        hover: vec![copy_action(ui, p, id, true)],
                        selected: ui.history.is_selected(id),
                    },
                    move |el| selection::gesture(el, id, primary),
                )
            }
        };
        list = list.child(el.position_in_set(i + 1, n));
    }
    let search = super::dispatch::search_field(ui, p);
    let rail = rail::filter_rail(ui, p, counts, tr("Filter"));
    let column = ld::list_column_with_rail(p, search, rail, "history-scroll", list);
    let picked = picked(ui, &all_rows);
    // A search or the type filter can leave the chosen dictation out of the
    // list; its card goes with it, as History's own search does.
    let chosen = ui.history.selected.is_some_and(|id| {
        all_rows
            .iter()
            .any(|row| matches!(row, Entry::Words(e) if e.id == id))
    });
    let detail = match picked {
        Some(entry) => file_detail(ui, p, entry),
        None if chosen => detail(ui, p, layer),
        // Nothing matches: said once, where a meeting search says it.
        None if n == 0 => ld::empty_state(
            p,
            "history-empty",
            ld::SEARCH_ICON,
            tr("No matching items"),
            // The search hid them, or else the type filter did.
            Some(if searching {
                tr("Try another search")
            } else {
                tr("Try another type")
            }),
        ),
        None => ld::empty_state(
            p,
            "history-detail",
            ld::HISTORY_ICON,
            tr("Select a history entry"),
            Some(tr("Its text and details show here")),
        ),
    };
    // One empty state for a History with nothing at all; every other state
    // (including an empty filter tab) keeps the list column, rail, and card.
    let body = if n == 0 && !searching && active_filter(ui) == Filter::All {
        empty(ui, p)
    } else {
        ld::body(p, "history-body", column, detail)
    };
    let mut pane = col().key("history-pane").grow(1.).shrink();
    if let Some(error) = &ui.history.error {
        pane = pane.child(error_panel(
            p,
            "history-error",
            tr("History could not be loaded."),
            error,
            Tone::Danger,
        ));
    }
    (
        actions,
        pane.children(super::stats::strip(ui, p)).child(body),
    )
}
