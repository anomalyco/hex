//! Labs › Screenshots' recording toolbar (macOS), as macOS's own ⌘⇧5 bar:
//! what to record (an area, a window, or a whole display), which display,
//! the sound a recording keeps, its settings, and Record. It rests at the
//! bottom of the display under the pointer, never takes focus, and is left
//! out of every capture; Hex's session tap gives it Escape and Return. What
//! a choice does is the controller's ([`crate::screenshots`]).

use super::*;
use crate::app_settings::{
    RECORD_MICROPHONE_DEFAULT, RECORD_MICROPHONE_NONE, RecordKind, RecordingQuality,
};
use rune::{PopupItem, PopupMenu};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};

static TOOLBAR: OnceLock<OverlayHandle<Toolbar>> = OnceLock::new();

/// Follows `capture.show_overlays_in_recordings` on the recording toolbar overlay.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) fn show_in_recordings(shown: bool) {
    if let Some(toolbar) = TOOLBAR.get() {
        toolbar.set_exclude_from_capture(!shown);
    }
}

/// The window, in points: the island, its Record label in the longest
/// translation, and room for its shadow.
pub(crate) const SIZE: (f32, f32) = (520.0, 80.0);
/// How far above the display's bottom edge it rests, clear of the Dock.
pub(crate) const MARGIN: f32 = 64.0;

/// One display the toolbar can record.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ToolbarDisplay {
    /// `CGDirectDisplayID`.
    pub(crate) id: u32,
    pub(crate) name: String,
    /// A point on it, in global points.
    pub(crate) at: [f64; 2],
}

/// A choice made on the toolbar.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum ToolbarAction {
    Kind(RecordKind),
    Display(usize),
    Microphone(String),
    SystemAudio(bool),
    OneX(bool),
    Fps(u32),
    Quality(RecordingQuality),
    Record,
    Close,
}

/// What the toolbar shows: the choices last made, the displays, and the
/// microphones connected when it opened.
#[derive(Clone, Debug, Default)]
pub(crate) struct Toolbar {
    pub(crate) kind: RecordKind,
    pub(crate) displays: Vec<ToolbarDisplay>,
    pub(crate) display: usize,
    pub(crate) microphone: String,
    pub(crate) microphones: Vec<String>,
    pub(crate) system_audio: bool,
    pub(crate) one_x: bool,
    pub(crate) fps: u32,
    pub(crate) quality: RecordingQuality,
    /// What the chosen microphone hears, 0 to 1, while the toolbar meters
    /// it; `None` when it keeps none or can't be heard.
    pub(crate) level: Option<f32>,
    /// The controller, told of every choice after the toolbar shows it.
    pub(crate) act: Option<fn(&Toolbar, ToolbarAction)>,
}

impl Toolbar {
    pub(crate) fn act(&mut self, action: ToolbarAction) {
        match &action {
            ToolbarAction::Kind(kind) => self.kind = *kind,
            ToolbarAction::Display(index) => self.display = *index,
            ToolbarAction::Microphone(name) => self.microphone.clone_from(name),
            ToolbarAction::SystemAudio(on) => self.system_audio = *on,
            ToolbarAction::OneX(on) => self.one_x = *on,
            ToolbarAction::Fps(fps) => self.fps = *fps,
            ToolbarAction::Quality(quality) => self.quality = *quality,
            ToolbarAction::Record | ToolbarAction::Close => {}
        }
        if let Some(act) = self.act {
            act(self, action);
        }
    }

    /// The display a full-screen recording takes.
    pub(crate) fn chosen_display(&self) -> Option<&ToolbarDisplay> {
        self.displays.get(self.display)
    }
}

