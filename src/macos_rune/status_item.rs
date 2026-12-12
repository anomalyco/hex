use std::cell::{Cell, RefCell};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};

use color_eyre::eyre::{Result, eyre};
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObjectProtocol, Sel};
use objc2::{AnyThread, DefinedClass, MainThreadOnly, msg_send, sel};
use objc2_app_kit::{
    NSCellImagePosition, NSEventModifierFlags, NSImage, NSMenu, NSMenuItem, NSStatusBar,
    NSStatusItem, NSVariableStatusItemLength,
};
use objc2_foundation::{MainThreadMarker, NSData, NSObject, NSSize, NSString};

use crate::app_settings::{AppSettings, HotkeyBinding};
use crate::calendar::CalendarMeeting;
use crate::desktop::i18n::{menu_label as label, tr, tr_fill};
use crate::desktop::tray_menu::ModelMenuEntry;
use crate::transcription::models::{MODELS, TranscriptionModelId};
use crate::transcription::preparation::PreparationStatus;

mod dictate;
mod vocabulary_menu;

use vocabulary_menu::refresh_vocabulary;

const IDLE_ICON_PNG: &[u8] = include_bytes!("../../assets/icons/menubar-idle@2x.png");
const RECORDING_ICON_PNG: &[u8] = include_bytes!("../../assets/icons/menubar-recording@2x.png");
const STATUS_ICON_POINTS: f64 = 18.0;

#[derive(Clone, Debug, PartialEq)]
pub enum StatusItemAction {
    OpenSettings,
    OpenModels,
    /// Labs › Vocabulary menu: the Vocabulary sheet, with a new focused term
    /// row at its end.
    AddVocabularyTerm,
    /// Labs › Vocabulary menu: the Vocabulary sheet alone.
    OpenVocabulary,
    /// Labs › Dictate from menu bar: start a dictation, or stop the one recording.
    ToggleDictation,
    SelectModel(TranscriptionModelId),
    CancelModelPreparation,
    PasteLast,
    /// Labs › Copy dictation audio: the newest kept recording as a file on
    /// the clipboard.
    CopyLastDictationAudio,
    /// Copy History entry `id` (Labs › Copy recent dictations).
    CopyRecentDictation(u64),
    /// Join a calendar meeting from the menu: opens its call link without
    /// recording and records the occurrence so no reminder pops (Labs ›
    /// Upcoming meetings in menu bar).
    JoinCalendarMeeting(CalendarMeeting),
    StartMeeting,
    StopMeeting,
    /// Labs › Mute the microphone while recording: the recording's microphone
    /// leaves or returns.
    ToggleMeetingMicrophoneMute,
    CopyLastMeetingTranscript,
    /// Pause Hex, or Resume Hex while shortcuts are suspended (Labs › Pause
    /// from menu bar).
    TogglePause,
    /// Start or stop an annotation (Annotate on and Scrawl.app not owning it).
    ToggleAnnotate,
    /// Copy chapter `n` of the recording meeting (Labs).
    CopyChapter(usize),
    /// The recording row: the Meetings pane.
    OpenMeetings,
    /// The update item: check, download, or restart into an update.
    Update,
    Quit,
}

#[derive(Debug)]
struct StatusItemTargetIvars {
    actions: SyncSender<StatusItemAction>,
}

objc2::define_class!(
    #[unsafe(super = NSObject)]
    #[thread_kind = MainThreadOnly]
    #[ivars = StatusItemTargetIvars]
    struct StatusItemTarget;

    unsafe impl NSObjectProtocol for StatusItemTarget {}

    impl StatusItemTarget {
        #[unsafe(method(openSettings:))]
        fn open_settings(&self, _sender: &AnyObject) {
            let _ = self.ivars().actions.try_send(StatusItemAction::OpenSettings);
        }

        #[unsafe(method(openModels:))]
        fn open_models(&self, _sender: &AnyObject) {
            let _ = self.ivars().actions.try_send(StatusItemAction::OpenModels);
        }

        #[unsafe(method(addVocabularyTerm:))]
        fn add_vocabulary_term(&self, _sender: &AnyObject) {
            let _ = self
                .ivars()
                .actions
                .try_send(StatusItemAction::AddVocabularyTerm);
        }

        #[unsafe(method(openVocabulary:))]
        fn open_vocabulary(&self, _sender: &AnyObject) {
            let _ = self
                .ivars()
                .actions
                .try_send(StatusItemAction::OpenVocabulary);
        }

        #[unsafe(method(selectModel:))]
        fn select_model(&self, sender: &NSMenuItem) {
            if let Some(model) = model_from_tag(sender.tag()) {
                let _ = self.ivars().actions.try_send(StatusItemAction::SelectModel(model));
            }
        }

        #[unsafe(method(cancelModelPreparation:))]
        fn cancel_model_preparation(&self, _sender: &AnyObject) {
            let _ = self.ivars().actions.try_send(StatusItemAction::CancelModelPreparation);
        }

        #[unsafe(method(pasteLast:))]
        fn paste_last(&self, _sender: &AnyObject) {
            let _ = self.ivars().actions.try_send(StatusItemAction::PasteLast);
        }

        #[unsafe(method(copyLastDictationAudio:))]
        fn copy_last_dictation_audio(&self, _sender: &AnyObject) {
            let _ = self
                .ivars()
                .actions
                .try_send(StatusItemAction::CopyLastDictationAudio);
        }

        #[unsafe(method(copyRecentDictation:))]
        fn copy_recent_dictation(&self, sender: &NSMenuItem) {
            if let Ok(id) = u64::try_from(sender.tag()) {
                let _ = self
                    .ivars()
                    .actions
                    .try_send(StatusItemAction::CopyRecentDictation(id));
            }
        }

        /// Labs › Screenshots: the capture card closed last, back in the
        /// corner, at once (it's safe from any thread).
        #[unsafe(method(restoreCapture:))]
        fn restore_capture(&self, _sender: &AnyObject) {
            #[cfg(hex_capture)]
            crate::screenshots::restore_last();
        }

        /// The status menu's delegate: it is about to open.
        #[unsafe(method(menuNeedsUpdate:))]
        fn menu_needs_update(&self, _menu: &NSMenu) {
            relabel();
            refresh_recent_dictations();
            refresh_vocabulary();
            refresh_copy_dictation_audio();
            refresh_restore_capture();
            refresh_upcoming();
            update_pause();
            update_software(&crate::macos_rune::update_status());
            refresh_annotate();
            dictate::refresh();
        }

        #[unsafe(method(menuWillOpen:))]
        fn menu_will_open(&self, _menu: &NSMenu) {
            MENU_OPEN.store(true, Ordering::Release);
            crate::macos_rune::wake_pump();
        }

        #[unsafe(method(menuDidClose:))]
        fn menu_did_close(&self, _menu: &NSMenu) {
            MENU_OPEN.store(false, Ordering::Release);
            crate::macos_rune::wake_pump();
        }

        /// Restore Last Capture is dimmed while no closed card can come
        /// back, Copy Last Dictation Audio while no kept recording can be
        /// copied, Restart to update while a meeting records (the updater
        /// would refuse it), and an upcoming meeting without a call link is
        /// informational; every other item stays enabled.
        #[unsafe(method(validateMenuItem:))]
        fn validate_menu_item(&self, item: &NSMenuItem) -> bool {
            match item.action() {
                Some(action) if action == sel!(restoreCapture:) => restore_capture_enabled(),
                Some(action) if action == sel!(toggleDictation:) => dictate::enabled(),
                Some(action) if action == sel!(copyLastDictationAudio:) => {
                    copy_last_dictation_audio_enabled()
                }
                Some(action) if action == sel!(checkForUpdates:) => update_enabled(
                    crate::meeting::recording(),
                    &crate::macos_rune::update_status(),
                ),
                Some(action) if action == sel!(openCalendarMeeting:) => {
                    let Ok(index) = usize::try_from(item.tag()) else {
                        return false.into();
                    };
                    STATUS_ITEM.with(|controller| {
                        controller.borrow().as_ref().is_some_and(|controller| {
                            controller
                                .upcoming_meetings
                                .borrow()
                                .get(index)
                                .is_some_and(|meeting| meeting.is_some())
                        })
                    })
                }
                _ => true,
            }
        }

        /// Labs › Upcoming meetings in menu bar: a meeting with a call link
        /// joins through the meeting controller, which opens the link,
        /// records the occurrence, and closes its reminder if showing;
        /// nothing records.
        #[unsafe(method(openCalendarMeeting:))]
        fn open_calendar_meeting(&self, sender: &NSMenuItem) {
            let Ok(index) = usize::try_from(sender.tag()) else {
                return;
            };
            let meeting = STATUS_ITEM.with(|controller| {
                controller.borrow().as_ref().and_then(|controller| {
                    controller
                        .upcoming_meetings
                        .borrow()
                        .get(index)
                        .cloned()
                        .flatten()
                })
            });
            if let Some(meeting) = meeting {
                let _ = self
                    .ivars()
                    .actions
                    .try_send(StatusItemAction::JoinCalendarMeeting(meeting));
            }
        }

        #[unsafe(method(toggleDictation:))]
        fn toggle_dictation(&self, _sender: &AnyObject) {
            let _ = self.ivars().actions.try_send(StatusItemAction::ToggleDictation);
        }

        #[unsafe(method(startMeeting:))]
        fn start_meeting(&self, _sender: &AnyObject) {
            let _ = self.ivars().actions.try_send(StatusItemAction::StartMeeting);
        }

        #[unsafe(method(stopMeeting:))]
        fn stop_meeting(&self, _sender: &AnyObject) {
            let _ = self.ivars().actions.try_send(StatusItemAction::StopMeeting);
        }

        /// Labs › Mute the microphone while recording: Hex's microphone leaves
        /// the recording while the call's audio keeps it.
        #[unsafe(method(muteMeeting:))]
        fn mute_meeting(&self, _sender: &AnyObject) {
            let _ = self
                .ivars()
                .actions
                .try_send(StatusItemAction::ToggleMeetingMicrophoneMute);
        }

        #[unsafe(method(copyLastMeetingTranscript:))]
        fn copy_last_meeting_transcript(&self, _sender: &AnyObject) {
            let _ = self
                .ivars()
                .actions
                .try_send(StatusItemAction::CopyLastMeetingTranscript);
        }

        /// Labs › Pause from menu bar: every capture shortcut goes inert, or
        /// comes back once the keyboard is neutral.
        #[unsafe(method(togglePause:))]
        fn toggle_pause(&self, _sender: &AnyObject) {
            let _ = self.ivars().actions.try_send(StatusItemAction::TogglePause);
        }

        #[unsafe(method(toggleAnnotate:))]
        fn toggle_annotate(&self, _sender: &AnyObject) {
            let _ = self.ivars().actions.try_send(StatusItemAction::ToggleAnnotate);
        }

        #[unsafe(method(copyChapter:))]
        fn copy_chapter(&self, sender: &NSMenuItem) {
            if let Ok(index) = usize::try_from(sender.tag()) {
                let _ = self.ivars().actions.try_send(StatusItemAction::CopyChapter(index));
            }
        }

        #[unsafe(method(openMeetings:))]
        fn open_meetings(&self, _sender: &AnyObject) {
            let _ = self.ivars().actions.try_send(StatusItemAction::OpenMeetings);
        }

        #[unsafe(method(checkForUpdates:))]
        fn check_for_updates(&self, _sender: &AnyObject) {
            let _ = self
                .ivars()
                .actions
                .try_send(StatusItemAction::Update);
        }

        #[unsafe(method(quit:))]
        fn quit(&self, _sender: &AnyObject) {
            let _ = self.ivars().actions.try_send(StatusItemAction::Quit);
        }
    }
);

