//! What the capture capsule shows, decided from what happens: the
//! capture's stages from `capture_host`, the router's answer, and the keys
//! and clicks the capture input sends. Pure: no Rune, no clock of its own.
//! [`Flow::input`] and [`Flow::tick`] move it, [`Flow::pres`] says what the
//! capsule draws, and each returns the [`Action`]s the host carries out.

use rune::TextEdit;
use scrawl_capture::capture::Stage;

use crate::capture_host::{AskedBy, AutoSendBy, CaptureNeed, RuleMatch};
use crate::desktop::i18n::{tr, tr_fill};

use super::tuning;
mod always;
mod done;
mod hold;
mod keys;
mod press;
mod routes;
mod step;
mod words;
pub(crate) use always::AlwaysConfig;
use done::*;
use routes::{sections, sent_to, short};
pub(crate) use words::annotation;
use words::{already_sent_to, not_running, plain_reason};

/// A send, a rule's or a pick's, can be taken back with the Undo button for this
/// long (Scrawl's `SMART_SEND_UNDO`).
pub(crate) fn undo_s() -> f64 {
    tuning::get().undo_s
}

/// A rule's send waits this long for Undo, and its ring drains over the
/// same time: the router's own deadline ([`crate::capture_host::SEND_HOLD`]),
/// so the ring never outlasts the send.
pub(crate) fn send_hold_s() -> f64 {
    crate::capture_host::SEND_HOLD.as_secs_f64()
}

/// The chips stay at least this long even when work starts at once, so
/// they are seen (Scrawl's `REVEAL_MIN_MS`).
pub(crate) const CHIPS_MIN_S: f64 = 0.9;
/// The chips never fold under the pointer, and stay this much longer once
/// it leaves (Scrawl's `REVEAL_LINGER_MS`).
pub(crate) const CHIPS_LINGER_S: f64 = 1.2;
/// A countdown the pointer held goes on with at least this long left, so
/// it never ends the instant the pointer leaves.
const RESUME_LEFT_S: f64 = 1.0;
/// The recording's ✕ asks "Discard?" for this long, then the capsule goes
/// back to recording; never while the pointer is on it, and this much
/// longer once it leaves.
pub(crate) const DISCARD_ASK_S: f64 = 4.0;
pub(crate) const DISCARD_LINGER_S: f64 = 1.5;
/// The rows a finished capture's suggestions show under it, when the
/// router has that many, and the most a search shows.
pub(crate) const SUGGEST_ROWS: usize = 5;
/// The permission helper waits this long for a grant, then folds; the
/// capture shortcut brings it back.
pub(crate) const PERMISSION_HOLD_S: f64 = 120.0;
/// How long an unanswered `Action::Undo` suppresses late delivery news before
/// expiring so a silent router cannot wedge the capsule.
pub(crate) const UNDO_REPLY_TIMEOUT_S: f64 = 10.0;
/// Session names in the capsule are cut to this many characters.
const ROUTE_NAME_MAX: usize = 18;

/// What a capture records, picked from the capsule's chips.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Mode {
    Area,
    Window,
    Screen,
    /// A cabled iPhone, offered only while one is.
    Iphone,
}

impl Mode {
    /// The chips, left to right: iPhone last, and only with one cabled.
    pub(crate) fn chips(phone: bool) -> impl Iterator<Item = Mode> {
        [Mode::Area, Mode::Window, Mode::Screen]
            .into_iter()
            // Wayland gives Hex no pointer to aim an area with yet.
            .filter(|mode| cfg!(not(target_os = "linux")) || *mode != Mode::Area)
            .chain(phone.then_some(Mode::Iphone))
    }

    pub(crate) fn label(self) -> &'static str {
        match self {
            Mode::Area => tr("Area"),
            Mode::Window => tr("Window"),
            Mode::Screen => tr("Screen"),
            Mode::Iphone => "iPhone",
        }
    }

    /// Area and Window start once something is picked on screen; Screen
    /// and iPhone need a Record press.
    pub(crate) fn shows_record(self) -> bool {
        matches!(self, Mode::Screen | Mode::Iphone)
    }
}

/// A session the list offers, and why.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Dest {
    pub(crate) name: String,
    pub(crate) why: String,
    /// The session id a send names, so two sessions with one title never
    /// collide.
    pub(crate) session: String,
    /// The name of the session's folder, when known: the search matches
    /// it, and a row shows it only when its title alone can't tell it apart.
    pub(crate) folder: Option<String>,
    /// Full project folder path when known, for the `Always…` configurator's
    /// "The project's newest session" option.
    pub(crate) directory: Option<String>,
}

impl Dest {
    /// A session known by its title alone, which the host resolves.
    pub(crate) fn new(name: impl Into<String>, why: impl Into<String>) -> Self {
        let name = name.into();
        Self {
            session: name.clone(),
            name,
            why: why.into(),
            folder: None,
            directory: None,
        }
    }

    pub(crate) fn session(self, session: impl Into<String>) -> Self {
        Self {
            session: session.into(),
            ..self
        }
    }

    pub(crate) fn folder(self, folder: Option<String>) -> Self {
        Self { folder, ..self }
    }

    pub(crate) fn directory(self, directory: Option<String>) -> Self {
        Self { directory, ..self }
    }
}

/// The router's answer for a finished capture (Scrawl's design f: only a
/// rule ever sends; a guess suggests).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Route {
    ResolvingRule {
        name: String,
    },
    /// A rule matched and will send to `to`. `site` is what the rule
    /// matches, for an always-rule sending it elsewhere instead.
    Rule {
        to: Dest,
        suggested: Vec<Dest>,
        recent: Vec<Dest>,
        site: Option<String>,
        by: AutoSendBy,
    },
    /// Guesses, best first; nothing was sent. `site` is what a rule
    /// would match ("example.com").
    Guess {
        suggested: Vec<Dest>,
        recent: Vec<Dest>,
        site: Option<String>,
    },
    /// Nothing fits: recent sessions only.
    Nothing {
        recent: Vec<Dest>,
    },
    /// The router never answered.
    NoAnswer {
        recent: Vec<Dest>,
    },
    /// OpenCode's sessions couldn't be read, so there's no list: `why` in
    /// a few words.
    Unreachable {
        why: String,
    },
}

/// What the capture engine says became of the bundle
/// (`scrawl_capture::delivery::Delivery`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Delivered {
    Sent {
        to: String,
    },
    /// `why` it didn't go, in a few words ("OpenCode can't see files").
    Queued {
        to: String,
        why: String,
    },
}

/// How a send the capsule asked to take back ended (Hex's router undo).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Undone {
    /// Taken back before the session saw it, or reverted.
    TakenBack,
    /// Too late: the session already acted on it.
    TooLate,
}

/// What failed, for the finished capsule's headline.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Failure {
    /// The capture never started recording.
    Start,
    /// It recorded, but wasn't written.
    Save,
    /// The router couldn't send it to this session.
    Send(String),
}

/// Where the permission helper's grant stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Grant {
    Off,
    /// Allow was pressed: System Settings and its guide are open.
    Asked,
    /// Granted, but Hex must restart to use it.
    Restart,
    /// Granted: the next capture records.
    Ready,
}

/// Everything that moves the capsule.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Input {
    /// A capture (or the Screenshots picker) was refused for a permission
    /// Hex lacks: the helper opens in its place, and its grant returns to
    /// what asked.
    NeedsPermission(CaptureNeed, AskedBy),
    /// How that permission stands now, while the helper shows.
    Permission(CaptureNeed, Grant),
    /// A capture's stage, from `capture_host`'s engine events.
    Stage(Stage),
    /// The finished annotation this capsule represents. A routed annotation
    /// waits for its answer before offering local paste.
    Written {
        bundle: std::path::PathBuf,
        routing: bool,
    },
    Delivered(Delivered),
    Routed(Route),
    Refined(Route),
    /// Structured match scope for the post-send `Always…` configurator.
    RuleMatch(Option<RuleMatch>),
    /// Something failed, and why, when the host knows.
    Failed(Failure, Option<String>),
    /// An iPhone was cabled (true) or unplugged.
    Phone(bool),
    Drawing(bool),
    /// Screenshots video clip (hides Annotate's pen and source switcher).
    Clip(bool),
    /// The recording got its first click, scroll, or stroke: the chips
    /// fold, once they have been seen.
    Worked,
    /// The capture shortcut while the picker is open: record what it's on.
    /// Over a capture's suggestions it opens the search.
    Record,
    /// Send to…: the list opens (or, when open, nothing).
    OpenList,
    /// Typed into the open list's field.
    Type(String),
    /// Editing or moving the caret in the open list's field.
    Edit(crate::capture_host::EditKey),
    /// Up and Down in the open list.
    Move(i32),
    /// Return (or ⇧Return, `always`) in the open list.
    Send {
        always: bool,
    },
    /// A row clicked: send to it.
    SendRow(usize),
    /// Tab in the toast (⇧ back): its next guess, round again after the
    /// last.
    Cycle(i32),
    /// Shift went down (true) or up while the list or suggestions show: a
    /// pick while it's down also saves a rule for the site or app.
    Shift(bool),
    Escape,
    /// The Undo button: the only way to take a send back.
    Undo,
    Undone(Undone),
    /// The ✕, or anything that should just close it.
    Dismiss,
    /// The recording it shows left the snapshot with no outcome: a chip's
    /// discard (the picker is already up) or `hex capture discard`.
    Gone,
    /// A mouse button went down while the list was open: off the capsule,
    /// the list closes, so typing goes back to the app in front.
    ClickAway,
    /// The written capture has no words: the microphone heard no speech.
    NothingHeard,
    /// The written capture's summary didn't reach the clipboard.
    CopyFailed,
    /// A retry put the written capture on the clipboard.
    Copied,
    /// The router sent the capture, from the capsule or not
    /// (`hex capture send`).
    Settled,
    /// The router started posting the capture: a rule's send has gone,
    /// and Undo can no longer stop it.
    Sending,
}

/// What the host should do about an input or a click.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Action {
    /// Start recording in this mode: the capsule's Record, or the capture
    /// shortcut while it picks. The picker turns it into [`Self::Start`]
    /// on what it shows; without one, it records the pointer's display.
    Record(Mode),
    /// Start recording what the picker picked on screen.
    Start(crate::capture_host::CaptureTarget),
    /// The Screenshots picker, once its permission is granted: opens it
    /// again to shoot, or to record when `record` is set, instead of
    /// starting an Annotate capture.
    OpenScreenshots {
        record: bool,
    },
    #[cfg(target_os = "macos")]
    OpenScreenshotText,
    /// The permission helper's Allow: macOS's prompt, or System Settings
    /// with the guide beside it.
    Allow(CaptureNeed),
    /// The permission helper's Restart Hex.
    Restart,
    /// Switch the recording's mode.
    Switch(Mode),
    Finish,
    Cancel,
    /// Drop the recording without an outcome: a chip turned the capsule
    /// into the picker in its place.
    Discard,
    /// Take back the send to `to`.
    Undo {
        to: String,
    },
    /// Hold a rule's send while the pointer is on the capsule (`true`),
    /// or let it go on with the time it had left.
    Hold(bool),
    /// Send the capture to the session `to`; `always` saves a rule for
    /// `site`.
    Send {
        to: String,
        always: Option<String>,
    },
    /// Save a rule configured in the post-send `Always…` popover.
    SaveRule {
        kind: scrawl_capture::RuleKind,
        key: String,
        target: String,
    },
    /// Open Hex's Settings window directly to `Modal::RoutingRules`.
    OpenRules,
    /// Copy the capture to the clipboard again after a failed copy.
    Copy(std::path::PathBuf),
    /// Paste the capture into the app in front.
    Paste(std::path::PathBuf),
    /// Open the capture to look it over.
    Inspect,
    /// The pen: drawing on until it's clicked again.
    Pen,
}

/// The permission helper's finished line, with recording's own action and
/// restart wording rather than Annotate's.
fn permission_done_for(need: CaptureNeed, grant: Grant, asked_by: AskedBy) -> Done {
    let mut done = permission_done(need, grant);
    if matches!(asked_by, AskedBy::Screenshots { record: true }) {
        match grant {
            Grant::Ready => {
                done.ask = Some(tr("Record").into());
                done.ask_keys = true;
            }
            Grant::Restart => {
                done.why = Some(tr("restart Hex to start recording").into());
            }
            Grant::Off | Grant::Asked => {}
        }
    }
    done
}

/// The glyph before the finished capsule's label.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Lead {
    Check,
    Warning,
    /// The capture's first frame, in the check's place once it's decoded.
    Thumbnail,
}

/// A moment the capsule marks with a sound ([`Flow::take_cues`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Cue {
    /// A capture started recording.
    Start,
    /// It stopped and is being written.
    Stop,
    /// A send went: a pick at once, a rule's once the router says so.
    Sent,
    /// A send was taken back.
    TakenBack,
    /// A recording was discarded.
    Discarded,
    Failed,
}

/// The open list's footer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Footer {
    /// The search: ⏎ sends, the capture shortcut records anew, and
    /// `remember`: ⇧⏎ also saves a rule for the site or app.
    Search { remember: bool },
    /// The suggestions have none: a click sends, and the header says ⇧
    /// remembers.
    Suggesting,
}

/// The list under the open capsule.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct List {
    /// The suggestions, then the newest sessions; searching, every
    /// session that matches.
    pub(crate) rows: Vec<Dest>,
    /// The header over the rows.
    pub(crate) title: &'static str,
    /// The rows the list keeps room for, so a search that matches fewer
    /// than the suggestions it opened from never shrinks it.
    pub(crate) min_rows: usize,
    pub(crate) selected: usize,
    /// The row a Shift pick would send to: the one under the pointer, else
    /// the search's highlighted row. Over the suggestions, a click picks,
    /// so with the pointer off the rows there is none.
    pub(crate) target: Option<usize>,
    pub(crate) footer: Footer,
    /// The site or app a Shift pick saves a rule for, and whether Shift is
    /// down: then the footer (or the suggestions' header) says so and the
    /// target row reads "always".
    pub(crate) always: Option<(String, bool)>,
    /// Opened from a queued send via `⌄`, so the footer also offers Cancel send.
    pub(crate) queued: bool,
    /// How many of `rows`, from the top, are suggestions; the rest are
    /// recent sessions, under their own header.
    pub(crate) suggested: usize,
    /// The suggestions take the arrow keys (Labs › Arrow keys pick a
    /// session): the selected row is highlighted and says ⏎ sends.
    pub(crate) arrows: bool,
}

impl List {
    /// The suggestions a capture opens with, not a search.
    pub(crate) fn suggesting(&self) -> bool {
        self.footer == Footer::Suggesting
    }
}

impl List {
    pub(crate) fn rows(&self) -> impl Iterator<Item = &Dest> {
        self.rows.iter()
    }

    pub(crate) fn target_dest(&self) -> Option<&Dest> {
        self.target.and_then(|row| self.rows().nth(row))
    }
}

/// The kind of split destination chip shown on the finished capsule.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SplitKind {
    /// Suggested destination: `[→ ACME  ⌄]`. Clicking left sends immediately.
    Suggest,
    /// Queued send: `[⏱ ACME  ⌄]`. Hover tooltip explains why; `⌄` redirects or cancels.
    Queued,
}

/// The unified destination split chip (one fill, no vertical divider).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SplitChip {
    pub(crate) kind: SplitKind,
    pub(crate) name: String,
    /// Hover tooltip text (e.g. why a send is queued).
    pub(crate) help: Option<String>,
}

impl SplitChip {
    pub(crate) fn suggest(name: String) -> Self {
        Self {
            kind: SplitKind::Suggest,
            name,
            help: None,
        }
    }

    pub(crate) fn queued(name: String, why: String) -> Self {
        Self {
            kind: SplitKind::Queued,
            name,
            help: (!why.is_empty()).then_some(why),
        }
    }
}

/// The finished capsule: its lead, a quiet word on why, the Undo chip,
/// the split destination chip, the `Always…` button/popover, the Send to… chip,
/// and (open) the field with its list.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Done {
    pub(crate) lead: Lead,
    pub(crate) text: String,
    /// Draw the lead headline in primary ink (`Sending to …`, `Sent to …`).
    pub(crate) strong_text: bool,
    pub(crate) why: Option<String>,
    /// It can still be taken back: the Undo chip shows.
    pub(crate) undo: bool,
    /// When Undo goes, on the flow's clock: the chip's ring drains to it.
    /// `None` while Undo waits on the router with no window to count.
    pub(crate) countdown: Option<f64>,
    /// How long the whole window is: the ring's full outline.
    pub(crate) window: f64,
    /// The pointer holds the countdown: how long it had left. The ring
    /// stands still until the pointer leaves.
    pub(crate) held: Option<f64>,
    /// Unified split destination chip (`[→ ACME ⌄]` or `[⏱ ACME ⌄]`).
    pub(crate) split: Option<SplitChip>,
    /// Post-send `Always…` chip: `Some(false)` quiet, `Some(true)` lit while open.
    pub(crate) always_button: Option<bool>,
    /// Open inline `Always…` rule configurator under the capsule.
    pub(crate) always_popover: Option<AlwaysConfig>,
    /// The Send to… chip's label.
    pub(crate) ask: Option<String>,
    /// The capture shortcut opens the search from here: its keycaps sit
    /// on the chip ("Search ⌥⇧S").
    pub(crate) ask_keys: bool,
    /// Draw `ask` as a filled pill button (Allow, Restart Hex, Try again)
    /// rather than plain text.
    pub(crate) ask_button: bool,
    /// Open: what's typed into the field, and the list under it.
    pub(crate) open: Option<(TextEdit, List)>,
    pub(crate) inspect: bool,
    pub(crate) paste: bool,
    /// About no capture (the permission helper): its glyph never gives
    /// way to an earlier capture's frame.
    pub(crate) no_frame: bool,
}

impl Done {
    /// On an ordinary result its preview doubles as Inspect. The explicit
    /// Inspect icon stays on outcomes whose title describes something else.
    pub(super) fn inspect_preview(&self) -> bool {
        self.inspect && self.paste && self.text == annotation()
    }
    pub(crate) fn plain(lead: Lead, text: impl Into<String>) -> Self {
        Self {
            lead,
            text: text.into(),
            strong_text: false,
            why: None,
            undo: false,
            countdown: None,
            window: undo_s(),
            held: None,
            split: None,
            always_button: None,
            always_popover: None,
            ask: None,
            ask_keys: false,
            ask_button: false,
            open: None,
            inspect: false,
            paste: false,
            no_frame: false,
        }
    }
}

/// What the capsule draws.
#[expect(
    clippy::large_enum_variant,
    reason = "a few live at a time, and the finished capsule is most of what's drawn"
)]
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Pres {
    Hidden,
    /// `phone`: an iPhone is cabled, so it has a chip.
    Selecting {
        mode: Mode,
        phone: bool,
    },
    /// `discarding`: its ✕ was pressed, and it asks before discarding.
    /// `pen`: the drawing pen beside the timer.
    Recording {
        chips: bool,
        phone: bool,
        discarding: bool,
        pen: Pen,
    },
    Processing,
    Done(Done),
}

impl Pres {
    pub(crate) fn phase(&self) -> &'static str {
        match self {
            Pres::Hidden => "hidden",
            Pres::Selecting { .. } => "selecting",
            Pres::Recording { .. } => "recording",
            Pres::Processing => "processing",
            Pres::Done(_) => "done",
        }
    }
}

/// The recording capsule's pen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Pen {
    /// Off, On, or Hidden (Screenshots clip).
    Off,
    On,
    Hidden,
}