/// Adds the toolbar, hidden.
pub(crate) fn install<S: 'static>(app: &mut rune::App<S>) -> OverlayHandle<Toolbar> {
    let spec = rune::OverlaySpec::new("Hex recording toolbar", SIZE, view)
        .edge(rune::ScreenEdge::Bottom)
        .margin(MARGIN)
        .align(rune::Align::Center)
        .inset(0.0)
        .interactive(true)
        .options(rune::OverlayOptions {
            display: rune::DisplayTarget::UnderPointer,
            exclude_from_capture: !crate::capture_host::own_windows_recorded(),
            input: rune::OverlayInput::Regions,
            ..Default::default()
        })
        .animate_reveal();
    let overlay = app.overlay(spec, Toolbar::default());
    let _ = TOOLBAR.set(overlay.clone());
    overlay
}

/// Whether one of the toolbar's menus is open (its callback, picked or
/// dismissed, closes it), so Escape and Return reach the menu.
static MENU_OPEN: AtomicBool = AtomicBool::new(false);

pub(crate) fn menu_open() -> bool {
    MENU_OPEN.load(Ordering::Acquire)
}

/// A toolbar opening has no menu open yet, whatever a hidden one left.
pub(crate) fn forget_menu() {
    MENU_OPEN.store(false, Ordering::Release);
}

/// Takes a toolbar choice at once (`screenshot_settings` shows it, so a
/// recording started next uses it) and saves it, in order, on one thread.
pub(crate) fn remember(
    what: &'static str,
    change: impl Fn(&mut crate::app_settings::ScreenshotSettings) + Send + Sync + 'static,
) {
    crate::app_settings::queue_screenshot_choice(std::sync::Arc::new(change));
    static SAVER: std::sync::OnceLock<Option<std::sync::mpsc::SyncSender<()>>> =
        std::sync::OnceLock::new();
    let saver = SAVER.get_or_init(|| {
        let (wake, woken) = std::sync::mpsc::sync_channel(1);
        std::thread::Builder::new()
            .name("hex-record-choice".into())
            .spawn(move || {
                for () in woken {
                    save_choices();
                }
            })
            .inspect_err(|error| tracing::warn!(%error, "could not start the choice saver"))
            .ok()
            .map(|_| wake)
    });
    match saver {
        // A wake already waiting saves this choice too.
        Some(wake) => {
            let _ = wake.try_send(());
        }
        None => {
            tracing::warn!(what, "could not save a recording choice");
            crate::app_settings::settle_screenshot_choices(1);
        }
    }
}

/// Saves every pending choice in one go, then lets them go.
fn save_choices() {
    let choices = crate::app_settings::pending_screenshot_choices();
    if choices.is_empty() {
        return;
    }
    if let Err(error) = crate::rune_ui::host::save_settings(|settings| {
        for choice in &choices {
            choice(&mut settings.screenshots);
        }
    }) {
        tracing::warn!(%error, count = choices.len(), "could not save recording choices");
    }
    crate::app_settings::settle_screenshot_choices(choices.len());
}

pub(crate) fn view(s: &Toolbar, cx: &mut Cx<Toolbar>) -> El {
    let p = glass::paint(cx.system_dark(), cx.env().scale);
    let (w, h) = SIZE;
    row()
        .key("record-toolbar")
        .size(w, h)
        .center()
        .child(island(p, s))
}

/// Shared 40 pt capsule island shell for the recording toolbar and unified bar.
pub(super) fn island_shell(p: Paint, key: &'static str) -> El {
    let k = p.k;
    let mut body = row()
        .key(key)
        .h(ISLAND_H)
        .px(ISLAND_PX)
        .gap(2.0)
        .center_y()
        .radius(ISLAND_RADIUS);
    if glass::on() {
        body = glass::shell(body, glass::Lift::Pill);
    } else {
        body = body.fill(k.c.bg_base).border(p.hair, k.c.border_weak);
        for shadow in &k.elevation.overlay {
            body = body.box_shadow(*shadow);
        }
    }
    body
}

fn island(p: Paint, s: &Toolbar) -> El {
    island_shell(p, "island")
        .child(close(p))
        .child(kinds(p, s).mx(GROUP_GAP))
        .child(sound(p, s))
        .child(options(p))
        .child(record(p).ml(GROUP_GAP))
        .role("group")
        .label(tr("Record screen"))
        .hit()
}

