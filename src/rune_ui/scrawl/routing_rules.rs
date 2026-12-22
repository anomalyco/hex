//! Annotate's Auto-send rules: the Annotate pane's row in `After an annotation`
//! (stacked icons + rule count) and the `Auto-send rules` modal sheet for
//! managing site/subpath, terminal-folder, and app rules plus the conditional
//! `Auto-send with Jev` toggle.

use std::path::Path;
use std::sync::mpsc::{Receiver, sync_channel};
use std::time::Duration;

use rune::{El, TextEdit, col, el, row, text};
use rune_kit::{
    Button, ButtonVariant, Combobox, ComboboxEvent, ComboboxOption, ComboboxState, ControlSize,
    IconButton, IconButtonVariant, Placement, Select, SelectAppearance, TextInput,
};
use rune_theme_opencode::icons as oc;
use scrawl_capture::RuleKind;
use scrawl_capture::routing::policy::AutoSend;

use crate::capture_host::routing::rule_match::{display_site, shorten_home, site_is_subpath};
use crate::capture_host::{RouteDest, jev_available, recent_sessions};
use crate::desktop::i18n::{tr, tr_fill};
use crate::rune_ui::controls::{
    ButtonKind, CardRow, METRICS, ModalWidth, Paint, button, card, folder_label, icon_row,
    modal_panel, modal_scroll_body, modal_sheet, note, section_with, segmented, setting_row,
    toggle_row, value_button, value_font,
};
use crate::rune_ui::{Modal, Pane, Ui, icons};
const ICON: f32 = 20.0;
const STACKED: usize = 4;
const STACK_ICON: f32 = 18.0;
const FIELD_WIDTH: f32 = 240.0;
const RELOAD_EVERY: f64 = 10.0;
/// The destination pickers' popover: wide enough for a long session title,
/// short enough to stay inside a sheet with `Done` under it.
const PICKER_WIDTH: f32 = 300.0;
const PICKER_HEIGHT: f32 = 320.0;

/// Loaded snapshot from the background OpenCode / Jev probe.
struct ProbeResult {
    jev_available: bool,
    sessions: Vec<RouteDest>,
}

/// Runtime UI state for the `Auto-send rules` modal sheet.
#[derive(Default)]
pub(crate) struct Routing {
    /// Whether Jev has an active credential available; controls whether the
    /// top `Auto-send with Jev` toggle card is shown.
    jev_available: bool,
    /// OpenCode sessions loaded off the UI thread while the sheet is open.
    sessions: Vec<RouteDest>,
    loader: Option<Receiver<ProbeResult>>,
    read_at: Option<f64>,
    /// Whether the sheet currently displays the `New rule` form.
    adding: bool,
    /// 0 = Website, 1 = Terminal folder, 2 = App.
    kind: usize,
    /// Website prefix, terminal folder, or fallback app bundle ID.
    prefix: TextEdit,
    /// Chosen app bundle ID from the installed-applications picker.
    selected_app: Option<String>,
    /// 0 = Specific session, 1 = Project folder.
    to_kind: usize,
    /// Chosen session ID (`ses_…`) when `to_kind == 0`.
    selected_session: Option<String>,
    /// Chosen project folder path when `to_kind == 1`.
    selected_folder: Option<String>,
    /// Manual target input (custom folder path, or session ID when offline).
    custom_target: TextEdit,
    /// Whether the user chose "Other folder…" in the project-folder picker.
    use_custom_folder: bool,
    /// Validation error shown under the `New rule` form.
    error: Option<String>,
    /// The one destination picker open over the sheet.
    picker_slot: Option<PickerSlot>,
    /// The open picker's search, highlight, and open state. Every picker in
    /// the sheet shares it, so only one is open and each opens with an empty
    /// query.
    picker: ComboboxState,
    /// Sessions the probe returned while a picker covered the list, adopted
    /// once it closes so rows never reshuffle under the pointer.
    pending_sessions: Option<Vec<RouteDest>>,
}

/// Which destination field the sheet's one open combobox belongs to.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum PickerSlot {
    /// A saved rule's destination, by its row.
    Rule(usize),
    /// The `New rule` form's session picker.
    AddSession,
    /// The `New rule` form's project-folder picker.
    AddFolder,
    /// The `New rule` form's app picker.
    AddApp,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct RuleEntry {
    kind: RuleKind,
    /// Exact map key persisted in `RouterConfig`.
    key: String,
    /// Display string shown on the row.
    display: String,
    /// True for a website rule covering a subpath rather than a whole host.
    subpath: bool,
    /// Persisted target (`ses_…` or project folder).
    target: String,
}

impl RuleEntry {
    fn caption(&self) -> &'static str {
        match self.kind {
            RuleKind::Site if self.subpath => tr("Subpath"),
            RuleKind::Site => tr("Website"),
            RuleKind::Terminal => tr("Terminal folder"),
            RuleKind::App => tr("App"),
        }
    }
}

/// Collects every saved rule from `settings.capture.routing` in stable order:
/// websites (subpaths & hosts), terminal folders, then apps.
fn entries(ui: &Ui) -> Vec<RuleEntry> {
    let config = ui.settings.capture.routing.config();
    let mut out =
        Vec::with_capacity(config.sites.len() + config.terminals.len() + config.apps.len());
    for (key, target) in &config.sites {
        out.push(RuleEntry {
            kind: RuleKind::Site,
            key: key.clone(),
            display: display_site(key),
            subpath: site_is_subpath(key),
            target: target.clone(),
        });
    }
    for (key, target) in &config.terminals {
        out.push(RuleEntry {
            kind: RuleKind::Terminal,
            key: key.clone(),
            display: folder_label(Path::new(key)),
            subpath: false,
            target: target.clone(),
        });
    }
    for (key, target) in &config.apps {
        let display = ui
            .modes
            .app_name(key)
            .map(str::to_owned)
            .unwrap_or_else(|| key.clone());
        out.push(RuleEntry {
            kind: RuleKind::App,
            key: key.clone(),
            display,
            subpath: false,
            target: target.clone(),
        });
    }
    out
}

/// Unique project folders known from loaded OpenCode sessions, as
/// `(full_path_or_tilde, short_display_name)`.
fn project_folders(ui: &Ui) -> Vec<(String, String)> {
    let mut folders: Vec<(String, String)> = Vec::new();
    for dest in &ui.routing.sessions {
        let Some(dir) = &dest.directory else {
            continue;
        };
        let key = shorten_home(dir);
        if folders.iter().any(|(existing, _)| existing == &key) {
            continue;
        }
        let name = dir
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| key.clone());
        folders.push((key, name));
    }
    folders
}

/// Installed applications that may have a `routing.apps` rule (macOS bundle
/// IDs). Any app is the user's to rule explicitly, browsers, terminals and
/// OpenCode included; only automatic offers skip general-purpose apps.
fn eligible_apps(ui: &Ui) -> Vec<(String, String)> {
    let mut apps: Vec<(String, String)> = ui
        .modes
        .loaded_applications()
        .iter()
        .filter_map(|app| {
            let id = app.bundle_id.as_deref()?.trim();
            if id.is_empty() {
                return None;
            }
            Some((id.to_owned(), app.name.clone()))
        })
        .collect();
    apps.sort_by_key(|a| a.1.to_lowercase());
    apps.dedup_by(|a, b| a.0.eq_ignore_ascii_case(&b.0));
    apps
}

/// Whether Jev auto-send is currently enabled in persisted settings.
fn jev_auto_send_on(ui: &Ui) -> bool {
    ui.settings.capture.routing.config().jev_auto_send()
}