#[derive(Clone, Debug, PartialEq)]
enum Phase {
    Hidden,
    /// A written capture was dismissed or its hold expired; late routing or
    /// delivery news for it leaves the capsule closed until the next stage.
    Dismissed,
    Selecting(Mode),
    /// `discard_until`: the ✕ asks "Discard?" until then (Escape never
    /// ends a recording, so discarding takes two clicks).
    Recording {
        chips_until: Option<f64>,
        discard_until: Option<f64>,
    },
    Processing,
    /// Written, with no word from the router (yet).
    Saved {
        at: f64,
    },
    Routed(Routed),
    /// Sent elsewhere from the list, or a rule saved.
    Sent(Sent),
    Queued {
        to: String,
        session: Option<String>,
        why: String,
        at: f64,
        back: Option<Route>,
    },
    /// Taken back with nowhere else to offer.
    TakenBack {
        at: f64,
    },
    /// Dismissed after a take-back: the bundle stays, sent nowhere.
    Kept {
        at: f64,
    },
    TooLate {
        to: String,
        at: f64,
    },
    Failed {
        at: f64,
        what: Failure,
        why: Option<String>,
    },
    /// The permission helper: a capture needs `need`, and its grant returns
    /// to `asked_by`.
    Permission {
        need: CaptureNeed,
        grant: Grant,
        at: f64,
        asked_by: AskedBy,
    },
}

#[derive(Clone, Debug, PartialEq)]
struct Routed {
    route: Route,
    /// When the rule sent it, for its Undo window.
    at: f64,
    open: Option<Open>,
    /// An Undo answered: it stays, offering the list again, until a pick
    /// or a dismissal, and never leaves by itself.
    taken_back: bool,
    /// The Undo came too late: this session already has it, and a pick
    /// sends a copy elsewhere.
    already_with: Option<String>,
    /// The session the send was taken back from. The list opens as the
    /// Undo is asked for, so a "too late" answer can still name it.
    taken_from: Option<Dest>,
    /// A rule's send went: the router said so, so it sounds Sent.
    delivered: bool,
    /// A rule's send is being posted: past stopping, so Undo is gone.
    sending: bool,
    /// Opened from a queued send via `⌄` to redirect or cancel.
    queued: bool,
    /// The `Always…` configurator opened on a Jev or last-pick auto-send:
    /// the send waits while Kit picks the rule's scope.
    always: Option<AlwaysConfig>,
    /// A rule saved from that configurator: it says so, and the send goes on.
    rule_saved: bool,
}

impl Routed {
    /// Compact finished capsule with reachable destinations still awaiting a
    /// send (`Copied [→ ACME ⌄]`, `Annotation copied [Send to…]`, or folded
    /// `Taken back [Send to…]`): pressing the capture shortcut opens search.
    pub(super) fn compact_searchable(&self) -> bool {
        self.open.is_none()
            && !self.sending
            && !self.delivered
            && self.already_with.is_none()
            && !matches!(
                self.route,
                Route::Rule { .. } | Route::ResolvingRule { .. } | Route::Unreachable { .. }
            )
            && sections(&self.route) != (&[][..], &[][..])
    }
}

#[derive(Clone, Debug, PartialEq)]
struct Open {
    query: Box<TextEdit>,
    selected: usize,
    /// Searching every session (Send to…): the field
    /// takes typing. Otherwise it's the suggestions a capture opens with.
    typing: bool,
    /// The search opened over the suggestions: Escape and a click away go
    /// back to them.
    back: bool,
    /// Shift is down: a pick also saves a rule.
    shift: bool,
    /// The row the pointer moved onto, until it leaves the row, a key
    /// moves the highlight, or the rows change under it.
    pointed: Option<usize>,
    /// Labs › Arrow keys pick a session opened these suggestions: the
    /// arrows move a highlight over them, Return sends it, Escape folds.
    arrows: bool,
}

impl Open {
    fn suggesting() -> Self {
        Self {
            query: Box::default(),
            selected: 0,
            typing: false,
            back: false,
            shift: false,
            pointed: None,
            arrows: false,
        }
    }

    /// The suggestions a capture opens with under Labs › Arrow keys pick a
    /// session, the best one highlighted.
    fn arrows() -> Self {
        Self {
            arrows: true,
            ..Self::suggesting()
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
struct Sent {
    to: String,
    /// The session id it went to, so taking it back moves that session,
    /// not one sharing its title, to the end of the list.
    session: String,
    /// Full project directory of the destination session, when known.
    directory: Option<String>,
    rule_saved: bool,
    /// Rule was saved from the post-send `Always…` popover (vs Shift-click).
    saved_from_popover: bool,
    at: f64,
    /// The route it was picked from, offered again when the send is taken
    /// back.
    back: Option<Route>,
    /// The capsule's own pick, which the router can take back for
    /// [`undo_s`]. A queued send that went on a retry can't be.
    undoable: bool,
    /// Match scope available for the post-send `Always…` configurator when
    /// no rule was already saved.
    rule_match: Option<RuleMatch>,
    /// Open inline `Always…` configurator state.
    always: Option<AlwaysConfig>,
}

impl Sent {
    fn picked(
        dest: &Dest,
        rule_saved: bool,
        at: f64,
        back: Option<Route>,
        rule_match: Option<RuleMatch>,
    ) -> Self {
        Self {
            to: dest.name.clone(),
            session: dest.session.clone(),
            directory: dest.directory.clone(),
            rule_saved,
            saved_from_popover: false,
            at,
            back,
            undoable: true,
            rule_match,
            always: None,
        }
    }

    fn from(&self) -> Dest {
        Dest::new(self.to.clone(), "")
            .session(self.session.clone())
            .directory(self.directory.clone())
    }
}

/// What the pointer moving on the capsule changed.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct Moved {
    /// The keys the capsule takes from Hex's tap.
    pub(crate) keys: bool,
    /// A countdown started or stopped holding: the ring stands still.
    pub(crate) held: bool,
    /// What the host should do ([`Action::Hold`] for a rule's send).
    pub(crate) actions: Vec<Action>,
}

/// An Undo countdown the pointer holds: since when, and the window's end
/// as it stood.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Pause {
    since: f64,
    end: f64,
    /// A rule's: the router holds its send too.
    router: bool,
}

/// Tracks an `Action::Undo` sent to the router until `Input::Undone` arrives
/// or [`UNDO_REPLY_TIMEOUT_S`] elapses.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Undo {
    #[default]
    Idle,
    /// An Undo was asked for at `at` and the router has not answered yet:
    /// late news of the send it takes back changes nothing.
    InFlight { at: f64 },
    /// A pick came at `at` while that Undo was unanswered: the router answers
    /// the earlier Undo first, so the next `Undone` and news for another
    /// session belong to the earlier send and leave the pick standing.
    Superseded { at: f64 },
}

impl Undo {
    fn deadline(self) -> Option<f64> {
        match self {
            Self::Idle => None,
            Self::InFlight { at } | Self::Superseded { at } => Some(at + UNDO_REPLY_TIMEOUT_S),
        }
    }

    fn expire(&mut self, now: f64) -> bool {
        if self.deadline().is_some_and(|due| now >= due) {
            *self = Self::Idle;
            true
        } else {
            false
        }
    }
}

/// The capsule's state machine.
#[derive(Clone, Debug)]
pub(crate) struct Flow {
    phase: Phase,
    written: Option<(std::path::PathBuf, bool)>,
    /// The pointer is on the capsule.
    hovered: bool,
    /// The pointer moved on the capsule since its suggestions last
    /// changed: typing over them searches. Being on it isn't enough, since
    /// a list that opens or grows under a resting pointer is hovered too,
    /// while Kit may still be typing in the app in front.
    aimed: bool,
    /// The pointer moved on the capsule since it came on, or since the
    /// capture's newest stage or answer: only then does it hold a
    /// countdown. A capsule that turns into a countdown under a resting
    /// pointer (the one that just clicked ■ to stop) is hovered too, but
    /// nobody is reading it, so its countdown runs.
    touched: bool,
    /// The pointer holds the Undo countdown: nothing sends or expires
    /// until it leaves.
    pause: Option<Pause>,
    /// No finished capsule leaves before this: a fold or the pointer's
    /// leaving gives it a moment more.
    hold_floor: f64,
    /// An iPhone is cabled.
    phone: bool,
    /// Sounds due, in order, for the host to play.
    cues: Vec<Cue>,
    /// The capture shown has no words.
    silent: bool,
    /// The capture shown isn't on the clipboard: its copy failed.
    uncopied: bool,
    /// In-flight router Undo tracking.
    undo: Undo,
    /// A guess opens its suggestions under the finished capsule (the Mac).
    /// On Linux the capsule shows Paste first and Send to… waits for a
    /// click, so Dax can paste again without a list in the way.
    suggest_on_route: bool,
    /// The capture shortcut presses Paste while it shows (Labs › Shortcut
    /// pastes a capture).
    shortcut_pastes: bool,
    /// A finished capture opens its top sessions for the arrow keys (Labs ›
    /// Arrow keys pick a session).
    arrow_suggestions: bool,
    /// A finished capsule leaves after a few seconds, not the full hold
    /// (Labs › Close the capsule sooner).
    quick_close: bool,
    /// Annotate draws now.
    drawing: bool,
    /// The active recording is a Screenshots video clip.
    clip: bool,
    /// A capture that just finished with no screen asked for the
    /// permission helper: it opens once that capture's capsule folds, and
    /// returns to what asked.
    helper_next: Option<(CaptureNeed, AskedBy)>,
    /// Structured match scope for the current capture's post-send `Always…`
    /// configurator (website subpath/host, terminal folder, or app).
    rule_match: Option<RuleMatch>,
}

impl Default for Flow {
    fn default() -> Self {
        Self::new()
    }
}

impl Flow {
    pub(crate) fn new() -> Self {
        Self {
            phase: Phase::Hidden,
            written: None,
            hovered: false,
            aimed: false,
            touched: false,
            pause: None,
            hold_floor: 0.0,
            phone: false,
            cues: Vec::new(),
            silent: false,
            uncopied: false,
            undo: Undo::Idle,
            suggest_on_route: true,
            shortcut_pastes: false,
            arrow_suggestions: false,
            quick_close: false,
            drawing: false,
            clip: false,
            helper_next: None,
            rule_match: None,
        }
    }

    /// Whether a guess opens its suggestions by itself; the Linux capsule
    /// says no (see [`Flow::suggest_on_route`]).
    pub(crate) fn suggesting_on_route(mut self, suggest: bool) -> Self {
        self.suggest_on_route = suggest;
        self
    }

    /// The sounds due since the last call.
    pub(crate) fn take_cues(&mut self) -> Vec<Cue> {
        std::mem::take(&mut self.cues)
    }

    /// The cue for moving from `before` to the current phase, if any.
    fn cue(&mut self, before: &Phase, actions: &[Action]) {
        let cue = match (before, &self.phase) {
            (Phase::Recording { .. }, Phase::Recording { .. }) => None,
            (_, Phase::Recording { .. }) => Some(Cue::Start),
            (Phase::Recording { .. }, Phase::Processing) => Some(Cue::Stop),
            (Phase::Failed { .. }, Phase::Failed { .. }) => None,
            (_, Phase::Failed { .. }) => Some(Cue::Failed),
            (Phase::TakenBack { .. }, Phase::TakenBack { .. }) => None,
            (_, Phase::TakenBack { .. }) => Some(Cue::TakenBack),
            (Phase::Sent(_), Phase::Sent(_)) => None,
            (_, Phase::Sent(_)) => Some(Cue::Sent),
            (
                Phase::Routed(Routed {
                    taken_back: true, ..
                }),
                _,
            ) => None,
            (
                _,
                Phase::Routed(Routed {
                    taken_back: true,
                    already_with: None,
                    ..
                }),
            ) => Some(Cue::TakenBack),
            (Phase::Recording { .. } | Phase::Selecting(_), Phase::Hidden)
                if actions.contains(&Action::Cancel) =>
            {
                Some(Cue::Discarded)
            }
            _ => None,
        };
        self.cues.extend(cue);
    }

    /// The pointer came onto the capsule or left it. Moving on it, an Undo
    /// countdown holds (and the router holds a rule's send with it).
    pub(crate) fn hover(&mut self, on: bool, now: f64) -> Vec<Action> {
        let was = self.hovered;
        self.hovered = on;
        if !on {
            self.aimed = false;
            self.touched = false;
            self.hold_floor = self.hold_floor.max(now + CHIPS_LINGER_S);
        } else if !was {
            // Rune queues a move before the hover that ends it: entering the
            // capsule in one move arrives with `hovered` still false, so the
            // move alone never touched it. Coming onto it is the move.
            self.touched = true;
            self.aimed = true;
        }
        if let (
            false,
            Phase::Recording {
                chips_until,
                discard_until,
            },
        ) = (on, &mut self.phase)
        {
            if let Some(until) = chips_until {
                *until = until.max(now + CHIPS_LINGER_S);
            }
            if let Some(until) = discard_until {
                *until = until.max(now + DISCARD_LINGER_S);
            }
        }
        self.hold_countdown(now)
    }

    /// The pointer moved on the capsule: it may change the keys the
    /// capsule takes, and it holds a countdown under it.
    pub(crate) fn pointer_moved(&mut self, now: f64) -> Moved {
        let (keys, pause) = (self.keys(), self.pause);
        self.aimed = self.hovered;
        self.touched = self.hovered;
        let actions = self.hold_countdown(now);
        Moved {
            keys: self.keys() != keys,
            held: self.pause != pause,
            actions,
        }
    }

    /// The pointer moved on the open list's `row` (`on`), or left it. The
    /// row it is on is where a Shift pick goes; in the search the highlight
    /// follows it too, as in a menu, and the arrow keys go on from there.
    /// True when that changes what the capsule draws.
    pub(crate) fn point(&mut self, row: usize, on: bool) -> bool {
        let Phase::Routed(Routed {
            route,
            open: Some(open),
            ..
        }) = &mut self.phase
        else {
            return false;
        };
        let before = (open.pointed, open.selected);
        if on {
            if row >= list(route, open).rows().count() {
                return false;
            }
            open.pointed = Some(row);
            if open.typing {
                open.selected = row;
            }
        } else if open.pointed == Some(row) {
            open.pointed = None;
        }
        (open.pointed, open.selected) != before
    }

    pub(crate) fn input(&mut self, input: Input, now: f64) -> Vec<Action> {
        if input == Input::Record && self.shortcut_pastes_now() {
            return self.click(super::surface::Id::Paste, now);
        }
        let input = match input {
            Input::Written { bundle, routing } => {
                self.written = Some((bundle, routing));
                Input::Stage(Stage::Done)
            }
            Input::Stage(_) => {
                self.written = None;
                input
            }
            input => input,
        };
        // A new capture or a new answer may change the list under a resting
        // pointer: it has to move again before typing searches.
        if matches!(
            input,
            Input::Stage(_) | Input::Routed(_) | Input::Refined(_) | Input::Undone(_)
        ) {
            self.aimed = false;
        }
        // A new stage or answer is a new countdown under a resting pointer:
        // it holds only once the pointer moves. A refinement changes nothing
        // under the pointer, but off it the countdown is never touched.
        if matches!(input, Input::Stage(_) | Input::Routed(_))
            || (matches!(input, Input::Refined(_)) && !self.hovered)
        {
            self.touched = false;
        }
        let before = self.phase.clone();
        let pointed = self.pointed();
        let actions = self.step(input, now);
        // Another session under a resting pointer: it has to move to
        // point again.
        if self.pointed() != pointed
            && let Phase::Routed(Routed {
                open: Some(open), ..
            }) = &mut self.phase
        {
            open.pointed = None;
        }
        self.cue(&before, &actions);
        self.track_undo(&actions, now);
        let mut actions = actions;
        actions.extend(self.hold_countdown(now));
        actions
    }

    /// The session of the open list's row under the pointer.
    fn pointed(&self) -> Option<String> {
        let Phase::Routed(Routed {
            route,
            open: Some(open),
            ..
        }) = &self.phase
        else {
            return None;
        };
        let row = open.pointed?;
        list(route, open)
            .rows()
            .nth(row)
            .map(|dest| dest.session.clone())
    }

    /// Follows an Undo until the router answers it or times out.
    fn track_undo(&mut self, actions: &[Action], now: f64) {
        if actions
            .iter()
            .any(|action| matches!(action, Action::Undo { .. }))
        {
            self.undo = Undo::InFlight { at: now };
        }
        // A pick while an Undo is unanswered: the router answers the Undo
        // first, then sends the pick, so news of the pick counts.
        if matches!(self.undo, Undo::InFlight { .. })
            && actions
                .iter()
                .any(|action| matches!(action, Action::Send { .. }))
        {
            self.undo = Undo::Superseded { at: now };
        }
        if !matches!(
            self.phase,
            Phase::Routed(_) | Phase::Sent(_) | Phase::TakenBack { .. }
        ) {
            self.undo = Undo::Idle;
        }
    }

    /// Runs what time decides: the chips closing, the Undo window ending,
    /// the finished capsule leaving, and an unanswered Undo expiring.
    /// True when one was due.
    pub(crate) fn tick(&mut self, now: f64) -> bool {
        let undo_expired = self.undo.expire(now);
        match &mut self.phase {
            Phase::Recording {
                chips_until,
                discard_until,
            } => {
                let mut due = undo_expired;
                for until in [chips_until, discard_until] {
                    if !self.hovered && until.is_some_and(|t| now >= t) {
                        *until = None;
                        due = true;
                    }
                }
                due
            }
            phase => {
                let was_permission = matches!(phase, Phase::Permission { .. });
                let due = !self.hovered
                    && hold_until(phase, self.quick_close)
                        .is_some_and(|at| now >= at.max(self.hold_floor));
                if due {
                    self.undo = Undo::Idle;
                    self.phase = if let Some((need, asked_by)) = self.helper_next.take() {
                        Phase::Permission {
                            need,
                            grant: Grant::Off,
                            at: now,
                            asked_by,
                        }
                    } else if was_permission {
                        Phase::Hidden
                    } else {
                        Phase::Dismissed
                    };
                }
                due || undo_expired
            }
        }
    }

    /// A folded list leaves the capsule up a brief moment more, not
    /// at once.
    fn fold_hold(&mut self, now: f64) {
        self.hold_floor = self.hold_floor.max(now + tuning::get().brief_hold_s);
    }

    /// When `tick` next has something to do.
    pub(crate) fn next_due(&self, now: f64) -> Option<f64> {
        // The Undo chip leaves when the window ends; its ring drains
        // without a tick.
        let undo_at = |at: f64| {
            let end = at + undo_s();
            (end > now).then_some(end)
        };
        let due = match &self.phase {
            Phase::Recording {
                chips_until,
                discard_until,
            } => [*chips_until, *discard_until]
                .into_iter()
                .flatten()
                .min_by(f64::total_cmp)
                .filter(|_| !self.hovered),
            // A held countdown ends only once the pointer leaves.
            _ if self.pause.is_some() => None,
            // The `Always…` configurator holds its send until it closes.
            Phase::Routed(routed) if routed.always.is_some() => None,
            Phase::Routed(Routed {
                route: Route::Rule { .. },
                at,
                delivered: false,
                sending: false,
                ..
            }) => {
                let end = at + send_hold_s();
                (end > now).then_some(end)
            }
            // A rule's send went: Undo fades at the end of its own window,
            // a full undo_s() after the router acknowledged it.
            Phase::Routed(Routed {
                route: Route::Rule { .. },
                at,
                delivered: true,
                ..
            }) => undo_at(*at),
            Phase::Sent(sent) if sent.always.is_some() => None,
            Phase::Sent(sent) if sent.undoable => undo_at(sent.at),
            _ => None,
        };
        let hold = hold_until(&self.phase, self.quick_close)
            .map(|at| at.max(self.hold_floor))
            .filter(|_| !self.hovered);
        let undo_reply = self.undo.deadline().filter(|&at| at > now);
        [due, hold, undo_reply]
            .into_iter()
            .flatten()
            .min_by(f64::total_cmp)
    }