/// The toolbar shares the capsule's geometry: 40 pt island, 14 pt shell
/// radius, 4 pt concentric inset, and 10 pt (`radius.xl`) inner corners.
const ISLAND_H: f32 = CAPSULE.island_h;
const ISLAND_INSET: f32 = CAPSULE.chip_inset;
const ISLAND_PX: f32 = CAPSULE.chip_inset;
const ISLAND_RADIUS: f32 = CAPSULE.radius;
pub(super) const TOOL_H: f32 = ISLAND_H - 2.0 * ISLAND_INSET;
pub(super) const TOOL_RADIUS: f32 = CAPSULE.inner(CAPSULE.chip_inset);
pub(super) const ICON: f32 = 18.0;
pub(super) const KIND_ICON: f32 = 16.0;
pub(super) const WAVEFORM: f32 = 16.0;
/// Space between the toolbar's groups, which have no lines between them.
pub(super) const GROUP_GAP: f32 = 6.0;
/// A segment of the kind control.
pub(super) const SEGMENT: (f32, f32) = (36.0, TOOL_H - 2.0 * TRACK_PAD);
pub(super) const TRACK_PAD: f32 = 2.0;
const TRACK_RADIUS: f32 = TOOL_RADIUS;
pub(super) const SEGMENT_RADIUS: f32 = TRACK_RADIUS - TRACK_PAD;
pub(super) const CHEVRON: f32 = 11.0;

pub(super) fn track(p: Paint, key: &'static str, name: &'static str) -> El {
    let c = &p.k.c;
    row()
        .key(key)
        .h(SEGMENT.1 + 2.0 * TRACK_PAD)
        .padding(TRACK_PAD)
        .gap(0.0)
        .center_y()
        .radius(TRACK_RADIUS)
        .fill(c.layer_01)
        .box_shadow(rune::Shadow {
            spread: 0.5,
            color: c.border_base,
            ..Default::default()
        })
        .role("radiogroup")
        .label(name)
}

fn segment(p: Paint, on: bool) -> El {
    let c = &p.k.c;
    let mut el = row().h(SEGMENT.1).center_y().radius(SEGMENT_RADIUS);
    if on {
        el = el.fill(c.bg_base).box_shadow(rune::Shadow {
            spread: 0.5,
            color: c.border_strong,
            ..Default::default()
        });
    }
    el
}

/// Area, Window, and Full screen as one icon-only segmented control: a
/// recessed track with the chosen segment raised, its name in the tooltip.
/// With more than one display, Full screen carries a chevron that picks
/// which, as does a second click on it.
fn kinds(p: Paint, s: &Toolbar) -> El {
    let mut track = track(p, "kinds", tr("Record"));
    for kind in RecordKind::ALL {
        let on = s.kind == kind;
        let mut segment = segment(p, on)
            .key(kind.id())
            .child(kind_segment(p, s, kind, on));
        if on && kind == RecordKind::Screen && s.displays.len() > 1 {
            segment = segment.child(display_chevron(p, s));
        }
        track = track.child(segment);
    }
    track
}

fn kind_segment(p: Paint, s: &Toolbar, kind: RecordKind, on: bool) -> El {
    let mode = kind.into_mode();
    let fg = if on { p.text() } else { p.muted() };
    let name = tr(kind.name());
    let mut segment = row()
        .key("segment")
        .size(SEGMENT.0, SEGMENT.1)
        .center()
        .radius(SEGMENT_RADIUS)
        .child(mark(Id::Mode(mode), KIND_ICON, fg));
    if !on {
        segment = segment.hover(p.k.c.hover).press(p.k.c.pressed);
    }
    let many = kind == RecordKind::Screen && s.displays.len() > 1;
    segment
        .role("radio")
        .label(name)
        .help(name)
        .checked(on)
        .hit()
        .on_press(move |s: &mut Toolbar, tx: &mut rune::Tx| {
            if many && s.kind == RecordKind::Screen {
                display_menu(s, tx);
            } else {
                s.act(ToolbarAction::Kind(kind));
            }
        })
}