impl StatusItemTarget {
    fn new(actions: SyncSender<StatusItemAction>, mtm: MainThreadMarker) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(StatusItemTargetIvars { actions });
        unsafe { msg_send![super(this), init] }
    }
}

/// One row of the status menu, top to bottom: what's coming up (Labs ›
/// Upcoming meetings in menu bar), what's happening now (the meeting group),
/// then things to do, then the app.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Row {
    /// Labs › Upcoming meetings in menu bar's disabled header: hidden until
    /// the menu opens with it on.
    UpcomingHeader,
    /// One upcoming meeting, ×[`UPCOMING_ROWS`], hidden until the menu opens
    /// with one.
    UpcomingSlot,
    /// "No upcoming meetings", while the section has none.
    UpcomingEmpty,
    UpcomingSeparator,
    MeetingStatus,
    StopMeeting,
    CopySection,
    RecordMeeting,
    MeetingSeparator,
    /// Labs › Dictate from menu bar: hidden until the menu opens with it on.
    Dictate,
    /// Labs › Pause from menu bar: hidden until the menu opens with it on.
    PauseHex,
    /// Annotate (or Stop Annotating while recording), shown while Annotate is
    /// on and Scrawl.app is not owning it.
    Annotate,
    PasteLast,
    /// Labs › Copy dictation audio: hidden until the menu opens with it on.
    CopyLastDictationAudio,
    /// Labs › Copy recent dictations: hidden until the menu opens with it on.
    CopyRecentDictation,
    CopyLastMeetingTranscript,
    /// Labs › Mute the microphone while recording: hidden until a meeting
    /// records with the lab on.
    MuteMeeting,
    /// Labs › Screenshots: hidden until the menu opens with it on.
    RestoreCapture,
    SpeechModel,
    /// Labs › Vocabulary menu: hidden until the menu opens with it on.
    Vocabulary,
    Separator,
    Settings,
    Update,
    Quit,
}

/// How many upcoming meetings the menu lists at most.
const UPCOMING_ROWS: usize = crate::calendar_menu::MAX_ROWS;

const ROWS: [Row; 28] = [
    Row::UpcomingHeader,
    Row::UpcomingSlot,
    Row::UpcomingSlot,
    Row::UpcomingSlot,
    Row::UpcomingSlot,
    Row::UpcomingSlot,
    Row::UpcomingEmpty,
    Row::UpcomingSeparator,
    Row::MeetingStatus,
    Row::StopMeeting,
    Row::MuteMeeting,
    Row::CopySection,
    Row::RecordMeeting,
    Row::MeetingSeparator,
    Row::Dictate,
    Row::PauseHex,
    Row::Annotate,
    Row::PasteLast,
    Row::CopyLastDictationAudio,
    Row::CopyRecentDictation,
    Row::CopyLastMeetingTranscript,
    Row::RestoreCapture,
    Row::SpeechModel,
    Row::Vocabulary,
    Row::Separator,
    Row::Settings,
    Row::Update,
    Row::Quit,
];

impl Row {
    /// The title it is built with, in the interface language; `None` for
    /// a separator.
    fn title(self) -> Option<String> {
        Some(match self {
            Row::UpcomingSeparator | Row::MeetingSeparator | Row::Separator => return None,
            Row::UpcomingHeader => label("Upcoming", tr("Upcoming")),
            // The section's own refresh titles these.
            Row::UpcomingSlot => return Some(String::new()),
            Row::UpcomingEmpty => tr("No upcoming meetings").into(),
            Row::MeetingStatus => tr("Recording").into(),
            Row::StopMeeting => label("Stop & Transcribe", tr("Stop & transcribe")),
            Row::MuteMeeting => mute_title(),
            Row::CopySection => label("Copy Section", tr("Copy section")),
            Row::RecordMeeting => label("Record Meeting", tr("Record meeting")),
            Row::Dictate => dictate::title(false),
            Row::PauseHex => pause_title(false),
            Row::Annotate => annotate_title(false),
            #[cfg(hex_capture)]
            Row::PasteLast => label("Paste Last", tr("Paste last")),
            #[cfg(not(hex_capture))]
            Row::PasteLast => label("Paste Last Dictation", tr("Paste last dictation")),
            Row::CopyLastDictationAudio => {
                label("Copy Last Dictation Audio", tr("Copy last dictation audio"))
            }
            Row::CopyRecentDictation => {
                label("Copy Recent Dictation", tr("Copy recent dictations"))
            }
            Row::CopyLastMeetingTranscript => label(
                "Copy Last Meeting Transcript",
                tr("Copy last meeting transcript"),
            ),
            Row::RestoreCapture => label("Restore Last Capture", tr("Restore last capture")),
            Row::SpeechModel => label("Speech Model", tr("Speech model")),
            Row::Vocabulary => label("Vocabulary", tr("Vocabulary")),
            Row::Settings => label("Settings…", tr("Settings")),
            Row::Update => update_title(&crate::desktop::host::DesktopUpdateStatus::Checking),
            Row::Quit => tr_fill("Quit {}", crate::app_paths::app_name()),
        })
    }

