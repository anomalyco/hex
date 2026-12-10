//! Narrow input ownership for a single nonactivating picker. Row identity
//! and invocation are both frozen: a late click can't act on the next list.
//! Its rows are read from the press, so the picker opens the moment the hold
//! passes, and once open it stays open until a choice, Escape, or a click
//! outside it. The first rows open it; the deep list replaces them once
//! read, the selection kept on the item it was on. The picker never takes
//! focus, so what's typed while it's open reaches it from the session tap:
//! letters filter the rows, digits paste one, and ⌘C copies the selection.
use super::recent::{Entry, Id, Version};
use std::sync::{
    Arc, Mutex, OnceLock,
    atomic::{AtomicU8, Ordering},
};

pub(crate) mod filter;
pub(crate) use filter::Scope;

#[derive(Clone, Default)]
pub(crate) struct View {
    pub epoch: u64,
    pub revision: u64,
    /// The rows the scope and the query keep, newest first.
    pub rows: Arc<[Entry]>,
    pub cursor: usize,
    pub open: bool,
    /// What's typed to filter the rows.
    pub query: String,
    pub scope: Scope,
    /// The scopes this list offers ([`filter::scopes`]).
    pub scopes: Arc<[Scope]>,
    /// Every row read, whatever the filter keeps.
    pub total: usize,
    /// The Raw view: a dictation's transcript before processing, shown and
    /// pasted in place of what was pasted.
    pub raw: bool,
    /// Closed by ⌘C: the panel copies the selection as it closes.
    pub copied: bool,
}
#[derive(Default)]
struct State {
    view: View,
    /// Every row read for this invocation, unfiltered.
    all: Arc<[Entry]>,
    outcome: Option<Choice>,
    armed: bool,
    /// Rows read before the hold passed, shown once it does.
    staged: Option<Vec<Entry>>,
    /// The hold passed: rows open as soon as they are read.
    due: bool,
}
pub(crate) enum Choice {
    Cancel,
    /// Pastes a row, in the version its preview shows.
    Item(Id, Version),
    /// A capture to open in the editor. Nothing is pasted.
    Open(Id),
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Nav {
    /// Closes the picker without a paste.
    Cancel,
    /// Clears what's typed, or closes the picker when nothing is.
    Escape,
    /// ↑ and ↓: stop at either end.
    Previous,
    Next,
    /// Paste Last's shortcut again: the next row, past the end to the first.
    Cycle,
    Commit,
    /// 1–9: pastes that row while nothing is typed, else types the digit.
    Digit(u8),
    Type(char),
    /// Backspace: the last character typed.
    Erase,
    /// ⌘C: copies the selection and closes.
    Copy,
    /// Tab: shows (and pastes) a dictation's transcript before processing.
    Raw,
    /// ← and →: the scope before or after this one.
    PreviousScope,
    NextScope,
}

impl State {
    fn begin(&mut self) -> u64 {
        self.view.epoch += 1;
        self.outcome = None;
        self.armed = true;
        self.staged = None;
        self.due = false;
        self.all = Arc::default();
        self.view = View {
            epoch: self.view.epoch,
            revision: self.view.revision,
            ..View::default()
        };
        self.view.epoch
    }
    fn current(&self, epoch: u64) -> bool {
        self.armed && self.view.epoch == epoch && self.outcome.is_none()
    }
    fn show(&mut self, epoch: u64, rows: Vec<Entry>) {
        if !self.current(epoch) {
            return;
        }
        if self.due {
            self.open(rows);
        } else {
            self.staged = Some(rows);
        }
    }
    fn reveal(&mut self, epoch: u64) {
        if !self.current(epoch) {
            return;
        }
        self.due = true;
        if let Some(rows) = self.staged.take() {
            self.open(rows);
        }
    }
    fn open(&mut self, rows: Vec<Entry>) {
        self.all = rows.into();
        self.refilter(None);
        self.view.open = true;
    }
    /// The rows the scope and query keep, the selection on `keep` while
    /// it's among them, else on the first that fits.
    fn refilter(&mut self, keep: Option<Id>) {
        let view = &mut self.view;
        let rows: Arc<[Entry]> = filter::keep(&self.all, view.scope, &view.query).into();
        let unfiltered = view.scope == Scope::All && view.query.trim().is_empty();
        view.cursor = keep
            .and_then(|id| rows.iter().position(|r| r.row.id == id))
            .unwrap_or_else(|| if unfiltered { initial(&rows) } else { 0 });
        view.scopes = filter::scopes(&self.all);
        view.total = self.all.len();
        view.rows = rows;
    }
    /// The version a paste of `entry` inserts: what its preview shows.
    fn version(&self, entry: &Entry) -> Version {
        if self.view.raw && entry.detail.raw_text.is_some() {
            Version::Raw
        } else {
            Version::Cleaned
        }
    }
    fn choose(&mut self, at: usize) {
        if let Some(entry) = self.view.rows.get(at) {
            let choice = Choice::Item(entry.row.id.clone(), self.version(entry));
            self.finish(choice);
        }
    }
    fn step_scope(&mut self, by: isize) {
        let scopes = &self.view.scopes;
        let Some(at) = scopes.iter().position(|s| *s == self.view.scope) else {
            return;
        };
        let next = (at as isize + by).clamp(0, scopes.len() as isize - 1) as usize;
        self.set_scope(scopes[next]);
    }
    fn set_scope(&mut self, scope: Scope) {
        if scope != self.view.scope && self.view.scopes.contains(&scope) {
            self.view.scope = scope;
            self.refilter(None);
        }
    }
    /// The deep list, read after the first rows: it replaces them, and the
    /// selection stays on the item it was on (or, with nothing selected yet,
    /// moves to what a tap would paste).
    fn extend(&mut self, epoch: u64, rows: Vec<Entry>) {
        if !self.current(epoch) {
            return;
        }
        if !self.view.open {
            return self.show(epoch, rows);
        }
        let selected = self
            .view
            .rows
            .get(self.view.cursor)
            .map(|r| r.row.id.clone());
        self.all = rows.into();
        self.refilter(selected);
    }
    fn finish(&mut self, choice: Choice) {
        if self.armed {
            self.armed = false;
            self.staged = None;
            self.outcome = Some(choice);
            self.view.open = false;
            self.view.rows = Arc::default();
            self.all = Arc::default();
        }
    }
    fn tap(&mut self, epoch: u64) -> bool {
        if !self.armed || self.view.epoch != epoch || self.view.open {
            return false;
        }
        self.armed = false;
        self.staged = None;
        true
    }
    fn navigate(&mut self, nav: Nav) -> bool {
        if !self.armed {
            return false;
        }
        let typed = !self.view.query.is_empty();
        if nav == Nav::Cancel || (nav == Nav::Escape && !(self.view.open && typed)) {
            self.finish(Choice::Cancel);
            return true;
        }
        if !self.view.open {
            return false;
        }
        let (n, cursor) = (self.view.rows.len(), self.view.cursor);
        // With nothing selected (only cancelled rows), any move selects the first.
        let selected = cursor < n;
        match nav {
            Nav::Cancel => unreachable!(),
            Nav::Escape => {
                self.view.query.clear();
                self.refilter(None);
            }
            Nav::Previous if n > 0 => {
                self.view.cursor = if selected {
                    cursor.saturating_sub(1)
                } else {
                    0
                }
            }
            Nav::Next if n > 0 => {
                self.view.cursor = if selected { (cursor + 1).min(n - 1) } else { 0 }
            }
            Nav::Cycle if n > 0 => self.view.cursor = if selected { (cursor + 1) % n } else { 0 },
            // Nothing matches what's typed: Return waits for better words.
            Nav::Commit if !selected && typed => {}
            Nav::Commit if !selected => self.finish(Choice::Cancel),
            Nav::Commit => self.choose(cursor),
            Nav::Digit(digit) if !typed => self.choose(usize::from(digit.max(1)) - 1),
            Nav::Digit(digit) => self.type_char(char::from(b'0' + digit.min(9))),
            Nav::Type(c) => self.type_char(c),
            Nav::Erase => {
                if self.view.query.pop().is_some() {
                    self.refilter(None);
                }
            }
            Nav::Copy if selected => {
                self.finish(Choice::Cancel);
                self.view.copied = true;
            }
            // Only a row with a raw transcript has a Raw view: Tab on any
            // other leaves the next one on Cleaned.
            Nav::Raw if selected && self.view.rows[cursor].detail.raw_text.is_some() => {
                self.view.raw = !self.view.raw
            }
            Nav::PreviousScope => self.step_scope(-1),
            Nav::NextScope => self.step_scope(1),
            _ => {}
        }
        true
    }
    fn type_char(&mut self, c: char) {
        // A leading space filters nothing; it would only hide the digits.
        if !(c.is_whitespace() && self.view.query.is_empty()) {
            self.view.query.push(c);
            self.refilter(None);
        }
    }
    fn position(&self, epoch: u64, id: &Id) -> Option<usize> {
        (self.view.open && self.view.epoch == epoch)
            .then(|| self.view.rows.iter().position(|r| &r.row.id == id))
            .flatten()
    }
    fn pick(&mut self, epoch: u64, id: Id) {
        if let Some(at) = self.position(epoch, &id) {
            self.choose(at);
        }
    }
    /// A click on a row: it becomes the selection, and a click on the
    /// selection pastes it, so a double click pastes any row.
    fn select(&mut self, epoch: u64, id: Id) {
        match self.position(epoch, &id) {
            Some(at) if at == self.view.cursor => self.choose(at),
            Some(at) => self.view.cursor = at,
            None => {}
        }
    }
    /// Open in Editor: a capture leaves for its editor, and nothing pastes.
    fn open_capture(&mut self, epoch: u64, id: Id) {
        if matches!(id, Id::Capture(_)) && self.position(epoch, &id).is_some() {
            self.finish(Choice::Open(id));
        }
    }
}

/// What a tap would paste: the newest row not cancelled, else none (the
/// cursor past the end).
fn initial(rows: &[Entry]) -> usize {
    rows.iter()
        .position(|r| !r.row.cancelled)
        .unwrap_or(rows.len())
}

static STATE: std::sync::LazyLock<Mutex<State>> = std::sync::LazyLock::new(Default::default);
static PHASE: AtomicU8 = AtomicU8::new(0);
type Watch = Box<dyn Fn(View) + Send + Sync>;
static WATCH: OnceLock<Watch> = OnceLock::new();
pub(crate) fn install(watch: Watch) {
    let _ = WATCH.set(watch);
}
fn update<R>(f: impl FnOnce(&mut State) -> R) -> R {
    let (r, view) = {
        let mut s = STATE.lock().unwrap_or_else(|e| e.into_inner());
        let r = f(&mut s);
        s.view.revision += 1;
        PHASE.store(
            if s.view.open { 2 } else { u8::from(s.armed) },
            Ordering::Release,
        );
        (r, s.view.clone())
    };
    if let Some(watch) = WATCH.get() {
        watch(view);
    }
    r
}
pub(crate) fn begin() -> u64 {
    update(State::begin)
}
pub(crate) fn available() -> bool {
    WATCH.get().is_some()
}
pub(crate) fn tap(epoch: u64) -> bool {
    update(|s| s.tap(epoch))
}
pub(crate) fn show(epoch: u64, rows: Vec<Entry>) {
    update(|s| s.show(epoch, rows));
}
/// The deep list for invocation `epoch`, read after its first rows.
pub(crate) fn extend(epoch: u64, rows: Vec<Entry>) {
    update(|s| s.extend(epoch, rows));
}
/// Whether invocation `epoch` still waits on its rows: neither a tap nor a
/// choice nor a newer press has claimed it.
pub(crate) fn wants(epoch: u64) -> bool {
    STATE
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .current(epoch)
}
/// The hold passed: open now if the rows are read, else when they are.
pub(crate) fn reveal(epoch: u64) {
    update(|s| s.reveal(epoch));
}
pub(crate) fn active() -> bool {
    PHASE.load(Ordering::Acquire) != 0
}
pub(crate) fn open() -> bool {
    PHASE.load(Ordering::Acquire) == 2
}
pub(crate) fn nav(key: Nav) -> bool {
    active() && update(|s| s.navigate(key))
}
/// Pastes row `id`: the preview's Paste.
pub(crate) fn click(epoch: u64, id: Id) {
    update(|s| s.pick(epoch, id));
}
pub(crate) fn select(epoch: u64, id: Id) {
    update(|s| s.select(epoch, id));
}
pub(crate) fn open_capture(epoch: u64, id: Id) {
    update(|s| s.open_capture(epoch, id));
}
/// Closes the open picker without a paste: a click outside it, or Show all
/// History, which consumes this invocation before activating the window.
pub(crate) fn dismiss(epoch: u64) -> bool {
    update(|s| s.view.epoch == epoch && s.view.open && s.navigate(Nav::Cancel))
}
/// A scope picked with the pointer.
pub(crate) fn scope(epoch: u64, scope: Scope) {
    update(|s| {
        if s.view.epoch == epoch && s.view.open {
            s.set_scope(scope);
        }
    });
}
/// The Raw view turned on or off with the pointer.
pub(crate) fn raw(epoch: u64, on: bool) {
    update(|s| {
        if s.view.epoch == epoch && s.view.open {
            s.view.raw = on;
        }
    });
}

/// A key press the session tap sees while a picker is armed or open.
#[derive(Clone, Copy, Default)]
pub(crate) struct Key {
    pub code: u16,
    pub repeat: bool,
    /// The whole Paste Last chord.
    pub trigger: bool,
    /// Paste Last's key, whatever modifiers are down (V once ⌥⇧ are up).
    pub trigger_key: bool,
    /// Another of Hex's shortcuts.
    pub other_shortcut: bool,
    /// ⌘C in the active layout.
    pub copy: bool,
    /// The one printable character the key types in the active layout;
    /// none with ⌘ or ⌃ down.
    pub typed: Option<char>,
}

impl Key {
    /// Whether a press is ⌘C in the active layout (its typed text when the
    /// layout isn't read yet).
    pub(crate) fn copies(code: u16, flags: u64, typed: &str) -> bool {
        use crate::app_settings::{COMMAND_KEY_MASK, CONTROL_KEY_MASK, OPTION_KEY_MASK};
        flags & (COMMAND_KEY_MASK | CONTROL_KEY_MASK | OPTION_KEY_MASK) == COMMAND_KEY_MASK
            && crate::keyboard::is_command_char(code, 'c')
                .unwrap_or_else(|| typed.eq_ignore_ascii_case("c"))
    }

