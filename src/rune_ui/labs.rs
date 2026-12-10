//! Labs: one sidebar item that opens a store of every Labs feature
//! (`crate::labs`), each off by default. Discover shows what's new, then
//! every lab as a card under its group's collapsible header, and Enabled
//! what's on. Each card shows its description and switch, and while on any
//! settings the lab has of its own. A feature with its own pane (Voice Filter,
//! Modes editor) joins the main sidebar while on and is hidden
//! while off.

mod clipboard_phrase;
mod group;
#[cfg(target_os = "macos")]
mod hud_height;
#[cfg(all(target_os = "macos", hex_capture))]
pub(super) mod screenshots;
mod signature;
mod stop_phrase;
mod store;
mod voice_prompt;
mod yolo_mode;

use std::borrow::Cow;

use rune::{El, Icon, TextEdit, Tx, row, text};

pub(super) use self::store::{page, search_field, tabs};
use super::controls::{self, Paint};
use super::icons::{
    BOOK, CAMERA, CLOCK, FOLDER, GLOBE, KEYBOARD, MIC, MOUSE, PANEL, SPARKLES, TERMINAL, TIMER,
    VOLUME, WAVE,
};
use super::sidebar::{NAV_ROW_GAP, NAV_ROW_HEIGHT, VOICE_FILTER_ICON};
use super::{Pane, Ui};
use crate::desktop::i18n::{tr, tr_fill, tr_named};
use crate::labs::{Feature, Group};

pub(super) static LABS_ICON: Icon = Icon {
    name: "hex-labs",
    view: 16.0,
    body: r#"<path d="M6.25 2.5h3.5M6.75 2.5v4L3.2 12.3a.8.8 0 0 0 .7 1.2h8.2a.8.8 0 0 0 .7-1.2L9.25 6.5v-4M4.8 10h6.4" fill="none" stroke="currentColor" stroke-width="1.3" stroke-linecap="round" stroke-linejoin="round"/>"#,
};

/// The main sidebar's panes, in order: General, Output, the Modes editor
/// while its lab is on, History, Meetings, Annotate, and Voice Filter while
/// its lab or driver is on.
pub(super) fn main_panes(ui: &Ui) -> Vec<Pane> {
    let mut panes = vec![Pane::General, Pane::Output];
    if Pane::Modes.shown(ui) {
        panes.push(Pane::Modes);
    }
    panes.push(Pane::History);
    #[cfg(hex_capture)]
    let optional = [Pane::Meetings, Pane::Annotate, Pane::VoiceFilter];
    #[cfg(not(hex_capture))]
    let optional = [Pane::Meetings, Pane::VoiceFilter];
    panes.extend(optional.into_iter().filter(|pane| pane.shown(ui)));
    panes
}

/// Every pane the sidebar can open, in its order, for Command-1 through 9.
pub(super) fn order(ui: &Ui) -> Vec<Pane> {
    main_panes(ui)
}

/// A sidebar item that isn't a pane (Labs). Its slot
/// takes presses in the gaps around it too; assistive technology sees the
/// item alone, selected while `on`. A focusable item joins the navigation
/// list's arrows.
fn nav_row(
    p: Paint,
    key: &'static str,
    icon: &'static Icon,
    label: &'static str,
    on: bool,
    focusable: bool,
    press: impl Fn(&mut Ui, &mut Tx) + 'static,
) -> El {
    let c = &p.k.c;
    let press = std::rc::Rc::new(press);
    let in_slot = press.clone();
    let mut item = row()
        .key(key)
        .role("listitem")
        .label(label)
        .focus_selected(on)
        .h(NAV_ROW_HEIGHT)
        .px(6.0)
        .gap(8.0)
        .center_y()
        .radius(p.k.radius.sm)
        .hover(c.hover)
        .press(c.pressed)
        .on_press_tx(move |ui: &mut Ui, tx: &mut Tx| press(ui, tx))
        .child(
            rune::icon(icon, 16.0)
                .key("icon")
                .color(if on { c.icon_base } else { c.icon_muted })
                .a11y_hidden(),
        )
        .child(
            text(label)
                .key("label")
                .font(p.k.ty.ui)
                .color(if on { c.text_base } else { c.text_muted })
                .a11y_hidden(),
        );
    if focusable {
        item = item.focusable(true);
    }
    if on {
        item = item.fill(c.layer_02);
    }
    row()
        .key(format!("{key}-slot"))
        .role("none")
        .pt(NAV_ROW_GAP / 2.0)
        .pb(NAV_ROW_GAP / 2.0)
        .on_press_tx(move |ui: &mut Ui, tx: &mut Tx| in_slot(ui, tx))
        .child(item.grow(1.0))
}

