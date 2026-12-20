//! Labs: one sidebar item that opens a store of every Labs feature
//! (`crate::labs`), each off by default. Discover shows what's new, then
//! every lab as a card under its group's collapsible header, and Enabled
//! what's on. Each card shows its description and switch, and while on any
//! settings the lab has of its own. A feature with its own pane (Voice Filter,
//! Modes editor) joins the main sidebar while on and is hidden
//! while off.

mod backup_microphone;
mod clipboard_phrase;
mod group;
#[cfg(target_os = "macos")]
mod hud_height;
mod keys;
#[cfg(hex_capture)]
pub(super) mod recording;
#[cfg(all(target_os = "macos", hex_capture))]
pub(super) mod screenshots;
mod signature;
mod stop_phrase;
mod store;
mod translate;
mod voice_prompt;
mod yolo_mode;

use std::borrow::Cow;

use rune::{El, Icon, TextEdit, Tx, row, text};

pub(super) use self::store::{page, search_field, tabs};
use super::controls::{self, Paint};
use super::icons::{
    BOOK, CAMERA, CIRCLE_X, CLOCK, FOLDER, GLOBE, KEYBOARD, LANGUAGES, MIC, MOUSE, PANEL, SPARKLES,
    TERMINAL, TIMER, VOLUME, WAVE,
};
use super::sidebar::VOICE_FILTER_ICON;
use super::{Pane, Ui};
use crate::desktop::i18n::{tr, tr_fill, tr_named};
use crate::labs::{Feature, Group};
use keys::row_key;

pub(super) static LABS_ICON: Icon = Icon {
    name: "hex-labs",
    view: 16.0,
    body: r#"<path d="M6.25 2.5h3.5M6.75 2.5v4L3.2 12.3a.8.8 0 0 0 .7 1.2h8.2a.8.8 0 0 0 .7-1.2L9.25 6.5v-4M4.8 10h6.4" fill="none" stroke="currentColor" stroke-width="1.3" stroke-linecap="round" stroke-linejoin="round"/>"#,
};

/// Screenshots shares Annotate's slot in the combined Capture pane.
pub(super) fn main_panes(ui: &Ui) -> Vec<Pane> {
    let mut panes = vec![Pane::General];
    if super::shortcuts::available(ui) {
        panes.push(Pane::Shortcuts);
    }
    panes.push(Pane::Output);
    if Pane::Modes.shown(ui) {
        panes.push(Pane::Modes);
    }
    panes.push(Pane::History);
    let optional = [
        Pane::Meetings,
        #[cfg(hex_capture)]
        Pane::Annotate,
        Pane::VoiceFilter,
    ];
    panes.extend(optional.into_iter().filter(|pane| pane.shown(ui)));
    panes
}

/// Every pane the sidebar can open, in its order, for Command-1 through 9.
pub(super) fn order(ui: &Ui) -> Vec<Pane> {
    main_panes(ui)
}

/// One lab: a Labs feature, or Annotate in capture builds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Lab {
    Feature(Feature),
    #[cfg(hex_capture)]
    Annotate,
}

impl Lab {
    /// Its stable id, in `hex://labs/<id>`.
    pub(super) fn id(self) -> &'static str {
        match self {
            Self::Feature(feature) => feature.name(),
            #[cfg(hex_capture)]
            Self::Annotate => "annotate",
        }
    }

    /// The day it joined Labs, `yyyymmdd`; 0 when it never counts as new.
    fn added(self) -> u32 {
        match self {
            Self::Feature(feature) => feature.added(),
            #[cfg(hex_capture)]
            Self::Annotate => 0,
        }
    }

    fn index(self) -> usize {
        match self {
            Self::Feature(feature) => Feature::ALL
                .iter()
                .position(|known| *known == feature)
                .unwrap_or(0),
            #[cfg(hex_capture)]
            Self::Annotate => 0,
        }
    }

    fn audience(self) -> crate::labs::Audience {
        match self {
            Self::Feature(feature) => feature.audience(),
            #[cfg(hex_capture)]
            Self::Annotate => crate::labs::Audience::Everyone,
        }
    }
}

/// Discover lists every lab; Enabled only those that are on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Tab {
    #[default]
    Discover,
    On,
}

/// What the Labs store shows: its search, tab, and chip.
#[derive(Default)]
pub(super) struct Store {
    #[cfg(hex_capture)]
    recording: recording::State,
    pub(super) search: TextEdit,
    pub(super) tab: Tab,
    /// The chip selected: only this group's labs show.
    pub(super) group: Option<Group>,
    /// Labs › Rewrite by voice's phrase while it's on: a draft, so invalid words
    /// stay in its field instead of replacing the saved phrase.
    pub(super) phrase: TextEdit,
    /// Whether `phrase` started from the saved phrase.
    pub(super) phrase_synced: bool,
    /// Labs › Stop phrase's phrase while it's on: a draft, so invalid words
    /// stay in its field instead of replacing the saved phrase.
    pub(super) stop_phrase: TextEdit,
    /// Whether `stop_phrase` started from the saved phrase.
    pub(super) stop_phrase_synced: bool,
    /// Labs › Signature's line while it's on: a draft, so invalid text stays
    /// in its field instead of replacing the saved signature.
    pub(super) signature: TextEdit,
    /// Whether `signature` started from the saved line.
    pub(super) signature_synced: bool,
    /// Labs › Clipboard phrase's words while it's on: a draft, so invalid
    /// words stay in its field instead of replacing the saved phrase.
    pub(super) clipboard_phrase: TextEdit,
    /// Whether `clipboard_phrase` started from the saved phrase.
    pub(super) clipboard_phrase_synced: bool,
    /// Labs › HUD height's slider while it drags: the point gap shown
    /// before release saves it.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    pub(super) hud_gap: Option<u16>,
    #[cfg(all(target_os = "macos", hex_capture))]
    pub(super) jpeg_quality_drag: Option<u32>,
    #[cfg(all(target_os = "macos", hex_capture))]
    pub(super) window_padding_drag: Option<u32>,
    /// The lab a `hex://labs/<feature>` link named and when, so its card
    /// shows a focus border for [`FLASH`].
    pub(super) flash: Option<(&'static str, std::time::Instant)>,
}

/// Which lab fields hold typing the saved settings don't have.
#[derive(Clone, Copy, Debug)]
pub(super) struct LabDrafts {
    phrase: bool,
    stop_phrase: bool,
    signature: bool,
    clipboard_phrase: bool,
}

/// How long a linked lab's card keeps its focus border.
pub(super) const FLASH: std::time::Duration = std::time::Duration::from_millis(1500);

impl Store {
    /// Starts the phrase field at `saved` when Labs opens or its lab turns on.
    pub(super) fn sync_phrase(&mut self, saved: &str) {
        self.phrase = TextEdit::new(saved.to_owned());
        self.phrase_synced = true;
    }

    /// Adopts a phrase another writer saved, unless the field holds an
    /// unsaved draft.
    pub(super) fn rebase_phrase(&mut self, before: &str, after: &str) {
        if !self.phrase_synced {
            self.sync_phrase(after);
        } else {
            rebase_field(&mut self.phrase, before, after);
        }
    }

    /// The phrase `settings` should hold: the draft when it passes
    /// validation. An invalid draft never replaces the saved phrase.
    pub(super) fn project_phrase(&self, settings: &mut crate::app_settings::AppSettings) {
        let draft = self.phrase.text.trim();
        if crate::dictation::voice_prompt::phrase_problem(draft).is_none() {
            settings.labs.voice_prompt_phrase = draft.to_owned();
        }
    }

    /// Whether the phrase field holds typing the saved settings don't have.
    /// A lab that's off has no draft to keep.
    pub(super) fn phrase_dirty(&self, settings: &crate::app_settings::AppSettings) -> bool {
        if !settings.labs.voice_prompt {
            return false;
        }
        let draft = self.phrase.text.trim();
        !draft.is_empty() && draft != settings.labs.voice_prompt_phrase
    }