/// Which display Full screen records, beside its segment.
fn display_chevron(p: Paint, s: &Toolbar) -> El {
    let name = s
        .chosen_display()
        .map(|display| display.name.clone())
        .unwrap_or_default();
    row()
        .key("display")
        .size(16.0, SEGMENT.1)
        .pr(4.0)
        .center()
        .radius(SEGMENT_RADIUS)
        .hover(p.k.c.hover)
        .press(p.k.c.pressed)
        .child(chevron(p))
        .role("button")
        .label(name.clone())
        .help(name)
        .hit()
        .on_press(|s: &mut Toolbar, tx: &mut rune::Tx| display_menu(s, tx))
}

pub(super) fn chevron(p: Paint) -> El {
    rune::icon(&rune_theme_opencode::icons::CHEVRON_DOWN, CHEVRON).color(p.muted())
}

/// An icon button with a chevron: its menu holds the words.
pub(super) fn menu_button(p: Paint, key: &'static str, name: String, interactive: bool) -> El {
    let mut button = row()
        .key(key)
        .h(TOOL_H)
        .px(8.0)
        .gap(4.0)
        .center_y()
        .radius(TOOL_RADIUS)
        .role("button")
        .label(name.clone())
        .help(name);
    if interactive {
        button = button.hover(p.k.c.hover).press(p.k.c.pressed).hit();
    }
    button
}

/// The microphone's line on its button: none, dictation's, or a name.
pub(super) fn microphone_label(microphone: &str) -> &str {
    match microphone {
        RECORD_MICROPHONE_NONE => tr("No microphone"),
        RECORD_MICROPHONE_DEFAULT => tr("Microphone"),
        name => name,
    }
}

/// Shared audio menu button (mic glyph, optional level bars, optional system
/// audio waveform, and chevron).
pub(super) fn sound_item(
    p: Paint,
    microphone_id: &str,
    system_audio: bool,
    level: Option<El>,
    interactive: bool,
) -> El {
    let microphone = microphone_id != RECORD_MICROPHONE_NONE;
    let mic_label = microphone_label(microphone_id);
    let name = match (microphone, system_audio) {
        (true, true) => format!("{mic_label}, {}", tr("Computer audio")),
        (true, false) => mic_label.to_owned(),
        (false, true) => tr("Computer audio").to_owned(),
        (false, false) => tr("No microphone").to_owned(),
    };
    let fg = if microphone || system_audio {
        p.text()
    } else {
        p.muted()
    };
    let glyph = if microphone {
        &crate::rune_ui::icons::MIC
    } else {
        &crate::rune_ui::icons::MIC_OFF
    };
    let mut button = menu_button(p, "audio", name, interactive)
        .child(rune::icon(glyph, ICON).color(fg).a11y_hidden());
    if let Some(bars) = level.filter(|_| microphone) {
        button = button.child(bars);
    }
    if system_audio {
        button = button.child(
            rune::icon(&rune_theme_opencode::icons::WAVEFORM, WAVEFORM)
                .color(fg)
                .a11y_hidden(),
        );
    }
    button.child(chevron(p).a11y_hidden())
}

/// What the recording hears: a microphone, crossed out when it keeps none,
/// and a waveform beside it when it keeps the computer's audio too. The
/// device's name lives in the menu and the tooltip.
fn sound(p: Paint, s: &Toolbar) -> El {
    sound_item(
        p,
        &s.microphone,
        s.system_audio,
        Some(level_bars(p, s.level)),
        true,
    )
    .on_press(|s: &mut Toolbar, tx: &mut rune::Tx| audio_menu(s, tx))
}