    /// Rows whose title follows state, set by their own update.
    fn titled_by_state(self) -> bool {
        matches!(
            self,
            Row::UpcomingSlot
                | Row::MeetingStatus
                | Row::MuteMeeting
                | Row::Dictate
                | Row::PauseHex
                | Row::Annotate
                | Row::Update
        )
    }

    fn action(self) -> Option<Sel> {
        Some(match self {
            Row::UpcomingSlot => sel!(openCalendarMeeting:),
            Row::MeetingStatus => sel!(openMeetings:),
            Row::StopMeeting => sel!(stopMeeting:),
            Row::MuteMeeting => sel!(muteMeeting:),
            Row::RecordMeeting => sel!(startMeeting:),
            Row::Dictate => sel!(toggleDictation:),
            Row::PauseHex => sel!(togglePause:),
            Row::Annotate => sel!(toggleAnnotate:),
            Row::PasteLast => sel!(pasteLast:),
            Row::CopyLastDictationAudio => sel!(copyLastDictationAudio:),
            Row::CopyLastMeetingTranscript => sel!(copyLastMeetingTranscript:),
            Row::RestoreCapture => sel!(restoreCapture:),
            Row::Settings => sel!(openSettings:),
            Row::Update => sel!(checkForUpdates:),
            Row::Quit => sel!(quit:),
            Row::UpcomingHeader
            | Row::UpcomingEmpty
            | Row::UpcomingSeparator
            | Row::MeetingSeparator
            | Row::Separator
            | Row::CopySection
            | Row::CopyRecentDictation
            | Row::SpeechModel
            | Row::Vocabulary => return None,
        })
    }

    /// A fixed ⌘ key equivalent. Paste Last Dictation follows the saved
    /// binding instead ([`update_paste_last`]).
    fn command_key(self) -> Option<&'static str> {
        match self {
            Row::Settings => Some(","),
            Row::Quit => Some("q"),
            _ => None,
        }
    }

    /// Rows shown only by a meeting or a Lab, from the first refresh on.
    fn starts_hidden(self) -> bool {
        matches!(
            self,
            Row::UpcomingHeader
                | Row::UpcomingSlot
                | Row::UpcomingEmpty
                | Row::UpcomingSeparator
                | Row::MeetingStatus
                | Row::StopMeeting
                | Row::MuteMeeting
                | Row::CopySection
                | Row::RecordMeeting
                | Row::MeetingSeparator
                | Row::Dictate
                | Row::PauseHex
                | Row::Annotate
                | Row::CopyLastDictationAudio
                | Row::CopyRecentDictation
                | Row::CopyLastMeetingTranscript
                | Row::RestoreCapture
                | Row::Vocabulary
        )
    }
}

/// A menu item's key equivalent: the key and its modifiers.
#[derive(Clone, Debug, Eq, PartialEq)]
struct KeyEquivalent {
    key: String,
    modifiers: NSEventModifierFlags,
}

/// What Paste Last Dictation shows for the saved binding: nothing when it is
/// unbound, modifier-only, or a key a menu can't name (a mouse button).
fn paste_last_key(binding: Option<&HotkeyBinding>) -> Option<KeyEquivalent> {
    let binding = binding?;
    let key = menu_key(&binding.key.as_ref()?.label)?;
    let shortcut = binding.modifiers;
    let mut modifiers = NSEventModifierFlags::empty();
    for (held, flag) in [
        (shortcut.control.is_some(), NSEventModifierFlags::Control),
        (shortcut.option.is_some(), NSEventModifierFlags::Option),
        (shortcut.shift.is_some(), NSEventModifierFlags::Shift),
        (shortcut.command.is_some(), NSEventModifierFlags::Command),
    ] {
        if held {
            modifiers |= flag;
        }
    }
    Some(KeyEquivalent { key, modifiers })
}

/// The key equivalent string for a keycap label: one character in lowercase
/// (the modifier mask carries Shift), Space, or F1 to F20.
fn menu_key(label: &str) -> Option<String> {
    let mut characters = label.chars();
    if let (Some(character), None) = (characters.next(), characters.next()) {
        return Some(character.to_lowercase().collect());
    }
    if label == "Space" {
        return Some(" ".into());
    }
    let number = label.strip_prefix('F')?.parse::<u32>().ok()?;
    // NSF1FunctionKey and on.
    (1..=20)
        .contains(&number)
        .then(|| char::from_u32(0xF704 + number - 1))
        .flatten()
        .map(String::from)
}

/// The Speech Model submenu's fixed items, with their titles.
fn no_models() -> String {
    tr("No downloaded models").into()
}

fn cancel_switch() -> String {
    label("Cancel Model Switch", tr("Cancel model switch"))
}

fn switch_failed() -> String {
    tr("Model switch failed — open Settings…").into()
}

fn manage_models() -> String {
    label("Manage Models…", tr("Manage models"))
}

fn managed_updates() -> String {
    label(
        crate::updater::MANAGED_LABEL,
        tr("Updates managed by your organization"),
    )
}

struct StatusItemController {
    item: Retained<NSStatusItem>,
    idle_symbol: Retained<NSImage>,
    recording_symbol: Retained<NSImage>,
    meeting_status: Retained<NSMenuItem>,
    meeting_start: Retained<NSMenuItem>,
    meeting_stop: Retained<NSMenuItem>,
    meeting_mute: Retained<NSMenuItem>,
    meeting_copy_last: Retained<NSMenuItem>,
    meeting_sections: Retained<NSMenuItem>,
    meeting_sections_menu: Retained<NSMenu>,
    meeting_section_labels: RefCell<Vec<String>>,
    meeting_separator: Retained<NSMenuItem>,
    meeting_button: RefCell<(String, bool)>,
    last_meeting_menu: RefCell<Option<(bool, MeetingMenu)>>,
    /// Labs › Dictate from menu bar's row and the title on it now.
    dictate: Retained<NSMenuItem>,
    dictate_title: RefCell<String>,
    annotate: Retained<NSMenuItem>,
    annotate_state: RefCell<(Option<bool>, String, Option<KeyEquivalent>)>,
    paste_last: Retained<NSMenuItem>,
    paste_last_key: RefCell<Option<KeyEquivalent>>,
    copy_last_dictation_audio: Retained<NSMenuItem>,
    pause: Retained<NSMenuItem>,
    pause_state: RefCell<(Option<bool>, String)>,
    recent: Retained<NSMenuItem>,
    recent_menu: Retained<NSMenu>,
    upcoming_header: Retained<NSMenuItem>,
    upcoming_slots: Vec<Retained<NSMenuItem>>,
    upcoming_empty: Retained<NSMenuItem>,
    upcoming_separator: Retained<NSMenuItem>,
    upcoming_hidden: Cell<bool>,
    /// The labels on the slots now, so a refresh writes only changes.
    upcoming_labels: RefCell<Vec<String>>,
    /// The call links behind the slots now, by slot; `None` is informational.
    upcoming_meetings: RefCell<Vec<Option<CalendarMeeting>>>,
    restore_capture: Retained<NSMenuItem>,
    /// The row and the term items its menu-open refresh rebuilds
    /// (Labs › Vocabulary menu).
    vocabulary: Retained<NSMenuItem>,
    vocabulary_menu: Retained<NSMenu>,
    update: Option<Retained<NSMenuItem>>,
    update_title: RefCell<String>,
    _menu: Retained<NSMenu>,
    target: Retained<StatusItemTarget>,
    model_items: Vec<(TranscriptionModelId, Retained<NSMenuItem>)>,
    model_empty: Retained<NSMenuItem>,
    model_preparing: Retained<NSMenuItem>,
    model_cancel: Retained<NSMenuItem>,
    model_error: Retained<NSMenuItem>,
    /// Items whose titles change only with the interface language, retitled
    /// as the menu opens.
    fixed: Vec<FixedTitle>,
}

/// A menu item and how to title it in the current interface language.
type FixedTitle = (Retained<NSMenuItem>, Box<dyn Fn() -> String>);

static MENU_OPEN: AtomicBool = AtomicBool::new(false);

pub fn is_menu_open() -> bool {
    MENU_OPEN.load(Ordering::Acquire)
}

thread_local! {
    static STATUS_ITEM: RefCell<Option<StatusItemController>> = const { RefCell::new(None) };
}