    /// Starts Stop phrase's field at `saved` when Labs opens or its lab turns
    /// on.
    pub(super) fn sync_stop_phrase(&mut self, saved: &str) {
        self.stop_phrase = TextEdit::new(saved.to_owned());
        self.stop_phrase_synced = true;
    }

    /// Adopts a phrase another writer saved, unless the field holds an
    /// unsaved draft.
    pub(super) fn rebase_stop_phrase(&mut self, before: &str, after: &str) {
        if !self.stop_phrase_synced {
            self.sync_stop_phrase(after);
        } else {
            rebase_field(&mut self.stop_phrase, before, after);
        }
    }

    /// The phrase Stop phrase's `settings` should hold: the draft when it
    /// passes validation. An invalid draft never replaces the saved phrase.
    pub(super) fn project_stop_phrase(&self, settings: &mut crate::app_settings::AppSettings) {
        let draft = self.stop_phrase.text.trim();
        if crate::dictation::voice_prompt::phrase_problem(draft).is_none() {
            settings.labs.stop_phrase_text = draft.to_owned();
        }
    }

    /// Whether Stop phrase's field holds typing the saved settings don't
    /// have. A lab that's off has no draft to keep.
    pub(super) fn stop_phrase_dirty(&self, settings: &crate::app_settings::AppSettings) -> bool {
        if !settings.labs.stop_phrase {
            return false;
        }
        let draft = self.stop_phrase.text.trim();
        !draft.is_empty() && draft != settings.labs.stop_phrase_text
    }

    /// Starts Signature's field at `saved` when Labs opens or its lab turns
    /// on.
    pub(super) fn sync_signature(&mut self, saved: &str) {
        self.signature = TextEdit::new(saved.to_owned());
        self.signature_synced = true;
    }

    /// Adopts a signature another writer saved, unless the field holds an
    /// unsaved draft.
    pub(super) fn rebase_signature(&mut self, before: &str, after: &str) {
        if !self.signature_synced {
            self.sync_signature(after);
        } else {
            rebase_field(&mut self.signature, before, after);
        }
    }

    /// The signature `settings` should hold: the draft when it passes
    /// validation. An invalid draft never replaces the saved line, and an
    /// empty one saves and appends nothing.
    pub(super) fn project_signature(&self, settings: &mut crate::app_settings::AppSettings) {
        // Until the field starts from the saved line, it holds no draft.
        if !self.signature_synced {
            return;
        }
        let draft = self.signature.text.trim();
        if crate::dictation::signature::text_problem(draft).is_none() {
            settings.labs.signature_text = draft.to_owned();
        }
    }

    /// Whether Signature's field holds typing the saved settings don't have.
    /// A lab that's off, or a field that never started from the saved line,
    /// has no draft to keep.
    pub(super) fn signature_dirty(&self, settings: &crate::app_settings::AppSettings) -> bool {
        if !self.signature_synced || !settings.labs.signature {
            return false;
        }
        let draft = self.signature.text.trim();
        draft != settings.labs.signature_text
    }

    /// Starts Clipboard phrase's field at `saved` when Labs opens or its lab
    /// turns on.
    pub(super) fn sync_clipboard_phrase(&mut self, saved: &str) {
        self.clipboard_phrase = TextEdit::new(saved.to_owned());
        self.clipboard_phrase_synced = true;
    }

    /// Adopts a phrase another writer saved, unless the field holds an
    /// unsaved draft.
    pub(super) fn rebase_clipboard_phrase(&mut self, before: &str, after: &str) {
        if !self.clipboard_phrase_synced {
            self.sync_clipboard_phrase(after);
        } else {
            rebase_field(&mut self.clipboard_phrase, before, after);
        }
    }

    /// The phrase Clipboard phrase's `settings` should hold: the draft when
    /// it passes validation. An invalid draft never replaces the saved
    /// phrase.
    pub(super) fn project_clipboard_phrase(&self, settings: &mut crate::app_settings::AppSettings) {
        // Until the field starts from the saved phrase, it holds no draft.
        if !self.clipboard_phrase_synced {
            return;
        }
        let draft = self.clipboard_phrase.text.trim();
        if crate::dictation::voice_prompt::phrase_problem(draft).is_none() {
            settings.labs.clipboard_phrase_text = draft.to_owned();
        }
    }

    /// Whether Clipboard phrase's field holds typing the saved settings
    /// don't have. A lab that's off has no draft to keep.
    pub(super) fn clipboard_phrase_dirty(
        &self,
        settings: &crate::app_settings::AppSettings,
    ) -> bool {
        if !self.clipboard_phrase_synced || !settings.labs.clipboard_phrase {
            return false;
        }
        let draft = self.clipboard_phrase.text.trim();
        !draft.is_empty() && draft != settings.labs.clipboard_phrase_text
    }

    /// Applies every lab field's draft that passes validation to `settings`.
    pub(super) fn project(&self, settings: &mut crate::app_settings::AppSettings) {
        self.project_phrase(settings);
        self.project_stop_phrase(settings);
        self.project_signature(settings);
        self.project_clipboard_phrase(settings);
    }

    /// Which lab fields hold typing `settings` don't have yet.
    pub(super) fn drafts(&self, settings: &crate::app_settings::AppSettings) -> LabDrafts {
        LabDrafts {
            phrase: self.phrase_dirty(settings),
            stop_phrase: self.stop_phrase_dirty(settings),
            signature: self.signature_dirty(settings),
            clipboard_phrase: self.clipboard_phrase_dirty(settings),
        }
    }

    /// Adopts the lab fields another write saved: a lab toggled elsewhere
    /// resyncs its field, and a saved text change rebases one with no draft.
    pub(super) fn follow_saved(
        &mut self,
        before: &crate::app_settings::LabsSettings,
        after: &crate::app_settings::LabsSettings,
        drafts: LabDrafts,
    ) {
        let LabDrafts {
            phrase,
            stop_phrase,
            signature,
            clipboard_phrase,
        } = drafts;
        if after.voice_prompt != before.voice_prompt {
            self.sync_phrase(&after.voice_prompt_phrase);
        } else if !phrase && after.voice_prompt_phrase != before.voice_prompt_phrase {
            self.rebase_phrase(&before.voice_prompt_phrase, &after.voice_prompt_phrase);
        }
        if after.stop_phrase != before.stop_phrase {
            self.sync_stop_phrase(&after.stop_phrase_text);
        } else if !stop_phrase && after.stop_phrase_text != before.stop_phrase_text {
            self.rebase_stop_phrase(&before.stop_phrase_text, &after.stop_phrase_text);
        }
        if after.signature != before.signature {
            self.sync_signature(&after.signature_text);
        } else if !signature && after.signature_text != before.signature_text {
            self.rebase_signature(&before.signature_text, &after.signature_text);
        }
        if after.clipboard_phrase != before.clipboard_phrase {
            self.sync_clipboard_phrase(&after.clipboard_phrase_text);
        } else if !clipboard_phrase && after.clipboard_phrase_text != before.clipboard_phrase_text {
            self.rebase_clipboard_phrase(
                &before.clipboard_phrase_text,
                &after.clipboard_phrase_text,
            );
        }
    }

    /// Adopts the lab texts a save committed, each unless its field holds a
    /// draft.
    pub(super) fn rebase_labs(
        &mut self,
        before: &crate::app_settings::LabsSettings,
        after: &crate::app_settings::LabsSettings,
    ) {
        self.rebase_phrase(&before.voice_prompt_phrase, &after.voice_prompt_phrase);
        self.rebase_stop_phrase(&before.stop_phrase_text, &after.stop_phrase_text);
        self.rebase_signature(&before.signature_text, &after.signature_text);
        self.rebase_clipboard_phrase(&before.clipboard_phrase_text, &after.clipboard_phrase_text);
    }
}

/// Adopts `after` into a field that still shows `before`, the text it last
/// saved. A save that changed nothing leaves it alone, and a change keeps
/// its focus: a new `TextEdit` would blur the field mid-typing.
fn rebase_field(field: &mut TextEdit, before: &str, after: &str) {
    if field.text.trim() == before && before != after {
        field.replace_text(after.to_owned());
    }
}

/// What a `hex://labs` link asks the store to show.
#[cfg_attr(
    not(any(target_os = "macos", all(test, target_os = "linux"))),
    allow(dead_code)
)]
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct LabsLink {
    /// The lab to show, by its id: its group's chip is selected.
    pub(crate) lab: Option<String>,
    /// Enabled instead of Discover (`?tab=on`).
    pub(crate) turned_on: bool,
    /// The chip selected (`?category=<id>`).
    pub(crate) category: Option<String>,
    /// The search typed in (`?search=<words>`).
    pub(crate) search: Option<String>,
}

