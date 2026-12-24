//! The Meetings pane: recorded calls by day with their status, search, a
//! detail with notes, the live or final transcript as turns, Copy transcript,
//! Rename, an overflow menu (copy summary, reveal, summarize, delete), and the
//! two-step trash confirmation. Recording is started and stopped from the
//! header, whose `Recordings | Settings` switch also shows the feature's
//! settings (When a call starts, After a meeting, Export, Advanced). With
//! Meetings off, the pane shows its one-screen setup.
//!
//! The pane reads [`Meeting`] values the host or window loads (formatted with
//! `meeting::day_label`, `meeting::clock`, and the coalesced transcript) and
//! sends [`MeetingRequest`]s back. Scenes feed [`MeetingsPane::fixture`].

use std::time::{Duration, Instant};

use rune::{El, TextEdit, Tx, col, row, text};
use rune_kit::{
    Button, ButtonVariant, ControlSize, Loader, Menu as KitMenu, MenuItem, Placement, TextInput,
};

use super::controls::{
    ButtonKind, DESCRIPTION, METRICS, Paint, PushSize, button, card, page, pulsing_dot,
    segmented_tx,
};
use super::list_detail::{self as ld, Item};
use super::lists::{Tone, dismissible_error_panel, error_panel, status_pill};
use super::notes_writer::NotesWriter;
use super::platform::MeetingRequest;
use super::{Menu, Ui};
use crate::desktop::file_dialog::{Dialog, Filter, Pending, Target};
use crate::desktop::i18n::{tr, tr_fill, tr_named};

mod again;
pub(in crate::rune_ui) mod audio_source;
mod detail;
mod fixture;
mod header;
pub(in crate::rune_ui) mod radar_terms;
mod selection;
mod setup;
mod tags;

use detail::*;
pub(in crate::rune_ui) use header::{handle_escape, header_back, header_title};

pub(super) static MORE_ICON: rune::Icon = rune::Icon {
    name: "hex-more",
    view: 16.0,
    body: r#"<circle cx="3.5" cy="8" r="1.25" fill="currentColor"/><circle cx="8" cy="8" r="1.25" fill="currentColor"/><circle cx="12.5" cy="8" r="1.25" fill="currentColor"/>"#,
};

// Only the macOS host reports the states fixtures do not show.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Status {
    Starting,
    Recording,
    Transcribing,
    Complete,
    Interrupted,
    Failed,
}

impl Status {
    pub(super) fn is_active(self) -> bool {
        matches!(self, Self::Starting | Self::Recording | Self::Transcribing)
    }
}

/// One speaker turn. `mine` is the microphone side ("You").
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Turn {
    pub(super) mine: bool,
    /// The remote speaker's name, when the meeting could name them.
    pub(super) name: Option<crate::meeting::SpeakerName>,
    /// The remote speaker's anonymous voice cluster (`Speaker 1`, …), when
    /// separated by voice without a display name.
    pub(super) voice: Option<crate::meeting::VoiceCluster>,
    pub(super) start_ms: u64,
    pub(super) text: String,
    /// A silence of 30 s or more before this turn.
    pub(super) pause_before_ms: Option<u64>,
    /// The published lines this displayed turn covers. Adjacent same-speaker
    /// entries within three seconds coalesce here, so deleting the turn
    /// deletes every line under it.
    pub(super) entries: Vec<crate::meeting::TranscriptEntryKey>,
}

/// One topic of a meeting (Labs), from `start_ms` to
/// the next chapter's start.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Chapter {
    pub(super) title: String,
    pub(super) summary: String,
    pub(super) start_ms: u64,
    /// What Copy section copies, from the same transcript lines as the menu
    /// bar and `hex meetings show --chapter`.
    pub(super) markdown: String,
}

// Only the macOS host reports the states fixtures do not show.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
#[derive(Clone, Debug, Eq)]
pub(super) enum Transcript {
    Loaded {
        turns: std::sync::Arc<[Turn]>,
        /// Lowercased turn texts joined by spaces, built once per loaded transcript.
        search: std::sync::Arc<str>,
    },
    Unavailable(String),
}

impl PartialEq for Transcript {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Loaded { turns: left, .. }, Self::Loaded { turns: right, .. }) => {
                std::sync::Arc::ptr_eq(left, right) || left == right
            }
            (Self::Unavailable(left), Self::Unavailable(right)) => left == right,
            _ => false,
        }
    }
}