/// The Labs item: opens the Labs page.
pub(super) fn nav(ui: &Ui, p: Paint) -> El {
    let on = ui.labs_open;
    nav_row(
        p,
        "nav-labs",
        &LABS_ICON,
        tr("Labs"),
        on,
        true,
        |ui: &mut Ui, tx: &mut Tx| {
            if !ui.labs_open {
                open(ui, tx);
            }
        },
    )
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
    fn query(&self) -> String {
        self.search.text.trim().to_lowercase()
    }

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
    let Some(id) = &link.lab else { return };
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

fn open(ui: &mut Ui, tx: &mut Tx) {
    ui.select_pane(Pane::General, tx);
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

pub(super) fn search_entries(
    ui: &Ui,
) -> impl Iterator<Item = (Lab, &'static str, Cow<'static, str>, &'static str)> {
    find_cards(ui).map(|row| (row.lab, row.title, row.about, group::name(row.group)))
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
            about: tr(feature.summary()).into(),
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
    if caps.meetings {
        rows.push(row(Feature::MeetingShortcut, Some(&KEYBOARD)));
        rows.push(row(Feature::MeetingAudioSource, None));
        rows.push(row(Feature::StopAnyCallRecording, None));
        rows.push(row(Feature::MeetingApiStatus, None));
        // macOS's menu bar, capsule, and Meetings pane offer the switch.
        if cfg!(target_os = "macos") {
            rows.push(row(Feature::MeetingMicrophoneMute, None));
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
        }
        // Windows' UI Automation reader finds the Google Meet app's window.
        if caps.os == super::platform::Os::Windows && caps.meeting_speaker_names {
            rows.push(row(Feature::MeetAppSpeakerNames, None));
        }
        // Every OS's recorder reports through the same local API.
        rows.push(row(Feature::MeetingLifecycleEvents, None));
        rows.push(row(Feature::MeetingTags, None));
    }
    rows.push(row(Feature::VocabularyFiles, Some(&BOOK)));
<<<<<<< HEAD
    rows.push(row(Feature::VocabularySpellings, None));
=======
    rows.push(row(Feature::CohereSpellings, None));
    rows.push(row(Feature::SoundAlikeVocabulary, None));
>>>>>>> 9a1852f6 (feat(labs): Sound-alike vocabulary spells names and split compounds as listed after every model)
    // macOS's menu-bar menu offers it, right under Speech Model.
    if caps.os == super::platform::Os::Macos {
        rows.push(row(Feature::VocabularyMenu, None));
    }

    if caps.keyboard_model_switching {
        rows.push(row(Feature::KeyboardModelSwitching, Some(&KEYBOARD)));
    }
    // One key swaps the dictation model with the other saved one, and back.
    rows.push(row(Feature::ModelSwitchShortcut, Some(&KEYBOARD)));
    // Every OS's paster can leave a dictation on the clipboard; only macOS's
    // and Windows' can skip the paste.
    rows.push(row(Feature::KeepOnClipboard, None));
    // Every OS's output stage signs a normal dictation at the one point its
    // paste, History, and Paste Last read.
    rows.push(row(Feature::Signature, None));
    // Every OS's output stage reads its clipboard before its own paste
    // replaces it.
    rows.push(row(Feature::ClipboardPhrase, None));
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
            // macOS's menu-bar menu lists them.
            rows.push(row(Feature::RecentDictations, None));
            // macOS's status item hides itself while nothing records.
            rows.push(row(Feature::HideMenuBarIcon, None));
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
            // The screenshot cards' own poll closes a card left alone.
            #[cfg(hex_capture)]
            rows.push(row(Feature::ScreenshotAutoClose, Some(&CAMERA)));
            // One capture bar in the picker, Shift to annotate, and a Trash target for cards.
            #[cfg(hex_capture)]
            rows.push(row(Feature::UnifiedCapture, Some(&CAMERA)));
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

fn row_key(lab: Lab) -> &'static str {
    let feature = match lab {
        Lab::Feature(feature) => feature,
        #[cfg(hex_capture)]
        Lab::Annotate => return "lab-annotate",
    };
    match feature {
        Feature::VoiceFilter => "lab-voice-filter",
        Feature::LiveText => "lab-live-text",
        Feature::FasterLiveText => "lab-faster-live-text",
        Feature::LiveTyping => "lab-live-typing",
        Feature::TerminalPaste => "lab-terminal-paste",
        Feature::KeyboardModelSwitching => "lab-keyboard-model-switching",
        Feature::ModelSwitchShortcut => "lab-model-switch-shortcut",
        Feature::MouseShortcuts => "lab-mouse-shortcuts",
        Feature::PauseBrowser => "lab-pause-browser",
        Feature::ShareShortcut => "lab-share-shortcut",
        Feature::UnloadIdle => "lab-unload-idle",
        Feature::KeepOnClipboard => "lab-keep-on-clipboard",
        Feature::CopyOnly => "lab-copy-only",
        Feature::ReturnToApp => "lab-return-to-app",
        Feature::SpokenFormatting => "lab-spoken-formatting",
        Feature::FillerWords => "lab-filler-words",
        Feature::TechWords => "lab-tech-words",
        Feature::CleanUpWithAppleIntelligence => "lab-clean-up",
        Feature::NeutralVoice => "lab-neutral-voice",
        Feature::PromptRewrite => "lab-prompt-rewrite",
        Feature::SecondDictationShortcut => "lab-second-dictation-shortcut",
        Feature::MoreDictationShortcuts => "lab-more-dictation-shortcuts",
        Feature::TerminalPasteShortcut => "lab-terminal-paste-shortcut",
        Feature::SmartSpacing => "lab-smart-spacing",
        Feature::SpokenSymbols => "lab-spoken-symbols",
        Feature::PickerSortFilter => "lab-picker-sort-filter",
        Feature::SidedChords => "lab-sided-modifier-chords",
        Feature::TapOrHold => "lab-tap-or-hold",
        Feature::DoubleTapModifiers => "lab-double-tap-modifiers",
        Feature::BenchmarkDetails => "lab-benchmark-details",
        Feature::ParakeetUltra => "lab-parakeet-ultra",
        Feature::StandaloneSpecialKeys => "lab-special-keys",
        Feature::HistoryStats => "lab-history-stats",
        Feature::HistoryStatsStrip => "lab-history-stats-strip",
        Feature::RecentDictations => "lab-recent-dictations",
        Feature::SkipPauses => "lab-skip-pauses",
        Feature::OutputFixes => "lab-output-fixes",
        Feature::ModelInPlace => "lab-model-in-place",
        Feature::KQuantModels => "lab-k-quant-models",
        Feature::PickerDownloaded => "lab-picker-downloaded",
        Feature::SectionKeyAlone => "lab-section-key",
        Feature::MicrophoneKeyAlone => "lab-microphone-key",
        Feature::KeepRecordings => "lab-keep-recordings",
        Feature::CopyDictationAudio => "lab-copy-dictation-audio",
        Feature::KeepCancelledWords => "lab-keep-cancelled-words",
        Feature::Appearance => "lab-appearance",
        Feature::HideMenuBarIcon => "lab-hide-menu-bar-icon",
        Feature::PauseMenu => "lab-pause-menu",
        Feature::CalendarMenu => "lab-calendar-menu",
        Feature::CapsLockDictation => "lab-caps-lock-dictation",
        Feature::GnomeClipboardRestore => "lab-gnome-clipboard-restore",
        Feature::TypedText => "lab-typed-text",
        Feature::NotchIndicator => "lab-notch-indicator",
        Feature::GnomeMeetingCapsules => "lab-gnome-meeting-capsules",
        Feature::GnomeAnnotate => "lab-gnome-annotate",
        Feature::AnnotatePointerScreen => "lab-annotate-pointer-screen",
        Feature::Screenshots => "lab-screenshots",
        Feature::AnnotateReplay => "lab-annotate-replay",
        Feature::CopyCaptureZip => "lab-copy-capture-zip",
        Feature::AnnotateAgentTools => "lab-annotate-agent-tools",
        Feature::AnnotateAgentInstall => "lab-annotate-agent-install",
        Feature::AnnotateShortcutPastes => "lab-annotate-shortcut-pastes",
        Feature::AnnotateLastSession => "lab-annotate-last-session",
        Feature::AnnotateRepeatSend => "lab-annotate-repeat-send",
        Feature::AnnotateArrowSuggestions => "lab-annotate-arrow-suggestions",
        Feature::OpenCodeInWsl => "lab-opencode-in-wsl",
        Feature::YoloMode => "lab-yolo-mode",
        Feature::ApiProcessing => "lab-api-processing",
        Feature::ApiTimestamps => "lab-api-timestamps",
        Feature::SpeakersOnly => "lab-speakers-only",
        Feature::KeepMicrophoneOpen => "lab-keep-microphone-open",
        Feature::VoicePrompt => "lab-voice-prompt",
        Feature::CursorContext => "lab-cursor-context",
        Feature::StopPhrase => "lab-stop-phrase",
        Feature::Signature => "lab-signature",
        Feature::HudHeight => "lab-hud-height",
        Feature::IndicatorFollowsMouse => "lab-indicator-follows-mouse",
        Feature::VoiceIsolation => "lab-voice-isolation",
        Feature::HoldThroughKeys => "lab-hold-through-keys",
        Feature::ModesEditor => "lab-modes-editor",
        Feature::SkipShortRewrites => "lab-skip-short-rewrites",
        Feature::DropTranscribe => "lab-drop-transcribe",
        Feature::VocabularyFiles => "lab-vocabulary-files",
        Feature::VocabularyMenu => "lab-vocabulary-menu",
        Feature::DictationStyle => "lab-dictation-style",
        Feature::StopAnyCallRecording => "lab-stop-any-call-recording",
        Feature::MeetingApiStatus => "lab-meeting-api-status",
        Feature::ClipboardPhrase => "lab-clipboard-phrase",
        Feature::MeetingMicrophoneMute => "lab-meeting-microphone-mute",
        Feature::MeetingAudioSource => "lab-meeting-audio-source",
        Feature::MiddleMouseDictation => "lab-middle-mouse-dictation",
        Feature::ScreenshotAutoClose => "lab-screenshot-auto-close",
        Feature::HideMeetingMenuBarTimer => "lab-hide-meeting-menu-bar-timer",
        Feature::DictationMenu => "lab-dictation-menu",
        Feature::LiquidGlassHud => "lab-liquid-glass-hud",
        Feature::VoiceRemote => "lab-voice-remote",
        Feature::MeetingRadar => "lab-meeting-radar",
        Feature::MeetingShortcut => "lab-meeting-shortcut",
        Feature::UnifiedCapture => "lab-unified-capture",
        Feature::ClassicIndicator => "lab-classic-indicator",
        Feature::RiseAndFallSounds => "lab-rise-and-fall-sounds",
        Feature::MeetAppSpeakerNames => "lab-meet-app-speaker-names",
        Feature::KeepBluetoothMicWarm => "lab-keep-bluetooth-mic-warm",
        Feature::AirPodsDirectCapture => "lab-airpods-direct-capture",
        Feature::AirpodsStereo => "lab-airpods-stereo",
        Feature::MeetingLifecycleEvents => "lab-meeting-lifecycle-events",
        Feature::MeetingTags => "lab-meeting-tags",
        Feature::HorizonTyping => "lab-horizon-typing",
<<<<<<< HEAD
        Feature::VocabularySpellings => "lab-vocabulary-spellings",
=======
        Feature::CohereSpellings => "lab-cohere-spellings",
        Feature::SoundAlikeVocabulary => "lab-sound-alike-vocabulary",
>>>>>>> 9a1852f6 (feat(labs): Sound-alike vocabulary spells names and split compounds as listed after every model)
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
        Lab::Feature(Feature::VoicePrompt) => Some(voice_prompt::body(ui, p)),
        Lab::Feature(Feature::StopPhrase) => Some(stop_phrase::body(ui, p)),
        Lab::Feature(Feature::Signature) => Some(signature::body(ui, p)),
        Lab::Feature(Feature::ClipboardPhrase) => Some(clipboard_phrase::body(ui, p)),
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
        Lab::Feature(Feature::Screenshots) => Some(screenshots::body(
            ui,
            p,
            crate::screenshots::system_takes_shortcut(),
        )),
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
        .unwrap_or(1);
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
        .map(|seconds| {
            if *seconds < 60 {
                tr_fill("{} s", &seconds.to_string())
            } else {
                tr_fill("{} min", &(seconds / 60).to_string())
            }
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
        let fields: [(Field, fn(&crate::app_settings::LabsSettings) -> &str); 4] = [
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