/// What the chosen microphone hears, as the recording capsule shows it:
/// three bars, dim and low while it hears nothing or can't be heard.
fn level_bars(p: Paint, level: Option<f32>) -> El {
    let level = level.unwrap_or(0.0);
    let mut bars = el()
        .key("level")
        .size(super::LEVEL_W, super::CHIP_H)
        .opacity(super::level_ink(level))
        .a11y_hidden();
    for k in 0..3 {
        let [x, y, w, h] = super::level_bar(k, level);
        bars = bars.child(el().absolute(x, y).size(w, h).radius(1.0).fill(p.text()));
    }
    bars
}

/// The steps the level moves in, so the toolbar redraws only when it
/// crosses one.
pub(crate) const LEVEL_STEPS: f32 = 8.0;

/// `level` in the steps the toolbar shows.
pub(crate) fn level_step(level: f32) -> u8 {
    (level.clamp(0.0, 1.0) * LEVEL_STEPS).round() as u8
}

fn options(p: Paint) -> El {
    menu_button(p, "options", tr("Options").to_owned(), true)
        .child(
            rune::icon(&rune_theme_opencode::icons::SLIDERS, ICON)
                .color(p.text())
                .a11y_hidden(),
        )
        .child(chevron(p).a11y_hidden())
        .on_press(|s: &mut Toolbar, tx: &mut rune::Tx| options_menu(s, tx))
}

pub(super) fn close_item(p: Paint, interactive: bool) -> El {
    let mut item = row()
        .key("close")
        .size(TOOL_H, TOOL_H)
        .center()
        .radius(TOOL_RADIUS)
        .child(
            rune::icon(p.k.glyph.close, ICON)
                .color(p.muted())
                .a11y_hidden(),
        )
        .role("button")
        .label(tr("Close"))
        .help(tr("Close"));
    if interactive {
        item = item.hover(p.k.c.hover).press(p.k.c.pressed).hit();
    }
    item
}

fn close(p: Paint) -> El {
    close_item(p, true).on_press(|s: &mut Toolbar| s.act(ToolbarAction::Close))
}

fn record(p: Paint) -> El {
    let c = &p.k.c;
    let name = tr("Record");
    const DOT: f32 = 8.0;
    row()
        .key("record")
        .h(TOOL_H)
        .pl(12.0)
        .pr(12.0)
        .gap(8.0)
        .center_y()
        .radius(TOOL_RADIUS)
        .fill(c.bg_contrast)
        .hover(c.contrast_hover)
        .press(c.contrast_pressed)
        .child(el().size(DOT, DOT).radius(DOT * 0.5).fill(p.danger()))
        .child(label(name, medium(), c.text_contrast))
        .role("button")
        .label(name)
        .hit()
        .on_press(|s: &mut Toolbar| s.act(ToolbarAction::Record))
}

fn set_menu_open(open: bool) {
    MENU_OPEN.store(open, Ordering::Release);
}

fn display_menu(s: &Toolbar, tx: &mut Tx) {
    let names = s
        .displays
        .iter()
        .enumerate()
        .map(|(index, display)| (index.to_string(), display.name.clone()));
    let menu = PopupMenu::picker(names, &s.display.to_string());
    set_menu_open(true);
    tx.popup_menu(menu, "display", |s: &mut Toolbar, picked, _| {
        set_menu_open(false);
        if let Some(index) = picked.and_then(|picked| picked.parse().ok()) {
            s.act(ToolbarAction::Display(index));
        }
    });
}

/// Menu ids for the microphone choices; a device's is `DEVICE` + its name.
const NONE: &str = "none";
const DICTATION: &str = "dictation";
const DEVICE: &str = "device:";
const COMPUTER: &str = "computer";

pub(super) enum AudioChoice {
    Microphone(String),
    SystemAudio(bool),
}