pub fn install() -> Result<Receiver<StatusItemAction>> {
    let mtm =
        MainThreadMarker::new().ok_or_else(|| eyre!("status item requires the main thread"))?;
    let (actions, receiver) = sync_channel(8);
    let target = StatusItemTarget::new(actions, mtm);
    let menu = NSMenu::initWithTitle(NSMenu::alloc(mtm), &NSString::from_str("Hex"));
    let meeting_sections_menu =
        NSMenu::initWithTitle(NSMenu::alloc(mtm), &NSString::from_str("Copy Section"));
    let recent_menu = NSMenu::initWithTitle(
        NSMenu::alloc(mtm),
        &NSString::from_str("Copy Recent Dictation"),
    );
    let models = NSMenu::initWithTitle(NSMenu::alloc(mtm), &NSString::from_str("Speech Model"));
    models.setAutoenablesItems(false);
    let vocabulary = NSMenu::initWithTitle(NSMenu::alloc(mtm), &NSString::from_str("Vocabulary"));
    vocabulary.setAutoenablesItems(false);
    let model_items = MODELS
        .iter()
        .enumerate()
        .filter(|(_, model)| model.available())
        .map(|(index, model)| {
            let item = add_item(
                &models,
                &target,
                model.name.as_ref(),
                sel!(selectModel:),
                mtm,
            );
            item.setTag(index as isize);
            item.setHidden(true);
            (model.id, item)
        })
        .collect();
    let model_empty = add_item(&models, &target, &no_models(), sel!(openModels:), mtm);
    model_empty.setEnabled(false);
    models.addItem(&NSMenuItem::separatorItem(mtm));
    let model_preparing = add_item(&models, &target, "…", sel!(openModels:), mtm);
    model_preparing.setEnabled(false);
    model_preparing.setHidden(true);
    let model_cancel = add_item(
        &models,
        &target,
        &cancel_switch(),
        sel!(cancelModelPreparation:),
        mtm,
    );
    model_cancel.setHidden(true);
    let model_error = add_item(&models, &target, &switch_failed(), sel!(openModels:), mtm);
    model_error.setHidden(true);
    let manage = add_item(&models, &target, &manage_models(), sel!(openModels:), mtm);
    let mut fixed: Vec<FixedTitle> = vec![
        (model_empty.clone(), Box::new(no_models)),
        (model_cancel.clone(), Box::new(cancel_switch)),
        (model_error.clone(), Box::new(switch_failed)),
        (manage, Box::new(manage_models)),
    ];

    let update_managed = crate::updater::managed_by_policy();
    let mut rows = Vec::with_capacity(ROWS.len());
    let mut upcoming_slots = Vec::with_capacity(UPCOMING_ROWS);
    for row in ROWS {
        let item = match (row, row.title()) {
            (_, None) => NSMenuItem::separatorItem(mtm),
            // An item without an action is shown disabled.
            (Row::Update, Some(_)) if update_managed => {
                let item = plain_item(&managed_updates(), mtm);
                fixed.push((item.clone(), Box::new(managed_updates)));
                item
            }
            (row, Some(title)) => match row.action() {
                Some(action) => action_item(&target, &title, action, mtm),
                None => {
                    let item = plain_item(&title, mtm);
                    match row {
                        Row::CopySection => item.setSubmenu(Some(&meeting_sections_menu)),
                        Row::CopyRecentDictation => item.setSubmenu(Some(&recent_menu)),
                        Row::SpeechModel => item.setSubmenu(Some(&models)),
                        Row::Vocabulary => item.setSubmenu(Some(&vocabulary)),
                        _ => {}
                    }
                    item
                }
            },
        };
        if let Some(key) = row.command_key() {
            item.setKeyEquivalent(&NSString::from_str(key));
            item.setKeyEquivalentModifierMask(NSEventModifierFlags::Command);
        }
        item.setHidden(row.starts_hidden());
        menu.addItem(&item);
        if row == Row::UpcomingSlot {
            // Its place in the section: the refresh fills that row's link.
            item.setTag(upcoming_slots.len() as isize);
            upcoming_slots.push(item.clone());
        }
        if !row.titled_by_state() && row.title().is_some() {
            fixed.push((
                item.clone(),
                Box::new(move || row.title().unwrap_or_default()),
            ));
        }
        rows.push((row, item));
    }
    let row = |wanted: Row| {
        rows.iter()
            .find(|(row, _)| *row == wanted)
            .map(|(_, item)| item.clone())
            .expect("every row is built")
    };

    // Variable, not square (`-2.0`): a recording meeting puts its elapsed
    // time beside the mark, which a square item clips to a few stray pixels.
    let item = NSStatusBar::systemStatusBar().statusItemWithLength(NSVariableStatusItemLength);
    let button = item
        .button(mtm)
        .ok_or_else(|| eyre!("status item button is unavailable"))?;
    let symbol = status_bar_icon(IDLE_ICON_PNG, "Hex")?;
    let recording_symbol = status_bar_icon(RECORDING_ICON_PNG, "Hex is recording a meeting")?;
    button.setImage(Some(&symbol));
    button.setImagePosition(NSCellImagePosition::ImageLeading);
    // SAFETY: the target answers `menuNeedsUpdate:` and outlives the menu's
    // weak delegate reference (both live in STATUS_ITEM for the app's life).
    unsafe {
        let _: () = msg_send![&*menu, setDelegate: &*target];
    }
    item.setMenu(Some(&menu));
    // Labs › Hide menu bar icon: the item stays installed, only hidden.
    item.setVisible(icon_shown(crate::labs::hide_menu_bar_icon(), false));

    STATUS_ITEM.with(|status_item| {
        *status_item.borrow_mut() = Some(StatusItemController {
            item,
            idle_symbol: symbol,
            recording_symbol,
            meeting_status: row(Row::MeetingStatus),
            meeting_start: row(Row::RecordMeeting),
            meeting_stop: row(Row::StopMeeting),
            meeting_mute: row(Row::MuteMeeting),
            meeting_copy_last: row(Row::CopyLastMeetingTranscript),
            meeting_sections: row(Row::CopySection),
            meeting_sections_menu,
            meeting_section_labels: RefCell::new(Vec::new()),
            meeting_separator: row(Row::MeetingSeparator),
            meeting_button: RefCell::new((String::new(), false)),
            last_meeting_menu: RefCell::new(None),
            dictate: row(Row::Dictate),
            dictate_title: RefCell::new(dictate::title(false)),
            annotate: row(Row::Annotate),
            annotate_state: RefCell::new((None, annotate_title(false), None)),
            paste_last: row(Row::PasteLast),
            paste_last_key: RefCell::new(None),
            copy_last_dictation_audio: row(Row::CopyLastDictationAudio),
            pause: row(Row::PauseHex),
            pause_state: RefCell::new((None, pause_title(false))),
            recent: row(Row::CopyRecentDictation),
            recent_menu,
            upcoming_header: row(Row::UpcomingHeader),
            upcoming_slots,
            upcoming_empty: row(Row::UpcomingEmpty),
            upcoming_separator: row(Row::UpcomingSeparator),
            upcoming_hidden: Cell::new(false),
            upcoming_labels: RefCell::new(Vec::new()),
            upcoming_meetings: RefCell::new(Vec::new()),
            restore_capture: row(Row::RestoreCapture),
            vocabulary: row(Row::Vocabulary),
            vocabulary_menu: vocabulary,
            update: (!update_managed).then(|| row(Row::Update)),
            update_title: RefCell::new(Row::Update.title().unwrap_or_default()),
            _menu: menu,
            target,
            model_items,
            model_empty,
            model_preparing,
            model_cancel,
            model_error,
            fixed,
        });
    });
    Ok(receiver)
}

fn status_bar_icon(png: &[u8], accessibility_description: &str) -> Result<Retained<NSImage>> {
    let data = NSData::with_bytes(png);
    let image = NSImage::initWithData(NSImage::alloc(), &data)
        .ok_or_else(|| eyre!("could not decode Hex status item icon"))?;
    image.setSize(NSSize::new(STATUS_ICON_POINTS, STATUS_ICON_POINTS));
    image.setTemplate(true);
    image.setAccessibilityDescription(Some(&NSString::from_str(accessibility_description)));
    Ok(image)
}

fn plain_item(title: &str, mtm: MainThreadMarker) -> Retained<NSMenuItem> {
    unsafe {
        NSMenuItem::initWithTitle_action_keyEquivalent(
            NSMenuItem::alloc(mtm),
            &NSString::from_str(title),
            None,
            &NSString::new(),
        )
    }
}