/// A deep link: the Labs store on its tab, chip, and search. A lab it names
/// selects that lab's group chip unless the link names a category. It never
/// turns a lab on. An unknown lab or category, or a lab this OS has no card
/// for, is logged and skipped.
#[cfg_attr(
    not(any(target_os = "macos", all(test, target_os = "linux"))),
    allow(dead_code)
)]
pub(super) fn reveal(ui: &mut Ui, link: &LabsLink, tx: &mut Tx) {
    super::show(ui, super::Destination::Settings, tx);
    open(ui, tx);
    let store = &mut ui.lab_store;
    store.tab = if link.turned_on {
        Tab::On
    } else {
        Tab::Discover
    };
    if let Some(id) = &link.category {
        match Group::from_id(id) {
            Some(group) => store.group = Some(group),
            None => tracing::warn!(category = %id, "a Labs link named no category"),
        }
    }
    if let Some(search) = &link.search {
        store.search = TextEdit::new(search.clone());
    }
    let Some(named) = &link.lab else { return };
    // Dev's Screenshots card owns the companion settings it replaced, so its
    // old links land there; an id that names no feature (Annotate) stands as
    // it is.
    let id =
        Feature::from_name(named).map_or(named.as_str(), |feature| feature.card_owner().name());
    match shown(ui).into_iter().find(|row| row.lab.id() == id) {
        Some(row) => {
            if link.category.is_none() {
                ui.lab_store.group = Some(row.group);
            }
            let id = row.lab.id();
            ui.lab_store.flash = Some((id, std::time::Instant::now()));
            tx.scroll_into_view(format!("lab-card-{id}"));
            tx.wake_after(FLASH);
        }
        None => tracing::warn!(feature = %id, "a Labs link named no feature this Hex has"),
    }
}

pub(super) fn open(ui: &mut Ui, tx: &mut Tx) {
    ui.leave_pane();
    ui.pane = Pane::General;
    ui.labs_open = true;
    ui.lab_store = Store::default();
    ui.lab_store
        .sync_phrase(&ui.settings.labs.voice_prompt_phrase);
    ui.lab_store
        .sync_stop_phrase(&ui.settings.labs.stop_phrase_text);
    ui.lab_store
        .sync_signature(&ui.settings.labs.signature_text);
    ui.lab_store
        .sync_clipboard_phrase(&ui.settings.labs.clipboard_phrase_text);
    tx.settle();
}

/// ⌘F (Ctrl+F off macOS) on the Labs page puts the caret in its search.
pub(super) fn focus_search(ui: &mut Ui) {
    ui.lab_store.search.focused = true;
}

/// One lab's card.
struct Row {
    lab: Lab,
    icon: &'static Icon,
    title: &'static str,
    /// The card's description: translated copy, or a translated template
    /// filled with this build's audio formats.
    about: Cow<'static, str>,
    /// A line computed from this computer's state, shown in addition to
    /// `about` (the Live text card naming the models that stream, or the Live
    /// typing card explaining this desktop has no input method it can use).
    note: Option<String>,
    on: bool,
    /// Can't be switched: on while an installed Hex Microphone driver or
    /// the dictation model needs it, off under an organization's lock, or off
    /// because this desktop offers no input method Live typing uses.
    locked: bool,
    group: Group,
}

/// The labs this OS and build show, in the store's order.
fn shown(ui: &Ui) -> Vec<Row> {
    rows(ui)
        .into_iter()
        .filter(|row| row.lab.audience().reaches(crate::dev_build::is_dev_build()))
        .collect()
}

/// Every lab this build offers anyone: its audience is everyone, it shows on
/// this OS, and nothing locks it, each with the icon its card draws. What's
/// new lists its newest entries from this.
pub(super) fn offered_labs(ui: &Ui) -> Vec<(Feature, &'static Icon)> {
    shown(ui)
        .into_iter()
        .filter(|row| !row.locked)
        .filter_map(|row| match row.lab {
            Lab::Feature(feature) if feature.audience() == crate::labs::Audience::Everyone => {
                Some((feature, row.icon))
            }
            _ => None,
        })
        .collect()
}

/// Search only the cards the current store can reveal. This also covers
/// Annotate's build-specific card without inventing a second feature gate.
fn find_cards(ui: &Ui) -> impl Iterator<Item = Row> {
    shown(ui).into_iter().filter(|row| !row.locked)
}

/// A lab as settings search lists it.
pub(super) struct SearchEntry {
    pub(super) lab: Lab,
    pub(super) title: &'static str,
    pub(super) english: &'static str,
    /// The card's English summary, which search matches as keywords.
    pub(super) english_about: &'static str,
    pub(super) about: Cow<'static, str>,
    pub(super) group: &'static str,
}

pub(super) fn search_entries(ui: &Ui) -> impl Iterator<Item = SearchEntry> {
    find_cards(ui).map(move |row| SearchEntry::for_card(&row, ui.platform.caps.recording_options))
}

impl SearchEntry {
    fn for_card(row: &Row, advanced: bool) -> Self {
        let (english, english_about) = match row.lab {
            Lab::Feature(Feature::ScreenRecording) if !advanced => (
                Feature::ScreenRecording.title(),
                "Record the screen under the pointer",
            ),
            Lab::Feature(feature) => (feature.title(), feature.summary()),
            #[cfg(hex_capture)]
            Lab::Annotate => (
                "Annotate",
                "Record your screen, draw on it, and talk over it with a shortcut",
            ),
        };
        let about = row.about.clone();
        #[cfg(hex_capture)]
        let about = match row.lab {
            Lab::Feature(Feature::ScreenRecording) => {
                recording::terms(about.into_owned(), advanced).into()
            }
            #[cfg(target_os = "macos")]
            Lab::Feature(Feature::Screenshots) if !row.on && crate::dev_build::is_dev_build() => {
                format!(
                    "{} {} {} {} {} {} {} keep screenshot history capture ocr pin markup desktop icons toolbar cursor shortcut",
                    about,
                    tr("Capture window"),
                    tr("Capture full screen"),
                    tr("Keep capture history"),
                    tr("Keep screenshot history"),
                    tr("Quick access"),
                    tr("Toolbar position")
                )
                .into()
            }
            _ => about,
        };
        SearchEntry {
            lab: row.lab,
            title: row.title,
            english,
            english_about,
            about,
            group: group::name(row.group),
        }
    }
}

pub(super) fn reveal_card(ui: &mut Ui, lab: Lab, tx: &mut Tx) {
    reveal(
        ui,
        &LabsLink {
            lab: Some(lab.id().into()),
            ..Default::default()
        },
        tx,
    );
    // Reveal lands on the card that owns `lab` (dev folds the screenshot
    // companions into Screenshots), so focus its switch.
    let lab = match lab {
        Lab::Feature(feature) => Lab::Feature(feature.card_owner()),
        #[cfg(hex_capture)]
        Lab::Annotate => Lab::Annotate,
    };
    tx.focus(row_key(lab), true);
}