pub(super) fn audio_popup(chosen: &str, microphones: &[String], system_audio: bool) -> PopupMenu {
    let mut menu = PopupMenu::new()
        .item(PopupItem::new("microphone", tr("Microphone")).enabled(false))
        .item(PopupItem::new(NONE, tr("None")).checked(chosen == RECORD_MICROPHONE_NONE))
        .item(
            PopupItem::new(DICTATION, tr("Same as dictation"))
                .checked(chosen == RECORD_MICROPHONE_DEFAULT),
        );
    let mut names = microphones.to_vec();
    // A chosen microphone that's unplugged still shows, checked.
    if chosen != RECORD_MICROPHONE_NONE
        && chosen != RECORD_MICROPHONE_DEFAULT
        && !names.iter().any(|name| name == chosen)
    {
        names.push(chosen.to_owned());
    }
    for name in names {
        let checked = name == chosen;
        menu = menu.item(PopupItem::new(format!("{DEVICE}{name}"), name).checked(checked));
    }
    menu.separator()
        .item(PopupItem::new(COMPUTER, tr("Record computer audio")).checked(system_audio))
}

pub(super) fn audio_choice(picked: Option<&str>, system_audio: bool) -> Option<AudioChoice> {
    match picked {
        Some(COMPUTER) => Some(AudioChoice::SystemAudio(!system_audio)),
        Some(NONE) => Some(AudioChoice::Microphone(RECORD_MICROPHONE_NONE.into())),
        Some(DICTATION) => Some(AudioChoice::Microphone(RECORD_MICROPHONE_DEFAULT.into())),
        Some(id) => id
            .strip_prefix(DEVICE)
            .map(|name| AudioChoice::Microphone(name.to_owned())),
        None => None,
    }
}

fn audio_menu(s: &Toolbar, tx: &mut Tx) {
    let menu = audio_popup(&s.microphone, &s.microphones, s.system_audio);
    set_menu_open(true);
    tx.popup_menu(menu, "audio", |s: &mut Toolbar, picked, _| {
        set_menu_open(false);
        let action = match audio_choice(picked, s.system_audio) {
            Some(AudioChoice::SystemAudio(on)) => ToolbarAction::SystemAudio(on),
            Some(AudioChoice::Microphone(name)) => ToolbarAction::Microphone(name),
            None => return,
        };
        s.act(action);
    });
}