fn action_item(
    target: &StatusItemTarget,
    title: &str,
    action: Sel,
    mtm: MainThreadMarker,
) -> Retained<NSMenuItem> {
    let item = unsafe {
        NSMenuItem::initWithTitle_action_keyEquivalent(
            NSMenuItem::alloc(mtm),
            &NSString::from_str(title),
            Some(action),
            &NSString::new(),
        )
    };
    unsafe { item.setTarget(Some(target)) };
    item
}

fn add_item(
    menu: &NSMenu,
    target: &StatusItemTarget,
    title: &str,
    action: Sel,
    mtm: MainThreadMarker,
) -> Retained<NSMenuItem> {
    let item = action_item(target, title, action, mtm);
    menu.addItem(&item);
    item
}

fn model_from_tag(tag: isize) -> Option<TranscriptionModelId> {
    MODELS
        .get(usize::try_from(tag).ok()?)
        .filter(|model| model.available())
        .map(|model| model.id)
}

pub fn installed() -> bool {
    STATUS_ITEM.with(|controller| controller.borrow().is_some())
}

pub fn update_transcription(entries: &[ModelMenuEntry], status: &PreparationStatus) {
    STATUS_ITEM.with(|controller| {
        let controller = controller.borrow();
        let Some(controller) = controller.as_ref() else {
            return;
        };
        for (model, item) in &controller.model_items {
            let entry = entries.iter().find(|entry| entry.model == *model);
            item.setHidden(entry.is_none());
            if let Some(entry) = entry {
                item.setTitle(&NSString::from_str(&entry.title));
                item.setState(if entry.selected { 1 } else { 0 });
                item.setEnabled(entry.enabled);
            }
        }
        controller.model_empty.setHidden(!entries.is_empty());
        controller.model_preparing.setHidden(status.model.is_none());
        controller.model_cancel.setHidden(status.model.is_none());
        if let Some(model) = status.model {
            controller
                .model_preparing
                .setTitle(&NSString::from_str(&tr_fill(
                    "Preparing {}…",
                    &crate::transcription::models::definition(model).name,
                )));
        }
        controller.model_error.setHidden(status.error.is_none());
    });
}

#[derive(Debug, Default, Eq, PartialEq)]
struct MeetingMenu {
    status: Option<String>,
    button_title: String,
    recording: bool,
    can_start: bool,
    can_stop: bool,
    /// Labs › Mute the microphone while recording: the row's title while it
    /// shows, which is only while a recording runs with the lab on.
    mute: Option<String>,
    /// One Copy Section item per live chapter.
    sections: Vec<String>,
}

fn meeting_menu(state: &crate::meeting::watcher::MeetingMenuState, enabled: bool) -> MeetingMenu {
    use crate::meeting::watcher::MeetingMenuState;
    match state {
        MeetingMenuState::Idle => MeetingMenu {
            can_start: enabled,
            ..Default::default()
        },
        // A stop asked while the recorder starts keeps Record disabled and
        // says so, exactly as the tray's Stopping item does.
        MeetingMenuState::Starting { stopping } => MeetingMenu {
            status: Some(if *stopping {
                tr("Stopping…").into()
            } else {
                tr("Starting meeting recording…").into()
            }),
            button_title: String::new(),
            recording: true,
            can_start: false,
            can_stop: false,
            mute: None,
            sections: Vec::new(),
        },
        // A stop already went to the recorder: Stop hides, Record stays
        // disabled, and the elapsed time holds until the transcription row
        // takes over (as the tray's Stopping item does).
        MeetingMenuState::Recording {
            started,
            stopping: true,
            ..
        } => MeetingMenu {
            status: Some(tr("Stopping…").into()),
            button_title: button_timer(
                &crate::meeting::format_duration(started.elapsed().as_millis() as u64),
                crate::labs::hide_meeting_menu_bar_timer(),
            ),
            recording: true,
            can_start: false,
            can_stop: false,
            mute: None,
            sections: Vec::new(),
        },
        MeetingMenuState::Recording {
            started,
            title,
            chapters,
            warning,
            ..
        } => {
            let elapsed = crate::meeting::format_duration(started.elapsed().as_millis() as u64);
            let mut status = format!("{} · {} · {elapsed}", tr("Recording"), menu_title(title));
            // Labs › Mute the microphone while recording says so in place of
            // the silence warning, which the microphone's own track no longer
            // shows while Hex leaves it out.
            let muted = crate::meeting::microphone_muted();
            if muted {
                status.push_str(" · ");
                status.push_str(tr("Microphone muted"));
            } else if warning.is_some() {
                status.push_str(" · ");
                status.push_str(tr("Microphone is silent"));
            }
            let mute = crate::labs::meeting_microphone_mute().then(mute_title);
            MeetingMenu {
                status: Some(status),
                button_title: button_timer(&elapsed, crate::labs::hide_meeting_menu_bar_timer()),
                recording: true,
                can_start: false,
                can_stop: true,
                mute,
                sections: chapters
                    .iter()
                    .map(|chapter| {
                        format!(
                            "{} · {}",
                            crate::meeting::format_duration(chapter.start_ms),
                            menu_title(&chapter.title)
                        )
                    })
                    .collect(),
            }
        }
        MeetingMenuState::Transcribing { .. } => MeetingMenu {
            status: Some(tr("Transcribing meeting…").into()),
            ..Default::default()
        },
    }
}

fn button_timer(elapsed: &str, hide: bool) -> String {
    if hide {
        String::new()
    } else {
        format!(" {elapsed}")
    }
}

/// Whether the menu-bar icon shows: always, unless Labs › Hide menu bar
/// icon is on and no meeting is under way.
fn icon_shown(hide: bool, meeting_active: bool) -> bool {
    !hide || meeting_active
}

/// Labs › Mute the microphone while recording's row: choosing it does what
/// the title says. Its title follows the switch itself, so a lab turned off
/// under a muted recording reads Mute Microphone again as the row goes.
fn mute_title() -> String {
    if crate::meeting::microphone_muted() {
        label("Unmute Microphone", tr("Unmute microphone"))
    } else {
        label("Mute Microphone", tr("Mute microphone"))
    }
}

/// Labs › Pause from menu bar's row: Pause Hex while shortcuts run, Resume
/// Hex while they are paused or a resume waits for a neutral keyboard.
fn pause_title(suspended: bool) -> String {
    if suspended {
        tr("Resume Hex").into()
    } else {
        tr("Pause Hex").into()
    }
}

fn annotate_title(recording: bool) -> String {
    if recording {
        label("Stop Annotating", tr("Stop annotating"))
    } else {
        label("Annotate", tr("Annotate"))
    }
}

#[derive(Debug, Eq, PartialEq)]
struct AnnotateMenu {
    shown: bool,
    title: String,
    key: Option<KeyEquivalent>,
}

fn annotate_menu(settings: &AppSettings, scrawl_running: bool, recording: bool) -> AnnotateMenu {
    #[cfg(hex_capture)]
    let shown = !crate::policy::Policy::current().locks(crate::policy::Lock::Annotate)
        && (recording || (settings.capture.enabled && !scrawl_running));
    #[cfg(not(hex_capture))]
    let shown = {
        let _ = (settings, scrawl_running, recording);
        false
    };
    AnnotateMenu {
        shown,
        title: annotate_title(recording),
        key: shown
            .then(|| paste_last_key(Some(&settings.capture.hotkey)))
            .flatten(),
    }
}

/// A meeting title short enough for one menu line.
fn menu_title(title: &str) -> String {
    const MAX_CHARS: usize = 48;
    let title = title.trim();
    if title.chars().count() <= MAX_CHARS {
        return title.into();
    }
    let cut = title.chars().take(MAX_CHARS - 1).collect::<String>();
    format!("{}…", cut.trim_end())
}

/// How many dictations Copy Recent Dictation lists.
const RECENT_DICTATIONS: usize = 5;

/// A dictation on one menu line: whitespace and line breaks collapsed, then
/// cut like a meeting title.
fn recent_title(text: &str) -> String {
    menu_title(&text.split_whitespace().collect::<Vec<_>>().join(" "))
}