/// Toggles `Auto-send with Jev` between `Confident` (+ `jev_routing` +
/// `smart_routing`) and `Rules` (clearing `jev_routing`, so Jev is never
/// asked; `smart_routing` stays, since it only weighs evidence locally).
fn toggle_jev(ui: &mut Ui) {
    let enable = !jev_auto_send_on(ui);
    ui.update(|settings| {
        settings.capture.routing.update(|config| {
            if enable {
                config.auto_send = AutoSend::Confident;
                config.jev_routing = true;
                config.smart_routing = true;
            } else {
                config.auto_send = AutoSend::Rules;
                config.jev_routing = false;
            }
        });
    });
}

/// Opens the `Auto-send rules` modal sheet and kicks off a fresh background
/// probe of Jev availability and OpenCode sessions.
pub(crate) fn open(ui: &mut Ui) {
    close_picker(ui);
    ui.open_modal(Modal::RoutingRules);
    ui.routing.adding = false;
    ui.routing.error = None;
    ui.routing.read_at = None;
}

pub(crate) fn close(ui: &mut Ui) {
    close_picker(ui);
    ui.close_modal_if(Modal::RoutingRules);
}

pub(crate) fn on_close(ui: &mut Ui) {
    ui.routing.adding = false;
    ui.routing.error = None;
    close_picker(ui);
    ui.open = None;
}

/// Closes the open destination combobox and adopts any sessions the probe
/// returned while it covered the list. Returns whether one was open, so
/// Escape closes it before the sheet.
pub(crate) fn close_picker(ui: &mut Ui) -> bool {
    let open = ui.routing.picker.is_open();
    if open {
        ui.routing.picker.close();
    }
    ui.routing.picker_slot = None;
    flush_sessions(ui);
    open
}

/// Opens `slot`'s combobox with `current` revealed, closing whichever picker
/// was open: one search field serves every picker in the sheet and each
/// opens on an empty query.
fn open_picker(ui: &mut Ui, slot: PickerSlot, current: Option<&str>) {
    if ui.routing.picker.is_open() {
        ui.routing.picker.close();
    }
    ui.routing.picker_slot = Some(slot);
    let _ = ui.routing.picker.step(ComboboxEvent::Toggle { current });
}

/// Adopts sessions the probe returned while a picker was open, keeping the
/// rows under the pointer still until it closes.
fn flush_sessions(ui: &mut Ui) -> bool {
    if ui.routing.picker.is_open() {
        return false;
    }
    match ui.routing.pending_sessions.take() {
        Some(sessions) if sessions != ui.routing.sessions => {
            ui.routing.sessions = sessions;
            true
        }
        _ => false,
    }
}

/// Polls Jev availability and OpenCode sessions off the UI thread ONLY while
/// the `Auto-send rules` modal sheet is open. Loads the app catalog when
/// Annotate shows app rules so stacked icons resolve.
pub(crate) fn poll(ui: &mut Ui, clock: f64, visible: bool) -> bool {
    let mut changed = false;
    if let Some(loader) = &ui.routing.loader
        && let Ok(result) = loader.try_recv()
    {
        ui.routing.loader = None;
        if ui.routing.jev_available != result.jev_available {
            ui.routing.jev_available = result.jev_available;
            changed = true;
        }
        if ui.routing.picker.is_open() {
            // A picker covers the list: adopting a reordered one would move
            // rows under the pointer mid-selection.
            ui.routing.pending_sessions = Some(result.sessions);
        } else if ui.routing.sessions != result.sessions {
            ui.routing.sessions = result.sessions;
            changed = true;
        }
    }
    if !ui.routing.picker.is_open() {
        ui.routing.picker_slot = None;
        changed |= flush_sessions(ui);
    }
    if !(visible && ui.live()) {
        return changed;
    }
    let modal_open = ui.is_modal(Modal::RoutingRules);
    let annotate_has_apps = ui.pane == Pane::Annotate
        && ui.settings.capture.enabled
        && !ui.settings.capture.routing.config().apps.is_empty();
    if modal_open || annotate_has_apps {
        ui.modes.ensure_applications();
    }
    if !modal_open {
        return changed;
    }
    if ui.routing.loader.is_none()
        && ui
            .routing
            .read_at
            .is_none_or(|at| clock - at >= RELOAD_EVERY)
    {
        ui.routing.read_at = Some(clock);
        let (sender, receiver) = sync_channel(1);
        std::thread::spawn(move || {
            let jev = jev_available(Duration::from_millis(500));
            let sessions = recent_sessions(Duration::from_secs(2)).unwrap_or_default();
            let _ = sender.send(ProbeResult {
                jev_available: jev,
                sessions,
            });
        });
        ui.routing.loader = Some(receiver);
    }
    changed
}

/// Populates fixture state with generic stand-ins for `mac-routing-rules`
/// and `mac-routing-add` scenes.
pub(crate) fn fixture(ui: &mut Ui, open_sheet: bool, adding: bool) {
    crate::rune_ui::modes::fixture_call_catalog(ui);
    ui.settings.capture.routing.update(|config| {
        config.auto_send = AutoSend::Confident;
        config.jev_routing = true;
        config.smart_routing = true;
        config.sites.clear();
        config
            .sites
            .insert("demo.example.com/docs/".into(), "ses_acme".into());
        config
            .sites
            .insert("status.example.com".into(), "ses_seer".into());
        config.terminals.clear();
        config
            .terminals
            .insert("~/code/acme-web".into(), "~/code/acme-web".into());
        config.apps.clear();
        config
            .apps
            .insert("com.tinyspeck.slackmacgap".into(), "ses_home".into());
    });
    ui.routing = Routing {
        jev_available: true,
        sessions: vec![
            RouteDest {
                session: "ses_acme".into(),
                name: "ACME".into(),
                why: "2m ago".into(),
                directory: Some("/Users/you/code/acme-web".into()),
            },
            RouteDest {
                session: "ses_seer".into(),
                name: "SEER".into(),
                why: "12m ago".into(),
                directory: Some("/Users/you/code/acme-api".into()),
            },
            RouteDest {
                session: "ses_home".into(),
                name: "HOME".into(),
                why: "1h ago".into(),
                directory: Some("/Users/you/code/home".into()),
            },
        ],
        adding,
        kind: 0,
        prefix: TextEdit::new("demo.example.com/docs/".to_owned()),
        selected_session: Some("ses_acme".into()),
        selected_folder: Some("~/code/acme-web".into()),
        ..Routing::default()
    };
    if open_sheet {
        self::open(ui);
        ui.routing.adding = adding;
        ui.routing.prefix = TextEdit::new("demo.example.com/docs/".to_owned());
        ui.routing.selected_session = Some("ses_acme".into());
    }
}

/// A rule's icon: its app's icon when available, else its kind's glyph.
fn rule_icon(ui: &Ui, p: Paint, entry: &RuleEntry, size: f32) -> El {
    if entry.kind == RuleKind::App
        && let Some(pixels) = ui.modes.app_icon(&entry.key)
    {
        return crate::rune_ui::modes::application_icon("icon", &pixels, size).a11y_hidden();
    }
    let glyph = match entry.kind {
        RuleKind::Site => &icons::GLOBE,
        RuleKind::Terminal => &oc::CONSOLE,
        RuleKind::App => &oc::MONITOR,
    };
    el().key("icon")
        .size(size, size)
        .center()
        .child(rune::icon(glyph, size - 4.0).key("glyph").color(p.muted()))
        .a11y_hidden()
}

/// A stacked icon for the `After an annotation` settings row.
fn stack_icon(ui: &Ui, p: Paint, entry: &RuleEntry) -> El {
    if entry.kind == RuleKind::App && ui.modes.app_icon(&entry.key).is_some() {
        return rule_icon(ui, p, entry, STACK_ICON);
    }
    let glyph = match entry.kind {
        RuleKind::Site => &icons::GLOBE,
        RuleKind::Terminal => &oc::CONSOLE,
        RuleKind::App => &oc::MONITOR,
    };
    el().key("tile")
        .size(STACK_ICON, STACK_ICON)
        .radius(STACK_ICON / 2.0)
        .fill(p.k.c.layer_02)
        .center()
        .child(rune::icon(glyph, 12.0).key("glyph").color(p.muted()))
        .a11y_hidden()
}