impl Transcript {
    pub(super) fn loaded(turns: Vec<Turn>) -> Self {
        let cap = turns.iter().map(|turn| turn.text.len() + 1).sum();
        let mut search = String::with_capacity(cap);
        for (index, turn) in turns.iter().enumerate() {
            if index > 0 {
                search.push(' ');
            }
            search.extend(turn.text.chars().flat_map(char::to_lowercase));
        }
        Self::Loaded {
            turns: turns.into(),
            search: search.into(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Meeting {
    pub(super) id: String,
    pub(super) title: String,
    pub(super) title_source: crate::meeting::TitleSource,
    pub(super) status: Status,
    /// `Today`, `Yesterday`, or a date, from `meeting::day_label`.
    pub(super) day: String,
    /// The start time, from `meeting::clock`.
    pub(super) clock: String,
    /// The start time on the 12-hour clock (`2:30 PM`), for stripping legacy
    /// default suffixes after switching to a 24-hour OS clock.
    pub(super) twelve_hour_clock: String,
    /// The start time on the 24-hour clock (`14:30`), for stripping legacy
    /// default suffixes after switching to a 12-hour OS clock.
    pub(super) twenty_four_hour_clock: String,
    pub(super) duration_ms: u64,
    pub(super) app: Option<String>,
    /// The user's tags (Labs › Meeting tags).
    pub(super) tags: Vec<String>,
    pub(super) summary: Option<String>,
    pub(super) notes_running: bool,
    /// Labs › Transcribe meetings again: the run under way, or how the
    /// last one failed.
    pub(super) again: Option<crate::meeting::retranscribe::Progress>,
    /// It keeps the transcript the last run replaced, to restore.
    pub(super) has_previous: bool,
    /// The exported Markdown while it still exists, which `Reveal Markdown`
    /// selects and Trash takes too; otherwise the recording folder, which
    /// only labels Trash.
    pub(super) reveal: crate::meeting::RevealTarget,
    /// The meeting's recording folder, which `Reveal files` always opens.
    pub(super) folder: std::path::PathBuf,
    pub(super) error: Option<String>,
    /// True while at least one recorded audio track is still saved on disk.
    pub(super) has_saved_audio: bool,
    pub(super) export_error: Option<String>,
    pub(super) notes_error: Option<String>,
    pub(super) live_error: Option<String>,
    /// The microphone was digitally silent for part of this recording.
    pub(super) microphone_warning: Option<crate::meeting::TrackWarning>,
    pub(super) transcript: Transcript,
    pub(super) chapters: std::sync::Arc<[Chapter]>,
    /// Imported from an audio file (Labs › Import audio): its one track is
    /// labelled Speaker.
    pub(super) imported: bool,
    /// How long it is kept once finished, as `MeetingRetention::label`;
    /// `None` when it is kept for good.
    pub(super) kept_for: Option<&'static str>,
}

impl Meeting {
    fn turns(&self) -> &[Turn] {
        match &self.transcript {
            Transcript::Loaded { turns, .. } => turns,
            Transcript::Unavailable(_) => &[],
        }
    }

    fn matches_query(&self, query: &str, tags_on: bool) -> bool {
        if query.is_empty() {
            return true;
        }
        if let Transcript::Loaded { search, .. } = &self.transcript
            && search.contains(query)
        {
            return true;
        }
        let mut header = format!(
            "{} {} {}",
            self.title,
            self.app.as_deref().unwrap_or_default(),
            self.summary.as_deref().unwrap_or_default()
        );
        if tags_on {
            for tag in &self.tags {
                header.push(' ');
                header.push_str(tag);
            }
        }
        header.to_lowercase().contains(query)
    }
}

/// What the pane shows, picked in its header.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum View {
    #[default]
    Recordings,
    Settings,
}

/// Meetings is on, so the pane lists recordings and settings instead of the
/// setup screen (`MeetingSettings::available`; scenes leave `developer` off).
pub(super) fn available(ui: &Ui) -> bool {
    !crate::policy::Policy::current().locks(crate::policy::Lock::Meetings)
        && (ui.settings.meetings.enabled || ui.platform.developer)
}

/// Whether the pane shows its setup screen, which names itself: no pane
/// header sits above it. A managed Meetings shows its locked row instead.
pub(super) fn setup_shown(ui: &Ui) -> bool {
    !available(ui) && !crate::policy::Policy::current().locks(crate::policy::Lock::Meetings)
}

/// Whether something can write a meeting's notes when asked: OpenCode once
/// Summaries chooses it, otherwise Apple Intelligence on a Mac that has it.
fn notes_available(ui: &Ui) -> bool {
    ui.settings.meetings.summaries == crate::app_settings::MeetingSummaries::OpenCode
        || apple_intelligence_here(ui)
}

/// Whether this Mac has Apple Intelligence: the other half of the writer
/// choice, which [`NotesWriter`] makes with the Summaries setting.
fn apple_intelligence_here(ui: &Ui) -> bool {
    ui.platform.caps.os == super::platform::Os::Macos && ui.platform.notes.is_available()
}

/// What writes the notes now, as the generator picks it.
fn notes_running_label(ui: &Ui) -> &'static str {
    NotesWriter::for_choice(ui.settings.meetings.summaries, apple_intelligence_here(ui))
        .running_label()
}

/// Which stage of a meeting failed, so the pane never tells the user their
/// call wasn't recorded when its audio was saved and only transcription failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MeetingFailureKind {
    Recording,
    Transcription,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct RuntimeError {
    pub(super) kind: MeetingFailureKind,
    pub(super) message: String,
}

#[derive(Default)]
pub(super) struct MeetingsPane {
    pub(super) view: View,
    /// Newest first, as the store lists them.
    pub(super) meetings: Vec<Meeting>,
    error: Option<String>,
    /// The last recording that could not start or finish.
    pub(super) runtime_error: Option<RuntimeError>,
    /// The last audio file that could not be imported (Labs › Import audio).
    pub(super) import_error: Option<String>,
    /// The audio file dialog while it is open.
    import_chooser: Option<Pending>,
    pub(super) search: TextEdit,
    pub(super) selected: Option<String>,
    pub(super) renaming: Option<String>,
    pub(super) rename: TextEdit,
    /// The meeting whose tags are being edited (Labs › Meeting tags).
    pub(super) tagging: Option<String>,
    /// The tag being typed.
    pub(super) tag_draft: TextEdit,
    /// The Recordings list shows only meetings with this tag.
    pub(super) tag_filter: Option<String>,
    /// Tags the pane saved that listings have not reported yet, by meeting.
    saved_tags: tags::Saved,
    pub(super) delete_armed: Option<String>,
    /// The selected transcript lines (Labs › Delete transcript lines).
    pub(super) selection: selection::Selection,
    action_error: Option<String>,
    /// Transcribe again's chosen language, for the meeting whose row shows.
    pub(super) again: Option<again::Pending>,
    /// The last transcript edit that failed.
    pub(super) edit_error: Option<String>,
    /// What was last copied (meeting, what) and when, for the button's
    /// "Copied" during [`COPIED_FEEDBACK`].
    copied: Option<(String, String, Instant)>,
    pub(super) start_pending: bool,
    pub(super) stop_pending: bool,
    pub(in crate::rune_ui) radar_terms: radar_terms::RadarTermsDraft,
    /// Where Linux and Windows perform meeting requests.
    #[cfg(not(target_os = "macos"))]
    pub(super) local: super::meetings_host::LocalMeetings,
}

/// `42 min` or `1 h 05 min`; anything under a minute reads `1 min`.
pub(super) fn length(milliseconds: u64) -> String {
    let minutes = (milliseconds / 60_000).max(1);
    match minutes {
        1..=59 => tr_fill("{} min", &minutes.to_string()),
        _ => tr_named(
            "{hours} h {minutes} min",
            &[
                ("hours", &(minutes / 60).to_string()),
                ("minutes", &format!("{:02}", minutes % 60)),
            ],
        ),
    }
}

/// Speaker turns as Markdown, delegating to the canonical meeting renderer.
fn transcript_markdown(turns: &[Turn], imported: bool) -> String {
    crate::meeting::render_turns_markdown(
        turns
            .iter()
            .map(|turn| (turn.label(imported), turn.start_ms, turn.text.as_str())),
    )
}

impl MeetingsPane {
    fn meeting(&self, id: &str) -> Option<&Meeting> {
        self.meetings.iter().find(|meeting| meeting.id == id)
    }

    fn active(&self) -> Option<&Meeting> {
        self.meetings
            .iter()
            .find(|meeting| meeting.status.is_active())
    }

    /// The meetings the list shows: those matching search and, while
    /// `tags_on` (Labs › Meeting tags), the tag filter.
    pub(super) fn visible(&self, tags_on: bool) -> Vec<&Meeting> {
        let query = self.search.text.trim().to_lowercase();
        let filter = self.tag_filter.as_deref().filter(|_| tags_on);
        self.meetings
            .iter()
            .filter(|meeting| meeting.matches_query(&query, tags_on))
            .filter(|meeting| tags::matches_filter(meeting, filter))
            .collect()
    }

    /// Adopts a fresh listing: follows a recording that just started,
    /// settles the Start/Stop buttons, and drops a selection that is gone.
    pub(super) fn adopt(&mut self, listed: Result<Vec<Meeting>, String>) {
        let mut meetings = match listed {
            Ok(meetings) => meetings,
            Err(error) => {
                self.error = Some(error);
                return;
            }
        };
        let active = meetings.iter().find(|meeting| meeting.status.is_active());
        let previous = self.active().map(|meeting| meeting.id.clone());
        if let Some(active) = active {
            self.start_pending = false;
            if previous.as_deref() != Some(active.id.as_str()) {
                self.select(active.id.clone());
            }
        }
        if active.is_none_or(|meeting| meeting.status == Status::Transcribing) {
            self.stop_pending = false;
        }
        if let Some(selected) = &self.selected
            && !meetings.iter().any(|meeting| &meeting.id == selected)
        {
            self.selected = None;
            self.selection.stop();
        }
        tags::keep_saved(&mut self.saved_tags, &mut meetings);
        self.meetings = meetings;
        self.error = None;
        // A filter on a tag no recording has any more would hide them all.
        if let Some(filter) = &self.tag_filter
            && !tags::known(self)
                .iter()
                .any(|tag| crate::meeting::tags::same_tag(tag, filter))
        {
            self.tag_filter = None;
        }
    }

    pub(super) fn select(&mut self, id: String) {
        if self.selected.as_deref() != Some(id.as_str()) {
            self.renaming = None;
            self.tagging = None;
            self.delete_armed = None;
            self.action_error = None;
            self.selection.stop();
        }
        self.selected = Some(id);
    }
}

/// Sends `request` where it is carried out (on Linux and Windows, the
/// window's own meetings, not the OS host, which ignores meeting requests).
pub(super) fn ask(ui: &mut Ui, request: MeetingRequest) -> bool {
    match ui.send_meeting(request) {
        Ok(()) => true,
        Err(error) => {
            ui.meetings.action_error = Some(error);
            false
        }
    }
}

fn start(ui: &mut Ui) {
    ui.meetings.start_pending = ask(ui, MeetingRequest::Start);
}

fn stop(ui: &mut Ui) {
    ui.meetings.stop_pending = ask(ui, MeetingRequest::Stop);
}

fn start_rename(ui: &mut Ui, id: String) {
    let Some(meeting) = ui.meetings.meeting(&id) else {
        return;
    };
    ui.meetings.rename = TextEdit::new(shown_title(meeting).to_owned());
    ui.meetings.renaming = Some(id);
    ui.open = None;
}

fn finish_rename(ui: &mut Ui) {
    let Some(id) = ui.meetings.renaming.take() else {
        return;
    };
    let title = ui.meetings.rename.text.trim().to_string();
    if title.is_empty() {
        return;
    }
    if ask(
        ui,
        MeetingRequest::Rename {
            id: id.clone(),
            title: title.clone(),
        },
    ) && ui.host.is_fixture()
        && let Some(meeting) = ui.meetings.meetings.iter_mut().find(|m| m.id == id)
    {
        meeting.title = title;
        meeting.title_source = crate::meeting::TitleSource::User;
    }
}

/// The first press arms the confirmation; the confirmation trashes.
fn trash(ui: &mut Ui, id: String) {
    ui.open = None;
    if ui.meetings.delete_armed.as_deref() != Some(id.as_str()) {
        ui.meetings.delete_armed = Some(id);
        return;
    }
    ui.meetings.delete_armed = None;
    if ask(ui, MeetingRequest::Trash(id.clone())) && ui.host.is_fixture() {
        ui.meetings.meetings.retain(|meeting| meeting.id != id);
        ui.meetings.selected = None;
    }
}

/// How long a copy button shows "Copied" before it reads Copy again, as
/// the meeting capsule's do.
const COPIED_FEEDBACK: Duration = Duration::from_millis(1_500);

fn copy(ui: &mut Ui, tx: &mut Tx, id: String, what: impl Into<String>, text: String) {
    tx.copy(text);
    ui.meetings.copied = Some((id, what.into(), Instant::now()));
    tx.wake_after(COPIED_FEEDBACK);
}

impl MeetingsPane {
    /// Whether `what` of meeting `id` was just copied.
    fn copied(&self, id: &str, what: &str) -> bool {
        self.copied
            .as_ref()
            .is_some_and(|(copied, copied_what, _)| copied == id && copied_what == what)
    }

    /// Ends "Copied" once it has shown for [`COPIED_FEEDBACK`]: true when it
    /// ended, else how long until it does.
    fn expire_copied(&mut self, now: Instant) -> Result<bool, Duration> {
        let Some((_, _, at)) = self.copied else {
            return Ok(false);
        };
        let due = at + COPIED_FEEDBACK;
        if due <= now {
            self.copied = None;
            Ok(true)
        } else {
            Err(due - now)
        }
    }
}

/// The pane's frame work: the audio file dialog's answer and the end of a
/// copy button's "Copied". True when either changed what the pane shows.
pub(super) fn poll(ui: &mut Ui, now: Instant, tx: &mut Tx) -> bool {
    poll_import(ui) | poll_copied(ui, now, tx)
}

/// Ends a copy button's "Copied" on time; true when that changed what shows.
fn poll_copied(ui: &mut Ui, now: Instant, tx: &mut Tx) -> bool {
    match ui.meetings.expire_copied(now) {
        Ok(changed) => changed,
        Err(wait) => {
            tx.wake_after(wait);
            false
        }
    }
}

/// The detail's status as a soft pill, while it is one worth showing; a
/// finished meeting shows none.
pub(super) fn status_tag(p: Paint, status: Status, stop_pending: bool) -> Option<El> {
    let (label, tone) = match status {
        Status::Recording if stop_pending => (tr("Transcribing"), Tone::Accent),
        Status::Starting | Status::Recording => (tr("Recording"), Tone::Danger),
        Status::Transcribing => (tr("Transcribing"), Tone::Accent),
        Status::Complete => return None,
        Status::Interrupted => (tr("Interrupted"), Tone::Neutral),
        Status::Failed => (tr("Failed"), Tone::Danger),
    };
    Some(status_pill(p, "status", label, tone))
}

/// Escape in the Meetings pane: the selection's confirmation or selection
/// itself, a rename, or a meeting delete's confirmation. False when none is
/// waiting.
pub(super) fn cancel_edit(ui: &mut Ui) -> bool {
    if ui.meetings.selection.escape() {
        return true;
    }
    let renaming = ui.meetings.renaming.take().is_some();
    let tagging = ui.meetings.tagging.take().is_some();
    let deleting = ui.meetings.delete_armed.take().is_some();
    renaming || tagging || deleting
}

/// The setup screen while Meetings is off; otherwise the header's view
/// switch and Start/Stop, then the recordings or the settings.
pub(super) fn pane(ui: &Ui, p: Paint, layer: &mut Vec<El>) -> (Vec<El>, El) {
    if !available(ui) {
        if !crate::policy::Policy::current().locks(crate::policy::Lock::Meetings) {
            return (Vec::new(), setup::setup(ui, p, layer));
        }
        let content = page(p, "content").child(card(
            p,
            "enable",
            vec![super::platform_settings::meetings_toggle(ui, p)],
        ));
        return (
            Vec::new(),
            super::settings_body(p, "meetings-locked-scroll", content),
        );
    }
    if ui.meetings.view == View::Settings {
        let content =
            page(p, "content").children(super::platform_settings::meetings_settings(ui, p, layer));
        let actions = if p.refined {
            settings_action(ui, p).into_iter().collect()
        } else {
            vec![recording_action(ui, p)]
        };
        return (actions, super::settings_body(p, "settings-scroll", content));
    }
    let action = recording_action(ui, p);
    recordings(ui, p, layer, action)
}

/// Under refined navigation the settings subpage keeps only an active
/// recording's elapsed time in the header; idle Start and Import actions
/// stay on Recordings.
fn settings_action(ui: &Ui, p: Paint) -> Option<El> {
    let active = ui.meetings.active();
    (active.is_some() || ui.meetings.stop_pending).then(|| elapsed_group(p, active))
}

/// The header's `Recordings | Settings` switch, beside the title so it stays
/// put whichever view shows; none while the opt-in card does, and none under
/// refined navigation, where Recordings drills into Settings.
pub(super) fn view_switch(ui: &Ui, p: Paint) -> Option<El> {
    if p.refined || !available(ui) {
        return None;
    }
    let views = [tr("Recordings"), tr("Settings")];
    let selected = match ui.meetings.view {
        View::Recordings => 0,
        View::Settings => 1,
    };
    Some(segmented_tx(
        p,
        "meetings-view",
        tr("View"),
        &views,
        selected,
        |ui: &mut Ui, index: usize, tx: &mut Tx| {
            select_view(
                ui,
                if index == 0 {
                    View::Recordings
                } else {
                    View::Settings
                },
                tx,
            );
        },
    ))
}

pub(super) fn select_view(ui: &mut Ui, view: View, tx: &mut Tx) {
    if ui.meetings.view != view {
        tx.settle();
        ui.leave_pane();
        ui.meetings.view = view;
        ui.meetings.renaming = None;
        ui.meetings.tagging = None;
    }
}

fn search(ui: &Ui, p: Paint, layer: &mut Vec<El>) -> El {
    let field = if p.refined {
        super::controls::search::FilledSearch::new(
            "meetings-search",
            &ui.meetings.search,
            tr("Search meetings"),
            |ui| &mut ui.meetings.search,
        )
        .build(p)
    } else {
        TextInput::new(&ui.meetings.search)
            .placeholder(tr("Search meetings"))
            .width(None)
            .leading_icon(p.k.glyph.search)
            .on_edit(|ui: &mut Ui| &mut ui.meetings.search)
            .build(p.k)
            .key("meetings-search")
    };
    // Labs › Meeting tags: the tag filter sits beside search.
    match tags::filter(ui, p, layer) {
        Some(filter) => row()
            .key("meetings-search-row")
            .gap(4.0)
            .center_y()
            .child(field.grow(1.0).shrink().min_w(0.0))
            .child(filter),
        None => field,
    }
}

/// Start recording, or the active recording's elapsed time and Stop.
fn recording_action(ui: &Ui, p: Paint) -> El {
    let pane = &ui.meetings;
    let busy = |label: &str| {
        text(label)
            .key("meeting-busy")
            .font(DESCRIPTION)
            .color(p.muted())
    };
    let active = pane.active();
    let action = match active.map(|meeting| meeting.status) {
        _ if pane.stop_pending => busy(tr("Finalizing…")),
        Some(Status::Transcribing) => busy(tr("Finalizing…")),
        Some(Status::Starting) => busy(tr("Starting…")),
        // Recording is a state, not the screen's main action.
        Some(Status::Recording) => row()
            .key("stop-meeting-control")
            .gap(12.0)
            .center_y()
            .child(elapsed_group(p, active))
            .children(mute_control(p))
            .child(button(
                p,
                "stop-meeting",
                tr("Stop & transcribe"),
                ButtonKind::Secondary,
                |ui: &mut Ui, _| stop(ui),
            )),
        _ if pane.start_pending => busy(tr("Starting…")),
        _ => button(
            p,
            "start-meeting",
            tr("Start recording"),
            ButtonKind::Primary,
            |ui: &mut Ui, _| start(ui),
        ),
    };
    // Importing is a second way in, never a competing main action.
    if ui.platform.caps.meeting_import && active.is_none() && !pane.start_pending {
        return row()
            .key("meeting-actions")
            .gap(8.0)
            .center_y()
            .child(button(
                p,
                "import-meeting",
                tr("Import audio…"),
                ButtonKind::Secondary,
                |ui: &mut Ui, _| choose_import(ui),
            ))
            .child(action);
    }
    action
}

/// The active recording's pulsing dot and optional elapsed time.
fn elapsed_group(p: Paint, active: Option<&Meeting>) -> El {
    row()
        .key("elapsed-group")
        .gap(6.0)
        .center_y()
        .child(pulsing_dot(p.danger()))
        .children(active.map(|meeting| {
            text(crate::meeting::format_duration(meeting.duration_ms))
                .key("elapsed")
                .font(p.clock())
                .color(p.muted())
        }))
}

/// The refined Recordings header's trailing Settings button.
fn settings_button(p: Paint) -> El {
    Button::new(tr("Settings"))
        .variant(ButtonVariant::Neutral)
        .icon(&rune_theme_opencode::icons::SETTINGS_GEAR)
        .on_press(|ui: &mut Ui, tx: &mut Tx| select_view(ui, View::Settings, tx))
        .build_push(p.k)
        .key("meetings-settings-btn")
}

/// Labs › Mute the microphone while recording: the recording's own
/// microphone switch beside Stop, only while that lab is on. The call's audio
/// keeps recording, so the recording never stops for it; the label reads the
/// switch the controller set, which the recording's own frames pick up.
fn mute_control(p: Paint) -> Option<El> {
    crate::labs::meeting_microphone_mute().then(|| {
        let muted = crate::meeting::microphone_muted();
        button(
            p,
            "mute-meeting-microphone",
            if muted {
                tr("Unmute microphone")
            } else {
                tr("Mute microphone")
            },
            ButtonKind::Secondary,
            move |ui: &mut Ui, _| {
                ask(ui, MeetingRequest::SetMicrophoneMuted(!muted));
            },
        )
    })
}

/// The Import audio file dialog: one supported audio file.
fn choose_import(ui: &mut Ui) {
    if ui.meetings.import_chooser.is_some() {
        return;
    }
    ui.meetings.action_error = None;
    let waker = ui.modes.waker.clone();
    let wake = move || {
        if let Some(waker) = &waker {
            waker();
        }
    };
    ui.meetings.import_chooser = Some(crate::desktop::file_dialog::open(
        Dialog {
            title: tr("Import audio").into(),
            target: Target::File(vec![Filter {
                label: tr("Audio files").into(),
                extensions: &["wav", "m4a", "mp3", "aiff", "aif", "caf"],
            }]),
            directory: dirs::audio_dir(),
        },
        wake,
    ));
}

/// The audio file dialog's answer: a chosen file is imported where meetings
/// are carried out. True when the answer changed what the pane shows.
fn poll_import(ui: &mut Ui) -> bool {
    let Some(choice) = ui.meetings.import_chooser.as_ref().and_then(Pending::poll) else {
        return false;
    };
    ui.meetings.import_chooser = None;
    match choice {
        Ok(Some(path)) => {
            ask(ui, MeetingRequest::Import(path));
        }
        Ok(None) => {}
        Err(error) => ui.meetings.action_error = Some(error),
    }
    true
}

/// An audio file could not be imported; the Meetings pane says why.
pub(crate) fn meeting_import_failed(ui: &mut Ui, error: String) {
    ui.meetings.import_error = Some(error);
}

/// A row's state line: what went wrong or is happening, else the app and
/// length.
fn row_meta(pane: &MeetingsPane, meeting: &Meeting, p: Paint) -> (String, Option<rune::Color>) {
    let (state, ink) = match meeting.status {
        Status::Recording if pane.stop_pending => (Some(tr("Transcribing")), None),
        Status::Starting | Status::Recording => (Some(tr("Recording")), Some(p.danger())),
        Status::Transcribing => (Some(tr("Transcribing")), None),
        Status::Failed => (Some(tr("Failed")), Some(p.danger())),
        Status::Interrupted => (Some(tr("Interrupted")), None),
        Status::Complete if meeting.notes_running => (Some(tr("Summarizing…")), None),
        Status::Complete => (None, None),
    };
    let mut parts: Vec<String> = state.map(String::from).into_iter().collect();
    // A failed row says why in place of its app and length, on the same
    // line, so every row stays two lines.
    if let Some(reason) = failure_reason(meeting) {
        parts.push(reason);
        return (parts.join(" · "), ink);
    }
    parts.extend(meeting.app.clone());
    if !meeting.status.is_active() {
        parts.push(length(meeting.duration_ms));
    }
    (parts.join(" · "), ink)
}

/// The title shown in the list and detail header: drops the trailing
/// ` — <clock>` from Hex's default title (`"Zoom call — 14:05"` or
/// `"Meeting — 09:58"`) when `meeting.title_source` is `TitleSource::Default`
/// and the suffix matches any of the meeting's current, 12-hour, or 24-hour
/// clock strings, since both the row and the detail meta already show the
/// time. User-authored titles stay untouched. Hex saves its default and
/// untitled-event titles in English, so a bare `"Meeting"` is shown in the
/// interface language.
fn shown_title(meeting: &Meeting) -> &str {
    if meeting.title == "Meeting" {
        return tr("Meeting");
    }
    if meeting.title_source != crate::meeting::TitleSource::Default {
        return &meeting.title;
    }
    let Some(prefix) = [
        meeting.clock.as_str(),
        meeting.twelve_hour_clock.as_str(),
        meeting.twenty_four_hour_clock.as_str(),
    ]
    .into_iter()
    .filter(|suffix| !suffix.is_empty())
    .find_map(|suffix| {
        meeting
            .title
            .strip_suffix(suffix)
            .and_then(|rest| rest.strip_suffix(" — "))
    }) else {
        return &meeting.title;
    };
    match meeting.app.as_deref() {
        Some(app) if is_default_call(prefix, app) => prefix,
        None if prefix == "Meeting" => tr("Meeting"),
        _ => &meeting.title,
    }
}

/// Whether `prefix` is Hex's default `"<app> call"` title for `app`.
fn is_default_call(prefix: &str, app: &str) -> bool {
    prefix
        .strip_suffix(" call")
        .is_some_and(|head| head.eq_ignore_ascii_case(app))
}

/// Why a failed meeting failed, in one concise line for its row's state
/// line; none when no error text was stored.
fn failure_reason(meeting: &Meeting) -> Option<String> {
    if meeting.status != Status::Failed {
        return None;
    }
    meeting
        .error
        .as_deref()
        .and_then(|error| error.lines().map(str::trim).find(|line| !line.is_empty()))
        .map(|line| line.strip_suffix('.').unwrap_or(line).to_owned())
        .filter(|line| !line.is_empty())
}

/// The icon before a row's title: the call service's when its app names
/// one and a filled generic call mark otherwise (another app, or a meeting
/// started by hand).
fn platform_icon(meeting: &Meeting) -> &'static rune::Icon {
    match meeting
        .app
        .as_deref()
        .and_then(crate::calendar::CallProvider::from_meeting_app)
    {
        Some(provider) => super::platform_settings::provider_icon(provider),
        None => super::platform_settings::call_icon(),
    }
}

/// Copy transcript as an icon: a completed row's hover action, or the
/// card's.
fn copy_action(p: Paint, pane: &MeetingsPane, meeting: &Meeting, what: &'static str) -> El {
    let copied = pane.copied(&meeting.id, what);
    let glyph = if copied {
        p.k.glyph.check_small
    } else {
        ld::COPY_ICON
    };
    let id = meeting.id.clone();
    let press = move |ui: &mut Ui, tx: &mut Tx| {
        if let Some(meeting) = ui.meetings.meeting(&id) {
            let markdown = transcript_markdown(meeting.turns(), meeting.imported);
            copy(ui, tx, id.clone(), what, markdown);
        }
    };
    if what == "row" {
        ld::row_action(p, "row-copy", glyph, tr("Copy transcript"), press)
    } else {
        ld::ghost_icon(
            p,
            "meeting-copy-transcript",
            glyph,
            tr("Copy transcript"),
            press,
        )
    }
}

/// The day-grouped list and the selected meeting's card.
fn recordings(ui: &Ui, p: Paint, layer: &mut Vec<El>, action: El) -> (Vec<El>, El) {
    let pane = &ui.meetings;
    let mut notices = Vec::new();
    if let Some(error) = &pane.error {
        notices.push(error_panel(
            p,
            "meetings-error",
            tr("Meetings could not be loaded."),
            error,
            Tone::Danger,
        ));
    }
    if let Some(error) = &pane.runtime_error {
        let headline = match error.kind {
            MeetingFailureKind::Recording => tr("Meeting could not be recorded."),
            MeetingFailureKind::Transcription => {
                tr("Meeting could not be transcribed. Your audio is saved.")
            }
        };
        notices.push(dismissible_error_panel(
            p,
            "meeting-runtime-error",
            headline,
            &error.message,
            |ui: &mut Ui| ui.meetings.runtime_error = None,
        ));
    }
    if let Some(error) = &pane.import_error {
        notices.push(dismissible_error_panel(
            p,
            "meeting-import-error",
            tr("Audio could not be imported."),
            error,
            |ui: &mut Ui| ui.meetings.import_error = None,
        ));
    }
    if let Some(error) = &pane.edit_error {
        notices.push(dismissible_error_panel(
            p,
            "meeting-edit-error",
            tr("Lines could not be deleted."),
            error,
            |ui: &mut Ui| ui.meetings.edit_error = None,
        ));
    }
    // Prototype: Hex can't hear the other side until System Audio
    // Recording is allowed.
    if ui.platform.caps.permissions && !ui.platform.system_audio {
        notices.push(system_audio_notice(p));
    }
    let empty = pane.meetings.is_empty();
    let body = if empty {
        empty_state(ui, p)
    } else {
        let mut list = col().key("meetings-list").label(tr("Meetings"));
        let mut day: Option<&str> = None;
        let visible = pane.visible(tags::on(ui));
        let count = visible.len();
        for (index, meeting) in visible.into_iter().enumerate() {
            if day != Some(meeting.day.as_str()) {
                list = list.child(ld::group(
                    p,
                    &format!("day{index}"),
                    day_label(&meeting.day),
                    day.is_none(),
                ));
                day = Some(&meeting.day);
            }
            let (meta, meta_ink) = row_meta(pane, meeting, p);
            let completed = meeting.status == Status::Complete && !meeting.turns().is_empty();
            let id = meeting.id.clone();
            list = list.child(
                ld::item_with_icon(
                    p,
                    Item {
                        key: format!("meeting-{}", meeting.id),
                        title: shown_title(meeting).to_owned(),
                        meta,
                        meta_ink,
                        time: meeting.clock.clone(),
                        hover: completed
                            .then(|| copy_action(p, pane, meeting, "row"))
                            .into_iter()
                            .collect(),
                        selected: pane.selected.as_deref() == Some(meeting.id.as_str()),
                    },
                    Some(platform_icon(meeting)),
                    move |ui: &mut Ui| ui.meetings.select(id.clone()),
                )
                .position_in_set(index + 1, count),
            );
        }
        let detail = match pane.selected.as_deref().and_then(|id| pane.meeting(id)) {
            Some(meeting) => detail(ui, p, meeting, layer),
            None if pane.visible(tags::on(ui)).is_empty() => ld::empty_state(
                p,
                "meetings-empty",
                ld::SEARCH_ICON,
                tr("No meetings match"),
                None,
            ),
            None => ld::empty_state(
                p,
                "meeting-detail",
                ld::HISTORY_ICON,
                tr("Select a meeting"),
                None,
            ),
        };
        let column = ld::list_column(p, search(ui, p, layer), "meetings-scroll", list);
        ld::body(p, "meetings-body", column, detail)
    };
    // An empty pane's own Start recording is the one main action.
    let idle = pane.active().is_none() && !pane.start_pending && !pane.stop_pending;
    let mut actions = if empty && idle {
        Vec::new()
    } else {
        vec![action]
    };
    if p.refined {
        actions.push(settings_button(p));
    }
    (
        actions,
        col()
            .key("meetings-pane")
            .grow(1.0)
            .shrink()
            .children((!notices.is_empty()).then(|| ld::notices(notices)))
            .child(body),
    )
}

/// The first-run pane, with Start recording as its one action
/// and where meetings are kept.
fn empty_state(ui: &Ui, p: Paint) -> El {
    use crate::app_settings::MeetingPolicy;
    // Says what happens next, from the answer setup chose.
    let hint = match ui.settings.meetings.default_policy {
        MeetingPolicy::Ask => tr("Hex offers to record when a call starts."),
        MeetingPolicy::AlwaysRecord => tr("Hex starts recording when a call starts."),
        MeetingPolicy::NeverOffer => tr("Record a call to get its transcript and notes here."),
    };
    let badge = 40.0 + tune!(p, badge_delta, 0.0);
    pickable!(Empty, col())
        .key("meetings-empty")
        .grow(1.0)
        .shrink()
        .center()
        .gap(6.0 + tune!(p, empty_gap, 0.0))
        .pb(40.0)
        .child(
            rune::el()
                .key("badge")
                .size(badge, badge)
                .mb(6.0)
                .radius(tune!(p, badge_radius, corner, p.k.radius.lg))
                .fill(p.k.c.layer_01)
                .center()
                .child(
                    rune::icon(super::sidebar::Pane::Meetings.icon(), badge / 2.0)
                        .key("icon")
                        .color(p.k.c.icon_faint),
                )
                .a11y_hidden(),
        )
        .child(
            text(tr("No meetings yet"))
                .key("title")
                .font(tune!(p, empty_type, view_type, p.k.ty.ui_medium))
                .color(p.text()),
        )
        .child(
            text(hint)
                .key("hint")
                .font(DESCRIPTION)
                .color(p.muted())
                .align(rune::Align::Center)
                .wrap()
                .w(300.0 + tune!(p, hint_delta, 0.0)),
        )
        .child(row().key("cta").mt(12.0).child(button(
            p,
            "start-meeting",
            tr("Start recording"),
            ButtonKind::Primary,
            |ui: &mut Ui, _| start(ui),
        )))
        .child(setup::kept_note(ui, p).mt(METRICS.row_px))
}

/// The pane's notice while System Audio Recording is off, with
/// the way to turn it on.
fn system_audio_notice(p: Paint) -> El {
    let c = &p.k.c.warning;
    row()
        .key("system-audio-off")
        .pl(12.0)
        .pr(8.0)
        .py(8.0)
        .gap(12.0)
        .center_y()
        .radius(p.k.radius.md)
        .fill(c.bg)
        .border(0.5, c.border)
        .child(
            col()
                .key("message")
                .grow(1.0)
                .shrink()
                .gap(2.0)
                .child(
                    text(tr("Hex can't hear the other participants"))
                        .key("title")
                        .font(p.k.ty.ui_medium)
                        .color(c.fg),
                )
                .child(
                    text(tr(
                        "Only your microphone is recorded until Hex is allowed in Screen & System Audio Recording.",
                    ))
                    .key("detail")
                    .font(DESCRIPTION)
                    .color(p.muted())
                    .wrap(),
                ),
        )
        .child(button(
            p,
            "open-system-audio",
            tr("Open System Settings"),
            ButtonKind::Secondary,
            |ui: &mut Ui, _| ui.ask(super::platform::PlatformRequest::SystemAudio),
        ))
}

/// What a detail copy puts on the clipboard: the agent prompt for
/// `"prompt"`, otherwise the transcript as Markdown.
fn copy_detail(ui: &mut Ui, tx: &mut Tx, id: &str, what: &'static str) {
    let Some(meeting) = ui.meetings.meeting(id) else {
        return;
    };
    let text = if what == "prompt" {
        let recording = (meeting.status == Status::Recording)
            .then(|| meeting.turns().last().map_or(0, |turn| turn.start_ms));
        super::meeting_capsules::meeting_agent_prompt(&meeting.id, shown_title(meeting), recording)
    } else {
        transcript_markdown(meeting.turns(), meeting.imported)
    };
    copy(ui, tx, id.to_string(), what, text);
}

/// The detail's two copies as quiet actions, transcript first, each under
/// its short `labels` entry, or as its icon alone without one. The tooltip
/// gives the full name.
fn copy_actions(
    p: Paint,
    pane: &MeetingsPane,
    meeting: &Meeting,
    labels: [Option<&'static str>; 2],
) -> [El; 2] {
    let copied = |what: &str| pane.copied(&meeting.id, what);
    let quiet =
        |key: &'static str, what: &'static str, glyph, label: Option<&'static str>, name| {
            let done = copied(what);
            let id = meeting.id.clone();
            ld::quiet_action(
                p,
                key,
                if done { p.k.glyph.check_small } else { glyph },
                label.map(|label| if done { tr("Copied") } else { label }),
                name,
                None,
                move |ui: &mut Ui, tx: &mut Tx| copy_detail(ui, tx, &id, what),
            )
        };
    let [transcript, prompt] = labels;
    [
        quiet(
            "meeting-copy-transcript",
            "transcript",
            ld::COPY_ICON,
            transcript,
            tr("Copy transcript"),
        ),
        quiet(
            "meeting-copy-prompt",
            "prompt",
            &super::icons::SPARKLES_OUTLINE,
            prompt,
            tr("Copy agent prompt"),
        ),
    ]
}

/// Whether the pane offers selection for this meeting: Meetings is available,
/// and the meeting is a finished transcript with turns and no summary running.
fn selectable(ui: &Ui, meeting: &Meeting) -> bool {
    available(ui)
        && meeting.status == Status::Complete
        && !meeting.notes_running
        && !meeting.turns().is_empty()
}

/// Drops a selection the pane no longer offers, before it is drawn: Meetings
/// went off, the selected meeting left Complete, or its notes started
/// running. Returns whether anything was dropped.
pub(super) fn settle_selection(ui: &mut Ui) -> bool {
    if !ui.meetings.selection.active() {
        return false;
    }
    let offered = ui
        .meetings
        .selected
        .as_deref()
        .and_then(|id| ui.meetings.meeting(id))
        .is_some_and(|meeting| selectable(ui, meeting));
    if offered {
        return false;
    }
    ui.meetings.selection.stop();
    true
}

fn day_label(day: &str) -> &str {
    match day {
        "Today" => tr("Today"),
        "Yesterday" => tr("Yesterday"),
        other => other,
    }
}

#[cfg(test)]
mod copied_tests {
    use super::*;