    /// The one printable character a press types into the filter; none
    /// with ⌘ or ⌃ down.
    pub(crate) fn types(flags: u64, typed: &str) -> Option<char> {
        use crate::app_settings::{COMMAND_KEY_MASK, CONTROL_KEY_MASK};
        let mut chars = typed.chars();
        match (chars.next(), chars.next()) {
            (Some(c), None) if flags & (COMMAND_KEY_MASK | CONTROL_KEY_MASK) == 0 => {
                (!c.is_control()).then_some(c)
            }
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum KeyUse {
    /// Taken from the app: move, choose, or close.
    Nav(Nav),
    /// Taken from the app, doing nothing (a held key's repeats).
    Swallow,
    /// Left for the app or the shortcut; the picker stays.
    Pass,
    /// Left for the app; the picker closes.
    Close,
}

/// What a key does to the picker. Once open it stays open with every key up:
/// ↑ and ↓ move, Paste Last's shortcut moves on round the list, Return
/// pastes, 1–9 paste that row, ⌘C copies, Tab shows the raw transcript, ←
/// and → change the scope, typing filters (Backspace erases), and Escape
/// clears what's typed, then closes. Any other key closes and reaches the
/// app.
pub(crate) fn key_use(key: Key, open: bool) -> KeyUse {
    match key.code {
        53 => KeyUse::Nav(Nav::Escape),
        _ if key.copy => KeyUse::Nav(Nav::Copy),
        _ if key.other_shortcut => KeyUse::Close,
        125 => KeyUse::Nav(Nav::Next),
        126 => KeyUse::Nav(Nav::Previous),
        36 | 76 => KeyUse::Nav(Nav::Commit),
        _ if open && key.trigger_key && key.repeat => KeyUse::Swallow,
        _ if open && key.trigger => KeyUse::Nav(Nav::Cycle),
        _ if key.trigger => KeyUse::Pass,
        _ if !open => KeyUse::Close,
        48 => KeyUse::Nav(Nav::Raw),
        51 => KeyUse::Nav(Nav::Erase),
        123 => KeyUse::Nav(Nav::PreviousScope),
        124 => KeyUse::Nav(Nav::NextScope),
        _ => match key.typed {
            Some(c) => match c.to_digit(10) {
                Some(digit @ 1..=9) => KeyUse::Nav(Nav::Digit(digit as u8)),
                _ => KeyUse::Nav(Nav::Type(c)),
            },
            None => KeyUse::Close,
        },
    }
}
/// What an Annotate capture records of the session's input while the
/// picker is open over it: nothing it does there. Its clicks, scrolls, and
/// keys choose a row and never mark the recording (or ink it, while
/// drawing). A press the picker took keeps its release, even once that
/// click has closed it.
#[derive(Default)]
pub(crate) struct Over {
    press: bool,
}

impl Over {
    /// Whether the picker takes `event`, so the capture never sees it.
    pub(crate) fn takes(&mut self, event: &scrawl_capture::capture::InputEvent) -> bool {
        self.decide(event, open())
    }
    fn decide(&mut self, event: &scrawl_capture::capture::InputEvent, open: bool) -> bool {
        use scrawl_capture::capture::InputEvent as E;
        match event {
            E::ButtonDown { .. } => {
                self.press = open;
                open
            }
            E::ButtonUp { .. } => std::mem::take(&mut self.press) || open,
            E::Scroll { .. } | E::KeyChord { .. } => open,
            E::Move { .. } | E::Laser { .. } | E::Flag { .. } => false,
        }
    }
}

pub(crate) fn take(epoch: u64) -> Option<Choice> {
    let mut s = STATE.lock().unwrap_or_else(|e| e.into_inner());
    (s.view.epoch == epoch).then(|| s.outcome.take()).flatten()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::history::paste_source;
    use crate::paste::recent::Row;
    fn row(id: u64) -> Entry {
        Row {
            cancelled: false,
            id: Id::Dictation(paste_source::Id::Retained(id)),
            preview: format!("note {id}"),
            ready_at: id,
        }
        .into()
    }
    fn capture(at: u64) -> Entry {
        Row {
            cancelled: false,
            id: Id::Capture(crate::capture_host::paste_source::Id::fixture(at)),
            preview: "over the chart".into(),
            ready_at: at,
        }
        .into()
    }

    /// A click selects and a click on the selection pastes; Open in Editor
    /// sends a capture to its editor without pasting, and does nothing for
    /// a dictation.
    #[test]
    fn a_click_selects_a_second_pastes_and_a_capture_opens_in_its_editor() {
        let mut s = State::default();
        let epoch = s.begin();
        s.reveal(epoch);
        s.show(epoch, vec![row(3), capture(2), row(1)]);
        s.select(epoch, row(1).row.id);
        assert_eq!(s.view.cursor, 2);
        assert!(s.outcome.is_none() && s.view.open);
        s.select(epoch, row(1).row.id);
        assert!(matches!(s.outcome.take(), Some(Choice::Item(id, _)) if id == row(1).row.id));
        assert!(!s.view.open);

        let epoch = s.begin();
        s.reveal(epoch);
        s.show(epoch, vec![row(3), capture(2)]);
        s.open_capture(epoch, row(3).row.id);
        assert!(s.outcome.is_none() && s.view.open);
        s.open_capture(epoch, capture(2).row.id);
        assert!(matches!(s.outcome.take(), Some(Choice::Open(id)) if id == capture(2).row.id));
        assert!(!s.view.open);
    }
    /// Tab shows Raw only on a row that kept a raw transcript.
    #[test]
    fn tab_toggles_raw_only_where_there_is_a_raw_transcript() {
        let mut s = State::default();
        let epoch = s.begin();
        s.reveal(epoch);
        let mut cleaned = row(2);
        cleaned.detail.raw_text = Some("um note two".into());
        s.show(epoch, vec![cleaned, row(1)]);
        s.view.cursor = 1;
        s.navigate(Nav::Raw);
        assert!(!s.view.raw, "nothing raw to show");
        s.view.cursor = 0;
        s.navigate(Nav::Raw);
        assert!(s.view.raw);
        s.navigate(Nav::Raw);
        assert!(!s.view.raw);
    }
    /// Newest first, as the reader lists them: ids `n - 1` down to 0.
    fn list(n: u64) -> Vec<Entry> {
        (0..n).rev().map(row).collect()
    }

    /// The picker opens on the first rows and the deep list replaces them,
    /// the selection staying on the item it was on; every row of the deep
    /// list can be moved to and chosen by its own identity. A deep list read
    /// for a tap, or before the hold passed, never shows on its own.
    #[test]
    fn the_deep_list_replaces_the_first_rows_and_keeps_the_selection_on_its_item() {
        let mut s = State::default();
        let deep = list(300);
        let first = deep[..16].to_vec();
        let epoch = s.begin();
        s.reveal(epoch);
        s.show(epoch, first);
        s.navigate(Nav::Next);
        s.navigate(Nav::Next);
        let selected = s.view.rows[2].row.id.clone();
        s.extend(epoch, deep.clone());
        assert_eq!(s.view.rows.len(), 300);
        assert_eq!(s.view.rows[s.view.cursor].row.id, selected);
        // ↑ and ↓ stop at either end; Paste Last again goes round, and the
        // oldest row is one only the deep list has.
        s.view.cursor = 0;
        s.navigate(Nav::Previous);
        assert_eq!(s.view.cursor, 0);
        s.view.cursor = 299;
        s.navigate(Nav::Next);
        assert_eq!(s.view.cursor, 299);
        s.navigate(Nav::Cycle);
        assert_eq!(s.view.cursor, 0);
        // A click deep in the list selects that very item; a second pastes it.
        let far = deep[250].row.id.clone();
        s.select(epoch, far.clone());
        assert_eq!(s.view.cursor, 250);
        s.select(epoch, far.clone());
        assert!(matches!(s.outcome.take(), Some(Choice::Item(id, _)) if id == far));

        // Read before the hold passed: it waits for the hold, deep.
        let epoch = s.begin();
        s.show(epoch, deep[..16].to_vec());
        s.extend(epoch, deep.clone());
        assert!(!s.view.open);
        s.reveal(epoch);
        assert_eq!(s.view.rows.len(), 300);
        assert_eq!(s.view.cursor, 0);

        // A tap claimed it: its deep list is never read into a picker.
        let epoch = s.begin();
        s.show(epoch, deep[..16].to_vec());
        assert!(s.tap(epoch));
        assert!(!s.current(epoch));
        s.extend(epoch, deep.clone());
        assert!(!s.view.open && s.view.rows.is_empty());
    }

    /// With only cancelled rows first nothing is selected; the deep list
    /// then selects what a tap would paste.
    #[test]
    fn a_deep_list_selects_what_a_tap_pastes_when_the_first_rows_had_nothing() {
        let mut s = State::default();
        let cancel = |id| {
            let mut entry = row(id);
            entry.row.cancelled = true;
            entry
        };
        let epoch = s.begin();
        s.reveal(epoch);
        s.show(epoch, vec![cancel(9), cancel(8)]);
        assert_eq!(s.view.cursor, 2);
        s.extend(epoch, vec![cancel(9), cancel(8), row(7)]);
        assert_eq!(s.view.cursor, 2);
        assert_eq!(s.view.rows[2].row.id, row(7).row.id);
    }

    /// While the picker is open over an Annotate capture, its clicks,
    /// scrolls, and keys are Hex's: the capture never records (or inks)
    /// them. The click that closes it keeps its release; moves always pass.
    #[test]
    fn an_open_picker_keeps_its_clicks_scrolls_and_keys_out_of_a_capture() {
        use scrawl_capture::capture::InputEvent as E;
        let down = E::ButtonDown {
            t_ms: 0,
            x: 1.0,
            y: 1.0,
            right: false,
            shift_only: false,
        };
        let up = E::ButtonUp {
            t_ms: 1,
            x: 1.0,
            y: 1.0,
            right: false,
            shift_only: false,
        };
        let scroll = E::Scroll {
            t_ms: 2,
            x: 1.0,
            y: 1.0,
            dx: -4.0,
            dy: 0.0,
        };
        let key = E::KeyChord {
            t_ms: 3,
            shortcut: "↓".into(),
        };
        let moved = E::Move {
            t_ms: 4,
            x: 2.0,
            y: 2.0,
            shift_only: false,
        };
        let mut over = Over::default();
        for event in [&down, &up, &scroll, &key, &moved] {
            assert!(!over.decide(event, false), "closed: {event:?}");
        }
        assert!(over.decide(&down, true));
        assert!(over.decide(&scroll, true));
        assert!(over.decide(&key, true));
        assert!(!over.decide(&moved, true));
        // The click chose a row and closed the picker before its release.
        assert!(over.decide(&up, false));
        assert!(!over.decide(&down, false));
        assert!(!over.decide(&up, false));
    }

    #[test]
    fn tap_and_cancel_claim_the_invocation_only_once() {
        let mut state = State::default();
        let old = state.begin();
        state.navigate(Nav::Cancel);
        assert!(!state.tap(old));
        let next = state.begin();
        assert!(!state.tap(old));
        assert!(state.tap(next));
        assert!(!state.navigate(Nav::Cancel));
        assert!(!state.tap(next));
    }

    #[test]
    fn cancelled_needs_an_explicit_selection_even_when_it_is_the_only_row() {
        let mut state = State::default();
        let mut cancelled = row(3);
        cancelled.row.cancelled = true;
        let epoch = state.begin();
        state.reveal(epoch);
        state.show(epoch, vec![cancelled.clone(), row(2)]);
        assert_eq!(state.view.cursor, 1);
        state.navigate(Nav::Commit);
        assert!(matches!(state.outcome.take(),Some(Choice::Item(id, _)) if id==row(2).row.id));
        let epoch = state.begin();
        state.reveal(epoch);
        state.show(epoch, vec![cancelled.clone()]);
        state.navigate(Nav::Commit);
        assert!(matches!(state.outcome.take(), Some(Choice::Cancel)));
        let epoch = state.begin();
        state.reveal(epoch);
        state.show(epoch, vec![cancelled.clone()]);
        state.navigate(Nav::Next);
        state.navigate(Nav::Commit);
        assert!(matches!(state.outcome.take(),Some(Choice::Item(id, _)) if id==cancelled.row.id));
    }
    #[test]
    fn escape_and_delayed_click_never_commit_to_another_invocation() {
        let mut s = State::default();
        let one = s.begin();
        s.reveal(one);
        s.show(one, vec![row(1)]);
        s.navigate(Nav::Cancel);
        let two = s.begin();
        s.reveal(two);
        s.show(two, vec![row(2), row(1)]);
        s.pick(one, row(1).row.id);
        assert!(s.outcome.is_none());
        s.navigate(Nav::Next);
        s.navigate(Nav::Commit);
        assert!(matches!(s.outcome.take(),Some(Choice::Item(id, _)) if id==row(1).row.id));
        s.pick(two, row(2).row.id);
        assert!(s.outcome.is_none());
    }

    #[test]
    fn rows_read_during_the_hold_open_the_moment_it_passes() {
        let mut s = State::default();
        let epoch = s.begin();
        s.show(epoch, vec![row(1)]);
        assert!(!s.view.open);
        s.reveal(epoch);
        assert!(s.view.open);
        // A tap claims the invocation; its rows never show.
        let tap = s.begin();
        s.show(tap, vec![row(2)]);
        assert!(s.tap(tap));
        s.reveal(tap);
        assert!(!s.view.open);
    }

    /// A tap pastes; a hold opens the picker, which stays open once the
    /// keys come up and moves on Paste Last's key alone; Escape closes it.
    #[test]
    fn a_tap_pastes_and_a_hold_opens_a_picker_that_stays_until_escape() {
        use crate::app_settings::RuntimeHotkey;
        use crate::audio::CaptureInstant;
        use crate::paste::gesture::{Effect, Gesture};
        use crate::suppression::InputEvent;
        let binding = RuntimeHotkey {
            modifiers: Default::default(),
            key_code: Some(9),
        };
        let at = |ms| CaptureInstant::from_nanos(ms * 1_000_000u64);
        let up = InputEvent::Key {
            code: 9,
            down: false,
            flags: 0,
        };
        let key = |code, trigger_key, repeat| Key {
            code,
            repeat,
            trigger: trigger_key,
            trigger_key,
            ..Key::default()
        };
        let mut hold = Gesture::default();
        let mut s = State::default();

        let tap = s.begin();
        hold.press(binding, at(0), true);
        assert_eq!(hold.edge(up, at(120)), Effect::PasteLatest);
        assert!(s.tap(tap));

        let epoch = s.begin();
        s.show(epoch, vec![row(3), row(2), row(1)]);
        hold.press(binding, at(1_000), true);
        assert_eq!(hold.tick(at(1_199)), Effect::Wait);
        assert_eq!(hold.tick(at(1_200)), Effect::Browse);
        s.reveal(epoch);
        assert_eq!(hold.edge(up, at(1_400)), Effect::Wait);
        assert!(s.view.open && s.armed);

        let open = s.view.open;
        for (k, expected) in [
            (key(9, true, false), KeyUse::Nav(Nav::Cycle)),
            (key(9, true, true), KeyUse::Swallow),
            (key(125, false, false), KeyUse::Nav(Nav::Next)),
            (key(126, false, false), KeyUse::Nav(Nav::Previous)),
        ] {
            let used = key_use(k, open);
            assert_eq!(used, expected);
            if let KeyUse::Nav(nav) = used {
                assert!(s.navigate(nav));
            }
        }
        assert_eq!(s.view.cursor, 1);
        assert!(s.view.open);
        assert_eq!(
            key_use(key(36, false, false), open),
            KeyUse::Nav(Nav::Commit)
        );
        assert_eq!(key_use(key(122, false, false), open), KeyUse::Close);

        assert_eq!(
            key_use(key(53, false, false), open),
            KeyUse::Nav(Nav::Escape)
        );
        s.navigate(Nav::Escape);
        assert!(!s.view.open);
        assert!(matches!(s.outcome.take(), Some(Choice::Cancel)));
    }
    fn open_on(s: &mut State, rows: Vec<Entry>) -> u64 {
        let epoch = s.begin();
        s.reveal(epoch);
        s.show(epoch, rows);
        epoch
    }

    fn said(id: u64, text: &str) -> Entry {
        let mut entry = row(id);
        entry.detail.text = text.into();
        entry.row.preview = text.into();
        entry
    }

    /// Keys while the picker is open: what's typed filters, digits paste,
    /// Tab shows the raw transcript, the arrows change the scope, and ⌘C
    /// copies; nothing reaches the app. Closed, a stray key still closes it.
    #[test]
    fn typing_filters_digits_paste_and_command_c_copies() {
        let typed = |c| Key {
            code: 0,
            typed: Some(c),
            ..Key::default()
        };
        assert_eq!(key_use(typed('l'), true), KeyUse::Nav(Nav::Type('l')));
        assert_eq!(key_use(typed('V'), true), KeyUse::Nav(Nav::Type('V')));
        assert_eq!(key_use(typed('3'), true), KeyUse::Nav(Nav::Digit(3)));
        assert_eq!(key_use(typed('0'), true), KeyUse::Nav(Nav::Type('0')));
        assert_eq!(key_use(typed('l'), false), KeyUse::Close);
        let code = |code| Key {
            code,
            ..Key::default()
        };
        assert_eq!(key_use(code(48), true), KeyUse::Nav(Nav::Raw));
        assert_eq!(key_use(code(51), true), KeyUse::Nav(Nav::Erase));
        assert_eq!(key_use(code(123), true), KeyUse::Nav(Nav::PreviousScope));
        assert_eq!(key_use(code(124), true), KeyUse::Nav(Nav::NextScope));
        let copy = Key {
            code: 8,
            copy: true,
            other_shortcut: true,
            ..Key::default()
        };
        assert_eq!(key_use(copy, true), KeyUse::Nav(Nav::Copy));
        assert_eq!(key_use(code(122), true), KeyUse::Close);

        let mut s = State::default();
        let rows = vec![
            said(4, "Move the launch review"),
            said(3, "Thanks, that works"),
            said(2, "Launch notes for the team"),
        ];
        open_on(&mut s, rows.clone());
        for c in "LAUNCH".chars() {
            s.navigate(Nav::Type(c));
        }
        assert_eq!((s.view.rows.len(), s.view.total), (2, 3));
        s.navigate(Nav::Next);
        assert_eq!(s.view.rows[s.view.cursor].row.id, rows[2].row.id);
        // Typed, a digit is a character, not a paste.
        s.navigate(Nav::Digit(2));
        assert!(s.view.rows.is_empty() && s.view.query == "LAUNCH2");
        // Nothing matches: Return waits, Backspace brings the rows back.
        s.navigate(Nav::Commit);
        assert!(s.view.open && s.outcome.is_none());
        s.navigate(Nav::Erase);
        assert_eq!(s.view.rows.len(), 2);
        // Escape clears what's typed, and only then closes.
        s.navigate(Nav::Escape);
        assert!(s.view.open && s.view.query.is_empty() && s.view.rows.len() == 3);
        // Nothing typed: 2 pastes the second row.
        s.navigate(Nav::Digit(2));
        assert!(
            matches!(s.outcome.take(), Some(Choice::Item(id, Version::Cleaned)) if id == rows[1].row.id)
        );

        // ⌘C closes with the selection to copy; nothing pastes.
        open_on(&mut s, rows.clone());
        s.navigate(Nav::Copy);
        assert!(s.view.copied && !s.view.open);
        assert!(matches!(s.outcome.take(), Some(Choice::Cancel)));
        open_on(&mut s, rows.clone());
        assert!(!s.view.copied, "a new picker starts uncopied");
        s.navigate(Nav::Escape);
        assert!(!s.view.open && matches!(s.outcome.take(), Some(Choice::Cancel)));
    }

    /// A press types one printable character, with Shift or ⌥ but never ⌘
    /// or ⌃; ⌘C copies, ⌘⌥C doesn't.
    #[test]
    fn a_press_types_one_printable_character_and_command_c_copies() {
        use crate::app_settings::{
            COMMAND_KEY_MASK, CONTROL_KEY_MASK, OPTION_KEY_MASK, SHIFT_KEY_MASK,
        };
        assert_eq!(Key::types(0, "l"), Some('l'));
        assert_eq!(Key::types(SHIFT_KEY_MASK, "L"), Some('L'));
        assert_eq!(Key::types(OPTION_KEY_MASK, "@"), Some('@'));
        assert_eq!(Key::types(0, " "), Some(' '));
        assert_eq!(Key::types(COMMAND_KEY_MASK, "l"), None);
        assert_eq!(Key::types(CONTROL_KEY_MASK, "l"), None);
        assert_eq!(Key::types(0, "\u{7f}"), None, "Backspace types nothing");
        assert_eq!(Key::types(0, "\r"), None);
        assert_eq!(Key::types(0, ""), None);
        assert_eq!(Key::types(0, "ab"), None);
        assert!(Key::copies(8, COMMAND_KEY_MASK, "c"));
        assert!(!Key::copies(8, 0, "c"));
        assert!(!Key::copies(8, COMMAND_KEY_MASK | OPTION_KEY_MASK, "c"));
    }

    /// The Raw view pastes the transcript before processing, for a row that
    /// has one; a row whose words were never processed pastes them as they
    /// are.
    #[test]
    fn the_raw_view_pastes_the_raw_transcript_where_there_is_one() {
        let mut s = State::default();
        let mut cleaned = said(2, "Ship it Monday.");
        cleaned.detail.raw_text = Some("um ship it monday".into());
        let rows = vec![cleaned.clone(), said(1, "as said")];
        open_on(&mut s, rows.clone());
        s.navigate(Nav::Raw);
        assert!(s.view.raw);
        s.navigate(Nav::Commit);
        assert!(
            matches!(s.outcome.take(), Some(Choice::Item(id, Version::Raw)) if id == cleaned.row.id)
        );
        open_on(&mut s, rows.clone());
        assert!(!s.view.raw, "each picker opens on the cleaned text");
        s.navigate(Nav::Raw);
        s.navigate(Nav::Next);
        s.navigate(Nav::Commit);
        assert!(matches!(
            s.outcome.take(),
            Some(Choice::Item(_, Version::Cleaned))
        ));
    }

    /// ← and → step through the scopes this list offers and stop at either
    /// end; a scope selects its first row, a cancelled one included.
    #[test]
    fn the_arrows_step_through_the_scopes_the_list_offers() {
        let mut s = State::default();
        let mut cancelled = said(3, "scratch that");
        cancelled.row.cancelled = true;
        open_on(&mut s, vec![cancelled.clone(), said(2, "two"), capture(1)]);
        assert_eq!(s.view.cursor, 1, "a cancelled row waits to be chosen");
        assert_eq!(
            &*s.view.scopes,
            [
                Scope::All,
                Scope::Dictations,
                Scope::Annotations,
                Scope::Cancelled
            ]
        );
        s.navigate(Nav::PreviousScope);
        assert_eq!(s.view.scope, Scope::All);
        for _ in 0..5 {
            s.navigate(Nav::NextScope);
        }
        assert_eq!(s.view.scope, Scope::Cancelled);
        assert_eq!(s.view.rows.len(), 1);
        assert_eq!((s.view.cursor, s.view.total), (0, 3));
        s.navigate(Nav::Commit);
        assert!(matches!(s.outcome.take(), Some(Choice::Item(id, _)) if id == cancelled.row.id));
    }
}