fn rows(ui: &Ui) -> Vec<Row> {
    let caps = ui.platform.caps;
    let settings = &ui.settings;
    let row = |feature: Feature, icon: Option<&'static Icon>| {
        let lab = Lab::Feature(feature);
        let group = feature.group();
        Row {
            lab,
            icon: icon.unwrap_or_else(|| group::icon(group)),
            title: tr(feature.title()),
            about: if feature == Feature::Screenshots
                && Feature::UnifiedCapture.card_owner() == feature
            {
                tr("Use unified capture to take screenshots or copy text").into()
            } else if feature == Feature::ScreenRecording && !caps.recording_options {
                tr("Record the screen under the pointer").into()
            } else {
                tr(feature.summary()).into()
            },
            note: None,
            on: feature.on(settings),
            locked: false,
            group,
        }
    };
    // An organization's lock shows the row off, disabled, and says why.
    let row = |feature: Feature, icon| match feature.managed() {
        Some(_) => Row {
            on: false,
            locked: true,
            about: super::managed_note().into(),
            ..row(feature, icon)
        },
        None => row(feature, icon),
    };
    let mut rows = Vec::new();
    if caps.fun && Feature::VoiceFilter.managed().is_some() {
        rows.push(row(Feature::VoiceFilter, Some(&VOICE_FILTER_ICON)));
    } else if caps.fun {
        let locked = super::fun::driver_installed(ui);
        let voice_filter = row(Feature::VoiceFilter, Some(&VOICE_FILTER_ICON));
        rows.push(Row {
            on: super::fun::running(ui),
            locked,
            about: if locked {
                tr("On while the Hex Microphone driver is installed. Uninstall the driver in Voice Filter to turn it off.").into()
            } else {
                voice_filter.about.clone()
            },
            ..voice_filter
        });
    }
    let live_text = row(Feature::LiveText, Some(&WAVE));
    rows.push(Row {
        note: live_text_note(ui),
        ..live_text
    });
    rows.push(row(Feature::FasterLiveText, None));
    rows.push(row(Feature::StopPhrase, None));
    if caps.os == super::platform::Os::Linux && ui.platform.wayland {
        let live_typing = row(Feature::LiveTyping, Some(&KEYBOARD));
        // An organization's lock and its note already say why the switch is
        // off; the desktop's own limit only replaces an unlocked card.
        if Feature::LiveTyping.managed().is_some() {
            rows.push(live_typing);
        } else {
            let unsupported = ui.platform.live_typing_unsupported;
            let on = live_typing.on;
            rows.push(Row {
                locked: unsupported && !on,
                note: unsupported.then(|| {
                    tr("This desktop doesn't offer the input method Live typing needs (GNOME doesn't), so dictations paste normally")
                        .to_owned()
                }),
                ..live_typing
            });
        }
    }
    rows.push(row(Feature::Appearance, Some(&PANEL)));
    rows.push(row(Feature::ClassicIndicator, Some(&WAVE)));
    rows.push(row(Feature::RiseAndFallSounds, Some(&VOLUME)));
    // Every OS's dictation can read text from the focused window screenshot
    // locally and add it as context.
    rows.push(row(Feature::LocalOcr, Some(&BOOK)));
    if caps.meetings {
        rows.push(row(Feature::MeetingShortcut, Some(&KEYBOARD)));
        rows.push(row(Feature::MeetingAudioSource, None));
        rows.push(row(Feature::StopAnyCallRecording, None));
        rows.push(row(Feature::MeetingApiStatus, None));
        // macOS's menu bar, capsule, and Meetings pane offer the switch.
        if cfg!(target_os = "macos") {
            rows.push(row(Feature::MeetingMicrophoneMute, None));
            rows.push(row(Feature::MeetingPause, None));
        }
        // The macOS and Windows dictation loops both mark their captures for
        // the meeting track.
        if cfg!(any(target_os = "macos", target_os = "windows")) {
            rows.push(row(Feature::MeetingExcludeDictation, None));
        }
        if cfg!(target_os = "macos") {
            rows.push(row(Feature::MeetingRadar, None));
        }
        // macOS's status item shows the elapsed time beside the mark.
        if cfg!(target_os = "macos") {
            rows.push(row(Feature::HideMeetingMenuBarTimer, None));
        }
        // macOS's status item lists them, from the meeting controller's own
        // calendar read.
        if cfg!(target_os = "macos") {
            rows.push(row(Feature::CalendarMenu, Some(&CLOCK)));
            // macOS's calendar read leaves the user's unanswered invitations out.
            rows.push(row(Feature::HideUnansweredInvites, None));
        }
        // Windows' UI Automation reader finds the Google Meet app's window.
        if caps.os == super::platform::Os::Windows && caps.meeting_speaker_names {
            rows.push(row(Feature::MeetAppSpeakerNames, None));
        }
        // Every OS's recorder reports through the same local API.
        rows.push(row(Feature::MeetingLifecycleEvents, None));
        rows.push(row(Feature::MeetingTags, None));
        rows.push(row(Feature::MeetingRetranscribe, None));
        rows.push(row(Feature::SpeakerDiarization, None));
        // Only macOS decodes imported audio.
        if caps.meeting_import {
            rows.push(row(Feature::MeetingImportCli, None));
        }
    }
    rows.push(row(Feature::VocabularyFiles, Some(&BOOK)));
    rows.push(row(Feature::VocabularySpellings, None));
    rows.push(row(Feature::SoundAlikeVocabulary, None));
    // macOS's menu-bar menu offers it, right under Speech Model.
    if caps.os == super::platform::Os::Macos {
        rows.push(row(Feature::VocabularyMenu, None));
    }

    if caps.keyboard_model_switching {
        rows.push(row(Feature::KeyboardModelSwitching, Some(&KEYBOARD)));
    }
    // One key swaps the dictation model with the other saved one, and back.
    rows.push(row(Feature::ModelSwitchShortcut, Some(&KEYBOARD)));
    // Every OS's dictation runs limit Auto to the languages General lists.
    rows.push(row(Feature::OnlyMyLanguages, Some(&LANGUAGES)));
    // Every OS's settings views can draw their rows in the new groups.
    rows.push(row(Feature::NewSettingsWindow, Some(&PANEL)));
    // Dev builds list every shortcut the current settings and desktop have in
    // one read-only pane while New settings window is on.
    rows.push(row(Feature::KeyboardShortcuts, Some(&KEYBOARD)));
    // Every OS's paster can leave a dictation on the clipboard; only macOS's
    // and Windows' can skip the paste.
    rows.push(row(Feature::KeepOnClipboard, None));
    // Every OS's output stage signs a normal dictation at the one point its
    // paste, History, and Paste Last read.
    rows.push(row(Feature::Signature, None));
    // Every OS's output stage reads its clipboard before its own paste
    // replaces it.
    rows.push(row(Feature::ClipboardPhrase, None));
    // macOS's Translation framework translates one hold dictation into the
    // chosen language.
    if caps.os == super::platform::Os::Macos && (Feature::Translate.on_this_os() || ui.is_fixture())
    {
        rows.push(row(Feature::Translate, Some(&LANGUAGES)));
    }
    // Every OS's paster can press Return after its paste.
    rows.push(row(Feature::YoloMode, None));
    if matches!(
        caps.os,
        super::platform::Os::Macos | super::platform::Os::Windows
    ) {
        rows.push(row(Feature::CopyOnly, None));
    }
    // macOS's paster can bring the app a capture started in back to the front.
    if caps.os == super::platform::Os::Macos {
        rows.push(row(Feature::ReturnToApp, Some(&PANEL)));
        // macOS's paster offers dictation audio alongside text for OpenCode Desktop.
        rows.push(row(Feature::PasteDictationAudio, None));
        // macOS's paster types into Omnissa Horizon instead of pasting, so
        // Linux renders of macOS scenes leave it out.
        if cfg!(target_os = "macos") {
            rows.push(row(Feature::HorizonTyping, Some(&KEYBOARD)));
        }
        // macOS's listener answers a printing start when its dictation ends.
    }
    // macOS's shortcut machine takes a shortcut without a key.
    if caps.os == super::platform::Os::Macos {
        rows.push(row(Feature::DoubleTapModifiers, Some(&KEYBOARD)));
        // A held Option long enough keeps recording through a joining key.
        rows.push(row(Feature::HoldThroughKeys, Some(&KEYBOARD)));
    }
    if caps.os == super::platform::Os::Macos {
        rows.push(row(Feature::MouseShortcuts, Some(&MOUSE)));
        rows.push(row(Feature::CapsLockDictation, Some(&KEYBOARD)));
        rows.push(row(Feature::PauseBrowser, Some(&GLOBE)));
        // macOS's listener only, so Linux renders of macOS scenes leave it out.
        if cfg!(target_os = "macos") {
            // Up to four more, each with its own activation mode.
            rows.push(row(Feature::MoreDictationShortcuts, Some(&KEYBOARD)));
            // The event tap times a held middle button.
            rows.push(row(Feature::MiddleMouseDictation, Some(&MOUSE)));
            // Reads the text before the cursor through macOS Accessibility.
            rows.push(row(Feature::SmartSpacing, None));
            // macOS's recorder reads each modifier key's side.
            rows.push(row(Feature::SidedChords, Some(&KEYBOARD)));
            // macOS's shortcut machine reads it at each Toggle release.
            rows.push(row(Feature::TapOrHold, Some(&KEYBOARD)));
            // macOS's shortcut machine tells Toggle's stopping press apart,
            // and its audio owner skips the release tail for it.
            rows.push(row(Feature::ToggleStopImmediately, Some(&KEYBOARD)));
            // macOS's menu-bar menu lists them.
            rows.push(row(Feature::RecentDictations, None));
            // macOS's status item hides itself while nothing records.
            rows.push(row(Feature::HideMenuBarIcon, None));
            // A launch that is set up leaves the window closed (macOS).
            rows.push(row(Feature::StartInMenuBar, None));
            // macOS's status item offers Pause Hex while its keyboard
            // listener stays up.
            rows.push(row(Feature::PauseMenu, None));
            // macOS's status item offers Start Dictation through the
            // listener's own toggle.
            rows.push(row(Feature::DictationMenu, None));
            // macOS's app menu Quit Hex closes the window instead.
            // macOS's HUD reads the screen's notch from NSScreen.
            rows.push(row(Feature::NotchIndicator, Some(&WAVE)));
            // macOS's HUD reads its bottom gap from the saved setting.
            rows.push(row(Feature::HudHeight, Some(&PANEL)));
            // macOS's HUD reads the pointer from NSEvent as it places itself.
            rows.push(row(Feature::IndicatorFollowsMouse, Some(&WAVE)));
            // macOS's HUD and floating surfaces draw the glass shell, and
            // the HUD reveals Lock -> Submit on hover while recording.
            rows.push(row(Feature::LiquidGlassHud, Some(&SPARKLES)));
            // macOS's AppKit URL opener and CoreGraphics pixel scroll wheel
            // drive silent navigation with a companion HUD echo.
            rows.push(row(Feature::VoiceRemote, Some(&WAVE)));
            // Hex's session tap takes the shortcut; ScreenCaptureKit shoots.
            #[cfg(hex_capture)]
            rows.push(row(Feature::Screenshots, Some(&CAMERA)));
            // Dev gathers the screenshot companions under the Screenshots
            // card; stable keeps a card for each.
            #[cfg(hex_capture)]
            for feature in [Feature::ScreenshotAutoClose, Feature::UnifiedCapture] {
                if feature.card_owner() == feature {
                    rows.push(row(feature, Some(&CAMERA)));
                }
            }
            // macOS 27's SCClipBufferingOutput keeps a rolling 15 s display ring in replayd.
            #[cfg(hex_capture)]
            if Feature::AnnotateReplay.on_this_os() {
                rows.push(row(Feature::AnnotateReplay, Some(Pane::Annotate.icon())));
            }
            // Hex's session tap hands a finished capsule the capture shortcut.
            #[cfg(hex_capture)]
            if ui.platform.scrawl.is_some() {
                rows.push(row(Feature::AnnotateShortcutPastes, Some(&KEYBOARD)));
                // Hex's session tap hands the open suggestions their arrow keys.
                rows.push(row(Feature::AnnotateArrowSuggestions, Some(&KEYBOARD)));
            }
        }
    }
    #[cfg(hex_capture)]
    if Feature::ScreenRecording.on_this_os() {
        rows.push(row(Feature::ScreenRecording, Some(&CAMERA)));
    }
    // The ISO section key, left of 1, may be a shortcut with no modifier
    // (Labs › § key alone, Linux and macOS).
    if matches!(
        caps.os,
        super::platform::Os::Linux | super::platform::Os::Macos
    ) {
        rows.push(row(Feature::SectionKeyAlone, Some(&KEYBOARD)));
    }
    // The microphone (dictation) key in a laptop keyboard's top row reports
    // itself as Fn with key code 176, which macOS's recorder otherwise
    // refuses (Labs › Microphone key alone, macOS).
    if caps.os == super::platform::Os::Macos {
        rows.push(row(Feature::MicrophoneKeyAlone, Some(&KEYBOARD)));
    }
    // Linux's X11 grabs and shortcuts portal take these keys alone.
    if caps.os == super::platform::Os::Linux {
        rows.push(row(Feature::StandaloneSpecialKeys, Some(&KEYBOARD)));
        // Linux's shortcut machine reads it with the listener's options.
        rows.push(row(Feature::TapOrHold, Some(&KEYBOARD)));
        // Only where the compositor offers `xx-hotkey-v1`, or while it is on.
        if ui.platform.wayland
            && (ui.platform.compositor_hotkeys || settings.labs.compositor_shortcuts)
        {
            rows.push(row(Feature::CompositorShortcuts, Some(&KEYBOARD)));
        }
        rows.push(row(Feature::GnomeClipboardRestore, None));
        rows.push(row(Feature::TypedText, Some(&KEYBOARD)));
        rows.push(row(Feature::GnomeMeetingCapsules, None));
        rows.push(row(Feature::GnomeAnnotate, None));
        // Wayland's ScreenCast keeps one remembered screen; this one asks for
        // the monitor under the pointer at each screen capture.
        rows.push(row(Feature::AnnotatePointerScreen, None));
    }
    // Linux's and Windows' engines transcribe a whole clip on the CPU.
    if caps.os != super::platform::Os::Macos {
        rows.push(row(Feature::SkipPauses, Some(&TIMER)));
    }
    rows.push(row(Feature::UnloadIdle, Some(&TIMER)));
    rows.push(row(Feature::SpokenFormatting, None));
    rows.push(row(Feature::SpokenSymbols, None));
    rows.push(row(Feature::FillerWords, None));
    rows.push(row(Feature::TechWords, None));
    rows.push(row(Feature::ItalianCleanup, None));

    // Every OS writes each dictation in the chosen style after its
    // corrections and before its transformations.
    rows.push(row(Feature::DictationStyle, None));
    // macOS reads the pass through Apple Intelligence: a managed lock keeps
    // the row it built (off, disabled, saying why), else the card says why.
    if caps.os == super::platform::Os::Macos {
        let clean_up = row(Feature::CleanUpWithAppleIntelligence, Some(&SPARKLES));
        rows.push(match Feature::CleanUpWithAppleIntelligence.managed() {
            Some(_) => clean_up,
            None => Row {
                locked: !ui.platform.notes.is_available() && !clean_up.on,
                note: super::platform_settings::clean_up_note(ui.platform.notes),
                ..clean_up
            },
        });
        // The same local model, in the modes that opt in, instead of the
        // OpenCode rewrite.
        let neutral = row(Feature::NeutralVoice, Some(&SPARKLES));
        rows.push(match Feature::NeutralVoice.managed() {
            Some(_) => neutral,
            None => Row {
                locked: !ui.platform.notes.is_available() && !neutral.on,
                note: super::platform_settings::clean_up_note(ui.platform.notes),
                ..neutral
            },
        });
        // The same local model again, restructuring a chosen mode's
        // dictations into a prompt for a coding agent.
        let prompt = row(Feature::PromptRewrite, Some(&SPARKLES));
        rows.push(match Feature::PromptRewrite.managed() {
            Some(_) => prompt,
            None => Row {
                locked: !ui.platform.notes.is_available() && !prompt.on,
                note: super::platform_settings::clean_up_note(ui.platform.notes),
                ..prompt
            },
        });
    }
    rows.push(row(Feature::HistoryStats, None));
    rows.push(row(Feature::HistoryStatsStrip, None));
    rows.push(row(Feature::KeepRecordings, None));
    rows.push(row(Feature::CopyDictationAudio, None));
    // A cancelled dictation's words are the Mac cancel path's.
    if caps.os == super::platform::Os::Macos {
        rows.push(row(Feature::KeepCancelledWords, None));
    }
    rows.push(row(Feature::OutputFixes, Some(&BOOK)));
    // The Modes editor's card carries its pane.
    rows.push(row(Feature::ModesEditor, Some(Pane::Modes.icon())));
    rows.push(row(Feature::SkipShortRewrites, Some(&TIMER)));
    rows.push(row(Feature::VoicePrompt, None));
    // Only the Windows and Linux listeners fail on empty output; macOS
    // already discards it quietly.
    if caps.os != super::platform::Os::Macos {
        rows.push(row(Feature::QuietEmptyTransforms, None));
    }
    // macOS's Accessibility reads the text element's caret and nearby text.
    if caps.os == super::platform::Os::Macos {
        rows.push(Row {
            note: Some(
                tr("That text goes to the mode's OpenCode model, which may be a cloud provider. Password fields are never read.")
                    .to_owned(),
            ),
            ..row(Feature::CursorContext, Some(&BOOK))
        });
    }
    rows.push(row(Feature::PickerSortFilter, None));
    rows.push(row(Feature::BenchmarkDetails, None));
    rows.push(row(Feature::ModelInPlace, None));
    // Metal has the K-quant kernels; the Vulkan builds embed shaders only for
    // the catalog's types, so elsewhere these files run on the CPU (#3590).
    rows.push(Row {
        note: (caps.os != super::platform::Os::Macos
            && ui.settings.transcription_device != crate::app_settings::TranscriptionDevice::Cpu)
            .then(|| {
            tr("These files run only on the CPU. Set General › Speech engine to CPU to use them.")
                .to_owned()
        }),
        ..row(Feature::KQuantModels, None)
    });
    rows.push(row(Feature::PickerDownloaded, None));
    // Windows' SSPI gives the signed-in user's proxy sign-in.
    if caps.os == super::platform::Os::Windows {
        rows.push(row(Feature::WindowsProxySignIn, None));
    }
    // The card names the kinds the drop target offers, unless an
    // organization's lock already says why it can't be used.
    let drop = row(Feature::DropTranscribe, Some(&WAVE));
    rows.push(match Feature::DropTranscribe.managed() {
        Some(_) => drop,
        None => Row {
            about: tr_fill(
                "Drop a {} file on the Hex window to save its transcript as a text file next to it",
                super::drop_transcribe::formats(),
            )
            .into(),
            ..drop
        },
    });
    rows.push(row(Feature::ApiProcessing, None));
    rows.push(row(Feature::ApiTimestamps, None));
    rows.push(row(Feature::SpeakersOnly, None));
    rows.push(row(Feature::KeepMicrophoneOpen, Some(&TIMER)));
    // macOS opens dictation's microphone through Apple's voice processing, so
    // Control Center's Mic Mode can offer Voice Isolation, and can keep a
    // Bluetooth dictation microphone warm across dictations.
    if caps.os == super::platform::Os::Macos {
        rows.push(row(Feature::KeepBluetoothMicWarm, Some(&MIC)));
        rows.push(row(Feature::AirpodsStereo, Some(&MIC)));
        rows.push(row(Feature::VoiceIsolation, Some(&MIC)));
        rows.push(row(Feature::DictationMic, Some(&MIC)));
        rows.push(row(Feature::BackupMicrophone, Some(&MIC)));
    }
    if caps.airpods_direct_capture {
        rows.push(row(Feature::AirPodsDirectCapture, Some(&MIC)));
    }
    let ultra_locked = Feature::ParakeetUltra.managed().is_none()
        && Feature::ParakeetUltra.off_refusal(&ui.settings).is_some();
    let ultra = row(Feature::ParakeetUltra, None);
    // A managed row already says so.
    rows.push(if ultra.locked || !ultra_locked {
        ultra
    } else {
        Row {
            locked: true,
            about: tr("On while it is the dictation model. Choose another model to turn it off.")
                .into(),
            ..ultra
        }
    });
    if caps.share_shortcut {
        rows.push(row(Feature::ShareShortcut, Some(&KEYBOARD)));
    }
    if caps.os == super::platform::Os::Windows {
        rows.push(row(Feature::TerminalPaste, Some(&TERMINAL)));
        rows.push(row(Feature::OpenCodeInWsl, Some(&TERMINAL)));
        // Windows's keyboard hook holds a modifier-only shortcut through a
        // joining key.
        rows.push(row(Feature::HoldThroughKeys, Some(&KEYBOARD)));
    }
    // Another shortcut dictates exactly like the main one, on every OS (#627).
    rows.push(row(Feature::SecondDictationShortcut, Some(&KEYBOARD)));
    // The saved cancel key discards a recording in every trigger mode, not
    // only in Tap (issue 3399).
    rows.push(row(Feature::CancelAnyMode, Some(&CIRCLE_X)));
    if caps.os != super::platform::Os::Macos {
        rows.push(row(Feature::TerminalPasteShortcut, Some(&TERMINAL)));
    }
    #[cfg(hex_capture)]
    if ui.platform.scrawl.is_some() {
        // Every Annotate-group feature carries Lock::Annotate in its managed()
        // check, so `row` locks them under DisableAnnotate automatically.
        rows.push(row(Feature::CopyCaptureZip, Some(&FOLDER)));
        rows.push(row(Feature::AnnotateAgentTools, Some(&TERMINAL)));
        rows.push(row(Feature::AnnotateAgentInstall, Some(&TERMINAL)));
        rows.push(row(
            Feature::AnnotateLastSession,
            Some(Pane::Annotate.icon()),
        ));
        rows.push(row(
            Feature::AnnotateRepeatSend,
            Some(Pane::Annotate.icon()),
        ));
        let locked = crate::policy::Policy::current().locks(crate::policy::Lock::Annotate);
        rows.push(Row {
            lab: Lab::Annotate,
            icon: Pane::Annotate.icon(),
            title: tr("Annotate"),
            about: if locked {
                super::managed_note().into()
            } else {
                tr("Record your screen, draw on it, and talk over it with a shortcut").into()
            },
            note: None,
            on: !locked && ui.settings.capture.enabled,
            locked,
            group: Group::Annotate,
        });
    }
    rows
}