    /// "Copied" used to stay until another meeting was copied (#4272); it
    /// now reads Copy again after the feedback, as the capsule's does.
    #[test]
    fn copied_ends_after_its_feedback() {
        let mut pane = MeetingsPane::fixture();
        let start = Instant::now();
        pane.copied = Some(("a".into(), "all".into(), start));
        assert!(pane.copied("a", "all"));
        assert!(!pane.copied("a", "notes"));
        assert!(!pane.copied("b", "all"));
        assert_eq!(
            pane.expire_copied(start + COPIED_FEEDBACK / 2),
            Err(COPIED_FEEDBACK / 2)
        );
        assert!(pane.copied("a", "all"));
        assert_eq!(pane.expire_copied(start + COPIED_FEEDBACK), Ok(true));
        assert!(!pane.copied("a", "all"));
        assert_eq!(pane.expire_copied(start + COPIED_FEEDBACK), Ok(false));
    }
}

/// Linux and Windows: the listing and a chosen transcript folder, from the
/// meetings the window keeps itself.
#[cfg(not(target_os = "macos"))]
pub(super) fn local_meetings(ui: &mut Ui) -> bool {
    let mut changed = false;
    if ui.pane == super::Pane::Meetings
        && available(ui)
        && let Some(listed) = ui.meetings.local.meetings()
    {
        ui.meetings.adopt(listed);
        changed = true;
    }
    match ui.meetings.local.chosen_folder() {
        Some(Ok(folder)) => {
            ui.platform.meeting_folder_error = None;
            ui.update(|settings| settings.meetings.output_folder = Some(folder));
            changed = true;
        }
        Some(Err(error)) => {
            ui.platform.meeting_folder_error = Some(error);
            changed = true;
        }
        None => {}
    }
    changed
}

#[cfg(all(test, not(target_os = "macos")))]
mod tests {
    use super::*;
    use crate::rune_ui::Service;
    use crate::rune_ui::platform::PlatformHost;