/// Rebuilds Copy Recent Dictation as the menu opens. History is read only
/// while Labs › Copy recent dictations is on; the item stays hidden while
/// it is off, History is off, or nothing is listed.
fn refresh_recent_dictations() {
    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    let entries = if crate::labs::recent_dictations() {
        crate::macos_rune::runtime()
            .and_then(|runtime| runtime.history())
            .map(|history| history.recent(RECENT_DICTATIONS))
            .unwrap_or_default()
    } else {
        Vec::new()
    };
    STATUS_ITEM.with(|controller| {
        let controller = controller.borrow();
        let Some(controller) = controller.as_ref() else {
            return;
        };
        controller.recent_menu.removeAllItems();
        let mut listed = false;
        for entry in &entries {
            let Ok(tag) = isize::try_from(entry.id) else {
                continue;
            };
            let item = add_item(
                &controller.recent_menu,
                &controller.target,
                &recent_title(&entry.final_text),
                sel!(copyRecentDictation:),
                mtm,
            );
            item.setTag(tag);
            listed = true;
        }
        controller.recent.setHidden(!listed);
    });
}

/// Retitles the fixed items as the menu opens, so a change of interface
/// language shows without a restart. Rows that follow state retitle with
/// their own updates.
fn relabel() {
    STATUS_ITEM.with(|controller| {
        let controller = controller.borrow();
        let Some(controller) = controller.as_ref() else {
            return;
        };
        for (item, title) in &controller.fixed {
            let title = title();
            if item.title().to_string() != title {
                item.setTitle(&NSString::from_str(&title));
            }
        }
    });
}

/// Shows Copy Last Dictation Audio while Labs › Copy dictation audio is on,
/// as the menu opens; `validateMenuItem:` dims it while nothing kept audio.
fn refresh_copy_dictation_audio() {
    let shown = crate::labs::copy_dictation_audio();
    STATUS_ITEM.with(|controller| {
        if let Some(controller) = controller.borrow().as_ref() {
            controller.copy_last_dictation_audio.setHidden(!shown);
        }
    });
}

/// Whether Copy Last Dictation Audio has a kept recording to copy: the lab
/// is on (the row is hidden otherwise) and the newest History entry that
/// kept its audio still has its WAV.
fn copy_last_dictation_audio_enabled() -> bool {
    crate::macos_rune::runtime()
        .and_then(|runtime| runtime.history())
        .as_ref()
        .and_then(crate::history::recordings::newest_copyable)
        .is_some()
}

/// Shows Restore Last Capture while Labs › Screenshots is on, as the menu
/// opens.
fn refresh_restore_capture() {
    let shown = crate::labs::screenshots();
    STATUS_ITEM.with(|controller| {
        if let Some(controller) = controller.borrow().as_ref() {
            controller.restore_capture.setHidden(!shown);
        }
    });
}

/// Labs › Upcoming meetings in menu bar's section, refreshed on the meeting
/// tick and as the menu opens. It only formats the meeting controller's last
/// calendar read: EventKit is never touched here.
pub fn update_calendar_menu() {
    refresh_upcoming();
}

fn refresh_upcoming() {
    let section = crate::calendar_menu::section(crate::calendar::wall_clock_ms());
    STATUS_ITEM.with(|controller| {
        let controller = controller.borrow();
        let Some(controller) = controller.as_ref() else {
            return;
        };
        let Some(rows) = section else {
            hide_upcoming(controller);
            return;
        };
        let labels = rows.iter().map(|row| row.label.clone()).collect::<Vec<_>>();
        let meetings = rows.into_iter().map(|row| row.meeting).collect::<Vec<_>>();
        let was_hidden = controller.upcoming_hidden.replace(false);
        let unchanged = !was_hidden && {
            let current_labels = controller.upcoming_labels.borrow();
            let current_meetings = controller.upcoming_meetings.borrow();
            *current_labels == labels && *current_meetings == meetings
        };
        if unchanged {
            return;
        }
        controller.upcoming_header.setHidden(false);
        controller.upcoming_separator.setHidden(false);
        controller.upcoming_empty.setHidden(!labels.is_empty());
        for (index, item) in controller.upcoming_slots.iter().enumerate() {
            item.setHidden(index >= labels.len());
            if let Some(label) = labels.get(index) {
                item.setTitle(&NSString::from_str(label));
            }
        }
        // Assign after every AppKit call: no `RefCell` borrow is held across
        // one, so a menu callback can read the shown rows meanwhile.
        *controller.upcoming_labels.borrow_mut() = labels;
        *controller.upcoming_meetings.borrow_mut() = meetings;
    });
}

/// Hides the section and forgets what it showed, so showing it again writes
/// every row anew.
fn hide_upcoming(controller: &StatusItemController) {
    if controller.upcoming_hidden.replace(true) {
        return;
    }
    controller.upcoming_header.setHidden(true);
    controller.upcoming_empty.setHidden(true);
    controller.upcoming_separator.setHidden(true);
    for item in &controller.upcoming_slots {
        item.setHidden(true);
    }
    controller.upcoming_labels.borrow_mut().clear();
    controller.upcoming_meetings.borrow_mut().clear();
}

/// Shows Pause Hex while Labs › Pause from menu bar is on, reads Resume Hex
/// while shortcuts are suspended, and resumes at once if the lab turned off
/// under a pause. The title follows the pause state itself, so it reads
/// Resume Hex while a resume waits for a neutral keyboard too.
pub fn update_pause() {
    let on = crate::labs::pause_menu();
    if !on && crate::shortcut_pause::suspended() {
        crate::shortcut_pause::reconcile(false);
    }
    let title = pause_title(crate::shortcut_pause::suspended());
    STATUS_ITEM.with(|controller| {
        let controller = controller.borrow();
        let Some(controller) = controller.as_ref() else {
            return;
        };
        let mut state = controller.pause_state.borrow_mut();
        if state.0 != Some(on) {
            controller.pause.setHidden(!on);
            state.0 = Some(on);
        }
        if state.1 != title {
            controller.pause.setTitle(&NSString::from_str(&title));
            state.1 = title;
        }
    });
}

#[cfg(hex_capture)]
fn restore_capture_enabled() -> bool {
    crate::screenshots::can_restore()
}

#[cfg(not(hex_capture))]
fn restore_capture_enabled() -> bool {
    false
}

fn update_title(status: &crate::desktop::host::DesktopUpdateStatus) -> String {
    crate::updater::menu_title(status)
}

/// While a meeting records, the updater refuses Restart to update, so the
/// item that would ask for it is dimmed instead. Every other update row
/// (Check for updates, Download update, a channel switch) stays usable.
fn update_enabled(recording: bool, status: &crate::desktop::host::DesktopUpdateStatus) -> bool {
    crate::updater::offer_hold(status, recording).is_none()
}

fn apply_key_equivalent(item: &NSMenuItem, key: Option<&KeyEquivalent>) {
    let (equivalent, modifiers) = key
        .map(|key| (key.key.as_str(), key.modifiers))
        .unwrap_or(("", NSEventModifierFlags::empty()));
    item.setKeyEquivalent(&NSString::from_str(equivalent));
    item.setKeyEquivalentModifierMask(modifiers);
}

/// Shows Annotate (or Stop Annotating while recording) with its shortcut
/// while Annotate is on and Scrawl.app is not owning it.
pub fn update_annotate(settings: &AppSettings) {
    #[cfg(hex_capture)]
    let (scrawl_running, recording) = (
        crate::capture_host::scrawl_running(),
        crate::capture_host::snapshot().recording.is_some(),
    );
    #[cfg(not(hex_capture))]
    let (scrawl_running, recording) = (false, false);
    let menu = annotate_menu(settings, scrawl_running, recording);
    STATUS_ITEM.with(|c| {
        let c = c.borrow();
        let Some(c) = c.as_ref() else { return };
        let mut state = c.annotate_state.borrow_mut();
        if state.0 != Some(menu.shown) {
            c.annotate.setHidden(!menu.shown);
            state.0 = Some(menu.shown);
        }
        if state.1 != menu.title {
            c.annotate.setTitle(&NSString::from_str(&menu.title));
            state.1 = menu.title;
        }
        if state.2 != menu.key {
            apply_key_equivalent(&c.annotate, menu.key.as_ref());
            state.2 = menu.key;
        }
    });
}

fn refresh_annotate() {
    if let Some(published) = crate::macos_rune::runtime().and_then(|r| r.published()) {
        update_annotate(&published.settings);
        update_paste_last(&published.settings);
    }
}