/// The Live text card's line when it can't show words: the selected model's
/// own catalog flag, or a Linux speech engine explicitly set to the CPU
/// (which never streams). `None` when nothing known would stop it, and for an
/// imported model, whose streaming is only known once it loads.
fn live_text_note(ui: &Ui) -> Option<String> {
    let cpu_engine = ui.platform.caps.os == super::platform::Os::Linux
        && ui.settings.transcription_device == crate::app_settings::TranscriptionDevice::Cpu;
    live_text_note_for(
        ui.settings.transcription.model,
        &ui.settings.transcription.language,
        cpu_engine,
    )
}

/// [`live_text_note`] over the model, language, and engine choice, so its
/// copy is tested without a window.
fn live_text_note_for(
    model: crate::transcription::models::TranscriptionModelId,
    language: &str,
    cpu_engine: bool,
) -> Option<String> {
    use crate::transcription::models::{MODELS, TranscriptionModelId, definition};
    // An imported model's catalog entry says it can't stream, but its GGUF is
    // only checked when it loads.
    if matches!(model, TranscriptionModelId::Custom(_)) {
        return None;
    }
    if definition(model).streams {
        return cpu_engine
            .then(|| tr("Live words need the GPU, and Speech engine is set to CPU").to_owned());
    }
    let streaming: Vec<&str> = MODELS
        .iter()
        .filter(|model| model.streams && model.available() && model.supports_language(language))
        .map(|model| model.name.as_ref())
        .collect();
    match streaming.as_slice() {
        [first, second, ..] => Some(tr_named(
            "This speech model doesn't show live words. Pick {first} or {second}.",
            &[("first", first), ("second", second)],
        )),
        [only] => Some(tr_fill(
            "This speech model doesn't show live words. Pick {}.",
            only,
        )),
        [] => Some(tr("The selected speech model doesn't show live words").to_owned()),
    }
}