    /// What the capsule draws at `now`.
    pub(crate) fn pres(&self, now: f64) -> Pres {
        let mut pres = self.pres_of(now);
        if let Pres::Done(done) = &mut pres {
            done.paste = self.paste_bundle().is_some();
        }
        if let (Pres::Done(done), Some(pause)) = (&mut pres, self.pause)
            && done.countdown == Some(pause.end)
        {
            done.held = Some(pause.end - pause.since);
        }
        // A copy that failed never reads as one that worked, and never offers
        // Paste (which needs the clipboard that just failed).
        if let Pres::Done(done) = &mut pres
            && self.uncopied
            && done.lead == Lead::Check
            && (done.text == annotation()
                || done.text == tr("Copied")
                || (done.text.is_empty() && done.why.is_none()))
        {
            done.lead = Lead::Warning;
            done.text = tr("Couldn't copy").into();
            if done.split.is_none() && done.ask.is_none() && self.written.is_some() {
                done.ask = Some(tr("Try again").into());
                done.ask_button = true;
            }
        }
        // Scrawl's "No speech": a capture with no words still copies.
        if let Pres::Done(done) = &mut pres
            && self.silent
            && (done.text.is_empty() || done.text == annotation() || done.text == tr("Copied"))
            && done.why.is_none()
        {
            done.why = Some(tr("no speech").into());
        }
        pres
    }