    /// An imported meeting has one track: every turn is Speaker, not Them.
    #[test]
    fn an_imported_meeting_labels_its_one_track_speaker() {
        let turn = |mine| Turn {
            mine,
            name: None,
            voice: None,
            start_ms: 1_000,
            text: "Hi.".into(),
            pause_before_ms: None,
            entries: Vec::new(),
        };
        assert!(transcript_markdown(&[turn(false)], true).contains("**Speaker** · 00:01"));
        assert!(transcript_markdown(&[turn(true)], true).contains("**Speaker**"));
        assert!(transcript_markdown(&[turn(true)], false).contains("**You**"));
        assert!(transcript_markdown(&[turn(false)], false).contains("**Them**"));
    }

    /// Linux and Windows carry meeting requests out in the window's own
    /// process; the OS host ignored them, so Stop, Rename, and Trash from
    /// the pane did nothing and reported nothing (#566).
    #[test]
    fn pane_requests_reach_the_window_s_own_meetings() {
        let mut ui = Ui::with(
            crate::app_settings::AppSettings::default(),
            Service::Fixture(Vec::new()),
        );
        assert!(matches!(ui.host, PlatformHost::Local(_)));
        ui.meetings = MeetingsPane::fixture();
        // No meeting controller runs in tests, so the request is refused
        // rather than silently accepted.
        stop(&mut ui);
        assert!(!ui.meetings.stop_pending);
        assert!(ui.meetings.action_error.is_some());
    }