fn options_menu(s: &Toolbar, tx: &mut Tx) {
    let mut menu = PopupMenu::new()
        .item(PopupItem::new("one-x", tr("Scale Retina to 1x")).checked(s.one_x))
        .separator()
        .item(PopupItem::new("fps", tr("Frame rate")).enabled(false));
    for fps in [30, 60] {
        let name = if fps == 30 {
            tr("30 fps")
        } else {
            tr("60 fps")
        };
        menu = menu.item(PopupItem::new(format!("fps:{fps}"), name).checked(s.fps == fps));
    }
    menu = menu
        .separator()
        .item(PopupItem::new("quality", tr("Quality")).enabled(false));
    for (index, quality) in RecordingQuality::ALL.into_iter().enumerate() {
        menu = menu.item(
            PopupItem::new(format!("quality:{index}"), tr(quality.name()))
                .checked(s.quality == quality),
        );
    }
    set_menu_open(true);
    tx.popup_menu(menu, "options", |s: &mut Toolbar, picked, _| {
        set_menu_open(false);
        let Some(picked) = picked else { return };
        let action = if picked == "one-x" {
            ToolbarAction::OneX(!s.one_x)
        } else if let Some(fps) = picked.strip_prefix("fps:").and_then(|f| f.parse().ok()) {
            ToolbarAction::Fps(fps)
        } else if let Some(quality) = picked
            .strip_prefix("quality:")
            .and_then(|i| i.parse::<usize>().ok())
            .and_then(|i| RecordingQuality::ALL.get(i))
        {
            ToolbarAction::Quality(*quality)
        } else {
            return;
        };
        s.act(action);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_choice_shows_before_the_controller_hears_it() {
        use std::sync::Mutex;
        static HEARD: Mutex<Vec<(RecordKind, ToolbarAction)>> = Mutex::new(Vec::new());
        fn act(toolbar: &Toolbar, action: ToolbarAction) {
            HEARD.lock().unwrap().push((toolbar.kind, action));
        }
        let mut toolbar = Toolbar {
            act: Some(act),
            ..Toolbar::default()
        };
        toolbar.act(ToolbarAction::Kind(RecordKind::Screen));
        toolbar.act(ToolbarAction::Record);
        assert_eq!(
            *HEARD.lock().unwrap(),
            [
                (RecordKind::Screen, ToolbarAction::Kind(RecordKind::Screen)),
                (RecordKind::Screen, ToolbarAction::Record),
            ]
        );
    }

    #[test]
    fn the_level_moves_in_whole_steps() {
        assert_eq!(level_step(0.0), 0);
        assert_eq!(level_step(0.04), 0);
        assert_eq!(level_step(1.0), LEVEL_STEPS as u8);
        assert_eq!(level_step(2.0), LEVEL_STEPS as u8);
    }

    #[test]
    fn the_sound_button_names_what_it_keeps() {
        assert_eq!(microphone_label(RECORD_MICROPHONE_NONE), "No microphone");
        assert_eq!(
            microphone_label("Studio Display Microphone"),
            "Studio Display Microphone"
        );
    }

    /// `HEX_TOOLBAR_RENDERS=<folder>` draws the toolbar offscreen, light and
    /// dark, with one display and with two. No golden checks it.
    #[test]
    #[ignore = "writes stills only when asked"]
    fn renders_the_toolbar() {
        let Some(folder) = std::env::var_os("HEX_TOOLBAR_RENDERS") else {
            return;
        };
        let folder = std::path::PathBuf::from(folder);
        std::fs::create_dir_all(&folder).unwrap();
        let Ok(gpu) = rune::render::Gpu::try_new(rune::render::Gpu::instance(), None) else {
            eprintln!("skipping the toolbar stills: no GPU adapter");
            return;
        };
        let display = |id, name: &str| ToolbarDisplay {
            id,
            name: name.into(),
            at: [0.0, 0.0],
        };
        let one = Toolbar {
            kind: RecordKind::Area,
            displays: vec![display(1, "Built-in Retina Display")],
            microphone: RECORD_MICROPHONE_DEFAULT.into(),
            fps: 30,
            one_x: true,
            ..Toolbar::default()
        };
        let two = Toolbar {
            kind: RecordKind::Screen,
            displays: vec![
                display(1, "Built-in Retina Display"),
                display(2, "Studio Display"),
            ],
            display: 1,
            microphone: "MacBook Pro Microphone".into(),
            system_audio: true,
            ..one.clone()
        };
        let silent = Toolbar {
            kind: RecordKind::Window,
            microphone: RECORD_MICROPHONE_NONE.into(),
            ..one.clone()
        };
        let quiet = Toolbar {
            level: Some(0.0),
            ..one.clone()
        };
        let speaking = Toolbar {
            level: Some(0.7),
            ..one.clone()
        };
        let speaking_two = Toolbar {
            level: Some(1.0),
            ..two.clone()
        };
        for (name, toolbar) in [
            ("one-display", one),
            ("two-displays", two),
            ("silent", silent),
            ("quiet", quiet),
            ("speaking", speaking),
            ("speaking-two-displays", speaking_two),
        ] {
            for dark in [false, true] {
                let theme = if dark { "dark" } else { "light" };
                let mut rt = crate::rune_ui::offscreen::runtime(
                    toolbar.clone(),
                    view,
                    SIZE,
                    rune::Env {
                        system_dark: dark,
                        scale: 2.0,
                    },
                    rune::text::TextSystem::new(
                        rune_theme_opencode::FONTS,
                        rune_theme_opencode::FAMILIES,
                    ),
                );
                let (w, h) = ((SIZE.0 * 2.0) as u32, (SIZE.1 * 2.0) as u32);
                let pixels = crate::rune_ui::offscreen::draw(&gpu, &mut rt, w, h);
                let path = folder.join(format!("toolbar-{name}-{theme}.png"));
                rune::render::write_png(&path, w, h, &pixels).unwrap();
            }
        }
    }
}