    fn pres_of(&self, now: f64) -> Pres {
        let now = self.clock(now);
        let undo_left = |at: f64| now - at < undo_s();
        match &self.phase {
            Phase::Hidden | Phase::Dismissed => Pres::Hidden,
            Phase::Selecting(mode) => Pres::Selecting {
                mode: *mode,
                phone: self.phone,
            },
            Phase::Recording {
                chips_until,
                discard_until,
            } => {
                let discarding = discard_until.is_some_and(|t| self.hovered || now < t);
                let pen = match (self.clip, self.drawing) {
                    (true, _) => Pen::Hidden,
                    (false, true) => Pen::On,
                    (false, false) => Pen::Off,
                };
                Pres::Recording {
                    chips: !discarding && chips_until.is_some_and(|t| self.hovered || now < t),
                    phone: self.phone,
                    discarding,
                    pen,
                }
            }
            Phase::Processing => Pres::Processing,
            Phase::Saved { .. }
                if self.written.as_ref().is_some_and(|(_, routing)| *routing) && !self.uncopied =>
            {
                Pres::Done(Done::plain(Lead::Check, tr("Looking for sessions…")))
            }
            Phase::Saved { .. } => Pres::Done(Done {
                inspect: true,
                ..Done::plain(Lead::Check, annotation())
            }),
            Phase::Failed { what, why, .. } => Pres::Done(Done {
                why: why.clone(),
                ..Done::plain(
                    Lead::Warning,
                    match what {
                        Failure::Start => tr("Couldn't start").to_owned(),
                        Failure::Save => tr("Couldn't save").to_owned(),
                        Failure::Send(to) => tr_fill("Couldn't send to {}", &short(to)),
                    },
                )
            }),
            Phase::Permission {
                need,
                grant,
                asked_by,
                ..
            } => Pres::Done(permission_done_for(*need, *grant, *asked_by)),
            Phase::TakenBack { .. } => Pres::Done(Done::plain(Lead::Check, tr("Taken back"))),
            Phase::Kept { .. } => Pres::Done(Done::plain(Lead::Check, tr("Kept"))),
            Phase::TooLate { to, .. } => Pres::Done(Done {
                inspect: true,
                ..Done::plain(Lead::Check, already_sent_to(to))
            }),
            Phase::Queued { to, why, .. } => Pres::Done(Done {
                split: Some(SplitChip::queued(short(to), why.clone())),
                ..Done::plain(Lead::Check, tr("Queued"))
            }),
            // A pick went at once: strong headline, optional `Always…` button
            // when no rule was saved yet, and Undo with its ring.
            Phase::Sent(sent) => {
                let open = sent.always.is_some();
                let undo = sent.undoable && (open || undo_left(sent.at));
                let countdown =
                    (sent.undoable && !open && undo_left(sent.at)).then(|| sent.at + undo_s());
                let why = if sent.rule_saved {
                    Some(
                        if sent.saved_from_popover {
                            tr("Rule saved")
                        } else {
                            tr("always")
                        }
                        .into(),
                    )
                } else {
                    None
                };
                let always_button = (!sent.rule_saved && sent.rule_match.is_some()).then_some(open);
                Pres::Done(Done {
                    strong_text: true,
                    why,
                    undo,
                    countdown,
                    always_button,
                    always_popover: sent.always.clone(),
                    inspect: !undo && always_button.is_none(),
                    ..Done::plain(Lead::Check, sent_to(&sent.to))
                })
            }
            Phase::Routed(routed) => Pres::Done(routed_done(routed, self.rule_match.as_ref(), now)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn guess() -> Route {
        Route::Guess {
            suggested: vec![
                Dest::new("SEER", "same page"),
                Dest::new("HEX", "last sent"),
            ],
            recent: vec![Dest::new("HOME", "yesterday")],
            site: Some("example.com".into()),
        }
    }

    /// Shaped like the router's answer: a saved rule names no runner-up,
    /// so it suggests only its own session, and the recent ones leave it
    /// out.
    fn rule() -> Route {
        let to = Dest::new("SEER", "sent · rule");
        Route::Rule {
            to: to.clone(),
            suggested: vec![to],
            recent: vec![Dest::new("HOME", "yesterday")],
            site: Some("example.com".into()),
            by: AutoSendBy::Rule,
        }
    }

    fn done(flow: &Flow, now: f64) -> Done {
        match flow.pres(now) {
            Pres::Done(done) => done,
            other => panic!("not done: {other:?}"),
        }
    }

    /// A send OpenCode didn't take says why, not that the session was
    /// unreachable ("couldn't reach SEER" read as "cannot find session").
    #[test]
    fn a_queued_send_says_why_it_didnt_go() {
        let mut flow = Flow::new();
        flow.input(Input::Stage(Stage::Done), 0.0);
        flow.input(
            Input::Delivered(Delivered::Queued {
                to: "SEER".into(),
                why: "OpenCode can't see files".into(),
            }),
            0.5,
        );
        let shown = done(&flow, 0.5);
        assert_eq!(shown.text, "Queued");
        assert_eq!(
            shown.split,
            Some(SplitChip::queued(
                "SEER".into(),
                "OpenCode can't see files".into()
            ))
        );
    }

    #[test]
    fn a_ready_title_never_masks_pending_or_delivery_status() {
        let mut flow = Flow::new();
        flow.input(
            Input::Written {
                bundle: "sample.scrawl".into(),
                routing: true,
            },
            0.0,
        );
        assert_eq!(done(&flow, 0.0).text, "Looking for sessions…");
        for (input, title, paste) in [
            (Input::Routed(guess()), "Copied", false),
            (Input::Sending, "Sending…", false),
            (Input::Settled, "Sent", false),
        ] {
            flow.input(input, 1.0);
            let shown = done(&flow, 1.0);
            assert_eq!((shown.text.as_str(), shown.paste), (title, paste));
        }
    }

    #[test]
    fn paste_only_hands_off_the_shown_written_annotation_once() {
        use super::super::surface::Id;
        let mut flow = Flow::new();
        assert!(flow.click(Id::Paste, 0.0).is_empty());
        for routing in [false, true] {
            flow.input(
                Input::Written {
                    bundle: "shown.scrawl".into(),
                    routing,
                },
                1.0,
            );
            if routing {
                assert!(!done(&flow, 1.0).paste, "a rule may still be found");
                flow.input(Input::Routed(Route::Nothing { recent: Vec::new() }), 1.1);
                flow.input(Input::Shift(true), 1.2);
            }
            assert!(done(&flow, 1.3).paste);
            assert_eq!(
                flow.click(Id::Paste, 1.3),
                [Action::Paste("shown.scrawl".into())]
            );
            assert!(flow.click(Id::Paste, 1.4).is_empty());
        }
        flow.input(
            Input::Written {
                bundle: "ruled.scrawl".into(),
                routing: true,
            },
            2.0,
        );
        flow.input(Input::Routed(rule()), 2.1);
        assert!(!done(&flow, 2.1).paste);
        assert!(flow.click(Id::Paste, 2.2).is_empty());
    }

    #[test]
    fn the_capsule_takes_only_the_keys_its_state_needs() {
        use crate::capture_host::CapsuleKeys;
        let mut flow = Flow::new();
        flow.input(Input::Stage(Stage::Recording), 0.0);
        assert_eq!(flow.keys(), None);
        flow.click(super::super::surface::Id::Source, 0.5);
        flow.click(super::super::surface::Id::Mode(Mode::Window), 1.0);
        assert_eq!(flow.keys(), Some(CapsuleKeys::Picker));

        flow.input(Input::Routed(rule()), 2.0);
        assert_eq!(flow.keys(), None);
        flow.input(Input::OpenList, 9.0);
        assert_eq!(flow.keys(), Some(CapsuleKeys::List));
        use crate::capture_host::{EditKey, TextStep};
        flow.input(Input::Type("ho".into()), 9.1);
        flow.input(Input::Type("x".into()), 9.2);
        flow.input(Input::Edit(EditKey::Backspace(TextStep::Char)), 9.3);
        assert_eq!(done(&flow, 9.3).open.unwrap().0.text, "ho");
        flow.input(Input::SendRow(0), 9.4);
        assert_eq!(flow.keys(), None, "a send takes no keys: Undo is a click");

        flow.input(Input::Stage(Stage::Done), 20.0);
        assert_eq!(flow.keys(), None);
    }

    /// The search's field is a `TextEdit` fed by Hex's tap: typing inserts
    /// at the caret, Backspace takes one character (not one byte) back,
    /// and the caret follows the text.
    #[test]
    fn the_search_field_edits_at_its_caret() {
        use crate::capture_host::{EditKey, TextStep};
        let mut flow = Flow::new();
        flow.input(Input::Stage(Stage::Recording), 0.0);
        flow.input(Input::Routed(guess()), 2.0);
        flow.input(Input::OpenList, 9.0);
        let field = |flow: &Flow| done(flow, 9.5).open.unwrap().0;
        let selected = |flow: &Flow| done(flow, 9.5).open.unwrap().1.selected;
        assert_eq!(field(&flow).text, "");
        assert!(field(&flow).focused, "opening search focuses its field");

        flow.input(Input::Type("hé".into()), 9.1);
        flow.input(Input::Type("x".into()), 9.2);
        let typed = field(&flow);
        assert_eq!(typed.text, "héx");
        assert_eq!(typed.range(), (4, 4), "the caret sits after what's typed");

        // Moving the caret keeps the highlighted session row; typing or
        // deleting text resets the highlight to the top match.
        flow.input(Input::Type("".into()), 9.21);
        flow.input(Input::Edit(EditKey::SelectAll), 9.22);
        assert_eq!(field(&flow).range(), (0, 4));
        flow.input(Input::Type("se er".into()), 9.23);
        assert_eq!(field(&flow).text, "se er");
        flow.input(Input::Edit(EditKey::Backspace(TextStep::Word)), 9.24);
        assert_eq!(field(&flow).text, "se ");
        flow.input(Input::Edit(EditKey::Backspace(TextStep::Line)), 9.25);
        assert_eq!(field(&flow).text, "");

        flow.input(Input::Move(1), 9.26);
        assert_eq!(selected(&flow), 1);
        flow.input(Input::Type("hx".into()), 9.27);
        assert_eq!(
            selected(&flow),
            0,
            "typing resets row selection to top match"
        );
        flow.input(Input::Edit(EditKey::Backspace(TextStep::Line)), 9.28);
        flow.input(Input::Type("e".into()), 9.29);
        // Move caret without changing text while multiple sessions match ("SEER", "HEX", "HOME").
        flow.input(Input::Move(1), 9.30);
        assert_eq!(selected(&flow), 1);
        flow.input(
            Input::Edit(EditKey::Left {
                step: TextStep::Char,
                shift: false,
            }),
            9.31,
        );
        assert_eq!(field(&flow).range(), (0, 0));
        assert_eq!(
            selected(&flow),
            1,
            "pure caret movement preserves Up/Down row highlight"
        );
        flow.input(Input::Type("s".into()), 9.32);
        assert_eq!(field(&flow).text, "se");
        assert_eq!(field(&flow).range(), (1, 1));
        flow.input(Input::Edit(EditKey::Delete(TextStep::Char)), 9.33);
        assert_eq!(field(&flow).text, "s");
        flow.input(Input::Edit(EditKey::Backspace(TextStep::Char)), 9.34);
        flow.input(Input::Edit(EditKey::Backspace(TextStep::Char)), 9.35);
        assert_eq!(
            field(&flow).text,
            "",
            "Backspace on an empty field does nothing"
        );
        assert_eq!(field(&flow).range(), (0, 0));
    }

    #[test]
    fn a_recording_that_leaves_unseen_hides_the_capsule_but_not_the_picker() {
        let mut flow = Flow::new();
        flow.input(Input::Stage(Stage::Recording), 0.0);
        flow.input(Input::Gone, 1.0);
        assert_eq!(flow.pres(1.0), Pres::Hidden);

        flow.input(Input::Stage(Stage::Recording), 2.0);
        flow.click(super::super::surface::Id::Source, 2.1);
        flow.click(super::super::surface::Id::Mode(Mode::Area), 2.5);
        flow.input(Input::Gone, 2.6);
        assert!(matches!(flow.pres(2.6), Pres::Selecting { .. }));
    }

    #[test]
    fn stages_walk_the_capsule_through_a_capture() {
        let mut flow = Flow::new();
        flow.input(Input::Stage(Stage::Recording), 0.0);
        assert_eq!(
            flow.pres(0.0),
            Pres::Recording {
                chips: false,
                phone: false,
                discarding: false,
                pen: Pen::Off,
            }
        );
        flow.click(super::super::surface::Id::Source, 1.0);
        assert_eq!(
            flow.pres(1.0),
            Pres::Recording {
                chips: true,
                phone: false,
                discarding: false,
                pen: Pen::Off,
            }
        );
        assert!(flow.tick(1.0 + tuning::get().chips_open_s));
        assert_eq!(
            flow.pres(5.0),
            Pres::Recording {
                chips: false,
                phone: false,
                discarding: false,
                pen: Pen::Off,
            }
        );
        for stage in [Stage::Stopping, Stage::Transcribing, Stage::Writing] {
            flow.input(Input::Stage(stage), 6.0);
            assert_eq!(flow.pres(6.0), Pres::Processing);
        }
        flow.input(Input::Stage(Stage::Done), 7.0);
        assert_eq!(done(&flow, 7.0).text, annotation());
        assert!(flow.tick(7.0 + tuning::get().done_hold_s));
        assert_eq!(flow.pres(40.0), Pres::Hidden);
    }

    /// The pen lights while drawing, and a click on it asks for the pen.
    #[test]
    fn the_pen_lights_while_drawing() {
        let mut flow = Flow::new();
        flow.input(Input::Stage(Stage::Recording), 0.0);
        let pen = |flow: &Flow, now| match flow.pres(now) {
            Pres::Recording { pen, .. } => pen,
            other => panic!("{other:?}"),
        };
        assert_eq!(pen(&flow, 1.0), Pen::Off);
        flow.input(Input::Drawing(true), 4.0);
        assert_eq!(pen(&flow, 4.0), Pen::On);
        flow.input(Input::Drawing(false), 5.0);
        assert_eq!(pen(&flow, 5.0), Pen::Off);
        assert_eq!(
            flow.click(super::super::surface::Id::Pen, 6.0),
            [Action::Pen]
        );
        // A new recording starts with the pen off.
        flow.input(Input::Drawing(true), 7.0);
        flow.input(Input::Stage(Stage::Done), 8.0);
        flow.input(Input::Stage(Stage::Recording), 9.0);
        assert_eq!(pen(&flow, 9.5), Pen::Off);
    }

    #[test]
    fn chips_fold_once_seen_when_work_starts_but_never_under_the_pointer() {
        let mut flow = Flow::new();
        flow.input(Input::Stage(Stage::Recording), 0.0);
        flow.click(super::super::surface::Id::Source, 0.0);
        flow.input(Input::Worked, 0.2);
        assert!(!flow.tick(0.5), "seen for CHIPS_MIN_S first");
        assert!(flow.tick(CHIPS_MIN_S));
        assert_eq!(
            flow.pres(1.0),
            Pres::Recording {
                chips: false,
                phone: false,
                discarding: false,
                pen: Pen::Off,
            }
        );

        flow.click(super::super::surface::Id::Source, 2.0);
        flow.hover(true, 3.0);
        assert_eq!(flow.next_due(5.0), None);
        assert!(!flow.tick(2.0 + tuning::get().chips_open_s + 1.0));
        assert_eq!(
            flow.pres(7.0),
            Pres::Recording {
                chips: true,
                phone: false,
                discarding: false,
                pen: Pen::Off,
            }
        );
        flow.hover(false, 7.0);
        assert!(!flow.tick(7.0 + CHIPS_LINGER_S - 0.1));
        assert!(flow.tick(7.0 + CHIPS_LINGER_S));
    }

    #[test]
    fn the_shortcut_records_the_pickers_screen_and_a_chip_discards_the_recording() {
        use super::super::surface::Id;
        let mut flow = Flow::new();
        flow.input(Input::Stage(Stage::Recording), 0.0);
        flow.click(super::super::surface::Id::Source, 0.0);
        flow.click(Id::Mode(Mode::Window), 0.2);
        flow.click(Id::Mode(Mode::Screen), 0.3);
        assert_eq!(
            flow.input(Input::Record, 0.5),
            [Action::Record(Mode::Screen)]
        );
        flow.click(Id::Mode(Mode::Window), 0.6);
        assert_eq!(
            flow.input(Input::Record, 0.7),
            [Action::Record(Mode::Window)]
        );
        let mut flow = Flow::new();
        flow.input(Input::Stage(Stage::Recording), 0.0);
        flow.click(super::super::surface::Id::Source, 0.0);
        assert_eq!(
            flow.click(super::super::surface::Id::Mode(Mode::Window), 0.5),
            [Action::Discard]
        );
        assert_eq!(
            flow.pres(0.5),
            Pres::Selecting {
                mode: Mode::Window,
                phone: false
            }
        );
    }

    #[test]
    fn a_rule_counts_down_and_stays_cancellable_until_delivered() {
        let mut flow = Flow::new();
        flow.input(Input::Routed(rule()), 10.0);
        let at = |t| done(&flow, t).undo;
        assert!(at(10.0) && at(11.2) && at(14.5));
        assert!(at(15.0), "a delayed send is still cancellable");
        assert_eq!(done(&flow, 10.0).text, "Sending to SEER");
        assert_eq!(done(&flow, 10.0).lead, Lead::Check);
        assert_eq!(done(&flow, 10.0).ask, None, "Undo, as a pick has");
        assert_eq!(done(&flow, 15.0).ask, None, "nothing after the window");
        // Subtle muted provenance names why it auto-sends ("Rule" or "Smart");
        // the Undo chip's ring drains to the window's end.
        assert_eq!(done(&flow, 10.0).why.as_deref(), Some("Rule"));
        assert!(done(&flow, 10.0).strong_text);
        for t in [10.0, 10.0 + send_hold_s() / 2.0, 10.0 + send_hold_s() - 0.1] {
            assert_eq!(done(&flow, t).countdown, Some(10.0 + send_hold_s()));
        }
        let actions = flow.input(Input::Undo, 11.0);
        assert_eq!(actions, vec![Action::Undo { to: "SEER".into() }]);
        flow.input(Input::Undone(Undone::TakenBack), 11.4);
        assert!(
            done(&flow, 11.4).open.is_some(),
            "taken back, the list opens"
        );
        // Escape never takes a send back or closes it, in the window or
        // after it: it was never Hex's.
        for at in [1.0, 5.5] {
            let mut late = Flow::new();
            late.input(Input::Routed(rule()), 0.0);
            assert!(late.input(Input::Escape, at).is_empty());
            assert!(matches!(late.pres(at), Pres::Done(_)));
        }
        assert_eq!(flow_keys_after_send(), None);
        // Time alone takes it away once the Undo window ends.
        let mut late = Flow::new();
        late.input(Input::Routed(rule()), 0.0);
        late.input(Input::Settled, 3.0);
        // Undo keeps a full window after the router acknowledges the send.
        let leaves = 3.0 + undo_s();
        assert!(done(&late, 3.0).undo);
        assert_eq!(done(&late, 3.0).countdown, Some(leaves));
        assert!(!late.tick(leaves - 0.1));
        assert_eq!(late.next_due(3.0), Some(leaves));
        assert!(late.tick(leaves));
        assert_eq!(late.pres(leaves), Pres::Hidden);
    }

    /// A rule's ring drains over the router's own hold, and once the router
    /// acknowledges the send Undo keeps a full window to take it back (the
    /// router can still undo a send it just posted).
    #[test]
    fn a_rules_ring_is_the_routers_hold_and_undo_follows_its_send() {
        assert_eq!(send_hold_s(), crate::capture_host::SEND_HOLD.as_secs_f64());
        let mut flow = Flow::new();
        flow.input(Input::Routed(rule()), 10.0);
        let shown = done(&flow, 10.0);
        assert!(shown.undo);
        assert_eq!(shown.countdown, Some(10.0 + send_hold_s()));
        assert_eq!(shown.window, send_hold_s(), "the ring's whole outline");
        assert_eq!(flow.next_due(10.0), Some(10.0 + send_hold_s()));

        let sent_at = 10.0 + send_hold_s();
        flow.input(Input::Sending, sent_at);
        let going = done(&flow, sent_at);
        assert!(going.undo, "posting, a click still stops the send");
        assert_eq!(going.countdown, None, "nothing left for the ring to count");
        assert!(!going.inspect, "never swaps under the cursor mid-send");
        assert_eq!(
            flow.input(Input::Undo, sent_at),
            [Action::Undo { to: "SEER".into() }],
            "Undo stops a send the router is still posting"
        );

        // Once it went, Undo lives a full undo_s() from the acknowledgement,
        // so it never disappears under the pointer mid-send.
        let mut flow = Flow::new();
        flow.input(Input::Routed(rule()), 10.0);
        flow.input(Input::Sending, 11.0);
        flow.input(Input::Settled, 11.2);
        let sent = done(&flow, 11.2);
        assert!(sent.undo, "a full window after the send went");
        assert_eq!(sent.countdown, Some(11.2 + undo_s()));
        assert_eq!(sent.window, undo_s());
        assert_eq!(sent.text, "Sent to SEER");
        assert_eq!(flow.next_due(11.2), Some(11.2 + undo_s()));
        assert_eq!(
            flow.input(Input::Undo, 12.0),
            [Action::Undo { to: "SEER".into() }]
        );
        let mut stale = Flow::new();
        stale.input(Input::Routed(rule()), 10.0);
        stale.input(Input::Settled, 10.2);
        assert!(stale.input(Input::Undo, 10.2 + undo_s()).is_empty());

        // An explicit send over the suggestions opens Undo at once.
        let mut flow = Flow::new();
        flow.input(Input::Routed(guess()), 0.0);
        flow.input(Input::OpenList, 0.5);
        flow.input(Input::SendRow(0), 1.0);
        assert_eq!(done(&flow, 1.0).window, undo_s());
        assert!(done(&flow, 1.0).undo);
    }
    /// A guess refining into a rule starts the rule's hold then, not when
    /// the guess first arrived: its countdown is a full send_hold_s().
    #[test]
    fn a_guess_that_refines_into_a_rule_starts_its_hold_then() {
        let mut flow = Flow::new();
        flow.input(Input::Routed(guess()), 0.0);
        assert!(!done(&flow, 0.0).undo, "a guess sends nothing");
        flow.input(Input::Refined(rule()), 2.0);
        let refined = done(&flow, 2.0);
        assert!(refined.undo, "the refined rule can be taken back");
        assert_eq!(refined.countdown, Some(2.0 + send_hold_s()));
        assert_eq!(flow.next_due(2.0), Some(2.0 + send_hold_s()));
        // A rule refining again keeps its hold.
        flow.input(Input::Refined(rule()), 2.5);
        assert_eq!(done(&flow, 2.5).countdown, Some(2.0 + send_hold_s()));
    }

    /// A search opened over a rule's undelivered send holds it wherever the
    /// pointer is, so the router never sends behind the search.
    #[test]
    fn a_search_over_a_rules_send_holds_it_until_it_closes() {
        let mut flow = Flow::new();
        flow.input(Input::Routed(rule()), 10.0);
        assert_eq!(
            flow.input(Input::OpenList, 10.4),
            [Action::Hold(true)],
            "opening the search holds the router's send"
        );
        assert_eq!(flow.next_due(10.4), None, "it waits while the search is up");
        assert!(!flow.tick(11.9), "it never sends behind the search");
        let left = send_hold_s() - 0.4;
        let actions = flow.input(Input::Escape, 12.0);
        assert!(actions.contains(&Action::Hold(false)), "{actions:?}");
        let resumed = done(&flow, 12.0);
        assert!(resumed.undo, "the send still shows Undo");
        assert_eq!(
            resumed.countdown,
            Some(12.0 + left),
            "with what it had left"
        );
    }

    /// A pick's match scope can arrive after the pick shows: `Always…` opens
    /// on it then, as it would have at once.
    #[test]
    fn a_picks_scope_arrives_even_after_the_pick_shows() {
        let site = crate::capture_host::RuleMatch::Site {
            subpath: Some("github.com/acme/web".into()),
            host: "github.com".into(),
            default_subpath: true,
        };
        let mut flow = Flow::new();
        flow.input(Input::Routed(guess()), 0.0);
        flow.input(Input::OpenList, 0.1);
        flow.input(Input::SendRow(0), 0.2);
        assert_eq!(done(&flow, 0.2).always_button, None, "no scope yet");
        flow.input(Input::RuleMatch(Some(site.clone())), 0.3);
        assert_eq!(
            done(&flow, 0.3).always_button,
            Some(false),
            "the scope reaches the pick already shown"
        );

        // A send the router reported went learns it too, for `Always…`.
        let mut flow = Flow::new();
        flow.input(Input::RuleMatch(Some(site)), 0.0);
        flow.input(Input::Delivered(Delivered::Sent { to: "SEER".into() }), 0.1);
        let shown = done(&flow, 0.1);
        assert!(!shown.undo);
        assert_eq!(shown.always_button, Some(false));
    }
    /// The pointer moving onto the capsule holds Undo's countdown (the
    /// router holds a rule's send with it); leaving lets it go on with what
    /// it had left.
    #[test]
    fn hover_holds_the_undo_countdown_and_leaving_resumes_it() {
        let mut flow = Flow::new();
        flow.input(Input::Routed(rule()), 10.0);
        // Rune queues a move before the hover that ends it: coming onto the
        // capsule in one move is the move.
        assert_eq!(flow.hover(true, 10.25), [Action::Hold(true)]);
        assert!(flow.pointer_moved(10.25).actions.is_empty(), "already held");
        for t in [12.0, 15.0, 30.0] {
            let held = done(&flow, t);
            assert!(held.undo, "Undo never runs out under the pointer");
            assert_eq!(held.countdown, Some(10.0 + send_hold_s()));
            assert_eq!(
                held.held,
                Some(send_hold_s() - 0.25),
                "the ring stands still"
            );
        }
        assert_eq!(flow.next_due(30.0), None);
        // Two seconds held, it ends two seconds later than it would have.
        assert_eq!(flow.hover(false, 12.25), [Action::Hold(false)]);
        let going = done(&flow, 12.25);
        assert_eq!(going.countdown, Some(10.0 + send_hold_s() + 2.0));
        assert_eq!(going.held, None);
        assert_eq!(flow.next_due(12.25), Some(10.0 + send_hold_s() + 2.0));

        // A pick's window too, the capsule's alone; one let go near its
        // end keeps a second.
        let mut flow = Flow::new();
        flow.input(Input::Routed(guess()), 0.0);
        flow.input(Input::OpenList, 0.5);
        flow.input(Input::SendRow(0), 1.0);
        assert!(flow.hover(true, 1.0 + undo_s() - 0.5).is_empty(), "it went");
        let moved = flow.pointer_moved(1.0 + undo_s() - 0.5);
        assert!(
            !moved.held && moved.actions.is_empty(),
            "the hover already held it: {moved:?}"
        );
        assert!(done(&flow, 20.0).undo);
        assert!(flow.hover(false, 20.0).is_empty());
        assert_eq!(done(&flow, 20.0).countdown, Some(20.0 + RESUME_LEFT_S));
        assert!(done(&flow, 20.0 + RESUME_LEFT_S - 0.01).undo);
        assert!(!done(&flow, 20.0 + RESUME_LEFT_S).undo);

        // An Undo while it's held still counts and lets the router go.
        let mut flow = Flow::new();
        flow.input(Input::Routed(rule()), 1.0);
        assert_eq!(flow.hover(true, 1.0), [Action::Hold(true)]);
        assert_eq!(done(&flow, 9.0).held, Some(send_hold_s()));
        let actions = flow.input(Input::Undo, 9.0);
        assert_eq!(actions.first(), Some(&Action::Undo { to: "SEER".into() }));
        assert!(actions.contains(&Action::Hold(false)), "{actions:?}");
    }

    /// The pointer that clicked ■ rests on the capsule while it finishes:
    /// the rule's countdown it turns into still runs and sends on time
    /// rather than standing still until the pointer leaves. Moving on it is
    /// what holds the countdown.
    #[test]
    fn a_rules_countdown_under_the_pointer_that_stopped_it_runs() {
        use super::super::surface::Id;
        let mut flow = Flow::new();
        flow.input(Input::Stage(Stage::Recording), 0.0);
        flow.hover(true, 280.0);
        flow.pointer_moved(280.0);
        assert_eq!(flow.click(Id::Finish, 281.5), [Action::Finish]);
        flow.input(Input::Stage(Stage::Stopping), 281.5);
        flow.input(Input::Stage(Stage::Transcribing), 281.5);
        flow.input(
            Input::Written {
                bundle: "long.scrawl".into(),
                routing: true,
            },
            283.8,
        );
        let actions = flow.input(Input::Routed(rule()), 283.8);
        assert!(!actions.contains(&Action::Hold(true)), "{actions:?}");
        let end = 283.8 + send_hold_s();
        let counting = done(&flow, 285.0);
        assert!(counting.undo);
        assert_eq!(counting.countdown, Some(end));
        assert_eq!(counting.held, None, "the ring drains");
        assert_eq!(flow.next_due(285.0), Some(end));

        // Moving on it holds the rest, and the router's send with it.
        let moved = flow.pointer_moved(285.0);
        assert_eq!(moved.actions, [Action::Hold(true)]);
        assert!(moved.held);
        assert_eq!(done(&flow, 290.0).held, Some(end - 285.0));
        assert!(
            flow.pointer_moved(286.0) == Moved::default(),
            "already held"
        );
    }

    /// The pointer on a finished capsule holds it; leaving gives it a moment.
    /// A click on Undo at the window's edge still counts, and folding a list
    /// gives a brief hold rather than hiding it at once.
    #[test]
    fn hover_and_folding_hold_a_finished_capsule_and_a_late_undo_counts() {
        let mut flow = Flow::new();
        flow.input(Input::Routed(rule()), 0.0);
        flow.input(Input::Settled, 3.0);
        flow.hover(true, 4.0);
        assert!(!flow.tick(undo_s() + 10.0));
        assert_eq!(flow.next_due(undo_s() + 10.0), None);
        // Let go at 20 with four seconds left on it: the capsule waits them
        // out, and the linger only adds to that.
        flow.hover(false, 20.0);
        let gone = 20.0 + (3.0 + undo_s() - 4.0);
        assert!(!flow.tick(gone - 0.1));
        assert!(flow.tick(gone));

        let mut flow = Flow::new();
        flow.input(Input::Routed(rule()), 0.0);
        assert_eq!(
            flow.input(Input::Undo, undo_s() + 0.01),
            [Action::Undo { to: "SEER".into() }]
        );

        let brief = tuning::get().brief_hold_s;
        let mut flow = Flow::new();
        flow.input(Input::Routed(rule()), 0.0);
        flow.input(Input::Settled, 3.0);
        flow.input(Input::OpenList, 4.0);
        flow.input(Input::Escape, 9.0);
        assert!(!flow.tick(9.0 + brief - 0.1));
        assert!(flow.tick(9.0 + brief));
    }

    fn flow_keys_after_send() -> Option<crate::capture_host::CapsuleKeys> {
        let mut flow = Flow::new();
        flow.input(Input::Routed(guess()), 0.0);
        flow.input(Input::OpenList, 0.5);
        flow.input(Input::SendRow(0), 1.0);
        flow.keys()
    }

    /// A pick leaves on its own when its Undo window ends, and a send
    /// that queued or came too late leaves after the brief hold.
    #[test]
    fn a_sent_capsule_hides_by_itself() {
        let mut flow = Flow::new();
        flow.input(Input::Routed(guess()), 0.0);
        flow.input(Input::OpenList, 0.5);
        flow.input(Input::SendRow(0), 1.0);
        assert!(matches!(
            flow.pres(1.0),
            Pres::Done(Done { undo: true, .. })
        ));
        assert_eq!(flow.next_due(1.0), Some(1.0 + undo_s()));
        assert!(!flow.tick(1.0 + undo_s() - 0.1));
        assert!(flow.tick(1.0 + undo_s()));
        assert_eq!(flow.pres(1.0 + undo_s()), Pres::Hidden);

        let brief = tuning::get().brief_hold_s;
        let mut queued = Flow::new();
        queued.input(
            Input::Delivered(Delivered::Queued {
                to: "SEER".into(),
                why: "will retry".into(),
            }),
            0.0,
        );
        assert!(queued.tick(brief));
        assert_eq!(queued.pres(brief), Pres::Hidden);

        let mut late = Flow::new();
        late.input(Input::Routed(rule_of_three()), 0.0);
        late.input(Input::Undo, 1.0);
        late.input(Input::Undone(Undone::TooLate), 1.2);
        late.input(Input::ClickAway, 2.0);
        assert!(late.tick(2.0 + brief));
        assert_eq!(late.pres(2.0 + brief), Pres::Hidden);
    }

    fn rule_of_three() -> Route {
        let to = Dest::new("SEER", "rule").session("ses_seer");
        Route::Rule {
            to: to.clone(),
            suggested: vec![to],
            recent: vec![
                Dest::new("HEX", "last sent").session("ses_hex"),
                Dest::new("HOME", "recent").session("ses_home"),
            ],
            site: Some("example.com".into()),
            by: AutoSendBy::Rule,
        }
    }

    fn rows(flow: &Flow, now: f64) -> Vec<String> {
        let (_, list) = done(flow, now).open.expect("the list is open");
        list.rows().map(|dest| dest.name.clone()).collect()
    }

    /// Kit's bug: an auto-send to the wrong session, taken back, must never
    /// lose the capture. However the Undo is asked for, the suggestions
    /// come back at once, before the router answers, and stay until a pick.
    #[test]
    fn rule_send_then_undo_shows_the_list_and_pick_2_sends_to_2() {
        use super::super::surface::Id;
        use crate::capture_host::CapsuleKeys;
        type Undo = fn(&mut Flow, f64) -> Vec<Action>;
        let ways: [(&str, Undo); 2] = [
            ("Undo input", |flow, now| flow.input(Input::Undo, now)),
            ("Undo chip", |flow, now| flow.click(Id::Undo, now)),
        ];
        for (how, undo) in ways {
            let mut flow = Flow::new();
            flow.input(Input::Routed(rule_of_three()), 0.0);
            assert_eq!(
                undo(&mut flow, 1.0),
                [Action::Undo { to: "SEER".into() }],
                "{how}"
            );
            // At once, the same suggestions, the wrong one last.
            assert_eq!(rows(&flow, 1.0), ["HEX", "HOME", "SEER"], "{how}");
            // 1-3 pick; Escape folds the reopened list.
            assert_eq!(
                flow.keys(),
                Some(CapsuleKeys::SuggestFold { search: false }),
                "{how}"
            );
            // The router's answer changes nothing, and nothing times out.
            flow.input(Input::Undone(Undone::TakenBack), 1.3);
            assert_eq!(rows(&flow, 1.3), ["HEX", "HOME", "SEER"], "{how}");
            assert!(flow.next_due(1.3).is_none(), "{how}");
            assert!(!flow.tick(1_000.0), "{how}");
            // Pick 2: sent to #2.
            assert_eq!(
                flow.input(Input::SendRow(1), 1_000.0),
                [Action::Send {
                    to: "ses_home".into(),
                    always: None
                }],
                "{how}"
            );
            assert_eq!(done(&flow, 1_000.0).text, "Sent to HOME", "{how}");
        }

        // Even with nothing else to offer, the list comes back with the
        // session it was taken from, so Search can still send it.
        let mut flow = Flow::new();
        let lone = Route::Rule {
            to: Dest::new("SEER", "rule"),
            suggested: Vec::new(),
            recent: Vec::new(),
            site: None,
            by: AutoSendBy::Rule,
        };
        flow.input(Input::Routed(lone), 0.0);
        flow.input(Input::Undo, 1.0);
        flow.input(Input::Undone(Undone::TakenBack), 1.2);
        assert_eq!(rows(&flow, 1.2), ["SEER"]);
        assert!(done(&flow, 1.2).open.is_some());
        assert!(flow.keys().is_some());
        assert!(!flow.tick(1_000.0), "it waits for a pick");
    }

    #[test]
    fn undoing_a_rule_send_reopens_the_list_until_a_pick() {
        use super::super::surface::Id;
        let mut flow = Flow::new();
        flow.input(Input::Routed(rule_of_three()), 0.0);
        assert_eq!(
            flow.input(Input::Undo, 1.0),
            [Action::Undo { to: "SEER".into() }]
        );
        flow.input(Input::Undone(Undone::TakenBack), 1.2);
        // The same sessions, the wrongly picked one last; nothing sent.
        assert_eq!(rows(&flow, 1.2), ["HEX", "HOME", "SEER"]);
        let (_, list) = done(&flow, 1.2).open.unwrap();
        assert_eq!(list.rows[2].why, "taken back");
        assert_eq!(list.selected, 0);
        assert_eq!(
            flow.keys(),
            Some(crate::capture_host::CapsuleKeys::SuggestFold { search: false })
        );
        // It never leaves by itself.
        assert!(flow.next_due(1.2).is_none());
        assert!(!flow.tick(1_000.0));
        assert!(done(&flow, 1_000.0).open.is_some());
        // Pick 2: sent to #2.
        assert_eq!(
            flow.input(Input::SendRow(1), 1_000.0),
            [Action::Send {
                to: "ses_home".into(),
                always: None
            }]
        );
        assert_eq!(done(&flow, 1_000.0).text, "Sent to HOME");

        // Clicking away folds the list and gives Escape back to the app; the
        // capsule leaves like any other, and Send to… brings the list back
        // while it shows. Escape (or ✕) is the dismissal, and the bundle is
        // kept.
        let hold = tuning::get().done_hold_s;
        let mut flow = Flow::new();
        flow.input(Input::Routed(rule_of_three()), 0.0);
        flow.input(Input::Undo, 1.0);
        flow.input(Input::Undone(Undone::TakenBack), 1.2);
        flow.input(Input::ClickAway, 2.0);
        let closed = done(&flow, 2.0);
        assert_eq!(closed.text, "Taken back");
        assert_eq!(closed.ask.as_deref(), Some("Send to…"));
        assert_eq!(
            flow.keys(),
            Some(crate::capture_host::CapsuleKeys::Suggest {
                cycle: false,
                search: false,
            }),
            "folded capsule releases Escape while keeping the shortcut for search"
        );
        assert_eq!(flow.next_due(2.0), Some(2.0 + hold));
        assert!(!flow.tick(2.0 + hold - 0.1));
        flow.input(Input::OpenList, 2.5);
        assert_eq!(rows(&flow, 2.5)[0], "HEX");
        assert!(flow.input(Input::Escape, 3.0).is_empty());
        let kept = done(&flow, 3.0);
        assert_eq!((kept.text.as_str(), kept.why.as_deref()), ("Kept", None));
        assert!(flow.tick(3.0 + tuning::get().brief_hold_s));

        // Taken back, ✕ is the dismissal too.
        let mut flow = Flow::new();
        flow.input(Input::Routed(rule_of_three()), 0.0);
        flow.input(Input::Undo, 1.0);
        flow.input(Input::Undone(Undone::TakenBack), 1.2);
        assert!(flow.click(Id::Close, 2.0).is_empty());
        assert_eq!(done(&flow, 2.0).text, "Kept");
        // Beside "Sent to X", a rule's or a pick's, ✕ just closes: the send
        // already went.
        for route in [rule_of_three(), guess()] {
            let mut flow = Flow::new();
            let routed = matches!(route, Route::Rule { .. });
            flow.input(Input::Routed(route), 0.0);
            if !routed {
                flow.input(Input::SendRow(0), 0.5);
            }
            assert!(flow.click(Id::Close, 1.0).is_empty());
            assert_eq!(flow.pres(1.0), Pres::Hidden);
        }
    }

    /// A host that named a session by id (an old build, or a rule that only
    /// knew the id) still reads as a name in the pill, including "Already sent".
    #[test]
    fn a_session_named_by_its_id_reads_as_a_session() {
        let to = Dest::new("ses_e853b1bd3ffe68OoWKFGtjPy43", "rule")
            .session("ses_e853b1bd3ffe68OoWKFGtjPy43");
        let route = Route::Rule {
            to: to.clone(),
            suggested: vec![to],
            recent: Vec::new(),
            site: None,
            by: AutoSendBy::Rule,
        };
        assert_eq!(
            routes::sent_to("ses_e853b1bd3ffe68OoWKFGtjPy43"),
            "Sent to session"
        );
        let mut flow = Flow::new();
        flow.input(Input::Routed(route), 0.0);
        assert_eq!(
            done(&flow, 0.0).text,
            "Sending to session",
            "the rule's own send, before OpenCode takes it"
        );
        flow.input(Input::Settled, 0.5);
        assert_eq!(done(&flow, 0.5).text, "Sent to session");
        flow.input(Input::Undo, 1.0);
        flow.input(Input::Undone(Undone::TooLate), 1.2);
        let shown = done(&flow, 1.2);
        assert_eq!(shown.text, "Already sent to session");
        assert_eq!(shown.why, None);
    }

    #[test]
    fn too_late_to_take_back_offers_the_list_for_a_copy() {
        let mut flow = Flow::new();
        flow.input(Input::Routed(rule_of_three()), 0.0);
        flow.input(Input::Undo, 1.0);
        flow.input(Input::Undone(Undone::TooLate), 1.2);
        let shown = done(&flow, 1.2);
        assert_eq!(shown.text, "Already sent to SEER");
        assert_eq!(shown.why, None);
        assert_eq!(rows(&flow, 1.2), ["HEX", "HOME", "SEER"]);
        let (_, list) = shown.open.unwrap();
        assert_eq!(list.rows[2].why, "already sent");
        assert!(!flow.tick(1_000.0), "it waits for a pick");
        // Pick 2: a copy goes to #2.
        assert_eq!(
            flow.input(Input::SendRow(1), 1_000.0),
            [Action::Send {
                to: "ses_home".into(),
                always: None
            }]
        );
        assert_eq!(done(&flow, 1_000.0).text, "Sent to HOME");

        // Folded, it says where it is; dismissed, it just goes.
        let mut flow = Flow::new();
        flow.input(Input::Routed(rule_of_three()), 0.0);
        flow.input(Input::Undo, 1.0);
        flow.input(Input::Undone(Undone::TooLate), 1.2);
        flow.input(Input::ClickAway, 2.0);
        let folded = done(&flow, 2.0);
        assert_eq!(folded.text, "Already sent to SEER");
        assert_eq!(folded.why, None);
        assert_eq!(folded.ask, None, "it is where it went");
        flow.input(Input::Dismiss, 3.0);
        assert_eq!(flow.pres(3.0), Pres::Hidden);
        // It's where it went: once gone, nothing waits for a pick.
        assert_eq!(flow.keys(), None);

        // Folded, it leaves by itself, and Send to… stays the app's.
        let mut flow = Flow::new();
        flow.input(Input::Routed(rule_of_three()), 0.0);
        flow.input(Input::Undo, 1.0);
        flow.input(Input::Undone(Undone::TooLate), 1.2);
        flow.input(Input::ClickAway, 2.0);
        assert!(flow.tick(2.0 + tuning::get().done_hold_s));
        assert_eq!(flow.keys(), None);
    }

    #[test]
    fn undoing_a_pick_reopens_the_list_it_came_from() {
        let mut flow = Flow::new();
        flow.input(Input::Routed(guess()), 0.0);
        flow.input(Input::OpenList, 0.5);
        flow.input(Input::SendRow(0), 1.0);
        assert_eq!(
            flow.input(Input::Undo, 2.0),
            [Action::Undo { to: "SEER".into() }]
        );
        flow.input(Input::Undone(Undone::TakenBack), 2.2);
        assert_eq!(rows(&flow, 2.2), ["HEX", "HOME", "SEER"], "last of all");
        let (_, list) = done(&flow, 2.2).open.unwrap();
        assert_eq!(list.always, Some(("example.com".into(), false)));
    }

    /// The session taken back goes once to the end of the whole list,
    /// matched by id: a twin sharing its title keeps its place.
    #[test]
    fn a_take_back_moves_that_session_last_by_id() {
        let to = Dest::new("SEER", "rule").session("ses_seer");
        let route = Route::Rule {
            to: to.clone(),
            suggested: vec![to.clone()],
            recent: vec![
                Dest::new("SEER", "2 min ago").session("ses_twin"),
                to.clone(),
                Dest::new("HEX", "last sent").session("ses_hex"),
            ],
            site: None,
            by: AutoSendBy::Rule,
        };
        let mut flow = Flow::new();
        flow.input(Input::Routed(route), 0.0);
        flow.input(Input::Undo, 1.0);
        let Phase::Routed(Routed {
            route: Route::Guess {
                suggested, recent, ..
            },
            ..
        }) = &flow.phase
        else {
            panic!("the list again: {:?}", flow.phase);
        };
        let sessions: Vec<&str> = suggested
            .iter()
            .chain(recent)
            .map(|dest| dest.session.as_str())
            .collect();
        assert_eq!(sessions, ["ses_twin", "ses_hex", "ses_seer"]);
        assert_eq!(recent.last().unwrap().why, "taken back");
    }

    /// A queued send that went on a retry can't be taken back by Hex: it
    /// says so plainly, with no Undo and no Escape.
    #[test]
    fn a_retried_send_has_no_undo() {
        let mut flow = Flow::new();
        flow.input(Input::Delivered(Delivered::Sent { to: "SEER".into() }), 0.0);
        let shown = done(&flow, 0.5);
        assert_eq!(shown.text, "Sent to SEER");
        assert!(!shown.undo);
        assert_eq!(flow.keys(), None);
        assert!(flow.input(Input::Escape, 0.5).is_empty());
        assert!(flow.click(super::super::surface::Id::Paste, 0.6).is_empty());
    }

    /// A rule reads Sending until the router acknowledges its delivery.
    #[test]
    fn a_rule_reads_sending_and_sounds_only_when_it_went() {
        let mut flow = Flow::new();
        flow.input(Input::Routed(rule()), 10.0);
        let sent = done(&flow, 10.0);
        assert_eq!(sent.text, "Sending to SEER");
        assert_eq!(sent.lead, Lead::Check);
        assert!(flow.take_cues().is_empty(), "not until the router says so");
        flow.input(Input::Settled, 10.2);
        assert_eq!(done(&flow, 10.2).text, "Sent to SEER");
        assert_eq!(flow.take_cues(), [Cue::Sent]);
        flow.input(Input::Settled, 10.4);
        assert!(flow.take_cues().is_empty(), "once");
    }

    /// An Undo window never wakes the capsule to count: its ring drains on
    /// its own, so the capsule changes only when the window ends.
    #[test]
    fn an_undo_window_wakes_only_when_it_ends() {
        let mut flow = Flow::new();
        flow.input(Input::Routed(rule()), 10.0);
        assert_eq!(
            flow.pres(10.0 + send_hold_s() - 0.5),
            flow.pres(10.0 + send_hold_s() - 0.25)
        );
        assert_eq!(flow.next_due(10.5), Some(10.0 + send_hold_s()));
        assert_ne!(flow.pres(10.0), flow.pres(10.0 + send_hold_s()));

        let mut flow = Flow::new();
        flow.input(Input::Routed(guess()), 0.0);
        flow.input(Input::OpenList, 0.5);
        flow.input(Input::SendRow(0), 1.0);
        assert_eq!(done(&flow, 1.5).countdown, Some(1.0 + undo_s()));
        assert_eq!(flow.pres(1.5), flow.pres(1.0 + undo_s() - 0.5));
        assert_eq!(flow.next_due(1.5), Some(1.0 + undo_s()));
    }

    /// Each rule capture sounds Sent when its send goes, even one shown at
    /// the same moment as the last.
    #[test]
    fn every_rule_send_sounds_sent_once() {
        let mut flow = Flow::new();
        for _ in 0..2 {
            flow.input(Input::Stage(Stage::Recording), 0.0);
            flow.input(Input::Stage(Stage::Done), 1.0);
            flow.input(Input::Routed(rule()), 1.0);
            flow.take_cues();
            flow.input(Input::Settled, 1.2);
            assert_eq!(flow.take_cues(), [Cue::Sent]);
        }
    }

    /// After a rule's send, picking its own session in the list only
    /// closes the list: it's already there, and nothing restarts.
    #[test]
    fn picking_the_rules_own_session_just_closes_the_list() {
        let mut flow = Flow::new();
        flow.input(Input::Routed(rule()), 0.0);
        flow.input(Input::Settled, 0.1);
        flow.take_cues();
        flow.input(Input::OpenList, 1.0);
        assert_eq!(rows(&flow, 1.0)[0], "SEER");
        assert!(flow.input(Input::SendRow(0), 2.0).is_empty());
        let shown = done(&flow, 2.0);
        assert_eq!(shown.open, None);
        assert_eq!(shown.text, "Sent to SEER");
        assert!(flow.take_cues().is_empty(), "no second Sent");
        assert!(
            !done(&flow, undo_s() + 0.5).undo,
            "the window isn't restarted"
        );

        // Saving it as a rule still goes to the router.
        flow.input(Input::OpenList, 3.5);
        flow.input(Input::Move(-1), 3.5);
        assert_eq!(
            flow.input(Input::Send { always: true }, 4.0),
            [Action::Send {
                to: "SEER".into(),
                always: Some("example.com".into())
            }]
        );
    }

    /// A pick made while the Undo of a rule's send is unanswered stands:
    /// the router takes the rule's send back first, and that answer (or
    /// its send's late news) never takes the pick back.
    #[test]
    fn a_pick_during_an_undo_stands_when_the_undo_answers() {
        let picked = |flow: &mut Flow| {
            flow.input(Input::Routed(rule_of_three()), 0.0);
            flow.input(Input::Undo, 1.0);
            assert_eq!(rows(flow, 1.0), ["HEX", "HOME", "SEER"]);
            flow.input(Input::SendRow(0), 1.1);
            assert_eq!(done(flow, 1.1).text, "Sent to HEX");
        };
        let mut flow = Flow::new();
        picked(&mut flow);
        flow.input(
            Input::Delivered(Delivered::Queued {
                to: "SEER".into(),
                why: "OpenCode isn't running".into(),
            }),
            1.2,
        );
        flow.input(Input::Undone(Undone::TakenBack), 1.3);
        flow.input(Input::Settled, 1.4);
        let shown = done(&flow, 1.4);
        assert_eq!(shown.text, "Sent to HEX");
        assert_eq!(shown.open, None);
        assert!(shown.undo, "the pick can still be taken back");
        assert_eq!(flow.take_cues(), [Cue::TakenBack, Cue::Sent]);

        // The take-back and the pick's sending, read as one change: the
        // pick's news still counts.
        let mut flow = Flow::new();
        picked(&mut flow);
        flow.input(Input::Settled, 1.4);
        assert!(!matches!(flow.undo, Undo::InFlight { .. }));
        assert_eq!(done(&flow, 1.4).text, "Sent to HEX");
    }

    /// A router that never answers an `Action::Undo` must not wedge delivery
    /// news forever: `next_due` schedules the reply timeout, and once it
    /// elapses delivery news is accepted again.
    #[test]
    fn a_silent_router_undo_expires_and_never_wedges_delivery_news() {
        let mut flow = Flow::new();
        flow.input(Input::Routed(rule_of_three()), 0.0);
        assert_eq!(
            flow.input(Input::Undo, 1.0),
            [Action::Undo { to: "SEER".into() }]
        );
        let deadline = 1.0 + UNDO_REPLY_TIMEOUT_S;
        assert_eq!(flow.next_due(1.5), Some(deadline));
        // Before the deadline, late news of the undone send is still ignored.
        flow.input(
            Input::Delivered(Delivered::Queued {
                to: "SEER".into(),
                why: "OpenCode isn't running".into(),
            }),
            2.0,
        );
        assert_eq!(rows(&flow, 2.0), ["HEX", "HOME", "SEER"]);
        // Once the silent router misses the deadline, the guard clears and
        // delivery news is accepted again.
        assert!(flow.tick(deadline));
        assert_eq!(flow.next_due(deadline), None);
        flow.input(
            Input::Delivered(Delivered::Sent { to: "HEX".into() }),
            deadline + 0.1,
        );
        assert_eq!(done(&flow, deadline + 0.1).text, "Sent to HEX");

        // Same when a pick superseded the unanswered Undo: once the deadline
        // elapses without `Input::Undone`, the superseded guard expires too.
        let mut flow = Flow::new();
        flow.input(Input::Routed(rule_of_three()), 0.0);
        flow.input(Input::Undo, 1.0);
        flow.input(Input::SendRow(0), 1.1);
        assert!(matches!(flow.undo, Undo::Superseded { .. }));
        assert!(flow.tick(1.1 + UNDO_REPLY_TIMEOUT_S));
        assert_eq!(flow.undo, Undo::Idle);
    }

    /// Dismissing the permission helper returns to clean `Hidden`, never
    /// suppressing routing news for a subsequent capture.
    #[test]
    fn dismissing_permission_helper_does_not_suppress_later_routing() {
        let mut flow = Flow::new();
        flow.input(
            Input::NeedsPermission(CaptureNeed::ScreenRecording, AskedBy::Capture),
            0.0,
        );
        flow.input(Input::Dismiss, 1.0);
        assert_eq!(flow.pres(1.0), Pres::Hidden);
        flow.input(Input::Routed(guess()), 2.0);
        assert!(matches!(flow.pres(2.0), Pres::Done(_)));
    }

    /// An Undo asked for while the rule's send is still under way keeps
    /// the list it reopened, however that send ends: queued or failed.
    #[test]
    fn a_send_undone_while_under_way_keeps_the_list_however_it_ends() {
        for ended in [
            Input::Delivered(Delivered::Queued {
                to: "SEER".into(),
                why: "OpenCode isn't running".into(),
            }),
            Input::Failed(Failure::Send("SEER".into()), Some("500".into())),
        ] {
            let mut flow = Flow::new();
            flow.input(Input::Routed(rule_of_three()), 0.0);
            flow.input(Input::Undo, 0.5);
            flow.input(ended.clone(), 0.6);
            assert_eq!(rows(&flow, 0.6), ["HEX", "HOME", "SEER"], "{ended:?}");
            flow.input(Input::Undone(Undone::TakenBack), 0.8);
            assert_eq!(rows(&flow, 0.8), ["HEX", "HOME", "SEER"], "{ended:?}");
            assert_eq!(flow.take_cues(), [Cue::TakenBack], "once: {ended:?}");
        }
    }

    #[test]
    fn a_pick_sends_at_once_and_a_rule_has_no_runner_up() {
        use super::super::surface::Id;
        let mut flow = Flow::new();
        flow.input(Input::Routed(guess()), 0.0);
        flow.click(Id::More, 0.5);
        assert_eq!(
            flow.click(Id::Row(1), 1.0),
            [Action::Send {
                to: "HEX".into(),
                always: None
            }]
        );
        assert_eq!(done(&flow, 1.0).text, "Sent to HEX");
        assert!(done(&flow, 1.0).undo);

        let mut flow = Flow::new();
        flow.input(Input::Routed(rule()), 0.0);
        assert_eq!(done(&flow, 1.0).text, "Sending to SEER");
    }

    #[test]
    fn a_click_away_closes_the_list_and_nothing_else() {
        use crate::capture_host::CapsuleKeys;
        let mut flow = Flow::new();
        flow.input(Input::Routed(guess()), 0.0);
        flow.input(Input::OpenList, 0.5);
        assert_eq!(flow.keys(), Some(CapsuleKeys::List));
        // A press on the capsule is the capsule's own click.
        flow.hover(true, 0.6);
        flow.input(Input::ClickAway, 0.6);
        assert_eq!(flow.keys(), Some(CapsuleKeys::List));
        flow.hover(false, 0.65);
        assert!(flow.input(Input::ClickAway, 0.7).is_empty());
        assert_eq!(
            flow.keys(),
            Some(CapsuleKeys::Suggest {
                cycle: false,
                search: false,
            }),
            "back to the compact capsule, keeping the shortcut for search"
        );
        assert!(matches!(flow.pres(0.8), Pres::Done(_)));
        flow.input(Input::ClickAway, 0.9);
        assert!(matches!(flow.pres(0.9), Pres::Done(_)), "the chips stay");
    }

    /// Two sessions may share a title: a send names the one picked by id.
    #[test]
    fn sends_name_the_session_by_id() {
        use super::super::surface::Id;
        let twins = || Route::Guess {
            suggested: vec![
                Dest::new("HEX", "same page").session("ses_a"),
                Dest::new("HEX", "last sent").session("ses_b"),
            ],
            recent: Vec::new(),
            site: None,
        };
        let mut flow = Flow::new();
        flow.input(Input::Routed(twins()), 0.0);
        flow.click(Id::More, 0.5);
        assert_eq!(
            flow.click(Id::Row(1), 1.0),
            [Action::Send {
                to: "ses_b".into(),
                always: None
            }]
        );
        assert_eq!(done(&flow, 1.0).text, "Sent to HEX");

        let mut flow = Flow::new();
        flow.input(Input::Routed(twins()), 0.0);
        flow.input(Input::OpenList, 0.5);
        flow.input(Input::Move(1), 0.6);
        assert_eq!(
            flow.input(Input::Send { always: false }, 0.7),
            [Action::Send {
                to: "ses_b".into(),
                always: None
            }]
        );
    }

    #[test]
    fn suggestions_stop_at_three() {
        let mut flow = Flow::new();
        let suggested = ["SEER", "HEX", "HOME", "A VERY LONG SESSION TITLE", "FIFTH"]
            .map(|name| Dest::new(name, ""))
            .to_vec();
        flow.input(
            Input::Routed(Route::Rule {
                to: Dest::new("OTHER", "rule"),
                suggested,
                recent: Vec::new(),
                site: None,
                by: AutoSendBy::Rule,
            }),
            0.0,
        );
        flow.input(Input::Undo, 0.5);
        let (_, list) = done(&flow, 0.5).open.unwrap();
        assert_eq!(list.rows().count(), SUGGEST_ROWS);
        assert_eq!(list.always, None, "no site, no rule to save");
    }

    #[test]
    fn the_screen_chip_folds_and_the_iphone_chip_restarts_on_the_phone() {
        use super::super::surface::Id;
        let mut flow = Flow::new();
        flow.input(Input::Stage(Stage::Recording), 0.0);
        flow.click(super::super::surface::Id::Source, 0.0);
        assert_eq!(
            flow.pres(0.1),
            Pres::Recording {
                chips: true,
                phone: false,
                discarding: false,
                pen: Pen::Off,
            }
        );
        assert_eq!(flow.click(Id::Mode(Mode::Screen), 0.5), []);
        assert_eq!(
            flow.pres(0.5),
            Pres::Recording {
                chips: false,
                phone: false,
                discarding: false,
                pen: Pen::Off,
            }
        );

        flow.input(Input::Phone(true), 1.0);
        flow.click(super::super::surface::Id::Source, 1.0);
        assert_eq!(
            flow.pres(1.1),
            Pres::Recording {
                chips: true,
                phone: true,
                discarding: false,
                pen: Pen::Off,
            }
        );
        assert_eq!(
            flow.click(Id::Mode(Mode::Iphone), 1.5),
            [Action::Switch(Mode::Iphone)]
        );
        assert_eq!(
            flow.pres(1.5),
            Pres::Recording {
                chips: false,
                phone: true,
                discarding: false,
                pen: Pen::Off,
            }
        );

        // Unplugged while the picker is on it: back to Screen.
        flow.input(Input::Stage(Stage::Recording), 1.8);
        flow.click(super::super::surface::Id::Source, 1.8);
        flow.click(Id::Mode(Mode::Window), 1.9);
        flow.click(Id::Mode(Mode::Iphone), 2.0);
        flow.input(Input::Phone(false), 2.5);
        assert_eq!(
            flow.pres(2.5),
            Pres::Selecting {
                mode: Mode::Screen,
                phone: false
            }
        );
    }

    #[test]
    fn a_guess_asks_and_the_list_sends_where_its_selected() {
        let mut flow = Flow::new();
        flow.input(Input::Routed(guess()), 0.0);
        let asked = done(&flow, 0.0);
        assert_eq!(asked.text, "Copied");
        assert_eq!(asked.split, Some(SplitChip::suggest("SEER".into())));
        assert!(
            asked.open.is_none(),
            "compact split chip until ⌄ opens the list"
        );
        flow.click(super::super::surface::Id::More, 1.0);
        let open = done(&flow, 1.0);
        let (query, list) = open.open.expect("open");
        assert_eq!(query.text, "");
        assert_eq!(list.rows().nth(list.selected).unwrap().name, "SEER");
        assert_eq!(list.footer, Footer::Search { remember: true });
        assert_eq!(list.title, "All sessions");
        assert!(open.ask.is_none(), "the field takes the chips' place");
        flow.input(Input::Type("ho".into()), 1.5);
        let (_, list) = done(&flow, 1.5).open.unwrap();
        assert_eq!(list.rows().count(), 1);
        let actions = flow.input(Input::Send { always: false }, 2.0);
        assert_eq!(
            actions,
            vec![Action::Send {
                to: "HOME".into(),
                always: None
            }]
        );
        let sent = done(&flow, 2.0);
        assert_eq!(sent.text, "Sent to HOME", "a pick goes at once");
        assert_eq!(sent.lead, Lead::Check);
        assert!(sent.undo, "and can still be taken back");
    }

    #[test]
    fn a_guess_suggests_three_and_a_click_sends_nothing_before_it() {
        let mut flow = Flow::new();
        flow.input(Input::Routed(guess()), 0.0);
        assert_eq!(
            done(&flow, 0.0).split,
            Some(SplitChip::suggest("SEER".into()))
        );
        assert!(flow.take_cues().is_empty(), "nothing sent, nothing heard");
        flow.click(super::super::surface::Id::More, 0.5);
        let (_, list) = done(&flow, 0.5).open.unwrap();
        let names: Vec<_> = list.rows().map(|dest| dest.name.as_str()).collect();
        assert_eq!(names, ["SEER", "HEX", "HOME"], "suggested, then recent");
        assert_eq!(list.selected, 0, "the best is marked");
        assert_eq!(list.always, Some(("example.com".into(), false)));
        flow.tick(4.0);
        assert!(matches!(flow.pres(4.0), Pres::Done(_)), "no countdown runs");
        assert_eq!(
            flow.input(Input::SendRow(1), 5.0),
            [Action::Send {
                to: "HEX".into(),
                always: None
            }],
            "without Shift, a pick saves no rule"
        );
        assert_eq!(flow.take_cues(), [Cue::Sent], "a pick sounds as it goes");
        assert_eq!(done(&flow, 5.0).why, None);
    }

    #[test]
    fn the_capture_shortcut_searches_every_session_and_escape_comes_back() {
        use crate::capture_host::CapsuleKeys;
        let mut flow = Flow::new();
        flow.input(Input::Routed(rule_of_three()), 0.0);
        flow.input(Input::Undo, 0.2);
        let (_, list) = done(&flow, 0.2).open.unwrap();
        assert_eq!(list.title, "Send to");
        let height = list.rows().count();
        assert!(
            flow.input(Input::Record, 1.0).is_empty(),
            "it records nothing"
        );
        assert_eq!(
            flow.keys(),
            Some(CapsuleKeys::List),
            "the search takes typing"
        );
        flow.input(Input::Type("hom".into()), 1.5);
        let (query, list) = done(&flow, 1.5).open.unwrap();
        assert_eq!(query.text, "hom");
        assert_eq!(list.title, "All sessions");
        assert_eq!(
            list.rows().map(|d| d.name.as_str()).collect::<Vec<_>>(),
            ["HOME"]
        );
        assert_eq!(list.min_rows, height, "fewer matches keep the height");
        assert!(flow.input(Input::Escape, 2.0).is_empty());
        let (query, list) = done(&flow, 2.0).open.unwrap();
        assert_eq!(query.text, "", "Escape goes back to the suggestions");
        assert!(list.suggesting());
        assert_eq!(
            flow.keys(),
            Some(CapsuleKeys::SuggestFold { search: false })
        );
    }

    /// t1326: typing over the suggestions searched nothing; the letters went
    /// to the app in front.
    #[test]
    fn typing_over_the_suggestions_with_the_pointer_on_them_searches() {
        use crate::capture_host::CapsuleKeys;
        let mut flow = Flow::new();
        flow.input(Input::Routed(rule_of_three()), 0.0);
        flow.input(Input::Undo, 0.2);
        // Rune's move arrives before the hover that ends it: coming onto the
        // capsule counts as the move that lets typing search.
        assert_eq!(flow.hover(true, 0.5), []);
        assert_eq!(flow.keys(), Some(CapsuleKeys::SuggestFold { search: true }));
        for typed in ["h", "e", "x"] {
            flow.input(Input::Type(typed.into()), 1.0);
        }
        let (query, list) = done(&flow, 1.0).open.unwrap();
        assert_eq!(query.text, "hex");
        assert_eq!(query.range(), (3, 3), "the caret follows what was typed");
        assert_eq!(list.title, "All sessions");
        assert_eq!(
            list.rows().map(|d| d.name.as_str()).collect::<Vec<_>>(),
            ["HEX"]
        );
        assert_eq!(
            flow.keys(),
            Some(CapsuleKeys::List),
            "the search takes typing"
        );
        flow.input(Input::Escape, 1.5);
        let (query, list) = done(&flow, 1.5).open.unwrap();
        assert_eq!(query.text, "", "Escape goes back to the suggestions");
        assert!(list.suggesting());
    }

    /// Typing is the app's unless the pointer moved onto the suggestions
    /// since they last changed: a list that opens under a resting pointer
    /// takes nothing.
    #[test]
    fn typing_stays_the_apps_until_the_pointer_moves_onto_the_suggestions() {
        use crate::capture_host::CapsuleKeys;
        let quiet = Some(CapsuleKeys::SuggestFold { search: false });
        let mut flow = Flow::new();
        flow.input(Input::Routed(rule_of_three()), 0.0);
        flow.input(Input::Undo, 0.2);
        assert_eq!(flow.keys(), quiet, "the pointer elsewhere");
        assert!(
            flow.pointer_moved(0.2) == Moved::default(),
            "a move off the capsule changes nothing"
        );
        // The pointer rests on the capsule before the list opens: it holds
        // from the list's own arrival, not from a new hover.
        flow.hover(true, 0.4);
        flow.input(Input::Routed(rule_of_three()), 0.5);
        flow.input(Input::Undo, 0.6);
        assert_eq!(flow.keys(), quiet, "opened under a resting pointer");
        assert!(flow.pointer_moved(0.6).keys);
        assert_ne!(flow.keys(), quiet);
        flow.hover(false, 1.0);
        assert_eq!(flow.keys(), quiet, "the pointer left");
        flow.hover(true, 1.5);
        flow.input(Input::Routed(rule_of_three()), 2.0);
        flow.input(Input::Undo, 2.2);
        assert_eq!(flow.keys(), quiet, "a new answer under a resting pointer");
        flow.pointer_moved(2.2);
        assert_ne!(flow.keys(), quiet);
    }

    fn sessions(dests: &[(&str, &str, &str)]) -> Route {
        Route::Guess {
            suggested: dests
                .iter()
                .map(|&(name, folder, id)| {
                    Dest::new(name, "1 h ago")
                        .session(id)
                        .folder(Some(folder.into()))
                })
                .collect(),
            recent: Vec::new(),
            site: None,
        }
    }

    fn search(route: Route, query: &str) -> Vec<(String, String)> {
        let mut flow = Flow::new();
        flow.input(Input::Routed(route), 0.0);
        flow.input(Input::OpenList, 0.5);
        flow.input(Input::Type(query.into()), 1.0);
        let (_, list) = done(&flow, 1.0).open.unwrap();
        list.rows()
            .map(|dest| (dest.name.clone(), dest.why.clone()))
            .collect()
    }

    #[test]
    fn the_search_matches_every_word_in_the_title_folder_or_id() {
        let route = || {
            sessions(&[
                (
                    "Annotate type to search",
                    "annotate-type-to-search",
                    "ses_1",
                ),
                ("Fix the capture tap", "hex", "ses_2"),
                ("Hex release notes", "docs", "ses_3"),
            ])
        };
        let names = |query| -> Vec<String> {
            search(route(), query)
                .into_iter()
                .map(|(name, _)| name)
                .collect()
        };
        assert_eq!(
            names("search ANNOTATE"),
            ["Annotate type to search"],
            "any order, any case"
        );
        assert_eq!(
            search(route(), "hex"),
            [
                ("Hex release notes".into(), "1 h ago".into()),
                ("Fix the capture tap".into(), "hex · 1 h ago".into()),
            ],
            "titles first, and a folder match names its folder"
        );
        assert_eq!(
            names("capture hex"),
            ["Fix the capture tap"],
            "title and folder"
        );
        assert_eq!(names("ses_3"), ["Hex release notes"], "the id");
        assert!(names("hex search").is_empty(), "every word, in one session");
    }

    #[test]
    fn a_row_names_its_folder_only_beside_a_row_with_the_same_title() {
        let route = sessions(&[
            ("HOME", "home", "ses_1"),
            ("Hex", "hex", "ses_2"),
            ("home", "dotfiles", "ses_3"),
        ]);
        let mut flow = Flow::new();
        flow.input(Input::Routed(route), 0.0);
        flow.input(Input::OpenList, 0.1);
        let (_, list) = done(&flow, 0.1).open.unwrap();
        let notes: Vec<_> = list.rows().map(|dest| dest.why.as_str()).collect();
        assert_eq!(notes, ["home · 1 h ago", "1 h ago", "dotfiles · 1 h ago"]);
    }

    #[test]
    fn shift_shows_the_rule_and_a_shift_pick_saves_it() {
        use super::super::surface::Id;
        let mut flow = Flow::new();
        flow.input(Input::Routed(rule_of_three()), 0.0);
        flow.input(Input::Undo, 0.2);
        flow.input(Input::Shift(true), 0.5);
        let (_, list) = done(&flow, 0.5).open.unwrap();
        assert_eq!(list.always, Some(("example.com".into(), true)));
        assert!(
            list.rows().all(|dest| dest.why != "always"),
            "over the suggestions a click picks: off the rows, nowhere yet"
        );
        assert!(flow.point(1, true));
        let (_, list) = done(&flow, 0.6).open.unwrap();
        let notes: Vec<_> = list.rows().map(|dest| dest.why.as_str()).collect();
        assert_eq!(
            notes[1], "always",
            "the row under the pointer is where it goes"
        );
        assert_ne!(notes[0], "always");
        assert_eq!(
            list.target_dest().map(|dest| dest.name.as_str()),
            Some("HOME")
        );
        flow.input(Input::Shift(false), 1.0);
        let (_, list) = done(&flow, 1.0).open.unwrap();
        assert_eq!(list.always, Some(("example.com".into(), false)));
        assert!(
            list.rows().all(|dest| dest.why != "always"),
            "released, as before"
        );
        flow.input(Input::Shift(true), 1.5);
        assert_eq!(
            flow.input(Input::SendRow(1), 2.0),
            [Action::Send {
                to: "ses_home".into(),
                always: Some("example.com".into())
            }]
        );
        let sent = done(&flow, 2.0);
        assert_eq!(sent.text, "Sent to HOME");
        assert_eq!(sent.why.as_deref(), Some("always"));
        assert!(sent.undo);
        assert_eq!(
            flow.click(Id::Undo, 2.5),
            [Action::Undo { to: "HOME".into() }],
            "Undo takes back the send, and the router the rule with it"
        );
        // A Shift click saves it too.
        let mut flow = Flow::new();
        flow.input(Input::Routed(guess()), 0.0);
        flow.click(Id::More, 0.2);
        flow.input(Input::Shift(true), 0.5);
        assert_eq!(
            flow.click(Id::Row(0), 1.0),
            [Action::Send {
                to: "SEER".into(),
                always: Some("example.com".into())
            }]
        );
    }

    #[test]
    fn shift_follows_the_pointer_and_the_arrows_go_on_from_it() {
        let names = |flow: &Flow| -> Vec<String> {
            let (_, list) = done(flow, 1.0).open.unwrap();
            list.rows()
                .filter(|dest| dest.why == "always")
                .map(|dest| dest.name.clone())
                .collect()
        };
        let mut flow = Flow::new();
        flow.input(Input::Routed(rule_of_three()), 0.0);
        flow.input(Input::Undo, 0.05);
        flow.input(Input::Shift(true), 0.1);
        flow.point(0, true);
        assert_eq!(names(&flow), ["HEX"]);
        // Onto the next row: the pointer reaches it before it leaves the
        // last one.
        flow.point(1, true);
        assert!(!flow.point(0, false), "leaving a row it already left");
        assert_eq!(names(&flow), ["HOME"]);
        assert!(flow.point(1, false));
        assert!(names(&flow).is_empty(), "off the rows");
        // A Shift click on the pointed row sends there and saves it.
        flow.point(1, true);
        assert_eq!(
            flow.click(super::super::surface::Id::Row(1), 0.5),
            [Action::Send {
                to: "ses_home".into(),
                always: Some("example.com".into())
            }]
        );
        // In the search the highlight follows the pointer, and the arrows
        // and ⇧⏎ go on from it.
        let mut flow = Flow::new();
        flow.input(Input::Routed(guess()), 0.0);
        flow.input(Input::OpenList, 0.1);
        flow.point(1, true);
        flow.input(Input::Shift(true), 0.2);
        assert_eq!(
            names(&flow),
            ["HEX"],
            "the search starts on the pointed row"
        );
        flow.point(2, true);
        assert_eq!(names(&flow), ["HOME"]);
        flow.input(Input::Move(-1), 0.3);
        assert_eq!(names(&flow), ["HEX"], "the arrows take over");
        assert_eq!(
            flow.input(Input::Send { always: true }, 0.4),
            [Action::Send {
                to: "HEX".into(),
                always: Some("example.com".into())
            }]
        );
    }

    #[test]
    fn a_click_away_folds_the_suggestions_and_they_leave_like_any_capsule() {
        let mut flow = Flow::new();
        flow.input(Input::Routed(rule_of_three()), 0.0);
        flow.input(Input::Undo, 0.2);
        // Escape folds the list an Undo reopened, back to the capsule.
        assert!(flow.input(Input::Escape, 0.5).is_empty());
        let folded = done(&flow, 0.5);
        assert_eq!(folded.open, None);
        assert_eq!(folded.text, "Taken back");
        assert_eq!(folded.ask.as_deref(), Some("Send to…"));
        // A click away then changes nothing more.
        flow.input(Input::ClickAway, 1.0);
        let folded = done(&flow, 1.0);
        assert_eq!(folded.open, None);
        assert_eq!(folded.ask.as_deref(), Some("Send to…"));
        assert_eq!(
            flow.keys(),
            Some(crate::capture_host::CapsuleKeys::Suggest {
                cycle: false,
                search: false,
            })
        );
        let mut flow = Flow::new();
        flow.input(Input::Routed(guess()), 0.0);
        flow.tick(tuning::get().done_hold_s);
        assert_eq!(flow.pres(tuning::get().done_hold_s), Pres::Hidden);
    }

    #[test]
    fn shift_return_saves_a_rule_for_the_site() {
        let mut flow = Flow::new();
        flow.input(Input::Routed(guess()), 0.0);
        flow.input(Input::OpenList, 0.5);
        let actions = flow.input(Input::Send { always: true }, 1.0);
        assert_eq!(
            actions,
            vec![Action::Send {
                to: "SEER".into(),
                always: Some("example.com".into())
            }]
        );
        let shown = done(&flow, 1.0);
        assert_eq!(shown.why.as_deref(), Some("always"));
    }

    #[test]
    fn an_answer_after_the_capsule_closed_leaves_it_closed() {
        let mut flow = Flow::new();
        flow.input(Input::Stage(Stage::Done), 0.0);
        let closed = tuning::get().done_hold_s + 1.0;
        flow.tick(closed);
        assert_eq!(flow.pres(closed), Pres::Hidden);
        assert!(flow.input(Input::Routed(guess()), closed).is_empty());
        assert_eq!(flow.pres(closed), Pres::Hidden);
        flow.input(
            Input::Delivered(Delivered::Queued {
                to: "SEER".into(),
                why: "OpenCode isn't running".into(),
            }),
            closed,
        );
        assert_eq!(flow.pres(closed), Pres::Hidden);
        // The next capture shows as ever.
        flow.input(Input::Stage(Stage::Done), closed + 1.0);
        flow.input(Input::Routed(guess()), closed + 2.0);
        assert!(matches!(flow.pres(closed + 2.0), Pres::Done(_)));
    }

    #[test]
    fn shift_return_in_a_rules_list_saves_a_rule_elsewhere() {
        let mut flow = Flow::new();
        flow.input(Input::Routed(rule_of_three()), 0.0);
        // A rule's list opens on the next best place, holding the pending
        // send until the pick takes over.
        flow.input(Input::OpenList, 0.5);
        assert_eq!(
            flow.input(Input::Send { always: true }, 1.0),
            [
                Action::Send {
                    to: "ses_hex".into(),
                    always: Some("example.com".into())
                },
                Action::Hold(false)
            ]
        );
        assert_eq!(done(&flow, 1.0).why.as_deref(), Some("always"));

        // And in the list an Undo of the rule's send reopens.
        let mut flow = Flow::new();
        flow.input(Input::Routed(rule_of_three()), 0.0);
        flow.input(Input::Undo, 1.0);
        flow.input(Input::Undone(Undone::TakenBack), 1.2);
        assert_eq!(
            flow.input(Input::Send { always: true }, 2.0),
            [Action::Send {
                to: "ses_hex".into(),
                always: Some("example.com".into())
            }]
        );
    }

    #[test]
    fn cues_mark_start_stop_sent_and_taking_back() {
        let mut flow = Flow::new();
        flow.input(Input::Stage(Stage::Recording), 0.0);
        assert_eq!(flow.take_cues(), [Cue::Start]);
        flow.input(Input::Stage(Stage::Recording), 0.1);
        assert!(flow.take_cues().is_empty(), "a repeat stage is silent");
        flow.click(super::super::surface::Id::Finish, 1.0);
        flow.input(Input::Stage(Stage::Stopping), 1.0);
        assert_eq!(flow.take_cues(), [Cue::Stop]);
        flow.input(Input::Stage(Stage::Done), 2.0);
        flow.input(Input::Routed(rule()), 2.0);
        assert!(flow.take_cues().is_empty(), "the router hasn't sent it");
        flow.input(Input::Settled, 2.2);
        flow.tick(7.5);
        assert_eq!(flow.take_cues(), [Cue::Sent], "once, when it went");

        // Taken back: the undo sounds, and the send never does, even when
        // the router says it went before the take-back.
        let mut flow = Flow::new();
        flow.input(Input::Routed(rule()), 0.0);
        flow.input(Input::Undo, 1.0);
        flow.input(Input::Settled, 1.1);
        flow.input(Input::Undone(Undone::TakenBack), 1.2);
        flow.tick(9.0);
        assert_eq!(flow.take_cues(), [Cue::TakenBack]);

        // A discarded recording (Escape sounds nothing), and a failure.
        let mut flow = Flow::new();
        flow.input(Input::Stage(Stage::Recording), 0.0);
        flow.input(Input::Undo, 0.5);
        flow.click(super::super::surface::Id::Cancel, 0.8);
        assert_eq!(flow.take_cues(), [Cue::Start]);
        flow.click(super::super::surface::Id::Discard, 1.0);
        assert_eq!(flow.take_cues(), [Cue::Discarded]);
        flow.input(Input::Failed(Failure::Start, None), 2.0);
        assert_eq!(flow.take_cues(), [Cue::Failed]);
    }

    #[test]
    fn nothing_heard_says_so() {
        let mut flow = Flow::new();
        flow.input(Input::Stage(Stage::Recording), 0.0);
        flow.input(Input::NothingHeard, 1.0);
        flow.input(Input::Stage(Stage::Done), 1.0);
        flow.input(Input::Routed(Route::Nothing { recent: Vec::new() }), 1.0);
        let shown = done(&flow, 1.0);
        assert_eq!(shown.text, "Annotation copied");
        assert_eq!(shown.why.as_deref(), Some("no speech"));
        // The next recording starts fresh.
        flow.input(Input::Stage(Stage::Recording), 2.0);
        flow.input(Input::Stage(Stage::Done), 3.0);
        flow.input(Input::Routed(Route::Nothing { recent: Vec::new() }), 3.0);
        assert_eq!(done(&flow, 3.0).why, None);
    }

    /// The capsule says what reached the clipboard, the summary, and only
    /// once it did: a copy that failed says so, with a warning.
    #[test]
    fn a_failed_copy_never_reads_as_copied() {
        use super::super::surface::Id;
        let mut flow = Flow::new();
        flow.input(Input::Stage(Stage::Recording), 0.0);
        flow.input(Input::Stage(Stage::Done), 1.0);
        let shown = done(&flow, 1.0);
        assert_eq!(shown.text, "Annotation copied");
        assert_eq!(shown.lead, Lead::Check);

        for route in [
            None,
            Some(guess()),
            Some(Route::Nothing { recent: Vec::new() }),
        ] {
            let mut flow = Flow::new();
            flow.input(Input::Stage(Stage::Recording), 0.0);
            flow.input(Input::CopyFailed, 1.0);
            flow.input(
                Input::Written {
                    bundle: "sample.scrawl".into(),
                    routing: route.is_some(),
                },
                1.0,
            );
            if let Some(route) = route.clone() {
                flow.input(Input::Routed(route), 1.0);
            }
            let shown = done(&flow, 1.0);
            assert_eq!(shown.text, "Couldn't copy");
            assert_eq!(shown.lead, Lead::Warning);
            assert!(!shown.paste, "failed copy never offers Paste");
            if route.is_none() {
                assert_eq!(shown.ask.as_deref(), Some("Try again"));
                assert!(shown.ask_button);
                assert_eq!(
                    flow.click(Id::Ask, 1.5),
                    vec![Action::Copy("sample.scrawl".into())]
                );
                // Once the retry copies, the capsule recovers cleanly.
                flow.input(Input::Copied, 1.6);
                let recovered = done(&flow, 1.6);
                assert_eq!(recovered.lead, Lead::Check);
                assert_eq!(recovered.text, "Annotation copied");
                assert!(recovered.paste);
            }
            // The next recording starts fresh.
            flow.input(Input::Stage(Stage::Recording), 2.0);
            flow.input(Input::Stage(Stage::Done), 3.0);
            assert_eq!(done(&flow, 3.0).text, "Annotation copied");
        }
    }

    #[test]
    fn escape_in_the_list_keeps_it_where_it_was() {
        let mut flow = Flow::new();
        flow.input(Input::Routed(rule()), 0.0);
        flow.input(Input::OpenList, 6.0);
        let (_, list) = done(&flow, 6.0).open.unwrap();
        assert_eq!(
            list.rows().nth(list.selected).unwrap().name,
            "HOME",
            "a rule opens on the next"
        );
        assert!(matches!(list.footer, Footer::Search { .. }));
        assert!(flow.next_due(6.0).is_none(), "an open list stays");
        // The send was still waiting: the list held it, and folding lets it
        // go on.
        assert_eq!(
            flow.input(Input::Escape, 7.0),
            [Action::Hold(false)],
            "the router's send goes on"
        );
        assert!(done(&flow, 7.0).open.is_none());
    }

    #[test]
    fn moving_stays_inside_the_list() {
        let mut flow = Flow::new();
        flow.input(Input::Routed(guess()), 0.0);
        flow.input(Input::OpenList, 0.0);
        flow.input(Input::Move(-4), 0.0);
        assert_eq!(done(&flow, 0.0).open.unwrap().1.selected, 0);
        flow.input(Input::Move(9), 0.0);
        assert_eq!(done(&flow, 0.0).open.unwrap().1.selected, 2);
    }

    #[test]
    fn the_router_not_answering_still_offers_the_list() {
        let mut flow = Flow::new();
        flow.input(
            Input::Routed(Route::NoAnswer {
                recent: vec![Dest::new("HOME", "yesterday")],
            }),
            0.0,
        );
        let shown = done(&flow, 0.0);
        assert_eq!(shown.why.as_deref(), Some("no suggestions"));
        assert_eq!(shown.ask.as_deref(), Some("Send to…"));
        flow.input(Input::OpenList, 0.5);
        let (_, list) = done(&flow, 0.5)
            .open
            .expect("recent sessions open from Send to…");
        assert_eq!(list.rows().next().unwrap().name, "HOME");
    }

    #[test]
    fn opencode_out_of_reach_says_so_and_leaves_the_list_key_alone() {
        let mut flow = Flow::new();
        flow.input(
            Input::Routed(Route::Unreachable {
                why: "didn't answer in time".into(),
            }),
            0.0,
        );
        let shown = done(&flow, 0.0);
        assert_eq!(shown.lead, Lead::Warning);
        assert_eq!(shown.text, "Couldn't reach OpenCode");
        assert_eq!(shown.why.as_deref(), Some("OpenCode didn't answer"));
        assert_eq!(shown.ask, None);
        assert!(shown.inspect);
        // Nothing to list, and a stray OpenList opens
        // nothing.
        assert_eq!(flow.keys(), None);
        flow.input(Input::OpenList, 0.5);
        assert_eq!(done(&flow, 0.5).open, None);
    }

    /// Without OpenCode running (and with no rule or explicit send), an
    /// annotation finishes cleanly as "Annotation copied" with Paste — never
    /// a scary yellow warning about a tool the user may not have.
    #[test]
    fn opencode_not_running_finishes_cleanly_without_warning() {
        for why in [
            "it isn't running",
            "OpenCode isn't running",
            "Could not reach server at http://127.0.0.1:4096",
        ] {
            let mut flow = Flow::new();
            flow.input(
                Input::Written {
                    bundle: "sample.scrawl".into(),
                    routing: true,
                },
                0.0,
            );
            flow.input(Input::Routed(Route::Unreachable { why: why.into() }), 0.1);
            let shown = done(&flow, 0.1);
            assert_eq!(shown.lead, Lead::Check, "{why}");
            assert_eq!(shown.text, "Annotation copied", "{why}");
            assert_eq!(shown.why, None, "{why}");
            assert!(shown.paste, "{why}");
            assert!(shown.inspect, "{why}");
            assert_eq!(shown.ask, None, "{why}");
            assert_eq!(flow.keys(), None, "{why}");
        }

        // A saved folder rule that tried to send while OpenCode isn't running
        // still warns, because a send was attempted.
        let mut ruled = Flow::new();
        ruled.input(
            Input::Written {
                bundle: "sample.scrawl".into(),
                routing: true,
            },
            0.0,
        );
        ruled.input(
            Input::Routed(Route::ResolvingRule {
                name: "board".into(),
            }),
            0.1,
        );
        ruled.input(
            Input::Refined(Route::Unreachable {
                why: "it isn't running".into(),
            }),
            0.2,
        );
        let failed = done(&ruled, 0.2);
        assert_eq!(failed.lead, Lead::Warning);
        assert_eq!(failed.text, "Couldn't send to board");
        assert_eq!(failed.why.as_deref(), Some("OpenCode isn't running"));
    }

    /// Kit: Escape never ends a screen recording (it may be meant for the
    /// app); ✕ asks, and Discard, the second click, ends it.
    #[test]
    fn discarding_a_recording_takes_two_clicks() {
        use super::super::surface::Id;
        let discarding = |flow: &Flow, now| {
            matches!(
                flow.pres(now),
                Pres::Recording {
                    discarding: true,
                    chips: false,
                    ..
                }
            )
        };
        let mut flow = Flow::new();
        flow.input(Input::Stage(Stage::Recording), 0.0);
        assert_eq!(flow.keys(), None, "Escape stays the app's");
        assert!(flow.input(Input::Escape, 0.5).is_empty());
        assert!(matches!(flow.pres(0.5), Pres::Recording { .. }));
        assert!(flow.click(Id::Discard, 0.6).is_empty(), "not asked yet");

        assert!(flow.click(Id::Cancel, 1.0).is_empty());
        assert!(discarding(&flow, 1.0));
        assert!(flow.input(Input::Escape, 1.5).is_empty());
        assert!(discarding(&flow, 1.5));
        assert_eq!(flow.keys(), None);
        // Nothing clicked: back to recording on its own.
        assert_eq!(flow.next_due(1.0), Some(1.0 + DISCARD_ASK_S));
        assert!(!flow.tick(1.0 + DISCARD_ASK_S - 0.1));
        assert!(flow.tick(1.0 + DISCARD_ASK_S));
        assert!(!discarding(&flow, 1.0 + DISCARD_ASK_S));
        assert!(flow.cues.iter().all(|cue| *cue != Cue::Discarded));

        // Never under the pointer, and a moment after it leaves; the
        // chips' ✕ asks too.
        flow.click(super::super::surface::Id::Source, 9.0);
        assert!(flow.click(Id::Close, 10.0).is_empty());
        flow.hover(true, 10.0);
        assert!(!flow.tick(20.0));
        assert!(discarding(&flow, 20.0));
        flow.hover(false, 20.0);
        assert!(!flow.tick(20.0 + DISCARD_LINGER_S - 0.1));
        assert!(flow.tick(20.0 + DISCARD_LINGER_S));
        assert!(!discarding(&flow, 22.0));

        // Keep recording goes back at once.
        flow.click(Id::Cancel, 30.0);
        assert!(flow.click(Id::Keep, 31.0).is_empty());
        assert!(!discarding(&flow, 31.0));

        // Discard ends it, keeping nothing.
        flow.click(Id::Cancel, 40.0);
        assert_eq!(flow.click(Id::Discard, 41.0), [Action::Cancel]);
        assert_eq!(flow.pres(41.0), Pres::Hidden);

        // The picker still closes on Escape, and on ✕ at once.
        for close in [Input::Escape, Input::Dismiss] {
            let mut flow = Flow::new();
            flow.input(Input::Stage(Stage::Recording), 0.0);
            flow.click(super::super::surface::Id::Source, 0.5);
            flow.click(Id::Mode(Mode::Window), 1.0);
            assert_eq!(flow.keys(), Some(crate::capture_host::CapsuleKeys::Picker));
            if close == Input::Escape {
                assert_eq!(flow.input(close, 2.0), [Action::Cancel]);
            } else {
                assert_eq!(flow.click(Id::Close, 2.0), [Action::Cancel]);
            }
            assert_eq!(flow.pres(2.0), Pres::Hidden);
        }
    }

    #[test]
    fn cancel_and_failure() {
        use super::super::surface::Id;
        let mut flow = Flow::new();
        flow.input(Input::Stage(Stage::Recording), 0.0);
        flow.click(Id::Cancel, 0.5);
        assert_eq!(flow.click(Id::Discard, 1.0), vec![Action::Cancel]);
        assert_eq!(flow.pres(1.0), Pres::Hidden);
        flow.input(Input::Stage(Stage::Failed), 2.0);
        assert_eq!(done(&flow, 2.0).lead, Lead::Warning);
        flow.tick(2.0 + tuning::get().brief_hold_s);
        assert_eq!(flow.pres(9.0), Pres::Hidden);
        flow.input(
            Input::Failed(
                Failure::Start,
                Some("starting the capture: the window closed".into()),
            ),
            10.0,
        );
        assert_eq!(done(&flow, 10.0).text, "Couldn't start");
        assert_eq!(done(&flow, 10.0).why.as_deref(), Some("the window closed"));
        flow.input(Input::Failed(Failure::Save, None), 11.0);
        assert_eq!(done(&flow, 11.0).text, "Couldn't save");
        flow.input(
            Input::Failed(Failure::Send("SEER".into()), Some("offline".into())),
            12.0,
        );
        assert_eq!(done(&flow, 12.0).text, "Couldn't send to SEER");
        assert_eq!(done(&flow, 12.0).why.as_deref(), Some("offline"));
    }

    #[test]
    fn quick_send_and_post_send_always_configurator_cover_sites_terminals_and_apps() {
        use super::super::surface::Id;
        use scrawl_capture::RuleKind;

        // 1) Shared host (github.com/acme/web) defaults to subpath and lets user
        // choose between specific session and project folder's newest session.
        let mut flow = Flow::new();
        flow.input(
            Input::RuleMatch(Some(RuleMatch::Site {
                subpath: Some("github.com/acme/web".into()),
                host: "github.com".into(),
                default_subpath: true,
            })),
            0.0,
        );
        let route = Route::Guess {
            suggested: vec![
                Dest::new("ACME", "same repo")
                    .session("ses_acme")
                    .directory(Some("/Users/you/code/acme-web".into())),
            ],
            recent: vec![Dest::new("HOME", "yesterday").session("ses_home")],
            site: Some("github.com/acme/web".into()),
        };
        flow.input(Input::Routed(route), 0.1);
        let bar = done(&flow, 0.1);
        assert_eq!(bar.text, "Copied");
        assert_eq!(bar.split, Some(SplitChip::suggest("ACME".into())));

        // One-click quick send transitions to Sent with Always… and Undo.
        assert_eq!(
            flow.click(Id::QuickSend, 1.0),
            [Action::Send {
                to: "ses_acme".into(),
                always: None,
            }]
        );
        let sent = done(&flow, 1.0);
        assert_eq!(sent.text, "Sent to ACME");
        assert!(sent.strong_text);
        assert_eq!(sent.always_button, Some(false));
        assert!(sent.undo);

        // Opening Always… pauses dismiss + Undo countdown and defaults to subpath + session.
        assert!(flow.click(Id::Always, 1.5).is_empty());
        assert_eq!(
            flow.next_due(1.5),
            None,
            "dismiss paused while Always… is open"
        );
        let open = done(&flow, 1.5);
        assert_eq!(open.always_button, Some(true));
        let cfg = open.always_popover.expect("Always popover open");
        assert!(cfg.use_subpath, "shared host defaults to subpath");
        assert!(cfg.to_session, "defaults to specific session");
        assert!(cfg.project_dir.is_some());

        // Switch to project folder's newest session and save.
        assert!(flow.click(Id::AlwaysToProject, 1.6).is_empty());
        assert_eq!(
            flow.click(Id::AlwaysSave, 1.7),
            [Action::SaveRule {
                kind: RuleKind::Site,
                key: "github.com/acme/web".into(),
                target: "/Users/you/code/acme-web".into(),
            }]
        );
        let saved = done(&flow, 1.7);
        assert!(saved.always_popover.is_none());
        assert_eq!(saved.always_button, None);
        assert_eq!(saved.why.as_deref(), Some("Rule saved"));

        // 2) Terminal working folder rule (never "any terminal app window").
        let mut flow = Flow::new();
        flow.input(
            Input::RuleMatch(Some(RuleMatch::Terminal {
                display: "~/code/acme-web".into(),
                folder: "/Users/you/code/acme-web".into(),
            })),
            0.0,
        );
        flow.input(
            Input::Routed(Route::Guess {
                suggested: vec![Dest::new("ACME", "same folder").session("ses_acme")],
                recent: Vec::new(),
                site: None,
            }),
            0.1,
        );
        flow.click(Id::QuickSend, 0.2);
        flow.click(Id::Always, 0.3);
        assert_eq!(
            flow.click(Id::AlwaysSave, 0.4),
            [Action::SaveRule {
                kind: RuleKind::Terminal,
                key: "/Users/you/code/acme-web".into(),
                target: "ses_acme".into(),
            }]
        );

        // 3) All rules… footer link dismisses the capsule and opens Modal::RoutingRules.
        let mut flow = Flow::new();
        flow.input(
            Input::RuleMatch(Some(RuleMatch::App {
                bundle_id: "anomaly.hex".into(),
                name: "Hex".into(),
            })),
            0.0,
        );
        flow.input(
            Input::Routed(Route::Guess {
                suggested: vec![Dest::new("HEX", "recent").session("ses_hex")],
                recent: Vec::new(),
                site: None,
            }),
            0.1,
        );
        flow.click(Id::QuickSend, 0.2);
        flow.click(Id::Always, 0.3);
        assert_eq!(flow.click(Id::OpenRules, 0.4), [Action::OpenRules]);
        assert_eq!(flow.pres(0.4), Pres::Hidden);
    }

    /// A Jev or "Same as last" auto-send offers `Always…`: turning the pick
    /// into a rule pauses the send while Kit chooses, and saving it lets the
    /// send go on.
    #[test]
    fn an_auto_sent_capture_can_become_a_rule_from_always() {
        use super::super::surface::Id;
        use crate::capture_host::CapsuleKeys;
        use scrawl_capture::RuleKind;

        let site = RuleMatch::Site {
            subpath: Some("github.com/acme/web".into()),
            host: "github.com".into(),
            default_subpath: true,
        };
        for by in [AutoSendBy::Jev, AutoSendBy::LastPick] {
            let mut flow = Flow::new();
            flow.input(Input::RuleMatch(Some(site.clone())), 0.0);
            let to = Dest::new("ACME", "suggested")
                .session("ses_acme")
                .directory(Some("/Users/you/code/acme-web".into()));
            flow.input(
                Input::Routed(Route::Rule {
                    to: to.clone(),
                    suggested: vec![to],
                    recent: Vec::new(),
                    site: Some("github.com/acme/web".into()),
                    by,
                }),
                0.1,
            );
            let sending = done(&flow, 0.1);
            assert_eq!(sending.text, "Sending to ACME", "{by:?}");
            assert_eq!(sending.always_button, Some(false), "{by:?}");
            let provenance = match by {
                AutoSendBy::Jev => "Smart",
                _ => "Same as last",
            };
            assert_eq!(sending.why.as_deref(), Some(provenance), "{by:?}");
            assert!(sending.undo && sending.countdown.is_some(), "{by:?}");

            // Opening it holds the send: the ring stands still, the router
            // waits, and the capsule stays up.
            assert_eq!(
                flow.click(Id::Always, 0.5),
                [Action::Hold(true)],
                "{by:?} holds the router's send"
            );
            let open = done(&flow, 0.5);
            assert_eq!(open.always_button, Some(true), "{by:?}");
            assert_eq!(open.countdown, None, "{by:?}: the ring stands still");
            assert_eq!(flow.next_due(0.5), None, "{by:?}");
            assert!(!flow.tick(30.0), "{by:?}: it waits while Kit chooses");
            assert_eq!(
                flow.keys(),
                Some(CapsuleKeys::Popover),
                "{by:?}: Escape closes it, the shortcut starts a new capture"
            );
            let config = open.always_popover.expect("the configurator opens");
            assert!(config.use_subpath && config.to_session, "{by:?}");
            assert_eq!(config.session_id, "ses_acme", "{by:?}");
            assert_eq!(
                config
                    .project_dir
                    .as_ref()
                    .map(|(dir, name)| (dir.as_str(), name.as_str())),
                Some(("/Users/you/code/acme-web", "acme-web")),
                "{by:?}"
            );

            // Scope and target switch as they do on a pick's send.
            assert!(flow.click(Id::AlwaysScopeWide, 0.6).is_empty(), "{by:?}");
            assert!(flow.click(Id::AlwaysToProject, 0.7).is_empty(), "{by:?}");
            let chosen = done(&flow, 0.7).always_popover.expect("still open");
            assert!(!chosen.use_subpath && !chosen.to_session, "{by:?}");

            // Saving it makes the pick a rule and lets the send go.
            let mut actions = flow.click(Id::AlwaysSave, 0.8);
            assert_eq!(
                actions.remove(0),
                Action::SaveRule {
                    kind: RuleKind::Site,
                    key: "github.com".into(),
                    target: "/Users/you/code/acme-web".into(),
                },
                "{by:?}"
            );
            assert_eq!(
                actions,
                [Action::Hold(false)],
                "{by:?}: the router's send goes on"
            );
            let saved = done(&flow, 0.8);
            assert!(saved.always_popover.is_none(), "{by:?}");
            assert_eq!(saved.always_button, None, "{by:?}: the pick is a rule now");
            assert_eq!(saved.why.as_deref(), Some("Rule saved"), "{by:?}");
            assert!(saved.undo, "{by:?}");
            assert_eq!(
                saved.countdown,
                Some(0.8 + send_hold_s()),
                "{by:?}: the send has its whole hold again"
            );
        }
    }

    /// Closing `Always…` resumes the send with the time it had left, so the
    /// capsule neither sits held forever nor rushes off.
    #[test]
    fn closing_the_always_configurator_resumes_the_send_countdown() {
        use super::super::surface::Id;
        let mut flow = Flow::new();
        flow.input(
            Input::RuleMatch(Some(RuleMatch::App {
                bundle_id: "anomaly.hex".into(),
                name: "Hex".into(),
            })),
            0.0,
        );
        let to = Dest::new("HEX", "Jev").session("ses_hex");
        flow.input(
            Input::Routed(Route::Rule {
                to: to.clone(),
                suggested: vec![to],
                recent: Vec::new(),
                site: None,
                by: AutoSendBy::Jev,
            }),
            0.0,
        );

        // Half a second in, the ring has a second left when it's held.
        assert_eq!(flow.click(Id::Always, 0.5), [Action::Hold(true)]);
        assert_eq!(flow.next_due(0.5), None);
        // Escape closes the configurator, and the capture shortcut stays
        // free to start a new capture while it is open.
        assert_eq!(
            flow.keys(),
            Some(crate::capture_host::CapsuleKeys::Popover),
            "the capture shortcut is not the popover's"
        );
        assert_eq!(flow.click(Id::Always, 1.0), [Action::Hold(false)]);
        let folded = done(&flow, 1.0);
        assert!(folded.always_popover.is_none());
        assert_eq!(folded.always_button, Some(false));
        assert_eq!(
            folded.countdown,
            Some(1.0 + (send_hold_s() - 0.5)),
            "it goes on with the time it had left"
        );
        assert_eq!(flow.next_due(1.0), folded.countdown);

        // Escape closes it the same way.
        assert_eq!(flow.click(Id::Always, 1.2), [Action::Hold(true)]);
        assert_eq!(flow.input(Input::Escape, 1.4), [Action::Hold(false)]);
        let escaped = done(&flow, 1.4);
        assert!(escaped.always_popover.is_none());
        assert_eq!(escaped.always_button, Some(false));
        assert!(escaped.countdown.is_some());
    }

    /// A bare `localhost` or an unbundled dev build teaches no rule: the
    /// button would do nothing, so a Jev auto-send never shows it.
    #[test]
    fn an_auto_send_with_no_scope_to_save_offers_no_always_button() {
        use super::super::surface::Id;
        let mut flow = Flow::new();
        let to = Dest::new("ACME", "Jev").session("ses_acme");
        flow.input(
            Input::Routed(Route::Rule {
                to: to.clone(),
                suggested: vec![to],
                recent: Vec::new(),
                site: None,
                by: AutoSendBy::Jev,
            }),
            0.0,
        );
        let shown = done(&flow, 0.0);
        assert_eq!(shown.always_button, None, "no rule scope to save");
        assert!(shown.undo, "the send can still be taken back");
        assert_eq!(flow.next_due(0.0), Some(send_hold_s()));

        assert!(flow.click(Id::Always, 0.1).is_empty());
        let still = done(&flow, 0.1);
        assert_eq!(still.always_button, None);
        assert!(still.always_popover.is_none());
        assert_eq!(flow.next_due(0.1), Some(send_hold_s()), "the send goes on");
    }

    #[test]
    fn queued_split_chip_opens_send_to_list_to_redirect_or_cancel() {
        use super::super::surface::Id;

        let mut flow = Flow::new();
        flow.input(Input::Routed(guess()), 0.0);
        flow.click(Id::QuickSend, 0.2);
        flow.input(
            Input::Delivered(Delivered::Queued {
                to: "SEER".into(),
                why: "OpenCode is starting".into(),
            }),
            0.4,
        );
        let q = done(&flow, 0.4);
        assert_eq!(q.text, "Queued");
        assert_eq!(
            q.split,
            Some(SplitChip::queued(
                "SEER".into(),
                "OpenCode is starting".into()
            ))
        );

        // Clicking ⌄ opens the searchable Send-to list marked queued.
        assert!(flow.click(Id::More, 0.5).is_empty());
        let (_, list) = done(&flow, 0.5).open.expect("list opened from queued");
        assert!(list.queued);
        // Clicking another session redirects.
        assert_eq!(
            flow.click(Id::Row(1), 0.6),
            [Action::Send {
                to: "HEX".into(),
                always: None,
            }]
        );

        // Or Cancel send cancels the queued send.
        let mut flow = Flow::new();
        flow.input(
            Input::Delivered(Delivered::Queued {
                to: "SEER".into(),
                why: "OpenCode is starting".into(),
            }),
            0.0,
        );
        flow.click(Id::More, 0.2);
        assert_eq!(
            flow.click(Id::Undo, 0.3),
            [Action::Undo { to: String::new() }]
        );
        let cancelled = done(&flow, 0.3);
        assert_eq!(cancelled.text, "Taken back");
        assert!(
            cancelled.open.is_some(),
            "the list it was opened from comes back"
        );
        assert_eq!(
            rows(&flow, 0.3),
            ["SEER"],
            "with the cancelled session once"
        );
    }

    #[test]
    fn auto_send_provenance_shows_rule_or_jev_and_clears_when_delivered() {
        let mut flow = Flow::new();
        let to = Dest::new("ACME", "Jev").session("ses_acme");
        flow.input(
            Input::Routed(Route::Rule {
                to: to.clone(),
                suggested: vec![to],
                recent: Vec::new(),
                site: None,
                by: AutoSendBy::Jev,
            }),
            0.0,
        );
        let pre = done(&flow, 0.0);
        assert_eq!(pre.text, "Sending to ACME");
        assert!(pre.strong_text);
        assert_eq!(pre.why.as_deref(), Some("Smart"));
        assert!(pre.undo);

        flow.input(Input::Settled, 0.5);
        let post = done(&flow, 0.5);
        assert_eq!(post.text, "Sent to ACME");
        assert!(post.strong_text);
        assert_eq!(post.why, None);
    }

    #[test]
    fn the_permission_helper_asks_follows_the_grant_and_records_once_ready() {
        use super::super::surface::Id;
        let screen = CaptureNeed::ScreenRecording;
        let mut flow = Flow::new();
        // News of a grant with no helper up shows nothing.
        flow.input(Input::Permission(screen, Grant::Ready), 0.5);
        assert_eq!(flow.pres(0.5), Pres::Hidden);

        flow.input(Input::NeedsPermission(screen, AskedBy::Capture), 1.0);
        let shown = done(&flow, 1.0);
        assert_eq!(shown.lead, Lead::Warning);
        assert_eq!(shown.text, "Hex needs Screen Recording");
        assert_eq!(shown.why, None);
        assert_eq!(shown.ask.as_deref(), Some("Allow"));
        assert!(shown.ask_button);
        assert_eq!(flow.keys(), None);

        assert_eq!(flow.click(Id::Ask, 2.0), vec![Action::Allow(screen)]);
        // Still off: it waits on System Settings, and the shortcut again
        // leaves it as it stands.
        flow.input(Input::Permission(screen, Grant::Off), 3.0);
        flow.input(Input::NeedsPermission(screen, AskedBy::Capture), 4.0);
        let waiting = done(&flow, 4.0);
        assert_eq!(
            waiting.why.as_deref(),
            Some("turn Hex on in System Settings")
        );
        // It waits a good while, and never folds under the pointer.
        flow.tick(60.0);
        assert_ne!(flow.pres(60.0), Pres::Hidden);

        flow.input(Input::Permission(screen, Grant::Restart), 61.0);
        let restart = done(&flow, 61.0);
        assert_eq!(restart.text, "Screen Recording allowed");
        assert_eq!(
            restart.why.as_deref(),
            Some("restart Hex to start annotating")
        );
        assert_eq!(restart.ask.as_deref(), Some("Restart Hex"));
        assert!(restart.ask_button);
        assert_eq!(flow.click(Id::Ask, 62.0), vec![Action::Restart]);

        flow.input(Input::Permission(screen, Grant::Ready), 63.0);
        let ready = done(&flow, 63.0);
        assert_eq!(ready.lead, Lead::Check);
        assert_eq!(ready.ask.as_deref(), Some("Annotate"));
        assert!(ready.ask_keys);
        assert_eq!(
            flow.click(Id::Ask, 64.0),
            vec![Action::Record(Mode::Screen)]
        );
        assert_eq!(flow.pres(64.0), Pres::Hidden);

        // Unanswered, it folds; ✕ closes it at once.
        flow.input(
            Input::NeedsPermission(CaptureNeed::Microphone, AskedBy::Capture),
            70.0,
        );
        assert_eq!(done(&flow, 70.0).text, "Hex needs Microphone");
        assert!(flow.tick(70.0 + PERMISSION_HOLD_S));
        assert_eq!(flow.pres(70.0 + PERMISSION_HOLD_S), Pres::Hidden);
        flow.input(Input::NeedsPermission(screen, AskedBy::Capture), 300.0);
        flow.click(Id::Close, 301.0);
        assert_eq!(flow.pres(301.0), Pres::Hidden);
        // A capture that starts takes its place.
        flow.input(Input::NeedsPermission(screen, AskedBy::Capture), 302.0);
        flow.input(Input::Stage(Stage::Recording), 303.0);
        assert!(matches!(flow.pres(303.0), Pres::Recording { .. }));
    }

    /// Screen recording's permission helper says Record and restart for
    /// recording, not Annotate's action or wording, while Annotate keeps its
    /// own helper copy.
    #[test]
    fn recording_permission_helper_uses_recording_messaging() {
        use super::super::surface::Id;
        let screen = CaptureNeed::ScreenRecording;
        let mut flow = Flow::new();
        flow.input(
            Input::NeedsPermission(screen, AskedBy::Screenshots { record: true }),
            1.0,
        );
        assert_eq!(done(&flow, 1.0).text, "Hex needs Screen Recording");
        flow.input(Input::Permission(screen, Grant::Restart), 2.0);
        let restart = done(&flow, 2.0);
        assert_eq!(
            restart.why.as_deref(),
            Some("restart Hex to start recording")
        );
        flow.input(Input::Permission(screen, Grant::Ready), 3.0);
        let ready = done(&flow, 3.0);
        assert_eq!(ready.ask.as_deref(), Some("Record"));
        assert!(ready.ask_keys);
        assert_eq!(
            flow.click(Id::Ask, 4.0),
            vec![Action::OpenScreenshots { record: true }]
        );

        let mut annotate = Flow::new();
        annotate.input(Input::NeedsPermission(screen, AskedBy::Capture), 1.0);
        annotate.input(Input::Permission(screen, Grant::Ready), 2.0);
        assert_eq!(done(&annotate, 2.0).ask.as_deref(), Some("Annotate"));
    }

    /// Labs › Screenshots' permission helper returns to its picker in the
    /// mode its shortcut asked for, never to Annotate's whole-screen
    /// recording. Annotate's own helper still records.
    #[test]
    fn a_granted_screenshots_permission_reopens_its_picker() {
        use super::super::surface::Id;
        let screen = CaptureNeed::ScreenRecording;
        for (record, action) in [
            (true, Action::OpenScreenshots { record: true }),
            (false, Action::OpenScreenshots { record: false }),
        ] {
            let mut flow = Flow::new();
            flow.input(
                Input::NeedsPermission(screen, AskedBy::Screenshots { record }),
                1.0,
            );
            assert_eq!(done(&flow, 1.0).text, "Hex needs Screen Recording");
            flow.input(Input::Permission(screen, Grant::Ready), 2.0);
            assert_eq!(flow.click(Id::Ask, 3.0), vec![action]);
            assert_eq!(flow.pres(3.0), Pres::Hidden, "the helper folds");
        }

        // The newest ask is what the grant returns to: Annotate asked
        // first, then the record shortcut.
        let mut flow = Flow::new();
        flow.input(Input::NeedsPermission(screen, AskedBy::Capture), 1.0);
        flow.input(
            Input::NeedsPermission(screen, AskedBy::Screenshots { record: true }),
            2.0,
        );
        flow.input(Input::Permission(screen, Grant::Ready), 3.0);
        assert_eq!(
            flow.click(Id::Ask, 4.0),
            vec![Action::OpenScreenshots { record: true }]
        );
        // The other way round, Annotate records its own capture.
        let mut flow = Flow::new();
        flow.input(
            Input::NeedsPermission(screen, AskedBy::Screenshots { record: false }),
            1.0,
        );
        flow.input(Input::NeedsPermission(screen, AskedBy::Capture), 2.0);
        flow.input(Input::Permission(screen, Grant::Ready), 3.0);
        assert_eq!(flow.click(Id::Ask, 4.0), vec![Action::Record(Mode::Screen)]);
    }

    #[test]
    fn second_shortcut_on_compact_copied_capsule_opens_session_search() {
        use crate::capture_host::CapsuleKeys;
        let mut flow = Flow::new();
        flow.input(Input::Routed(guess()), 0.0);
        let compact = done(&flow, 0.0);
        assert_eq!(compact.text, "Copied");
        assert!(compact.open.is_none());
        assert_eq!(
            flow.keys(),
            Some(CapsuleKeys::Suggest {
                cycle: false,
                search: false,
            }),
            "compact Copied capsule claims the capture shortcut for search"
        );
        // Second shortcut opens the searchable session list without recording.
        assert!(flow.input(Input::Record, 0.5).is_empty());
        let (_, list) = done(&flow, 0.5).open.expect("search list opens");
        assert_eq!(list.title, "All sessions");
        assert!(!list.suggesting());
        assert_eq!(
            flow.keys(),
            Some(CapsuleKeys::List),
            "open search list hands the shortcut back to the listener to record anew"
        );
        // Once search is already open, Record does not hijack or mutate it.
        assert!(flow.input(Input::Record, 0.8).is_empty());
        assert_eq!(flow.keys(), Some(CapsuleKeys::List));
    }

    #[test]
    fn second_shortcut_on_compact_queued_capsule_opens_session_search() {
        use crate::capture_host::CapsuleKeys;
        let mut flow = Flow::new();
        flow.input(Input::Routed(guess()), 0.0);
        flow.input(
            Input::Delivered(Delivered::Queued {
                to: "SEER".into(),
                why: "OpenCode is offline".into(),
            }),
            0.5,
        );
        let compact = done(&flow, 0.5);
        assert_eq!(compact.text, "Queued");
        assert!(compact.open.is_none());
        assert_eq!(
            flow.keys(),
            Some(CapsuleKeys::Suggest {
                cycle: false,
                search: false,
            }),
            "compact Queued capsule claims the capture shortcut for search"
        );
        assert!(flow.input(Input::Record, 1.0).is_empty());
        let (_, list) = done(&flow, 1.0).open.expect("search list opens");
        assert_eq!(list.title, "All sessions");
        assert!(list.queued);
        assert_eq!(flow.keys(), Some(CapsuleKeys::List));
    }

    #[test]
    fn clipboard_only_and_unreachable_capsules_never_claim_the_shortcut() {
        let mut clipboard_only = Flow::new();
        clipboard_only.input(Input::Routed(Route::Nothing { recent: Vec::new() }), 0.0);
        assert_eq!(clipboard_only.keys(), None);
        assert!(clipboard_only.input(Input::Record, 0.5).is_empty());
        assert!(done(&clipboard_only, 0.5).open.is_none());

        let mut no_answer_empty = Flow::new();
        no_answer_empty.input(Input::Routed(Route::NoAnswer { recent: Vec::new() }), 0.0);
        assert_eq!(no_answer_empty.keys(), None);

        let mut unreachable = Flow::new();
        unreachable.input(
            Input::Routed(Route::Unreachable {
                why: "OpenCode isn't running".into(),
            }),
            0.0,
        );
        assert_eq!(unreachable.keys(), None);
        assert!(unreachable.input(Input::Record, 0.5).is_empty());
        assert!(done(&unreachable, 0.5).open.is_none());
    }
}