    /// A known call service's icon, and the neutral one for any other or
    /// no app (#1290).
    #[test]
    fn platform_icons_fall_back_to_a_neutral_one() {
        let pane = MeetingsPane::platforms_fixture();
        let name = |id: &str| platform_icon(pane.meeting(id).unwrap()).name;
        assert_eq!(name("preview-live"), "hex-provider-zoom");
        assert_eq!(name("preview-meet"), "hex-provider-meet");
        assert_eq!(name("preview-teams"), "hex-provider-teams");
        assert_eq!(name("preview-huddle"), "hex-provider-slack");
        assert_eq!(name("preview-design"), "hex-provider-call");
        assert_eq!(name("preview-failed"), "hex-provider-call");
    }

    #[test]
    fn default_titles_hide_the_clock_the_row_already_shows() {
        let pane = MeetingsPane::fixture();
        assert_eq!(
            shown_title(pane.meeting("preview-live").unwrap()),
            "Zoom call"
        );
        assert_eq!(
            shown_title(pane.meeting("preview-failed").unwrap()),
            "Meeting"
        );
        assert_eq!(
            shown_title(pane.meeting("preview-notes").unwrap()),
            "Arcade launch plan"
        );
        let mut custom = pane.meeting("preview-notes").unwrap().clone();
        custom.title = "Standup — 11:12".into();
        assert_eq!(shown_title(&custom), "Standup — 11:12");
        crate::desktop::i18n::apply(Some("hu"));
        assert_eq!(
            shown_title(pane.meeting("preview-failed").unwrap()),
            "Megbeszélés"
        );
        custom.title = "Meeting".into();
        assert_eq!(shown_title(&custom), "Megbeszélés");
        crate::desktop::i18n::apply(Some("en"));

        // Default titles written under 24-hour or 12-hour clocks still strip
        // their clock suffix after the OS hour cycle changes.
        let mut live_24_under_12 = pane.meeting("preview-live").unwrap().clone();
        live_24_under_12.title = "Zoom call — 14:05".into();
        live_24_under_12.clock = "2:05 PM".into();
        live_24_under_12.twelve_hour_clock = "2:05 PM".into();
        live_24_under_12.twenty_four_hour_clock = "14:05".into();
        live_24_under_12.title_source = crate::meeting::TitleSource::Default;
        assert_eq!(shown_title(&live_24_under_12), "Zoom call");

        let mut meeting_12_under_24 = pane.meeting("preview-failed").unwrap().clone();
        meeting_12_under_24.title = "Meeting — 9:58 AM".into();
        meeting_12_under_24.clock = "09:58".into();
        meeting_12_under_24.twelve_hour_clock = "9:58 AM".into();
        meeting_12_under_24.twenty_four_hour_clock = "09:58".into();
        meeting_12_under_24.title_source = crate::meeting::TitleSource::Default;
        assert_eq!(shown_title(&meeting_12_under_24), "Meeting");

        // User-authored titles matching the default pattern stay untouched.
        live_24_under_12.title_source = crate::meeting::TitleSource::User;
        assert_eq!(shown_title(&live_24_under_12), "Zoom call — 14:05");
    }