fn flip(ui: &mut Ui, lab: Lab) {
    let feature = match lab {
        Lab::Feature(feature) => feature,
        #[cfg(hex_capture)]
        Lab::Annotate => {
            if ui.settings.capture.enabled {
                group::keep_open(ui, Group::Annotate);
            }
            return super::scrawl::toggle(ui);
        }
    };
    if feature.managed().is_some() {
        return;
    }
    if feature == Feature::VoiceFilter && super::fun::driver_installed(ui) {
        return;
    }
    let on = !feature.on(&ui.settings);
    // Parakeet Ultra stays on while it dictates; its card says why.
    if !on && feature.off_refusal(&ui.settings).is_some() {
        return;
    }
    if !on {
        group::keep_open(ui, feature.group());
    }
    ui.update(|settings| feature.set(settings, on));
    match feature {
        Feature::KeyboardModelSwitching => ui.open = None,
        // The card's duration menu closes when its lab does.
        Feature::KeepMicrophoneOpen => ui.open = None,
        // Its application picker closes with it.
        Feature::YoloMode => {
            if ui.modes.picker_target == super::modes::PickerTarget::YoloMode {
                ui.modes.application_picker_open = false;
            }
        }
        // The phrase field starts at the saved phrase, and an invalid draft
        // leaves with its lab.
        Feature::VoicePrompt => {
            let saved = ui.settings.labs.voice_prompt_phrase.clone();
            ui.lab_store.sync_phrase(&saved);
        }
        // Its phrase field starts at the saved phrase, and an invalid draft
        // leaves with its lab.
        Feature::StopPhrase => {
            let saved = ui.settings.labs.stop_phrase_text.clone();
            ui.lab_store.sync_stop_phrase(&saved);
        }
        // Its line field starts at the saved signature, and an invalid draft
        // leaves with its lab.
        Feature::Signature => {
            let saved = ui.settings.labs.signature_text.clone();
            ui.lab_store.sync_signature(&saved);
        }
        // Its phrase field starts at the saved phrase, and an invalid draft
        // leaves with its lab.
        Feature::ClipboardPhrase => {
            let saved = ui.settings.labs.clipboard_phrase_text.clone();
            ui.lab_store.sync_clipboard_phrase(&saved);
        }
        // Hex hears the browser through System Audio Recording.
        Feature::PauseBrowser if on && !ui.platform.system_audio => {
            ui.ask(super::platform::PlatformRequest::SystemAudio);
        }
        // Both the featured card and its normal row toggle through `flip`.
        #[cfg(all(target_os = "macos", hex_capture))]
        Feature::LocalOcr if on => super::screen_recording::request(),
        _ => {}
    }
}