/// The Annotate pane's row in `After an annotation`: stacked icons of active
/// rule types + count (`N rules ›` or `No rules ›`), opening `Modal::RoutingRules`.
pub(crate) fn settings_row(ui: &Ui, p: Paint) -> El {
    let rules = entries(ui);
    let c = &p.k.c;
    let ring = STACK_ICON + 3.0;
    // Deduplicate non-app kinds so multiple websites stack as one globe and
    // multiple terminals stack as one console icon, while distinct apps each
    // keep their own icon.
    let mut shown: Vec<&RuleEntry> = Vec::new();
    for entry in &rules {
        let same = shown.iter().any(|seen| match (seen.kind, entry.kind) {
            (RuleKind::Site, RuleKind::Site) => true,
            (RuleKind::Terminal, RuleKind::Terminal) => true,
            (RuleKind::App, RuleKind::App) => seen.key == entry.key,
            _ => false,
        });
        if !same {
            shown.push(entry);
        }
    }
    let stack = row()
        .key("stack")
        .center_y()
        .a11y_hidden()
        .children(
            shown
                .iter()
                .take(STACKED)
                .enumerate()
                .map(|(index, entry)| {
                    el().key(format!("rule{index}"))
                        .size(ring, ring)
                        .ml(if index == 0 { 0.0 } else { -6.0 })
                        .radius(ring / 2.0)
                        .fill(c.bg_base)
                        .center()
                        .child(stack_icon(ui, p, entry))
                }),
        )
        .children((shown.len() > STACKED).then(|| {
            text(format!("+{}", shown.len() - STACKED))
                .key("more")
                .font(p.k.ty.small)
                .color(p.muted())
                .ml(4.0)
        }));
    let count = match rules.len() {
        0 => tr("No rules").to_owned(),
        1 => tr("1 rule").to_owned(),
        n => tr_fill("{} rules", &n.to_string()),
    };
    let description = if jev_auto_send_on(ui) {
        tr("Saved rules and Jev")
    } else {
        tr("Send matching annotations automatically")
    };
    let control = row()
        .key("routing-controls")
        .gap(6.0)
        .center_y()
        .child(stack)
        .child(value_button(
            p,
            "routing-control",
            tr("Auto-send rules"),
            &count,
            &oc::CHEVRON_RIGHT,
            open,
        ));
    icon_row(
        p,
        "auto-send",
        &icons::ZAP,
        tr("Auto-send rules"),
        Some(description),
        control,
    )
    .on_press(open)
}

/// Resolves a rule target (`ses_…` or project folder) to its glyph and label.
fn target_display(ui: &Ui, target: &str) -> (&'static rune::Icon, String) {
    if target.starts_with("ses_") {
        let label = ui
            .routing
            .sessions
            .iter()
            .find(|dest| dest.session == target)
            .map(|dest| dest.name.clone())
            .unwrap_or_else(|| tr("Session").to_owned());
        (&oc::SPEECH_BUBBLE, label)
    } else {
        let name = Path::new(target)
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| folder_label(Path::new(target)));
        (&oc::FOLDER, name)
    }
}

/// Updates an existing rule's target in persisted `capture.routing`.
fn update_rule_target(ui: &mut Ui, kind: RuleKind, key: String, target: String) {
    ui.update(|settings| {
        settings.capture.routing.update(|config| {
            // A scheme-prefixed duplicate of the same site goes, so only this rule remains.
            let mut next = config.without_rule(kind, &key);
            let map = match kind {
                RuleKind::Site => &mut next.sites,
                RuleKind::Terminal => &mut next.terminals,
                RuleKind::App => &mut next.apps,
            };
            map.insert(key, target);
            *config = next;
        });
    });
}

/// Deletes a rule from persisted `capture.routing`.
fn remove_rule(ui: &mut Ui, kind: RuleKind, key: String) {
    close_picker(ui);
    ui.update(|settings| {
        settings.capture.routing.update(|config| {
            *config = config.without_rule(kind, &key);
        });
    });
}

/// One picker's rows and the value each row picks, in the same order. A
/// row's id is its index, since session IDs and paths carry slashes.
struct PickerChoices {
    options: Vec<ComboboxOption>,
    targets: Vec<String>,
}

impl PickerChoices {
    fn new() -> Self {
        Self {
            options: Vec::new(),
            targets: Vec::new(),
        }
    }

    fn push(
        &mut self,
        label: impl Into<String>,
        detail: impl Into<String>,
        target: impl Into<String>,
    ) {
        let mut option = ComboboxOption::new(self.targets.len().to_string(), label);
        option.detail = detail.into();
        self.options.push(option);
        self.targets.push(target.into());
    }

    /// The chosen row's id, when `value` is one of the targets.
    fn id(&self, value: Option<&str>) -> Option<String> {
        let value = value?;
        self.targets
            .iter()
            .position(|target| target == value)
            .map(|index| index.to_string())
    }

    /// The label the field shows for `value`, else `placeholder`.
    fn label(&self, value: Option<&str>, placeholder: &str) -> String {
        value
            .and_then(|value| self.targets.iter().position(|target| target == value))
            .map(|index| self.options[index].label.clone())
            .unwrap_or_else(|| placeholder.to_owned())
    }
}

/// A picker's search field and empty-list copy.
#[derive(Clone, Copy)]
struct PickerCopy {
    search: &'static str,
    empty: &'static str,
}

/// What a searchable field shows: its element key, accessible name, copy,
/// and the rows it offers.
struct PickerSpec<'a> {
    key: String,
    name: &'static str,
    copy: PickerCopy,
    choices: &'a PickerChoices,
}

/// A form field's pick: the chosen row's value and the label shown while
/// nothing is chosen.
#[derive(Clone, Copy)]
struct PickerSelection<'a> {
    value: Option<&'a str>,
    placeholder: &'static str,
}