    #[test]
    fn failed_rows_show_one_line_reason() {
        let pane = MeetingsPane::fixture();
        assert_eq!(
            failure_reason(pane.meeting("preview-failed").unwrap()).as_deref(),
            Some("ScreenCaptureKit stopped the capture")
        );
        let mut bare = pane.meeting("preview-failed").unwrap().clone();
        bare.error = None;
        assert_eq!(failure_reason(&bare), None);
        assert_eq!(failure_reason(pane.meeting("preview-notes").unwrap()), None);
    }

    /// Only a recording meeting's transcript follows its newest line (#1332).
    #[test]
    fn only_a_recording_transcript_follows() {
        let settings = crate::app_settings::AppSettings::default();
        let pane = MeetingsPane::fixture();
        let live = pane.meeting("preview-live").unwrap();
        let finished = pane.meeting("preview-notes").unwrap();
        let mut ui = Ui::with(settings, Service::Fixture(Vec::new()));
        assert!(follows_live_transcript(&ui, live));
        assert!(!follows_live_transcript(&ui, finished));
        ui.meetings.stop_pending = true;
        assert!(!follows_live_transcript(&ui, live));
    }

    /// Off a Mac the notes are written by OpenCode, so the progress line
    /// names it, never Apple Intelligence (#1151).
    #[test]
    fn notes_progress_names_opencode_off_a_mac() {
        let ui = Ui::with(
            crate::app_settings::AppSettings::default(),
            Service::Fixture(Vec::new()),
        );
        let label = notes_running_label(&ui);
        assert!(label.contains("OpenCode"), "{label}");
        assert!(!label.contains("Apple Intelligence"), "{label}");
    }
}