/// Shows the saved Paste Last binding beside Paste Last Dictation, or
/// nothing when it is unbound.
pub fn update_paste_last(settings: &AppSettings) {
    let key = paste_last_key(settings.paste_last_hotkey.as_ref());
    STATUS_ITEM.with(|c| {
        let c = c.borrow();
        let Some(c) = c.as_ref() else { return };
        if *c.paste_last_key.borrow() != key {
            apply_key_equivalent(&c.paste_last, key.as_ref());
            c.paste_last_key.replace(key);
        }
    });
}

/// Retitles the update item after the updater's status, so an update ready
/// or available stays reachable from the menu bar.
pub fn update_software(status: &crate::desktop::host::DesktopUpdateStatus) {
    let title = update_title(status);
    STATUS_ITEM.with(|controller| {
        let controller = controller.borrow();
        let Some(controller) = controller.as_ref() else {
            return;
        };
        if let Some(item) = &controller.update
            && *controller.update_title.borrow() != title
        {
            item.setTitle(&NSString::from_str(&title));
            controller.update_title.replace(title);
        }
    });
}

/// Mirrors the meeting recorder into the menu bar so an active recording
/// stays visible and stoppable after the Settings window closes.
pub fn update_meeting(state: &crate::meeting::watcher::MeetingMenuState, enabled: bool) {
    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    STATUS_ITEM.with(|controller| {
        let controller = controller.borrow();
        let Some(controller) = controller.as_ref() else {
            return;
        };
        let menu = meeting_menu(state, enabled);
        // A meeting starting, recording, or transcribing keeps the icon shown
        // so it stays visible and stoppable.
        let shown = icon_shown(crate::labs::hide_menu_bar_icon(), menu.status.is_some());
        if controller.item.isVisible() != shown {
            controller.item.setVisible(shown);
        }
        if controller
            .last_meeting_menu
            .borrow()
            .as_ref()
            .is_some_and(|(prev_enabled, prev_menu)| *prev_enabled == enabled && *prev_menu == menu)
        {
            return;
        }
        let visible = enabled || menu.status.is_some();
        controller.meeting_separator.setHidden(!visible);
        controller.meeting_copy_last.setHidden(!visible);
        controller.meeting_start.setHidden(!menu.can_start);
        controller.meeting_stop.setHidden(!menu.can_stop);
        controller.meeting_mute.setHidden(menu.mute.is_none());
        if let Some(title) = &menu.mute {
            controller.meeting_mute.setTitle(&NSString::from_str(title));
        }
        controller.meeting_status.setHidden(menu.status.is_none());
        controller
            .meeting_sections
            .setHidden(menu.sections.is_empty());
        let mut labels = controller.meeting_section_labels.borrow_mut();
        if *labels != menu.sections {
            controller.meeting_sections_menu.removeAllItems();
            for (index, label) in menu.sections.iter().enumerate() {
                let item = add_item(
                    &controller.meeting_sections_menu,
                    &controller.target,
                    label,
                    sel!(copyChapter:),
                    mtm,
                );
                item.setTag(index as isize);
            }
            labels.clone_from(&menu.sections);
        }
        drop(labels);
        if let Some(status) = &menu.status {
            controller
                .meeting_status
                .setTitle(&NSString::from_str(status));
        }
        let mut button_state = controller.meeting_button.borrow_mut();
        if (button_state.0 != menu.button_title || button_state.1 != menu.recording)
            && let Some(button) = controller.item.button(mtm)
        {
            button.setTitle(&NSString::from_str(&menu.button_title));
            let symbol = if menu.recording {
                &controller.recording_symbol
            } else {
                &controller.idle_symbol
            };
            button.setImage(Some(symbol));
            button_state.0.clone_from(&menu.button_title);
            button_state.1 = menu.recording;
        }
        drop(button_state);
        *controller.last_meeting_menu.borrow_mut() = Some((enabled, menu));
    });
}

#[cfg(test)]
mod tests {
    use super::vocabulary_menu::{add_vocabulary_term, open_vocabulary, vocabulary_list};
    use super::*;
    use crate::dictation::vocabulary::VocabularyEntry;

    #[test]
    fn meeting_menu_offers_one_action_per_state() {
        use crate::meeting::watcher::MeetingMenuState;
        let idle = meeting_menu(&MeetingMenuState::Idle, true);
        assert!(idle.can_start && !idle.can_stop && idle.status.is_none());
        assert!(!meeting_menu(&MeetingMenuState::Idle, false).can_start);
        let started = std::time::Instant::now() - std::time::Duration::from_secs(754);
        let recording_state =
            |title: &str, chapters, warning, stopping| MeetingMenuState::Recording {
                started,
                started_at_ms: 1_700_000_000_000,
                id: "1".into(),
                title: title.into(),
                chapters,
                warning,
                stopping,
            };
        let recording = meeting_menu(
            &recording_state("Zoom call — 2:30 PM", Vec::new(), None, false),
            false,
        );
        assert_eq!(
            recording.status.as_deref(),
            Some("Recording · Zoom call — 2:30 PM · 12:34")
        );
        let long = meeting_menu(
            &recording_state(
                "A very long provisional title that keeps going past the limit",
                Vec::new(),
                None,
                false,
            ),
            false,
        );
        assert_eq!(
            long.status.as_deref(),
            Some("Recording · A very long provisional title that keeps going… · 12:34")
        );
        assert_eq!(recording.button_title, " 12:34");
        assert!(recording.can_stop && !recording.can_start);
        assert!(recording.sections.is_empty());
        let silent = meeting_menu(
            &recording_state(
                "Team sync",
                Vec::new(),
                Some(crate::meeting::TrackWarning::DigitalSilence),
                false,
            ),
            false,
        );
        assert_eq!(
            silent.status.as_deref(),
            Some("Recording · Team sync · 12:34 · Microphone is silent")
        );
        let chapter = |title: &str, start_ms| crate::meeting::Chapter {
            title: title.into(),
            summary: String::new(),
            start_ms,
        };
        let chaptered = meeting_menu(
            &recording_state(
                "Team sync",
                vec![chapter("Image storage", 0), chapter("Motion lint", 190_000)],
                None,
                false,
            ),
            false,
        );
        assert_eq!(
            chaptered.sections,
            ["00:00 · Image storage", "03:10 · Motion lint"]
        );
        let transcribing = meeting_menu(&MeetingMenuState::Transcribing { id: None }, true);
        assert!(!transcribing.can_start && !transcribing.can_stop);
        assert_eq!(
            transcribing.status.as_deref(),
            Some("Transcribing meeting…")
        );
        // A stop under way keeps the recording visible with no Record and no
        // Stop until the transcription row takes over.
        let stopping = meeting_menu(&recording_state("Team sync", Vec::new(), None, true), true);
        assert!(!stopping.can_start && !stopping.can_stop);
        assert!(stopping.recording);
        assert_eq!(stopping.status.as_deref(), Some("Stopping…"));
    }

    #[test]
    fn button_timer_hides_elapsed_time_when_the_lab_is_on() {
        assert_eq!(button_timer("12:34", false), " 12:34");
        assert_eq!(button_timer("12:34", true), "");
    }

    #[test]
    fn the_menu_reads_upcoming_then_meetings_then_actions_then_the_app() {
        let titles = ROWS
            .iter()
            .map(|row| row.title().unwrap_or_else(|| "—".into()))
            .collect::<Vec<_>>();
        assert_eq!(
            titles,
            [
                "Upcoming".to_string(),
                "".into(),
                "".into(),
                "".into(),
                "".into(),
                "".into(),
                "No upcoming meetings".into(),
                "—".into(),
                "Recording".into(),
                "Stop & Transcribe".into(),
                "Mute Microphone".into(),
                "Copy Section".into(),
                "Record Meeting".into(),
                "—".into(),
                "Start Dictation".into(),
                "Pause Hex".into(),
                "Annotate".into(),
                "Paste Last".into(),
                "Copy Last Dictation Audio".into(),
                "Copy Recent Dictation".into(),
                "Copy Last Meeting Transcript".into(),
                "Restore Last Capture".into(),
                "Speech Model".into(),
                "Vocabulary".into(),
                "—".into(),
                "Settings…".into(),
                "Check for Updates…".into(),
                format!("Quit {}", crate::app_paths::app_name()),
            ]
        );
        assert_eq!(Row::Settings.command_key(), Some(","));
        assert_eq!(Row::Quit.command_key(), Some("q"));
        // Every row with neither a submenu, a separator, nor the Upcoming
        // section's own header or "none" line does something.
        for row in ROWS {
            let opens_submenu = matches!(
                row,
                Row::CopySection | Row::CopyRecentDictation | Row::SpeechModel | Row::Vocabulary
            );
            let informational = matches!(row, Row::UpcomingHeader | Row::UpcomingEmpty);
            assert_eq!(
                row.action().is_some(),
                row.title().is_some() && !opens_submenu && !informational,
                "{row:?}"
            );
        }
    }