/// A session's project folder name, for its row's faint detail.
fn session_detail(dest: &RouteDest) -> String {
    dest.directory
        .as_deref()
        .and_then(|directory| Path::new(directory).file_name())
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// The rows a saved rule's destination picker offers: loaded OpenCode
/// sessions, then known project folders, keeping `target` present even while
/// OpenCode is offline.
fn destination_options(ui: &Ui, target: &str) -> PickerChoices {
    let mut choices = PickerChoices::new();
    for dest in &ui.routing.sessions {
        choices.push(
            dest.name.clone(),
            session_detail(dest),
            dest.session.clone(),
        );
    }
    for (folder, name) in project_folders(ui) {
        choices.push(name, tr("Project folder"), folder);
    }
    if !choices.targets.iter().any(|saved| saved == target) {
        let (_, label) = target_display(ui, target);
        let detail = if target.starts_with("ses_") {
            tr("Specific session")
        } else {
            tr("Project folder")
        };
        let mut option = ComboboxOption::new("0", label);
        option.detail = detail.to_owned();
        choices.options.insert(0, option);
        choices.targets.insert(0, target.to_owned());
        // Row ids are their index into the targets, so the insertion shifts
        // every row after it.
        for (index, option) in choices.options.iter_mut().enumerate() {
            option.id = index.to_string();
        }
    }
    choices
}

/// A field's searchable popover over `spec`'s rows, opening on `current`
/// and handing the chosen row's target to `choose`.
fn searchable_picker(
    ui: &Ui,
    p: Paint,
    spec: &PickerSpec,
    trigger: El,
    current: Option<String>,
    choose: impl Fn(&mut Ui, &str) + 'static,
    menus: &mut Vec<El>,
) -> El {
    let targets = spec.choices.targets.clone();
    Combobox::new(
        spec.key.clone(),
        &ui.routing.picker,
        &spec.choices.options,
        |ui: &mut Ui| &mut ui.routing.picker,
    )
    .trigger(trigger)
    .label(spec.name)
    .placement(Placement::BottomEnd)
    .width(PICKER_WIDTH)
    .max_height(PICKER_HEIGHT)
    .current(current.as_deref())
    .search_placeholder(spec.copy.search)
    .search_label(spec.copy.search)
    .empty_message(spec.copy.empty)
    .on_choose(move |ui: &mut Ui, id: &str, _| {
        let target = id
            .parse::<usize>()
            .ok()
            .and_then(|index| targets.get(index))
            .cloned();
        if let Some(target) = target {
            close_picker(ui);
            choose(ui, &target);
        }
    })
    .build(p.k, menus)
}

/// The trigger for a searchable destination field: the chosen value, its
/// kind's glyph, and a chevron.
fn picker_trigger(p: Paint, key: &str, name: &str, glyph: &'static rune::Icon, value: &str) -> El {
    let c = &p.k.c;
    row()
        .key(key)
        .role("button")
        .label(name)
        .a11y_value(value)
        .focusable(true)
        .min_w(0.0)
        .h(26.0)
        .pl(8.0)
        .pr(4.0)
        .gap(6.0)
        .center_y()
        .radius(p.k.radius.sm)
        .fill(c.layer_02)
        .hover(c.hover)
        .press(c.pressed)
        .child(rune::icon(glyph, 14.0).key("kind").color(c.icon_muted))
        .child(
            text(value)
                .key("name")
                .font(value_font(p))
                .color(c.text_base)
                .truncate(),
        )
        .child(
            rune::icon(&oc::CHEVRON_DOWN, 14.0)
                .key("chevron")
                .color(c.icon_muted),
        )
}

/// A saved rule's destination field: a searchable picker while it is open,
/// else the same field with a press that opens it.
fn rule_destination_picker(
    ui: &Ui,
    p: Paint,
    index: usize,
    entry: &RuleEntry,
    menus: &mut Vec<El>,
) -> El {
    let key = format!("rule{index}-to");
    let slot = PickerSlot::Rule(index);
    let (glyph, dest_name) = target_display(ui, &entry.target);
    let trigger = picker_trigger(p, &key, tr("Send to"), glyph, &dest_name);
    let target = entry.target.clone();
    if ui.routing.picker_slot == Some(slot) && ui.routing.picker.is_open() {
        let choices = destination_options(ui, &target);
        let current = choices.id(Some(&target));
        let spec = PickerSpec {
            key,
            name: tr("Send to"),
            copy: PickerCopy {
                search: tr("Search destinations"),
                empty: tr("No destinations match"),
            },
            choices: &choices,
        };
        let kind = entry.kind;
        let rule_key = entry.key.clone();
        return searchable_picker(
            ui,
            p,
            &spec,
            trigger,
            current,
            move |ui: &mut Ui, target: &str| {
                update_rule_target(ui, kind, rule_key.clone(), target.to_owned());
            },
            menus,
        );
    }
    trigger.on_press(move |ui: &mut Ui| {
        // The open picker highlights and reveals the chosen row, whose id is
        // its place in the same list, not the target it stands for.
        let current = destination_options(ui, &target).id(Some(&target));
        open_picker(ui, slot, current.as_deref())
    })
}

/// One saved rule's row: icon, match pattern + kind caption, destination
/// picker button, and `✕` remove button.
fn rule_row(ui: &Ui, p: Paint, index: usize, entry: &RuleEntry, menus: &mut Vec<El>) -> El {
    let picker = rule_destination_picker(ui, p, index, entry, menus);
    let rm_kind = entry.kind;
    let rm_key = entry.key.clone();
    row()
        .key(format!("rule{index}"))
        .role("group")
        .label(entry.display.clone())
        .min_h(52.0)
        .pl(METRICS.row_px)
        .pr(8.0)
        .gap(12.0)
        .center_y()
        .child(rule_icon(ui, p, entry, ICON))
        .child(
            col()
                .key("copy")
                .grow(1.0)
                .shrink()
                .gap(1.0)
                .child(
                    text(entry.display.clone())
                        .key("match")
                        .font(p.k.ty.ui)
                        .color(p.text())
                        .truncate(),
                )
                .child(
                    text(entry.caption())
                        .key("kind")
                        .font(p.k.ty.small)
                        .color(p.muted()),
                ),
        )
        .child(picker)
        .child(
            IconButton::new(&oc::CLOSE_SMALL)
                .variant(IconButtonVariant::GhostMuted)
                .control_size(ControlSize::Small)
                .label(tr("Remove rule"))
                .on_press(move |ui: &mut Ui| remove_rule(ui, rm_kind, rm_key.clone()))
                .build(p.k)
                .key("remove"),
        )
}

/// A field whose choices open in a searchable popover, for the `New rule`
/// form: the chosen value and a chevron, opening the sheet's one combobox.
fn picker_field(
    ui: &Ui,
    p: Paint,
    spec: &PickerSpec,
    slot: PickerSlot,
    selection: PickerSelection,
    choose: impl Fn(&mut Ui, &str) + 'static,
    menus: &mut Vec<El>,
) -> El {
    let open = ui.routing.picker_slot == Some(slot) && ui.routing.picker.is_open();
    let label = spec.choices.label(selection.value, selection.placeholder);
    let current = spec.choices.id(selection.value);
    let trigger = Select::new::<&str>(format!("{}-field", spec.key), &[])
        .appearance(SelectAppearance::Inline)
        .current(Some(&label))
        .open(open)
        .trigger(p.k)
        .label(spec.name)
        .a11y_value(&label)
        .mr(-8.0);
    if open {
        return searchable_picker(ui, p, spec, trigger, current, choose, menus);
    }
    trigger.on_press(move |ui: &mut Ui| open_picker(ui, slot, current.as_deref()))
}

fn titled(key: &str, p: Paint, title: &str, body: El) -> El {
    col()
        .key(key)
        .gap(METRICS.label_gap)
        .child(p.section_label(title).mx(METRICS.row_px))
        .child(body)
}

/// Prepares the `New rule` form with sensible defaults from loaded sessions
/// and apps.
fn begin_add(ui: &mut Ui) {
    close_picker(ui);
    ui.routing.adding = true;
    ui.routing.kind = 0;
    ui.routing.prefix = TextEdit::default();
    ui.routing.selected_app = eligible_apps(ui).first().map(|(id, _)| id.clone());
    ui.routing.to_kind = if ui.routing.sessions.is_empty() { 1 } else { 0 };
    ui.routing.selected_session = ui.routing.sessions.first().map(|d| d.session.clone());
    let folders = project_folders(ui);
    ui.routing.selected_folder = folders.first().map(|(f, _)| f.clone());
    ui.routing.use_custom_folder = folders.is_empty();
    ui.routing.custom_target = TextEdit::default();
    ui.routing.error = None;
}

/// Validates and persists the `New rule` form into `settings.capture.routing`.
fn save_new_rule(ui: &mut Ui) {
    let kind = match ui.routing.kind {
        0 => RuleKind::Site,
        1 => RuleKind::Terminal,
        _ => RuleKind::App,
    };
    let key = match kind {
        RuleKind::App => ui
            .routing
            .selected_app
            .clone()
            .filter(|id| !id.trim().is_empty())
            .unwrap_or_else(|| ui.routing.prefix.text.trim().to_owned()),
        RuleKind::Site | RuleKind::Terminal => ui.routing.prefix.text.trim().to_owned(),
    };
    let target = if ui.routing.to_kind == 0 {
        ui.routing
            .selected_session
            .clone()
            .filter(|id| !id.trim().is_empty())
            .unwrap_or_else(|| ui.routing.custom_target.text.trim().to_owned())
    } else if ui.routing.use_custom_folder {
        ui.routing.custom_target.text.trim().to_owned()
    } else {
        ui.routing
            .selected_folder
            .clone()
            .unwrap_or_else(|| ui.routing.custom_target.text.trim().to_owned())
    };
    let current = ui.settings.capture.routing.config().clone();
    match current.with_rule(kind, &key, &target) {
        Ok(next) => {
            close_picker(ui);
            ui.routing.error = None;
            ui.routing.adding = false;
            ui.update(|settings| {
                settings.capture.routing = next.into();
            });
        }
        Err(error) => {
            ui.routing.error = Some(error.to_string());
        }
    }
}

fn rules_view(ui: &Ui, p: Paint, menus: &mut Vec<El>) -> Vec<El> {
    let mut sections = Vec::new();
    // Show the Jev auto-send toggle ONLY when Jev is available.
    if ui.routing.jev_available {
        sections.push(card(
            p,
            "jev-card",
            vec![toggle_row(
                p,
                "auto-send-jev",
                tr("Auto-send with Jev"),
                tr("When no rule matches, send if Jev is sure. Every send waits 1.5 seconds with Undo."),
                jev_auto_send_on(ui),
                toggle_jev,
            )],
        ));
    }
    let add = Button::new(tr("Add rule"))
        .icon(&oc::PLUS_SMALL)
        .variant(ButtonVariant::Ghost)
        .control_size(ControlSize::Small)
        .on_press(begin_add)
        .build(p.k)
        .key("add-rule")
        .mr(-8.0);
    let saved = entries(ui);
    let rows: Vec<CardRow> = if saved.is_empty() {
        vec![
            note(
                "rules-empty",
                tr("Choose Always… after a send, or add a rule above."),
                p.muted(),
            )
            .into(),
        ]
    } else {
        saved
            .iter()
            .enumerate()
            .map(|(index, entry)| rule_row(ui, p, index, entry, menus).into())
            .collect()
    };
    sections.push(section_with(p, "rules", tr("Rules"), add, rows));
    if !ui.routing.jev_available {
        sections.push(
            note(
                "undo-hold",
                tr("Each send waits 1.5 seconds first, so you can Undo it."),
                p.muted(),
            )
            .mt(-4.0),
        );
    }
    sections
}

fn editor_view(ui: &Ui, p: Paint, menus: &mut Vec<El>) -> Vec<El> {
    let routing = &ui.routing;
    let kind_labels = [tr("Website"), tr("Terminal folder"), tr("App")];
    let apps = eligible_apps(ui);
    let match_row = match routing.kind {
        0 => setting_row(
            p,
            "rule-match",
            tr("Address"),
            Some(tr("This page and pages under it, or a whole website")),
            TextInput::new(&routing.prefix)
                .placeholder("example.com/path/")
                .width(Some(FIELD_WIDTH))
                .on_edit(|ui: &mut Ui| &mut ui.routing.prefix)
                .build(p.k)
                .key("rule-prefix"),
        ),
        1 => setting_row(
            p,
            "rule-match",
            tr("Folder"),
            Some(tr("A terminal working in this folder or below it")),
            TextInput::new(&routing.prefix)
                .placeholder("~/code/project")
                .width(Some(FIELD_WIDTH))
                .on_edit(|ui: &mut Ui| &mut ui.routing.prefix)
                .build(p.k)
                .key("rule-prefix"),
        ),
        _ => {
            let control = if !apps.is_empty() {
                let mut choices = PickerChoices::new();
                for (id, name) in &apps {
                    choices.push(name.clone(), String::new(), id.clone());
                }
                picker_field(
                    ui,
                    p,
                    &PickerSpec {
                        key: "rule-app-picker".to_owned(),
                        name: tr("App"),
                        copy: PickerCopy {
                            search: tr("Search applications"),
                            empty: tr("No applications match"),
                        },
                        choices: &choices,
                    },
                    PickerSlot::AddApp,
                    PickerSelection {
                        value: routing.selected_app.as_deref(),
                        placeholder: tr("Choose an app"),
                    },
                    |ui: &mut Ui, id: &str| ui.routing.selected_app = Some(id.to_owned()),
                    menus,
                )
            } else {
                TextInput::new(&routing.prefix)
                    .placeholder("com.example.app")
                    .width(Some(FIELD_WIDTH))
                    .on_edit(|ui: &mut Ui| &mut ui.routing.prefix)
                    .build(p.k)
                    .key("rule-prefix")
            };
            setting_row(
                p,
                "rule-match",
                tr("App"),
                Some(tr("Any window of this app")),
                control,
            )
        }
    };
    let matching = vec![
        setting_row(
            p,
            "rule-kind",
            tr("Kind"),
            None,
            segmented(
                p,
                "rule-kind-control",
                tr("Kind"),
                &kind_labels,
                routing.kind,
                |ui, index| {
                    close_picker(ui);
                    ui.routing.kind = index;
                    ui.routing.error = None;
                    if index == 2 && ui.routing.selected_app.is_none() {
                        ui.routing.selected_app =
                            eligible_apps(ui).first().map(|(id, _)| id.clone());
                    }
                },
            ),
        ),
        match_row,
    ];
    let folders = project_folders(ui);
    let (target_title, target_hint, target_control) = if routing.to_kind == 0 {
        let control = if !routing.sessions.is_empty() {
            let mut choices = PickerChoices::new();
            for dest in &routing.sessions {
                choices.push(
                    dest.name.clone(),
                    session_detail(dest),
                    dest.session.clone(),
                );
            }
            picker_field(
                ui,
                p,
                &PickerSpec {
                    key: "rule-target".to_owned(),
                    name: tr("Destination"),
                    copy: PickerCopy {
                        search: tr("Search sessions"),
                        empty: tr("No sessions match"),
                    },
                    choices: &choices,
                },
                PickerSlot::AddSession,
                PickerSelection {
                    value: routing.selected_session.as_deref(),
                    placeholder: tr("Choose a session"),
                },
                |ui: &mut Ui, id: &str| ui.routing.selected_session = Some(id.to_owned()),
                menus,
            )
        } else {
            TextInput::new(&routing.custom_target)
                .placeholder("ses_…")
                .width(Some(FIELD_WIDTH))
                .on_edit(|ui: &mut Ui| &mut ui.routing.custom_target)
                .build(p.k)
                .key("rule-target-input")
        };
        (
            tr("Session"),
            tr("Even after newer sessions start"),
            control,
        )
    } else {
        let control = if !folders.is_empty() && !routing.use_custom_folder {
            let mut choices = PickerChoices::new();
            for (path, name) in &folders {
                choices.push(name.clone(), path.clone(), path.clone());
            }
            choices.push(tr("Other folder…"), String::new(), String::new());
            picker_field(
                ui,
                p,
                &PickerSpec {
                    key: "rule-target".to_owned(),
                    name: tr("Destination"),
                    copy: PickerCopy {
                        search: tr("Search projects"),
                        empty: tr("No projects match"),
                    },
                    choices: &choices,
                },
                PickerSlot::AddFolder,
                PickerSelection {
                    value: routing.selected_folder.as_deref(),
                    placeholder: tr("Choose a project"),
                },
                |ui: &mut Ui, target: &str| {
                    if target.is_empty() {
                        ui.routing.use_custom_folder = true;
                    } else {
                        ui.routing.selected_folder = Some(target.to_owned());
                        ui.routing.use_custom_folder = false;
                    }
                },
                menus,
            )
        } else {
            TextInput::new(&routing.custom_target)
                .placeholder("~/code/project")
                .width(Some(FIELD_WIDTH))
                .on_edit(|ui: &mut Ui| &mut ui.routing.custom_target)
                .build(p.k)
                .key("rule-target-input")
        };
        (tr("Project"), tr("Its newest session"), control)
    };
    let sending = vec![
        setting_row(
            p,
            "rule-to-kind",
            tr("Send to"),
            None,
            segmented(
                p,
                "rule-to-kind-control",
                tr("Send to"),
                &[tr("Specific session"), tr("Project folder")],
                routing.to_kind,
                |ui, index| {
                    close_picker(ui);
                    ui.routing.to_kind = index;
                    ui.routing.use_custom_folder = index == 1 && project_folders(ui).is_empty();
                    ui.routing.error = None;
                },
            ),
        ),
        setting_row(
            p,
            "rule-target-row",
            target_title,
            Some(target_hint),
            target_control,
        ),
    ];
    let mut body = vec![
        titled("match", p, tr("Match"), card(p, "card", matching)),
        titled(
            "destination",
            p,
            tr("Destination"),
            card(p, "card", sending),
        ),
    ];
    if let Some(error) = &routing.error {
        body.push(note("rule-error", error, p.danger()).mt(-4.0));
    }
    body
}

/// The sheet's scrim and panel via `modal_sheet`, plus any open dropdown menu.
pub(crate) fn modal(ui: &Ui, p: Paint) -> Vec<El> {
    let mut menus = Vec::new();
    let adding = ui.routing.adding;
    let (title, body) = if adding {
        (tr("New rule"), editor_view(ui, p, &mut menus))
    } else {
        (tr("Auto-send rules"), rules_view(ui, p, &mut menus))
    };
    let footer = if adding {
        vec![
            button(
                p,
                "cancel-rule",
                tr("Cancel"),
                ButtonKind::Secondary,
                |ui: &mut Ui, _| {
                    close_picker(ui);
                    ui.routing.adding = false;
                    ui.routing.error = None;
                },
            ),
            button(
                p,
                "save-rule",
                tr("Save rule"),
                ButtonKind::Primary,
                |ui: &mut Ui, _| save_new_rule(ui),
            )
            .default_button(),
        ]
    } else {
        vec![
            button(
                p,
                "close-routing",
                tr("Done"),
                ButtonKind::Secondary,
                |ui: &mut Ui, _| close(ui),
            )
            .default_button(),
        ]
    };
    let body_key = if adding {
        "routing-editor-body"
    } else {
        "routing-rules-body"
    };
    let panel = modal_panel(
        p,
        "routing-sheet",
        title,
        ModalWidth::Medium,
        vec![modal_scroll_body(p, body_key, body)],
        footer,
    );
    let mut layers = Vec::from(modal_sheet(p, "routing", panel, close));
    layers.extend(menus);
    layers
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rune_ui::scenes::mac_fixture;

    #[test]
    fn jev_toggle_is_conditional_and_switches_between_confident_and_rules() {
        let mut ui = mac_fixture();
        ui.routing.jev_available = false;
        let p = Paint::new(true, 2.0);
        let mut menus = Vec::new();
        let sections = rules_view(&ui, p, &mut menus);
        assert_eq!(sections.len(), 2, "rules + undo hold note without Jev card");

        ui.routing.jev_available = true;
        let sections = rules_view(&ui, p, &mut menus);
        assert_eq!(sections.len(), 2, "Jev card + rules without redundant note");

        assert!(!jev_auto_send_on(&ui));
        toggle_jev(&mut ui);
        let cfg = ui.settings.capture.routing.config();
        assert_eq!(cfg.auto_send, AutoSend::Confident);
        assert!(cfg.jev_routing && cfg.smart_routing);

        toggle_jev(&mut ui);
        let cfg = ui.settings.capture.routing.config();
        assert_eq!(cfg.auto_send, AutoSend::Rules);
        assert!(!cfg.jev_routing, "Jev is turned off, not just auto-send");
        assert!(cfg.smart_routing, "weighing evidence stays a local choice");
        assert!(!jev_auto_send_on(&ui));
    }

    #[test]
    fn adding_updating_and_removing_site_terminal_and_app_rules_persists() {
        let mut ui = mac_fixture();
        // Add a website subpath rule.
        begin_add(&mut ui);
        ui.routing.kind = 0;
        ui.routing.prefix = TextEdit::new("demo.example.com/docs/");
        ui.routing.to_kind = 0;
        ui.routing.selected_session = Some("ses_acme".into());
        save_new_rule(&mut ui);
        assert!(!ui.routing.adding);
        assert_eq!(
            ui.settings
                .capture
                .routing
                .config()
                .sites
                .get("demo.example.com/docs/")
                .map(String::as_str),
            Some("ses_acme")
        );

        // Add a terminal folder rule targeting a project folder.
        begin_add(&mut ui);
        ui.routing.kind = 1;
        ui.routing.prefix = TextEdit::new("~/code/acme-web");
        ui.routing.to_kind = 1;
        ui.routing.use_custom_folder = true;
        ui.routing.custom_target = TextEdit::new("~/code/acme-web");
        save_new_rule(&mut ui);
        assert_eq!(
            ui.settings
                .capture
                .routing
                .config()
                .terminals
                .get("~/code/acme-web")
                .map(String::as_str),
            Some("~/code/acme-web")
        );

        // Any app can be ruled explicitly, a browser included.
        begin_add(&mut ui);
        ui.routing.kind = 2;
        ui.routing.selected_app = Some("com.apple.Safari".into());
        ui.routing.to_kind = 0;
        ui.routing.selected_session = Some("ses_acme".into());
        save_new_rule(&mut ui);
        assert!(!ui.routing.adding);
        assert_eq!(
            ui.settings
                .capture
                .routing
                .config()
                .apps
                .get("com.apple.Safari")
                .map(String::as_str),
            Some("ses_acme")
        );

        // A key that isn't a bundle ID is still refused.
        begin_add(&mut ui);
        ui.routing.kind = 2;
        ui.routing.selected_app = None;
        ui.routing.prefix = TextEdit::new("not a bundle id");
        ui.routing.to_kind = 0;
        ui.routing.selected_session = Some("ses_acme".into());
        save_new_rule(&mut ui);
        assert!(ui.routing.adding);
        assert!(
            ui.routing.error.is_some(),
            "a key with spaces isn't a bundle ID"
        );

        // Kit's own app succeeds too, as does OpenCode (Rune).
        begin_add(&mut ui);
        ui.routing.kind = 2;
        ui.routing.selected_app = Some("anomaly.opencode-rune".into());
        ui.routing.to_kind = 0;
        ui.routing.selected_session = Some("ses_acme".into());
        save_new_rule(&mut ui);
        assert!(!ui.routing.adding);
        assert_eq!(
            ui.settings
                .capture
                .routing
                .config()
                .apps
                .get("anomaly.opencode-rune")
                .map(String::as_str),
            Some("ses_acme")
        );
        begin_add(&mut ui);
        ui.routing.kind = 2;
        ui.routing.selected_app = Some("anomaly.hex".into());
        ui.routing.to_kind = 0;
        ui.routing.selected_session = Some("ses_acme".into());
        save_new_rule(&mut ui);
        assert!(!ui.routing.adding);
        assert_eq!(
            ui.settings
                .capture
                .routing
                .config()
                .apps
                .get("anomaly.hex")
                .map(String::as_str),
            Some("ses_acme")
        );

        // Update destination and then remove rules.
        update_rule_target(
            &mut ui,
            RuleKind::Site,
            "demo.example.com/docs/".into(),
            "ses_seer".into(),
        );
        assert_eq!(
            ui.settings
                .capture
                .routing
                .config()
                .sites
                .get("demo.example.com/docs/")
                .map(String::as_str),
            Some("ses_seer")
        );
        remove_rule(&mut ui, RuleKind::Site, "demo.example.com/docs/".into());
        assert!(
            !ui.settings
                .capture
                .routing
                .config()
                .sites
                .contains_key("demo.example.com/docs/")
        );
        remove_rule(&mut ui, RuleKind::Terminal, "~/code/acme-web".into());
        assert!(ui.settings.capture.routing.config().terminals.is_empty());
        remove_rule(&mut ui, RuleKind::App, "anomaly.hex".into());
        remove_rule(&mut ui, RuleKind::App, "anomaly.opencode-rune".into());
        remove_rule(&mut ui, RuleKind::App, "com.apple.Safari".into());
        assert!(ui.settings.capture.routing.config().apps.is_empty());
    }

    fn headless(ui: Ui, size: (f32, f32)) -> rune::Runtime<Ui> {
        let env = rune::Env {
            system_dark: true,
            scale: 2.0,
        };
        let text =
            rune::text::TextSystem::new(rune_theme_opencode::FONTS, rune_theme_opencode::FAMILIES);
        let mut rt = crate::rune_ui::offscreen::runtime(ui, crate::rune_ui::view, size, env, text);
        rt.poll = Some(crate::rune_ui::poll);
        rt.on_key = Some(crate::rune_ui::on_key);
        rt.settle_all();
        rt.frame(0.0);
        rt
    }

    fn settle_rt(rt: &mut rune::Runtime<Ui>) {
        for _ in 0..90 {
            rt.frame(1.0 / 30.0);
        }
        rt.settle_all();
        rt.frame(0.0);
    }

    fn rect_of(rt: &rune::Runtime<Ui>, key: &str) -> [f32; 4] {
        rt.presented(key)
            .map(|(rect, _)| rect)
            .or_else(|| {
                rt.elements()
                    .into_iter()
                    .find(|e| e.key.as_deref() == Some(key) || e.path.ends_with(key))
                    .map(|e| e.rect)
            })
            .unwrap_or_else(|| panic!("no element {key}"))
    }

    #[test]
    fn routing_rules_modal_hugs_short_list_and_scrolls_long_list_in_compact_window() {
        use crate::rune_ui::controls::MODAL;

        // Short list (4 fixture rules) in a normal window hugs its content.
        let mut short_ui = mac_fixture();
        fixture(&mut short_ui, true, false);
        let short_rt = headless(short_ui, (980.0, 860.0));
        let short_dialog = rect_of(&short_rt, "routing-sheet");
        assert!(
            short_dialog[1] >= MODAL.margin - 0.5
                && short_dialog[1] + short_dialog[3] <= 860.0 - MODAL.margin + 0.5,
            "short dialog fits: {short_dialog:?}"
        );
        assert!(
            short_dialog[3] < 860.0 - 2.0 * MODAL.margin - 100.0,
            "short dialog hugs content instead of stretching: {short_dialog:?}"
        );
        let short_vp = rect_of(&short_rt, "routing-rules-body");
        let short_content = rect_of(&short_rt, "routing-rules-body/body-content");
        assert!(
            short_content[3] <= short_vp[3] + 0.5,
            "short dialog does not overflow: content {short_content:?} in {short_vp:?}"
        );

        // Long list (20 rules) in a compact window fits, pins title & footer,
        // scrolls to the last rule, and anchors its destination menu in view.
        let win_h = 620.0;
        let mut long_ui = mac_fixture();
        fixture(&mut long_ui, true, false);
        long_ui.settings.capture.routing.update(|config| {
            config.sites.clear();
            config.terminals.clear();
            config.apps.clear();
            for i in 0..20 {
                config
                    .sites
                    .insert(format!("site-{i:02}.example.com"), "ses_acme".into());
            }
        });
        let mut rt = headless(long_ui, (980.0, win_h));
        let dialog = rect_of(&rt, "routing-sheet");
        assert!(
            dialog[1] >= MODAL.margin - 0.5 && dialog[1] + dialog[3] <= win_h - MODAL.margin + 0.5,
            "long dialog stays inside window margins: {dialog:?}"
        );
        let title_before = rect_of(&rt, "routing-sheet/title");
        let done_before = rect_of(&rt, "close-routing");
        assert!(
            title_before[1] >= dialog[1] && title_before[1] + title_before[3] <= win_h,
            "title stays visible: {title_before:?} in {dialog:?}"
        );
        assert!(
            done_before[1] >= dialog[1] && done_before[1] + done_before[3] <= dialog[1] + dialog[3],
            "Done button stays inside dialog: {done_before:?} in {dialog:?}"
        );
        let jev_card = rect_of(&rt, "jev-card");
        let vp = rect_of(&rt, "routing-rules-body");
        assert!(
            jev_card[1] >= vp[1] && jev_card[1] + jev_card[3] <= vp[1] + vp[3],
            "Auto-send with Jev card starts visible: {jev_card:?} in {vp:?}"
        );
        let content = rect_of(&rt, "routing-rules-body/body-content");
        assert!(
            content[3] > vp[3],
            "20 rules overflow the body viewport so scrolling activates: {content:?} vs {vp:?}"
        );
        assert!(
            vp[1] + vp[3] <= done_before[1],
            "scroll viewport ends above Done button: {vp:?} vs {done_before:?}"
        );

        // Wheel scroll until the last rule sits cleanly inside the viewport.
        let mut last = rect_of(&rt, "rule19");
        assert!(
            last[1] + last[3] > vp[1] + vp[3],
            "rule19 starts below the viewport: {last:?} vs {vp:?}"
        );
        for _ in 0..200 {
            if last[1] >= vp[1] && last[1] + last[3] <= vp[1] + vp[3] {
                break;
            }
            rt.wheel(vp[0] + vp[2] / 2.0, vp[1] + vp[3] / 2.0, -30.0);
            rt.frame(1.0 / 60.0);
            last = rect_of(&rt, "rule19");
        }
        assert!(
            last[1] >= vp[1] && last[1] + last[3] <= vp[1] + vp[3],
            "scrolling reveals rule19 inside viewport: {last:?} in {vp:?}"
        );
        // Title and footer remained pinned at the exact same positions.
        assert_eq!(rect_of(&rt, "routing-sheet/title"), title_before);
        assert_eq!(rect_of(&rt, "close-routing"), done_before);

        // Open rule19's destination picker after scrolling: its search opens
        // focused, the popover stays inside the window and no wider than the
        // picker, and choosing a row updates the rule.
        let trigger = rect_of(&rt, "rule19-to");
        assert!(
            trigger[1] >= vp[1] && trigger[1] + trigger[3] <= vp[1] + vp[3],
            "rule19 trigger is visible: {trigger:?} in {vp:?}"
        );
        press(&mut rt, "rule19-to");
        assert!(rt.state.routing.picker.is_open());
        assert!(rt.state.routing.picker.search().focused);
        assert_eq!(rt.state.routing.picker_slot, Some(PickerSlot::Rule(19)));
        let content = rect_of(&rt, "rule19-to-content");
        assert!(
            content[1] >= 0.0 && content[1] + content[3] <= win_h,
            "open picker stays inside window bounds: {content:?}"
        );
        assert!(
            content[2] <= PICKER_WIDTH + 0.5,
            "open picker keeps its width whatever the rows say: {content:?}"
        );
        let touches_below = (content[1] - (trigger[1] + trigger[3])).abs() <= 16.0;
        let touches_above = (trigger[1] - (content[1] + content[3])).abs() <= 16.0;
        assert!(
            touches_below || touches_above,
            "open picker anchors to scrolled trigger: picker {content:?}, trigger {trigger:?}"
        );
        // Choose SEER (the second session row).
        press(&mut rt, "rule19-to-option-1");
        assert_eq!(
            rt.state
                .settings
                .capture
                .routing
                .config()
                .sites
                .get("site-19.example.com")
                .map(String::as_str),
            Some("ses_seer")
        );
    }

    #[test]
    fn an_offline_target_keeps_its_row_and_every_id_matches_its_index() {
        let mut ui = mac_fixture();
        fixture(&mut ui, false, false);
        let entry = RuleEntry {
            kind: RuleKind::Site,
            key: "demo.example.com/old/".into(),
            display: "demo.example.com/old/".into(),
            subpath: true,
            target: "ses_gone".into(),
        };
        let choices = destination_options(&ui, &entry.target);
        assert!(
            choices.targets.len() > 1,
            "sessions and folders follow the kept target"
        );
        assert_eq!(choices.id(Some("ses_gone")).as_deref(), Some("0"));
        for (index, option) in choices.options.iter().enumerate() {
            assert_eq!(option.id, index.to_string(), "row ids follow the insertion");
        }
    }

    fn press(rt: &mut rune::Runtime<Ui>, key: &str) {
        let rect = rect_of(rt, key);
        let (x, y) = (rect[0] + rect[2] / 2.0, rect[1] + rect[3] / 2.0);
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        settle_rt(rt);
    }

    fn key(rt: &mut rune::Runtime<Ui>, key: rune::Key, mods: rune::Mods) {
        rt.key(rune::KeyEvent { key, mods });
        rt.frame(0.0);
    }

    #[test]
    fn rule_destination_picker_focuses_search_and_filters_names_and_folders() {
        let mut ui = mac_fixture();
        fixture(&mut ui, true, false);
        let mut rt = headless(ui, (980.0, 860.0));
        press(&mut rt, "rule0-to");
        assert!(rt.state.routing.picker.is_open());
        assert!(
            rt.state.routing.picker.search().focused,
            "the picker opens with its search focused"
        );

        // A session title filters the rows.
        key(
            &mut rt,
            rune::Key::Text("seer".into()),
            rune::Mods::default(),
        );
        assert!(
            rt.elements()
                .iter()
                .any(|e| e.key.as_deref() == Some("rule0-to-option-1")),
            "SEER survives the filter"
        );
        assert!(
            !rt.elements()
                .iter()
                .any(|e| e.key.as_deref() == Some("rule0-to-option-0")),
            "ACME is filtered out"
        );

        // A project folder's directory name filters them too.
        key(&mut rt, rune::Key::Escape, rune::Mods::default());
        assert!(!rt.state.routing.picker.is_open());
        press(&mut rt, "rule0-to");
        key(
            &mut rt,
            rune::Key::Text("acme-api".into()),
            rune::Mods::default(),
        );
        assert!(
            rt.elements()
                .iter()
                .any(|e| e.key.as_deref() == Some("rule0-to-option-1")),
            "SEER matches by its project folder"
        );
        assert!(
            !rt.elements()
                .iter()
                .any(|e| e.key.as_deref() == Some("rule0-to-option-0")),
            "ACME's folder does not match"
        );

        // Another row opens a fresh picker on an empty query.
        key(&mut rt, rune::Key::Escape, rune::Mods::default());
        press(&mut rt, "rule1-to");
        assert_eq!(rt.state.routing.picker_slot, Some(PickerSlot::Rule(1)));
        assert!(
            rt.state.routing.picker.search().text.is_empty(),
            "each picker opens on an empty query"
        );
    }

    #[test]
    fn new_rule_form_session_picker_searches() {
        let mut ui = mac_fixture();
        fixture(&mut ui, true, true);
        let mut rt = headless(ui, (980.0, 900.0));
        press(&mut rt, "rule-target-field-trigger");
        assert_eq!(rt.state.routing.picker_slot, Some(PickerSlot::AddSession));
        assert!(rt.state.routing.picker.search().focused);
        key(
            &mut rt,
            rune::Key::Text("home".into()),
            rune::Mods::default(),
        );
        assert!(
            rt.elements()
                .iter()
                .any(|e| e.key.as_deref() == Some("rule-target-option-2")),
            "HOME survives the filter"
        );
        assert!(
            !rt.elements()
                .iter()
                .any(|e| e.key.as_deref() == Some("rule-target-option-0")),
            "ACME is filtered out"
        );
    }

    #[test]
    fn a_rules_picker_opens_on_its_chosen_row() {
        let mut ui = mac_fixture();
        fixture(&mut ui, true, false);
        ui.settings.capture.routing.update(|config| {
            config
                .sites
                .insert("demo.example.com/docs/".into(), "ses_seer".into());
        });
        let mut rt = headless(ui, (980.0, 860.0));
        press(&mut rt, "rule0-to");
        assert!(rt.state.routing.picker.is_open());
        assert_eq!(
            rt.state.routing.picker.active(),
            Some("1"),
            "the open picker highlights the rule's chosen row"
        );
    }

    #[test]
    fn removing_a_rule_closes_its_picker_and_adopts_pending_sessions() {
        let mut ui = mac_fixture();
        fixture(&mut ui, false, false);
        open_picker(&mut ui, PickerSlot::Rule(0), Some("0"));
        ui.routing.pending_sessions = Some(vec![RouteDest {
            session: "ses_new".into(),
            name: "NEW".into(),
            why: String::new(),
            directory: None,
        }]);
        remove_rule(&mut ui, RuleKind::Site, "demo.example.com/docs/".into());
        assert!(!ui.routing.picker.is_open());
        assert_eq!(ui.routing.picker_slot, None);
        assert!(ui.routing.pending_sessions.is_none());
        assert_eq!(ui.routing.sessions.len(), 1, "the probe's list lands");
    }

    #[test]
    fn probe_updates_wait_for_the_open_picker_to_close() {
        let mut ui = mac_fixture();
        fixture(&mut ui, false, false);
        let before = ui.routing.sessions.clone();
        open_picker(&mut ui, PickerSlot::Rule(0), Some("ses_acme"));
        let (sender, receiver) = std::sync::mpsc::sync_channel(1);
        sender
            .send(ProbeResult {
                jev_available: true,
                sessions: vec![RouteDest {
                    session: "ses_new".into(),
                    name: "NEW".into(),
                    why: String::new(),
                    directory: None,
                }],
            })
            .unwrap();
        ui.routing.loader = Some(receiver);
        poll(&mut ui, 0.0, false);
        assert_eq!(ui.routing.sessions, before, "rows stay put while open");
        assert!(ui.routing.pending_sessions.is_some());

        assert!(close_picker(&mut ui));
        assert_eq!(ui.routing.sessions.len(), 1, "adopted once closed");
        assert_eq!(ui.routing.sessions[0].session, "ses_new");
        assert!(ui.routing.pending_sessions.is_none());
    }

    #[test]
    fn escape_closes_the_picker_before_the_sheet() {
        let mut ui = mac_fixture();
        fixture(&mut ui, true, false);
        let mut rt = headless(ui, (980.0, 860.0));
        press(&mut rt, "rule0-to");
        assert!(rt.state.routing.picker.is_open());

        key(&mut rt, rune::Key::Escape, rune::Mods::default());
        settle_rt(&mut rt);
        assert!(
            !rt.state.routing.picker.is_open(),
            "the picker closes first"
        );
        assert_eq!(
            rt.state.modal,
            Some(Modal::RoutingRules),
            "the sheet stays open"
        );

        key(&mut rt, rune::Key::Escape, rune::Mods::default());
        settle_rt(&mut rt);
        assert_eq!(rt.state.modal, None, "a second Escape closes the sheet");
    }

    #[test]
    fn choosing_a_filtered_session_updates_the_rule_target() {
        let mut ui = mac_fixture();
        fixture(&mut ui, true, false);
        let mut rt = headless(ui, (980.0, 860.0));
        press(&mut rt, "rule0-to");
        key(
            &mut rt,
            rune::Key::Text("seer".into()),
            rune::Mods::default(),
        );
        press(&mut rt, "rule0-to-option-1");
        assert!(!rt.state.routing.picker.is_open());
        assert_eq!(rt.state.routing.picker_slot, None);
        assert_eq!(
            rt.state
                .settings
                .capture
                .routing
                .config()
                .sites
                .get("demo.example.com/docs/")
                .map(String::as_str),
            Some("ses_seer")
        );
    }
}