/// A lab's own settings, on its card while it's on: how long the model sits
/// unused before it unloads, or the screenshot shortcut and folder.
fn extras(ui: &Ui, p: Paint, entry: &Row, layer: &mut Vec<El>) -> Option<El> {
    if !entry.on {
        return None;
    }
    match entry.lab {
        Lab::Feature(Feature::UnloadIdle) => Some(
            row()
                .key("unload-after")
                .gap(8.0)
                .center_y()
                .flex_wrap()
                .child(
                    text(tr("Unload after"))
                        .key("label")
                        .font(controls::DESCRIPTION)
                        .color(p.muted()),
                )
                .child(unload_after(ui, p, layer)),
        ),
        Lab::Feature(Feature::KeepMicrophoneOpen) => Some(
            row()
                .key("keep-microphone-open-row")
                .gap(8.0)
                .center_y()
                .flex_wrap()
                .child(
                    text(tr("Keep open for"))
                        .key("label")
                        .font(controls::DESCRIPTION)
                        .color(p.muted()),
                )
                .child(keep_microphone_open_for(ui, p, layer)),
        ),
        Lab::Feature(Feature::YoloMode) => Some(yolo_mode::body(ui, p, layer)),
        Lab::Feature(Feature::BackupMicrophone) => Some(backup_microphone::body(ui, p, layer)),
        Lab::Feature(Feature::CapsLockDictation) => Some(
            row()
                .key("caps-lock-light-row")
                .gap(8.0)
                .center_y()
                .flex_wrap()
                .child(
                    text(tr("Recording light"))
                        .key("label")
                        .font(controls::DESCRIPTION)
                        .color(p.muted()),
                )
                .child(caps_lock_light(ui, p)),
        ),
        Lab::Feature(Feature::Appearance) => Some(
            row()
                .key("appearance-theme-row")
                .gap(8.0)
                .center_y()
                .flex_wrap()
                .child(
                    text(tr("Theme"))
                        .key("label")
                        .font(controls::DESCRIPTION)
                        .color(p.muted()),
                )
                .child(appearance_theme(ui, p)),
        ),
        Lab::Feature(Feature::NewSettingsWindow) => Some(
            row()
                .key("settings-rows-icons-row")
                .gap(8.0)
                .center_y()
                .flex_wrap()
                .child(
                    text(tr("Icons"))
                        .key("label")
                        .font(controls::DESCRIPTION)
                        .color(p.muted()),
                )
                .child({
                    use crate::app_settings::SettingsRowsIcons;
                    let labels: Vec<&str> = SettingsRowsIcons::ALL
                        .iter()
                        .map(|icons| tr(icons.name()))
                        .collect();
                    let selected = SettingsRowsIcons::ALL
                        .iter()
                        .position(|icons| *icons == ui.settings.labs.new_settings_window_icons)
                        .unwrap_or(0);
                    controls::segmented(p, "settings-rows-icons", &labels, selected, |ui, index| {
                        let icons = SettingsRowsIcons::ALL[index];
                        ui.update(|settings| settings.labs.new_settings_window_icons = icons);
                    })
                }),
        ),
        Lab::Feature(Feature::VoicePrompt) => Some(voice_prompt::body(ui, p)),
        Lab::Feature(Feature::StopPhrase) => Some(stop_phrase::body(ui, p)),
        Lab::Feature(Feature::Signature) => Some(signature::body(ui, p)),
        Lab::Feature(Feature::ClipboardPhrase) => Some(clipboard_phrase::body(ui, p)),
        Lab::Feature(Feature::Translate) => Some(translate::body(ui, p, layer)),
        #[cfg(target_os = "macos")]
        Lab::Feature(Feature::HudHeight) => Some(hud_height::body(ui, p)),
        Lab::Feature(Feature::DictationStyle) => Some(
            row()
                .key("dictation-style-row")
                .gap(8.0)
                .center_y()
                .flex_wrap()
                .child(
                    text(tr("Style"))
                        .key("label")
                        .font(controls::DESCRIPTION)
                        .color(p.muted()),
                )
                .child(dictation_style_choice(ui, p, layer)),
        ),
        // Wayland reports no file drags, so its card offers the file dialog.
        Lab::Feature(Feature::DropTranscribe) => Some(super::drop_transcribe::card(p)),
        #[cfg(all(target_os = "macos", hex_capture))]
        Lab::Feature(Feature::Screenshots) => Some(screenshots::body(ui, p)),
        #[cfg(hex_capture)]
        Lab::Feature(Feature::ScreenRecording) => Some(recording::card(ui, p)),
        #[cfg(all(target_os = "macos", hex_capture))]
        Lab::Feature(Feature::LocalOcr) => {
            super::screen_recording::row(ui, p, "local-ocr-screen-recording")
        }
        _ => None,
    }
}

/// Whether the Caps Lock light stays solid or blinks slowly while recording.
fn caps_lock_light(ui: &Ui, p: Paint) -> El {
    use crate::app_settings::CapsLockLight;
    let labels: Vec<&str> = CapsLockLight::ALL
        .iter()
        .map(|light| tr(light.name()))
        .collect();
    let selected = CapsLockLight::ALL
        .iter()
        .position(|light| *light == ui.settings.labs.caps_lock_light)
        .unwrap_or(0);
    controls::segmented(p, "caps-lock-light", &labels, selected, |ui, index| {
        let light = CapsLockLight::ALL[index];
        ui.update(|settings| settings.labs.caps_lock_light = light);
    })
}