    #[test]
    fn paste_last_shows_the_saved_binding_or_nothing() {
        let default = paste_last_key(Some(&HotkeyBinding::paste_last_default())).unwrap();
        assert_eq!(default.key, "v");
        assert_eq!(
            default.modifiers,
            NSEventModifierFlags::Option | NSEventModifierFlags::Shift
        );
        assert_eq!(paste_last_key(None), None);
        let modifier_only = HotkeyBinding {
            key: None,
            ..HotkeyBinding::paste_last_default()
        };
        assert_eq!(paste_last_key(Some(&modifier_only)), None);
        let mut with_fn = HotkeyBinding::paste_last_default();
        with_fn.modifiers.function = true;
        assert_eq!(
            paste_last_key(Some(&with_fn)).unwrap().modifiers,
            NSEventModifierFlags::Option | NSEventModifierFlags::Shift
        );
        assert_eq!(menu_key("F12").as_deref(), Some("\u{F70F}"));
        assert_eq!(menu_key("Space").as_deref(), Some(" "));
        assert_eq!(menu_key(","), Some(",".into()));
        assert_eq!(menu_key("Mouse 4"), None);
        assert_eq!(menu_key("F99"), None);
    }

    #[cfg(hex_capture)]
    #[test]
    fn annotate_menu_shows_shortcut_when_enabled_and_hides_for_scrawl() {
        let mut settings = AppSettings::default();
        settings.capture.enabled = true;
        let idle = annotate_menu(&settings, false, false);
        assert!(idle.shown);
        assert_eq!(idle.title, "Annotate");
        let key = idle.key.expect("default ⌥⇧S key equivalent");
        assert_eq!(key.key, "s");
        assert_eq!(
            key.modifiers,
            NSEventModifierFlags::Option | NSEventModifierFlags::Shift
        );

        let recording = annotate_menu(&settings, false, true);
        assert!(recording.shown);
        assert_eq!(recording.title, "Stop Annotating");

        assert!(!annotate_menu(&settings, true, false).shown);
        settings.capture.enabled = false;
        assert!(!annotate_menu(&settings, false, false).shown);
    }

    #[test]
    fn a_hidden_icon_comes_back_while_a_meeting_is_under_way() {
        assert!(icon_shown(false, false));
        assert!(icon_shown(false, true));
        assert!(!icon_shown(true, false));
        assert!(icon_shown(true, true));
    }

    #[test]
    fn the_menu_follows_the_interface_language() {
        use crate::desktop::host::DesktopUpdateStatus;
        use crate::desktop::i18n;
        use crate::meeting::watcher::MeetingMenuState;
        let recording = MeetingMenuState::Recording {
            started: std::time::Instant::now() - std::time::Duration::from_secs(754),
            started_at_ms: 1_700_000_000_000,
            id: "1".into(),
            title: "Team sync".into(),
            chapters: Vec::new(),
            warning: None,
            stopping: false,
        };

        i18n::apply(Some("en"));
        assert_eq!(
            Row::RecordMeeting.title().as_deref(),
            Some("Record Meeting")
        );
        assert_eq!(Row::Settings.title().as_deref(), Some("Settings…"));
        assert_eq!(
            update_title(&DesktopUpdateStatus::ReadyToRestart),
            "Restart to Update"
        );

        i18n::apply(Some("zh"));
        assert_eq!(Row::RecordMeeting.title().as_deref(), Some("录制会议"));
        assert_eq!(Row::StopMeeting.title().as_deref(), Some("停止并转写"));
        assert_eq!(Row::Settings.title().as_deref(), Some("设置…"));
        // The meeting's own title is never translated.
        assert_eq!(
            meeting_menu(&recording, false).status.as_deref(),
            Some("录音中 · Team sync · 12:34")
        );
        assert_eq!(
            update_title(&DesktopUpdateStatus::ReadyToRestart),
            "重启以更新"
        );
        assert_eq!(update_title(&DesktopUpdateStatus::Current), "检查更新…");
        i18n::apply(Some("en"));
    }

    #[test]
    fn restart_to_update_is_dimmed_only_while_a_meeting_records() {
        use crate::desktop::host::DesktopUpdateStatus;
        assert!(!update_enabled(true, &DesktopUpdateStatus::ReadyToRestart));
        assert!(update_enabled(false, &DesktopUpdateStatus::ReadyToRestart));
        // Checking and downloading stay usable during a meeting.
        assert!(update_enabled(true, &DesktopUpdateStatus::Current));
        assert!(update_enabled(true, &DesktopUpdateStatus::Available));
    }

    #[test]
    fn the_pause_row_reads_pause_or_resume() {
        // Suspended covers a pause and the resume that waits for a neutral
        // keyboard, so the row never says Pause Hex while keys are inert.
        assert_eq!(pause_title(false), "Pause Hex");
        assert_eq!(pause_title(true), "Resume Hex");
        assert_eq!(Row::PauseHex.title().as_deref(), Some("Pause Hex"));
        assert!(Row::PauseHex.action().is_some());
        assert!(Row::PauseHex.starts_hidden());
    }

    #[test]
    fn the_dictation_row_reads_start_or_stop() {
        assert_eq!(super::dictate::title(false), "Start Dictation");
        assert_eq!(super::dictate::title(true), "Stop Dictation");
        assert_eq!(Row::Dictate.title().as_deref(), Some("Start Dictation"));
        assert!(Row::Dictate.action().is_some());
        assert!(Row::Dictate.starts_hidden());
        assert!(Row::Dictate.titled_by_state());
    }

    #[test]
    fn recent_dictations_show_on_one_short_line() {
        assert_eq!(
            recent_title("  Hello\nthere,\n\n  world  "),
            "Hello there, world"
        );
        let long = recent_title(
            "A long dictation that goes on\nand on well past what fits on one menu line",
        );
        assert_eq!(long, "A long dictation that goes on and on well past…");
        assert_eq!(long.chars().count(), 47);
    }

    #[test]
    fn vocabulary_lists_the_last_five_terms_newest_first() {
        let entry = |term: &str| VocabularyEntry {
            term: term.into(),
            sounds_like: Vec::new(),
        };
        let entries: Vec<_> = ["one", "two", "three", "four", "five", "six"]
            .into_iter()
            .map(entry)
            .collect();
        assert_eq!(
            vocabulary_list(&entries).terms,
            ["six", "five", "four", "three", "two"]
        );
        assert!(vocabulary_list(&[]).terms.is_empty());
        assert_eq!(
            vocabulary_list(&[entry(
                "  A very long term that goes on and on well past one menu line  "
            )])
            .terms,
            ["A very long term that goes on and on well past…"]
        );
        assert_eq!(
            vocabulary_list(&[entry("Dax   Inc.\n")]).terms,
            ["Dax Inc."]
        );
        assert_eq!(add_vocabulary_term(), "Add Term…");
        assert_eq!(open_vocabulary(), "Open Vocabulary…");
    }

    #[test]
    fn menu_tags_only_resolve_available_catalog_models() {
        assert_eq!(model_from_tag(-1), None);
        assert_eq!(model_from_tag(MODELS.len() as isize), None);
        for (index, model) in MODELS.iter().enumerate() {
            assert_eq!(
                model_from_tag(index as isize),
                model.available().then_some(model.id)
            );
        }
    }

    #[test]
    fn status_bar_icons_load_as_18pt_retina_templates() {
        for (png, description) in [
            (IDLE_ICON_PNG, "Hex"),
            (RECORDING_ICON_PNG, "Hex is recording a meeting"),
        ] {
            let icon = status_bar_icon(png, description).unwrap();
            assert!(icon.isTemplate());
            assert_eq!(
                icon.size(),
                NSSize::new(STATUS_ICON_POINTS, STATUS_ICON_POINTS)
            );
            assert_eq!(
                icon.accessibilityDescription().unwrap().to_string(),
                description
            );
            let rep = icon.representations().firstObject().unwrap();
            assert_eq!(rep.pixelsWide(), 36);
            assert_eq!(rep.pixelsHigh(), 36);
        }
    }
}