/// Which of the four styles every dictation is written as. Four labels no
/// longer fit a segmented control on a half-width card in every language,
/// so the choice opens in a menu.
fn dictation_style_choice(ui: &Ui, p: Paint, layer: &mut Vec<El>) -> El {
    use crate::app_settings::DictationStyle;
    let labels: Vec<String> = DictationStyle::ALL
        .iter()
        .map(|style| tr(style.name()).to_owned())
        .collect();
    let selected = DictationStyle::ALL
        .iter()
        .position(|style| *style == ui.settings.labs.dictation_style_choice)
        .unwrap_or(0);
    super::general::quiet_select(
        ui,
        p,
        super::Menu::Pick("dictation-style"),
        "dictation-style-choice".to_owned(),
        tr("Style"),
        labels,
        selected,
        |ui, index| {
            let style = DictationStyle::ALL[index];
            ui.update(|settings| settings.labs.dictation_style_choice = style);
        },
        layer,
    )
}

/// Which appearance the main window shows instead of the system's.
fn appearance_theme(ui: &Ui, p: Paint) -> El {
    use crate::app_settings::AppearanceTheme;
    let labels: Vec<&str> = AppearanceTheme::ALL
        .iter()
        .map(|theme| tr(theme.name()))
        .collect();
    let selected = AppearanceTheme::ALL
        .iter()
        .position(|theme| *theme == ui.settings.labs.appearance_theme)
        .unwrap_or(0);
    controls::segmented(p, "appearance-theme", &labels, selected, |ui, index| {
        let theme = AppearanceTheme::ALL[index];
        ui.update(|settings| settings.labs.appearance_theme = theme);
    })
}

/// How long the model sits unused before it unloads.
fn unload_after(ui: &Ui, p: Paint, layer: &mut Vec<El>) -> El {
    use crate::app_settings::UNLOAD_IDLE_MINUTES;
    let labels: Vec<String> = UNLOAD_IDLE_MINUTES
        .iter()
        .map(|minutes| tr_fill("{} min", &minutes.to_string()))
        .collect();
    let selected = UNLOAD_IDLE_MINUTES
        .iter()
        .position(|minutes| *minutes == ui.settings.labs.unload_idle_minutes)
        .or_else(|| {
            let default = crate::app_settings::LabsSettings::default().unload_idle_minutes;
            UNLOAD_IDLE_MINUTES
                .iter()
                .position(|minutes| *minutes == default)
        })
        .unwrap_or(0);
    super::general::quiet_select(
        ui,
        p,
        super::Menu::Pick("unload-idle-minutes"),
        "unload-idle-minutes".to_owned(),
        tr("Unload after"),
        labels,
        selected,
        |ui, index| {
            let minutes = UNLOAD_IDLE_MINUTES[index];
            ui.update(|settings| settings.labs.unload_idle_minutes = minutes);
        },
        layer,
    )
}

/// How long the microphone stays open after a dictation before it is
/// released. Five choices no longer fit a segmented control on a half-width
/// card, so the choice opens in a menu.
fn keep_microphone_open_for(ui: &Ui, p: Paint, layer: &mut Vec<El>) -> El {
    use crate::app_settings::KEEP_MICROPHONE_OPEN_SECONDS;
    let labels: Vec<String> = KEEP_MICROPHONE_OPEN_SECONDS
        .iter()
        .map(|seconds| match *seconds {
            0..=59 => tr_fill("{} s", &seconds.to_string()),
            _ => tr_fill("{} min", &(seconds / 60).to_string()),
        })
        .collect();
    let selected = KEEP_MICROPHONE_OPEN_SECONDS
        .iter()
        .position(|seconds| *seconds == ui.settings.labs.keep_microphone_open_seconds)
        .unwrap_or(1);
    super::general::quiet_select(
        ui,
        p,
        super::Menu::Pick("keep-microphone-open"),
        "keep-microphone-open-seconds".to_owned(),
        tr("Keep open for"),
        labels,
        selected,
        |ui, index| {
            let seconds = KEEP_MICROPHONE_OPEN_SECONDS[index];
            ui.update(|settings| settings.labs.keep_microphone_open_seconds = seconds);
        },
        layer,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::transcription::models::{CustomModelId, TranscriptionModelId};

    fn custom_model() -> TranscriptionModelId {
        TranscriptionModelId::Custom(
            CustomModelId::parse("custom-0123456789abcdef").expect("a custom id"),
        )
    }

    /// Typing in a lab's field saves after a short pause; the save leaves the
    /// field focused with what was typed, trailing space and all.
    #[test]
    fn a_lab_field_keeps_focus_through_its_draft_saves() {
        type Field = fn(&mut Store) -> &mut TextEdit;
        type Saved = fn(&crate::app_settings::LabsSettings) -> &str;
        let fields: [(Field, Saved); 4] = [
            (|s| &mut s.phrase, |l| &l.voice_prompt_phrase),
            (|s| &mut s.stop_phrase, |l| &l.stop_phrase_text),
            (|s| &mut s.signature, |l| &l.signature_text),
            (|s| &mut s.clipboard_phrase, |l| &l.clipboard_phrase_text),
        ];
        for (field, saved) in fields {
            let mut settings = crate::app_settings::AppSettings::default();
            settings.labs.voice_prompt = true;
            settings.labs.stop_phrase = true;
            settings.labs.signature = true;
            settings.labs.clipboard_phrase = true;
            let mut ui = Ui::with(settings, super::super::Service::Fixture(Vec::new()));
            let labs = ui.settings.labs.clone();
            ui.lab_store.sync_phrase(&labs.voice_prompt_phrase);
            ui.lab_store.sync_stop_phrase(&labs.stop_phrase_text);
            ui.lab_store.sync_signature(&labs.signature_text);
            ui.lab_store
                .sync_clipboard_phrase(&labs.clipboard_phrase_text);
            let edit = field(&mut ui.lab_store);
            edit.focused = true;
            for typed in ["dictated not", "dictated not ", "dictated not read"] {
                field(&mut ui.lab_store).text = typed.into();
                assert!(ui.flush_drafts());
                assert_eq!(saved(&ui.settings.labs), typed.trim());
                let edit = field(&mut ui.lab_store);
                assert_eq!(edit.text, typed, "the typing stays");
                assert!(edit.focused, "{typed:?}: the save keeps focus");
            }
        }
    }

    /// The Live text card names the catalog's streaming models instead of
    /// hardcoding them, filtered to the selected language.
    #[test]
    fn live_text_says_which_models_show_live_words() {
        let note = live_text_note_for(TranscriptionModelId::ParakeetV3, "en", false).unwrap();
        let streaming: Vec<&str> = crate::transcription::models::MODELS
            .iter()
            .filter(|model| model.streams && model.available() && model.supports_language("en"))
            .map(|model| model.name.as_ref())
            .collect();
        for name in streaming.iter().take(2) {
            assert!(note.contains(*name), "{note:?} names {name}");
        }
        assert_eq!(
            live_text_note_for(TranscriptionModelId::ParakeetUnifiedEnglish, "en", false),
            None
        );
    }

    /// With no streaming model for the saved language, the card says so
    /// without suggesting one that can't run it.
    #[test]
    fn live_text_suggests_no_model_for_another_language() {
        let note = live_text_note_for(TranscriptionModelId::ParakeetV3, "he", false).unwrap();
        assert_eq!(
            note,
            tr("The selected speech model doesn't show live words")
        );
    }

    /// An imported model's catalog entry says it can't stream, but its file is
    /// only checked when it loads, so its card claims nothing.
    #[test]
    fn live_text_never_judges_an_imported_model() {
        assert_eq!(live_text_note_for(custom_model(), "en", false), None);
        assert_eq!(live_text_note_for(custom_model(), "en", true), None);
    }

    /// A streaming model on a CPU engine still shows no live words, and the
    /// card says which setting to change.
    #[test]
    fn live_text_says_when_the_cpu_engine_stops_the_words() {
        let note = live_text_note_for(TranscriptionModelId::ParakeetUnifiedEnglish, "en", true)
            .expect("a note");
        assert!(note.contains(tr("Speech engine")), "{note:?}");
        assert!(note.to_lowercase().contains("gpu"), "{note:?}");
    }
}
