//! Settings controls on `rune-kit`, themed with OpenCode's design language
//! (`rune-theme-opencode`): the card, row, switch, segmented control,
//! select-style menus, buttons, keycaps, and note. Colours,
//! type, radii, elevation, and motion come from the kit's tokens.

mod keycaps;
mod landing;
mod modal;
mod rows_v2;

pub(super) use keycaps::*;
pub(in crate::rune_ui) use landing::SETTING_ROW;
use landing::landing_shade;
pub(super) use modal::*;
pub(super) use rows_v2::{
    VIEW_TITLE, key_paint, page, page_edge, panel_surface, section_stack, settings_paint,
};
use rows_v2::{described_copy, label_gap};

use rune::{
    Color, Cursor, El, LoopSpec, SpringPair, TextStyle, Transition, Tx, col, el, row, text,
};
use rune_kit::{
    Button, ButtonVariant, ControlSize, Kit, Menu, MenuItem, Placement, SegmentedControl, Select,
    SelectAppearance, Switch,
};

use super::Ui;

/// Row descriptions and secondary copy.
pub(super) const DESCRIPTION: TextStyle = TextStyle::new(12.0, 440.0).lh(16.0);
/// Pane, setup and sheet titles, and headline stat numbers.
pub(super) const DISPLAY: TextStyle = TextStyle::new(18.0, 600.0).lh(24.0);
/// A document's title where it leads its own column at full width: a
/// meeting's name over its summary and transcript. Above [`DISPLAY`], and
/// tracked in a touch as large type wants.
pub(super) const HEADLINE: TextStyle = TextStyle::new(22.0, 600.0).lh(28.0).tracking(-0.3);
pub(super) const SELECT_WIDTH: f32 = 220.0;
/// A select whose rows carry a description: wide enough for a full choice
/// name beside the hint under it, which takes whatever is left.
const DESCRIBED_SELECT_WIDTH: f32 = 260.0;
/// The microphone field, wide enough for "System default" and a faint
/// "Studio Display Microphone".
pub(super) const DEVICE_SELECT_WIDTH: f32 = 320.0;
/// Narrower than this, a row moves its control below the copy instead of
/// squeezing the description to a word per line (tiling desktops ignore
/// the window's 860 px minimum width).
const COPY_MIN_WIDTH: f32 = 100.0;

/// The pane title and card edges frame a page. Inside that frame, a
/// section heading starts above the first row's mark; its actions end
/// above the row controls. Sheets use the same two edges.
#[derive(Clone, Copy)]
#[allow(dead_code)]
pub(super) struct Metrics {
    /// The common edge for section labels, row marks and actions.
    pub(super) gutter: f32,
    pub(super) section_gap: f32,
    /// From a section label to its card.
    pub(super) label_gap: f32,
    /// A row's text inset inside its card: from the page's edge to the
    /// gutter.
    pub(super) row_px: f32,
    /// Let a value's hover fill pass its chevron, to put the ink on the rail.
    pub(super) value_bleed: f32,
    /// Extra space below a two-line block: Inter's top bearing is larger.
    pub(super) copy_tail: f32,
    pub(super) row_h: f32,
    pub(super) row_h_described: f32,
    /// Pane header height.
    pub(super) header_h: f32,
    /// The sidebar holds global search, navigation and the update footer.
    pub(super) sidebar_w: f32,
    pub(super) nav_h: f32,
    /// Compact row height (menu rows).
    pub(super) row_h_compact: f32,
    /// Two-line list item height in split panes.
    pub(super) item_h: f32,
    /// Leading row icon size.
    pub(super) icon: f32,
    /// Leading icon column width (icon + gap) in settings rows and list rows.
    pub(super) icon_lead: f32,
    /// Leave the detail this much room to read before growing the list.
    pub(super) reading_w: f32,
    /// Preferred list column width in list + detail panes.
    pub(super) list_w: f32,
    /// Gap between list column and detail card.
    pub(super) split_gap: f32,
    /// Detail card inner padding on all sides.
    pub(super) detail_pad: f32,
    /// Fact label column width in detail views.
    pub(super) fact_label_w: f32,
    /// Centred empty-state and option copy width.
    pub(super) copy_w: f32,
    /// The Meetings setup column: its header, card, and action.
    pub(super) setup_w: f32,
}

pub(super) const METRICS: Metrics = Metrics {
    gutter: 32.0,
    section_gap: 24.0,
    label_gap: 8.0,
    row_px: 16.0,
    value_bleed: 8.0,
    copy_tail: 2.0,
    row_h: 44.0,
    row_h_described: 60.0,
    header_h: 56.0,
    sidebar_w: 200.0,
    nav_h: 32.0,
    row_h_compact: 28.0,
    item_h: 52.0,
    icon: 16.0,
    icon_lead: 28.0,
    reading_w: 320.0,
    list_w: 320.0,
    split_gap: 12.0,
    detail_pad: 24.0,
    fact_label_w: 120.0,
    copy_w: 280.0,
    setup_w: 480.0,
};

/// Standard modal sheet widths. A modal keeps its title, labels, and footer
/// on its rows' text rail: card edge at `gutter - row_px` (16), title, labels,
/// and footer on `gutter` (32).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ModalWidth {
    /// Sounds, Dictation stats.
    Narrow = 460,
    /// Calls, Auto-send rules.
    Medium = 560,
    /// Shortcut mode, Vocabulary.
    Wide = 640,
}

impl ModalWidth {
    pub(super) const fn px(self) -> f32 {
        self as u16 as f32
    }
}

/// Shared vertical rhythm and window clearance for modal sheets.
#[derive(Clone, Copy)]
pub(super) struct Modal {
    pub(super) top: f32,
    pub(super) bottom: f32,
    pub(super) gap: f32,
    pub(super) margin: f32,
}

pub(super) const MODAL: Modal = Modal {
    top: 20.0,
    bottom: 16.0,
    gap: 16.0,
    margin: 24.0,
};

/// Unified capsule geometry shared across overlay surfaces (Meetings, Annotate,
/// and Screenshots). Every nested shape obeys `R_inner = CAPSULE.radius - inset`
/// and lands on a kit radius token (`xl`, `lg`, `md`).
#[derive(Clone, Copy)]
#[allow(dead_code)]
pub(crate) struct Capsule {
    pub(crate) radius: f32,
    pub(crate) window_inset: f32,
    pub(crate) chip_inset: f32,
    pub(crate) row_inset: f32,
    pub(crate) button_inset: f32,
    pub(crate) row_px: f32,
    pub(crate) icon: f32,
    pub(crate) icon_gap: f32,
    pub(crate) header_h: f32,
    pub(crate) row_h: f32,
    pub(crate) row_gap: f32,
    pub(crate) island_h: f32,
    pub(crate) banner_h: f32,
    pub(crate) close: f32,
    pub(crate) panel_w: f32,
}

#[allow(dead_code)]
pub(crate) const CAPSULE: Capsule = Capsule {
    radius: 14.0,
    window_inset: 4.0,
    chip_inset: 4.0,
    row_inset: 6.0,
    // One 6 pt inset for rows, buttons and the ✕ box: every inner shape
    // rounds 8 pt (14 − 6), the capsules' one concentric rule.
    button_inset: 6.0,
    row_px: 10.0,
    icon: 16.0,
    icon_gap: 8.0,
    header_h: 36.0,
    row_h: 32.0,
    row_gap: 2.0,
    island_h: 40.0,
    banner_h: 44.0,
    close: 28.0,
    panel_w: 252.0,
};

#[allow(dead_code)]
impl Capsule {
    pub(crate) const fn inner(self, inset: f32) -> f32 {
        self.radius - inset
    }
    pub(crate) const fn text_rail(self) -> f32 {
        self.row_inset + self.row_px
    }
    pub(crate) const fn icon_spine(self) -> f32 {
        self.text_rail() + self.icon / 2.0
    }
    pub(crate) const fn label_rail(self) -> f32 {
        self.text_rail() + self.icon + self.icon_gap
    }
}

// The concentric radius table, checked at compile time.
const _: () = assert!(CAPSULE.inner(CAPSULE.chip_inset) == 10.0); // radius.xl
const _: () = assert!(CAPSULE.inner(CAPSULE.row_inset) == 8.0); // radius.lg
const _: () = assert!(CAPSULE.inner(CAPSULE.button_inset) == 8.0); // radius.lg
const _: () = assert!(CAPSULE.text_rail() == METRICS.row_px);

impl Metrics {
    /// The page's edge: where the pane title, cards and fields start,
    /// and where the header's actions end.
    pub(super) const fn edge(self) -> f32 {
        self.gutter - self.row_px
    }
}

/// A page of free-standing content with no cards, on the page's edge as
/// the title is.
pub(super) fn bare_page(key: &str) -> El {
    col().key(key).px(METRICS.edge()).gap(METRICS.section_gap)
}

/// Everything a control needs to paint itself.
#[derive(Clone, Copy)]
pub(crate) struct Paint {
    #[cfg(hex_live_knobs)]
    pub(super) tuning: Option<super::knobs::Values>,
    pub(super) k: &'static Kit,
    pub(super) hair: f32,
    /// Labs › New settings window: rows on the Figma rows-v2 rhythm (14 pt
    /// above and below, 4 pt between title and subtitle) on flat groups.
    pub(super) rows_v2: bool,
    /// Whether rows lead with their icon (Labs › New settings window can hide
    /// them).
    pub(super) icons: bool,
    /// Which rows keep their icon, by row key, when only some do (Labs › New
    /// settings layout's Limited icons, on General).
    pub(super) icon_rows: Option<fn(&str) -> bool>,
    /// The row settings search just opened, shaded while it lands.
    pub(super) landing: Option<&'static str>,
    /// The zoomed window viewport in view points, or `(0.0, 0.0)` off-window.
    pub(super) viewport: (f32, f32),
}

impl Paint {
    pub(super) fn new(dark: bool, scale: f32) -> Self {
        Self {
            k: rune_theme_opencode::kit(dark),
            hair: 1.0 / scale,
            #[cfg(hex_live_knobs)]
            tuning: None,
            rows_v2: false,
            icons: true,
            icon_rows: None,
            landing: None,
            viewport: (0.0, 0.0),
        }
    }
    /// The window gives each segment a groove, so a 6 pt track encloses a
    /// 4 pt indicator. On pale groups the off switch also needs an outline.
    pub(super) fn window(dark: bool, scale: f32) -> Self {
        fn window_kit(dark: bool) -> Kit {
            let mut kit = rune_theme_opencode::kit(dark).clone();
            kit.metrics.segmented = Some(rune_kit::SegmentedMetrics {
                inset: kit.radius.md - kit.radius.sm,
                gap: 2.0,
                ..rune_kit::SegmentedMetrics::kit(&kit)
            });
            if !dark {
                kit.metrics.switch_look = Some(rune_kit::SwitchLook {
                    track_border: 1.0,
                    track_border_off: kit.c.icon_muted,
                    ..rune_kit::SwitchLook::kit(&kit)
                });
            }
            kit
        }
        static DARK: std::sync::LazyLock<Kit> = std::sync::LazyLock::new(|| window_kit(true));
        static LIGHT: std::sync::LazyLock<Kit> = std::sync::LazyLock::new(|| window_kit(false));
        Self {
            k: if dark { &DARK } else { &LIGHT },
            hair: 1.0 / scale,
            #[cfg(hex_live_knobs)]
            tuning: None,
            rows_v2: false,
            icons: true,
            icon_rows: None,
            landing: None,
            viewport: (0.0, 0.0),
        }
    }

    /// Shades the row keyed `key` while settings search lands on it.
    pub(super) fn landing(self, key: Option<&'static str>) -> Self {
        Self {
            landing: key,
            ..self
        }
    }

    /// The icon sits on the title's first line even when the explanation wraps.
    pub(super) fn row_icon(self, glyph: &'static rune::Icon) -> El {
        let size = tune!(self, row_icon, METRICS.icon);
        rune::icon(glyph, size)
            .key("icon")
            .mt((self.row_title().line_px() - size) / 2.0)
            .color(self.k.c.icon_muted)
            .a11y_hidden()
    }
    /// Section and kind detail titles.
    pub(super) fn title(self) -> TextStyle {
        self.k.ty.body_medium
    }
    /// Pane, setup and sheet titles, and headline stat numbers.
    #[allow(dead_code)]
    pub(super) fn display(self) -> TextStyle {
        DISPLAY
    }
    /// A row’s value (value button, borderless select).
    pub(super) fn label(self) -> TextStyle {
        self.k.ty.ui_medium.lh(16.0)
    }
    /// Row title and sidebar item.
    #[allow(dead_code)]
    pub(super) fn row_title(self) -> TextStyle {
        self.k.ty.ui
    }
    /// List item title, capsule title, capsule primary row, and button label.
    #[allow(dead_code)]
    pub(super) fn strong(self) -> TextStyle {
        self.k.ty.ui_medium
    }
    /// Selection brings the current name forward; secondary lines stay put.
    pub(super) fn item_title(self, selected: bool) -> TextStyle {
        if selected {
            self.strong()
        } else {
            self.row_title()
        }
    }
    /// Note, detail meta, capsule detail/summary, and empty-state hints.
    #[allow(dead_code)]
    pub(super) fn description(self) -> TextStyle {
        DESCRIPTION
    }
    /// List item meta, sidebar footer, and compact hints.
    #[allow(dead_code)]
    pub(super) fn meta(self) -> TextStyle {
        self.k.ty.small
    }
    /// Timer, elapsed time, and countdown (`ui_medium` with tabular numerals).
    #[allow(dead_code)]
    pub(super) fn clock(self) -> TextStyle {
        self.tabular(self.k.ty.ui_medium)
    }
    /// Applies tabular numerals (`'tnum' 1`) so digits changing in place or
    /// stacked in a column stay aligned.
    #[allow(dead_code)]
    pub(super) fn tabular(self, style: TextStyle) -> TextStyle {
        style.features("'tnum' 1")
    }
    pub(super) fn text(self) -> Color {
        self.k.c.text_base
    }
    pub(super) fn muted(self) -> Color {
        self.k.c.text_muted
    }
    pub(super) fn faint(self) -> Color {
        self.k.c.text_faint
    }
    /// A persistent selection is one step past hover. Use the kit's
    /// translucent pressed tone so that step holds on the sidebar, panel
    /// and popovers alike, including in the light theme.
    pub(super) fn selection(self) -> Color {
        self.k.c.pressed
    }
    pub(super) fn danger(self) -> Color {
        self.k.c.danger.fg
    }
    pub(super) fn success(self) -> Color {
        self.k.c.success.fg
    }
    pub(super) fn warning(self) -> Color {
        self.k.c.warning.fg
    }
    pub(super) fn accent(self) -> Color {
        self.k.c.text_accent
    }
}

/// A row of a [`card`]: always there, or a slot of rows that folds away.
pub(super) enum CardRow {
    Shown(Box<El>),
    /// The slot stays in the card and clips its rows, so they close under
    /// the rows below as those slide up, rather than fading over them, and
    /// the separator above folds with them.
    Folding {
        key: &'static str,
        rows: Vec<CardRow>,
    },
}

impl From<El> for CardRow {
    fn from(row: El) -> Self {
        CardRow::Shown(Box::new(row))
    }
}

/// A [`CardRow::Folding`] slot keyed `key`, open while it holds rows.
pub(super) fn folding<R: Into<CardRow>>(
    key: &'static str,
    rows: impl IntoIterator<Item = R>,
) -> CardRow {
    CardRow::Folding {
        key,
        rows: rows.into_iter().map(Into::into).collect(),
    }
}

/// A titled card of rows with hairline separators between them.
pub(super) fn section(p: Paint, key: &str, title: &str, rows: Vec<impl Into<CardRow>>) -> El {
    section_stack(key, label_gap(p))
        .child(p.section_label(title).mx(p.heading_inset()))
        .child(card(p, "card", rows))
}

/// A section with a control on its label’s line (a status, Add).
pub(super) fn section_with(
    p: Paint,
    key: &str,
    title: &str,
    accessory: El,
    rows: Vec<impl Into<CardRow>>,
) -> El {
    section_stack(key, label_gap(p))
        .child(p.section_header(title, accessory))
        .child(card(p, "card", rows))
}

/// A group of rows with hairline separators.
pub(super) fn card(p: Paint, key: &str, rows: Vec<impl Into<CardRow>>) -> El {
    card_surface(p, key).children(stack(p, rows.into_iter().map(Into::into).collect()))
}

/// Group related settings by tone. Elevation belongs to controls and overlays.
pub(super) fn card_surface(p: Paint, key: &str) -> El {
    let surface = if p.rows_v2 {
        rows_v2::group_surface(p, key)
    } else {
        col()
            .key(key)
            .fill(tune!(p, group_fill, surface, p.k.c.surface_base))
            .radius(tune!(p, group_radius, corner, p.k.radius.lg))
            .border(p.hair, p.k.c.border_muted)
    };
    #[cfg(hex_live_knobs)]
    let surface = surface.data(super::knobs::Part::Group);
    surface
}

/// Each divider spans the card. Only the rows inset their contents.
pub(super) fn stack(p: Paint, rows: Vec<CardRow>) -> Vec<El> {
    let mut children = Vec::new();
    for (index, row) in rows.into_iter().enumerate() {
        match row {
            CardRow::Shown(row) => {
                children.extend((index > 0).then(|| separator(p, format!("sep{}", index - 1))));
                let row = *row;
                #[cfg(hex_live_knobs)]
                let row = match row.key_ref() {
                    Some("tuning") => row.data(super::knobs::Part::Adjustments),
                    _ => row.data(super::knobs::Part::Row),
                };
                children.push(row);
            }
            CardRow::Folding { key, rows } => {
                let lead =
                    (index > 0 && !rows.is_empty()).then(|| separator(p, "sep-above".into()));
                let rows = lead.into_iter().chain(stack(p, rows));
                children.push(
                    col()
                        .key(key)
                        .clip_soft(0.0)
                        .children(rows.map(|row| row.transition(folds()))),
                );
            }
        }
    }
    children
}

/// How a folding slot's rows come and go. The slot's clip does most of the
/// work, so they fade only partway, and leave on a slower spring than the
/// slot closes on, so no sliver of them pops away.
pub(super) fn folds() -> Transition {
    let mut transition = Transition::opacity().springs(SpringPair::new(
        rune::Spring::new(0.3, 0.0),
        rune::Spring::new(0.45, 0.0),
    ));
    transition.insertion.opacity = 0.4;
    transition.removal.opacity = 0.4;
    transition
}

fn separator(p: Paint, key: String) -> El {
    // Labs › New settings window: dividers stop on the rows' text rail.
    let inset = if p.rows_v2 { METRICS.row_px } else { 0.0 };
    el().key(key)
        .h(p.hair)
        .mx(tune!(p, divider, inset))
        .fill(tune!(p, divider_ink, divider_color, p.k.c.border_muted))
        .a11y_hidden()
}

/// A folder as a label for the row that chooses it: a path under the home
/// folder reads from `~` ("~/Pictures/Hex Shots"), else it reads whole.
pub(super) fn folder_label(folder: &std::path::Path) -> String {
    crate::app_paths::home_dir()
        .and_then(|home| {
            folder
                .strip_prefix(home)
                .ok()
                .map(|relative| format!("~/{}", relative.display()))
        })
        .unwrap_or_else(|| folder.display().to_string())
}

/// A setting: title and optional description on the left, its control on
/// the right.
pub(super) fn setting_row(
    p: Paint,
    key: &str,
    title: &str,
    description: Option<&str>,
    control: El,
) -> El {
    described_row(
        p,
        key,
        title,
        description.map(|text| (text.to_string(), p.muted())),
        control,
    )
}

/// A [`setting_row`] whose description has its own colour (errors, progress).
pub(super) fn described_row(
    p: Paint,
    key: &str,
    title: &str,
    description: Option<(String, Color)>,
    control: El,
) -> El {
    let said = description.as_ref().map(|(copy, _)| copy.clone());
    let description = description.map(|(copy, color)| described_copy(p, copy, color));
    described(
        copy_row(p, key, None, title, description, control, false),
        said,
    )
}

/// A row that belongs to the [`icon_row`] above it: its title starts where
/// that row's title does.
pub(super) fn nested(row: El) -> El {
    row.pl(METRICS.row_px + METRICS.icon_lead)
}

/// A numbered instruction or processing step. Explanations wrap under
/// the title, tags stay at the trailing edge.
pub(super) fn step_row(
    p: Paint,
    key: &str,
    number: usize,
    title: &str,
    description: Option<&str>,
    tag: Option<El>,
) -> El {
    use super::lists::{lead_mark, step_badge};
    let copy = col()
        .key("copy")
        .grow(1.0)
        .shrink()
        .gap(2.0)
        .pb(if description.is_some() {
            METRICS.copy_tail
        } else {
            0.0
        })
        .child(
            text(title)
                .key("label")
                .font(p.row_title())
                .color(p.text())
                .wrap()
                .a11y_hidden(),
        )
        .children(description.map(|copy| described_copy(p, copy, p.muted())));
    let step = row()
        .key(key)
        .min_h(if description.is_some() {
            METRICS.row_h_described
        } else {
            METRICS.row_h
        })
        .px(METRICS.row_px)
        .py(8.0)
        .center_y()
        .label(title)
        .child(
            row()
                .key("lead")
                .items_start()
                .grow(1.0)
                .shrink()
                .child(lead_mark(step_badge(p, number)))
                .child(copy),
        )
        .children(tag.map(|tag| tag.ml(12.0)));
    described(step, description.map(str::to_owned))
}

/// `row` with `description` as its accessible description.
fn described(row: El, description: Option<String>) -> El {
    match description {
        Some(description) => row.description(description),
        None => row,
    }
}

/// A [`setting_row`] led by an icon in the icon colour.
pub(super) fn icon_row(
    p: Paint,
    key: &str,
    glyph: &'static rune::Icon,
    title: &str,
    description: Option<&str>,
    control: El,
) -> El {
    icon_row_tagged(p, key, glyph, title, None, description, control)
}

/// An [`icon_row`] with a small tag after its title.
pub(super) fn icon_row_tagged(
    p: Paint,
    key: &str,
    glyph: &'static rune::Icon,
    title: &str,
    tag: Option<El>,
    description: Option<&str>,
    control: El,
) -> El {
    let said = description.map(str::to_owned);
    let description = description.map(|copy| described_copy(p, copy, p.muted()));
    described(
        copy_row_tagged(p, key, Some(glyph), title, tag, description, control, false),
        said,
    )
}

/// An [`icon_row`] whose description has its own colour (errors, progress).
pub(super) fn icon_described_row(
    p: Paint,
    key: &str,
    glyph: &'static rune::Icon,
    title: &str,
    description: Option<(String, Color)>,
    control: El,
) -> El {
    let said = description.as_ref().map(|(copy, _)| copy.clone());
    let description = description.map(|(copy, color)| described_copy(p, copy, color));
    described(
        copy_row(p, key, Some(glyph), title, description, control, false),
        said,
    )
}

/// A [`select`] showing its one choice, disabled: the value as a select
/// draws it, so a fixed choice sits level with the ones beside it.
pub(super) fn fixed_select(p: Paint, key: &str, name: &str, label: &str) -> El {
    Select::new::<&str>(format!("{key}-field"), &[])
        .appearance(SelectAppearance::Inline)
        .current(Some(label))
        .disabled(true)
        .trigger(p.k)
        .key(key)
        .label(name)
        .a11y_value(label)
        .disabled(true)
}

/// A switch an organization holds off (`crate::policy`): shown off and
/// disabled with the managed note; pressing it does nothing.
pub(super) fn managed_row(
    p: Paint,
    key: &str,
    glyph: Option<&'static rune::Icon>,
    title: &str,
) -> El {
    let switch = disabled_row_switch(p);
    let row = match glyph {
        Some(glyph) => icon_row(p, key, glyph, title, Some(super::managed_note()), switch),
        None => setting_row(p, key, title, Some(super::managed_note()), switch),
    };
    row.role("switch").checked(false).disabled(true)
}

/// OpenCode Desktop's compact switch, shared by rows and standalone controls.
pub(super) fn switch(on: bool) -> Switch {
    Switch::new(on).web()
}

pub(super) fn disabled_row_switch(p: Paint) -> El {
    switch(false)
        .disabled(true)
        .build(p.k)
        .key("switch")
        .focusable(false)
        .a11y_hidden()
}

/// A whole-row switch led by an icon.
pub(super) fn icon_toggle_row<'a>(
    p: Paint,
    key: &str,
    glyph: &'static rune::Icon,
    title: &str,
    description: impl Into<Option<&'a str>>,
    on: bool,
    flip: impl Fn(&mut Ui) + 'static,
) -> El {
    pressable_row(
        icon_row(p, key, glyph, title, description.into(), row_switch(p, on)),
        on,
    )
    .on_press(flip)
}

pub(super) fn copy_row(
    p: Paint,
    key: &str,
    glyph: Option<&'static rune::Icon>,
    title: &str,
    description: Option<El>,
    control: El,
    compact: bool,
) -> El {
    copy_row_tagged(p, key, glyph, title, None, description, control, compact)
}

/// A [`copy_row`] with a small tag after its title.
#[allow(clippy::too_many_arguments)]
pub(super) fn copy_row_tagged(
    p: Paint,
    key: &str,
    glyph: Option<&'static rune::Icon>,
    title: &str,
    tag: Option<El>,
    description: Option<El>,
    control: El,
    compact: bool,
) -> El {
    let m = METRICS;
    let described = description.is_some() && !compact;
    let glyph = glyph.filter(|_| p.icons && p.icon_rows.is_none_or(|keeps| keeps(key)));
    let height = if described {
        tune!(
            p,
            described_h,
            if p.rows_v2 { 0.0 } else { m.row_h_described }
        )
    } else {
        tune!(p, row_h, if p.rows_v2 { 0.0 } else { m.row_h })
    };
    let (py, copy_py, copy_gap, tail) = match (p.rows_v2, compact) {
        (_, true) => (4.0, 0.0, 0.0, 0.0),
        (true, false) => rows_v2::ROW_SPACING,
        // The shortcut's 32 pt hit target fits the same 44 pt line as a select.
        (false, false) if described => (8.0, 0.0, 2.0, m.copy_tail),
        (false, false) => (4.0, 0.0, 2.0, 0.0),
    };
    // The row is named by its title, so the title's text stays out of the
    // accessibility tree.
    let title_text = || {
        text(title)
            .key("label")
            .font(tune!(p, row_font, row_type, p.row_title()))
            .color(tune!(p, row_ink, heading_color, p.text()))
            .shrink()
            .min_w(0.0)
            .wrap()
            .a11y_hidden()
    };
    let copy = col()
        .key("copy")
        .w(COPY_MIN_WIDTH)
        .min_w(COPY_MIN_WIDTH)
        .grow(1.0)
        .py(copy_py)
        .gap(if compact {
            copy_gap
        } else {
            tune!(p, row_gap, copy_gap)
        })
        .pb(copy_py + tail)
        .child(match tag {
            None => title_text(),
            Some(tag) => row()
                .key("title")
                .gap(8.0)
                .center_y()
                .child(title_text())
                .child(tag),
        })
        .children(description);
    row()
        .key(key)
        .min_h(height)
        .px(tune!(p, row_px, m.row_px))
        .py(py)
        .gaps(8.0, 24.0)
        .center_y()
        .justify_between()
        .flex_wrap()
        .radius(p.k.radius.md)
        .label(title)
        // Settings search's coverage test finds every setting by this id.
        .test_id(SETTING_ROW)
        .children((p.landing == Some(key)).then(|| landing_shade(p)))
        .child(match glyph {
            None => copy,
            Some(glyph) => {
                let size = tune!(p, row_icon, METRICS.icon);
                let icon_lead = tune!(p, icon_lead, METRICS.icon_lead).max(size);
                let lead = row()
                    .key("lead")
                    .w(COPY_MIN_WIDTH + icon_lead)
                    .min_w(COPY_MIN_WIDTH + icon_lead)
                    .grow(1.0)
                    .gap(icon_lead - size);
                if p.rows_v2 {
                    lead.items_start()
                        .child(rows_v2::row_icon(p, glyph))
                        .child(copy)
                } else {
                    lead.items_start().child(p.row_icon(glyph)).child(copy)
                }
            }
        })
        .child(control)
}

/// The switch of a row that toggles: the row takes focus and presses, and
/// the switch shows its state and the focus ring. The row is the switch
/// assistive technology reads ([`pressable_row`]), so this one stays out of
/// the tree.
pub(super) fn row_switch(p: Paint, on: bool) -> El {
    switch(on)
        .build(p.k)
        .key("switch")
        .focusable(false)
        .a11y_hidden()
}

/// A whole-row switch: the row presses, the switch shows the state.
pub(super) fn toggle_row<'a>(
    p: Paint,
    key: &str,
    title: &str,
    description: impl Into<Option<&'a str>>,
    on: bool,
    flip: impl Fn(&mut Ui) + 'static,
) -> El {
    pressable_row(
        setting_row(p, key, title, description.into(), row_switch(p, on)),
        on,
    )
    .on_press(flip)
}

/// A settings row that toggles when pressed anywhere: a switch, named by
/// its title and on while `on`. Only its switch reacts to the pointer; the
/// row itself never paints a hover or press fill.
pub(super) fn pressable_row(row: El, on: bool) -> El {
    row.role("switch").checked(on).focusable(true)
}

/// A few exclusive choices: equal segments sized for the longest label.
pub(super) fn segmented(
    p: Paint,
    key: &str,
    labels: &[&str],
    selected: usize,
    pick: impl Fn(&mut Ui, usize) + Clone + 'static,
) -> El {
    segmented_tx(p, key, labels, selected, move |ui, index, _| {
        pick(ui, index)
    })
}

/// A [`segmented`] whose pick also gets the transaction, to swap views
/// without animating.
pub(super) fn segmented_tx(
    p: Paint,
    key: &str,
    labels: &[&str],
    selected: usize,
    pick: impl Fn(&mut Ui, usize, &mut Tx) + Clone + 'static,
) -> El {
    let control = SegmentedControl::new(labels, Some(selected))
        .fit()
        .on_pick(pick);
    #[cfg(hex_live_knobs)]
    let control = control
        .build(p.segment_kit().as_ref().unwrap_or(p.k))
        .data(super::knobs::Part::Segmented);
    #[cfg(not(hex_live_knobs))]
    let control = control.build(p.k);
    control.key(key).role("segmented")
}

/// One choice of a [`select`].
pub(super) struct Choice {
    pub(super) label: String,
    /// Faint text after the label on the field and under it in the menu,
    /// such as what a choice resolves to.
    pub(super) detail: Option<String>,
    pub(super) selected: bool,
    pub(super) choose: Box<dyn Fn(&mut Ui)>,
}

/// An action after a select's choices, under a separator, such as Select all:
/// it applies to every choice at once rather than being one of them.
pub(super) struct SelectAction {
    /// Ends the menu item's key: `{select key}-{key}`.
    pub(super) key: &'static str,
    pub(super) label: String,
    pub(super) choose: Box<dyn Fn(&mut Ui)>,
}

/// A select field whose choices open in an anchored menu above the page.
/// Assistive technology reads it as `name` (what it chooses), with `label`,
/// the current choice, as its value.
#[allow(clippy::too_many_arguments)]
pub(super) fn select(
    p: Paint,
    key: &str,
    name: &str,
    label: &str,
    open: bool,
    choices: Vec<Choice>,
    toggle: impl Fn(&mut Ui) + 'static,
    layer: &mut Vec<El>,
) -> El {
    select_sized(
        p,
        key,
        name,
        label,
        None,
        open,
        choices,
        Vec::new(),
        toggle,
        layer,
        SELECT_WIDTH,
    )
}

/// The press that opens a select's menu, telling Rune to reveal the chosen
/// row: a menu shows only six or seven rows of a long list, so a choice
/// further down would open below the edge with its check out of sight.
/// `scope` is the key around that menu's rows, so rows keyed alike
/// elsewhere never answer for it.
pub(super) fn revealing_press(
    open: bool,
    scope: String,
    chosen: Option<String>,
    toggle: impl Fn(&mut Ui) + 'static,
) -> impl Fn(&mut Ui, &mut Tx) + 'static {
    move |ui: &mut Ui, tx: &mut Tx| {
        toggle(ui);
        if !open && let Some(chosen) = chosen.clone() {
            tx.scroll_into_view_in(scope.clone(), chosen);
        }
    }
}

/// A [`select`] `width` points wide, for labels such as device names that
/// would truncate at the usual width. A `detail` follows the field's label
/// in faint text.
#[allow(clippy::too_many_arguments)]
pub(super) fn select_sized(
    p: Paint,
    key: &str,
    name: &str,
    label: &str,
    detail: Option<&str>,
    open: bool,
    choices: Vec<Choice>,
    actions: Vec<SelectAction>,
    toggle: impl Fn(&mut Ui) + 'static,
    layer: &mut Vec<El>,
    width: f32,
) -> El {
    let chosen = choices
        .iter()
        .position(|choice| choice.selected)
        .map(|index| format!("{key}-item{index}"));
    let press = revealing_press(open, format!("{key}-menu"), chosen, toggle);
    let trigger = match detail {
        // The value and a chevron, as every row's choice is drawn; the
        // chevron, not the hover fill, ends on the control rail.
        None => Select::new::<&str>(format!("{key}-field"), &[])
            .appearance(SelectAppearance::Inline)
            .current(Some(label))
            .open(open)
            .trigger(p.k)
            .on_press(press)
            .label(name)
            .a11y_value(label)
            .mr(-METRICS.value_bleed),
        Some(detail) => detailed_field(p, key, label, detail, open, width)
            .label(name)
            .on_press(press),
    };
    // A described row stacks its hint, so the menu needs room for both.
    let menu_width = if choices.iter().any(|choice| choice.detail.is_some()) {
        width.max(DESCRIBED_SELECT_WIDTH)
    } else {
        width
    };
    let mut menu = Menu::new(key)
        .trigger(trigger)
        .placement(Placement::BottomEnd)
        .gutter(4.0)
        .min_width(menu_width)
        .open(open)
        .on_close(|ui: &mut Ui| ui.open = None);
    for choice in choices {
        let mut item = MenuItem::new(choice.label).checked(choice.selected);
        if let Some(detail) = choice.detail {
            // A sentence, not a shortcut: the kit puts it on a second line,
            // so the choice's name keeps the room it needs and only the
            // detail truncates. As a shortcut it would squeeze the name to
            // an ellipsis.
            item = item.description(detail);
        }
        menu = menu.item(item.on_select(move |ui: &mut Ui| (choice.choose)(ui)));
    }
    if !actions.is_empty() {
        menu = menu.separator();
        for action in actions {
            menu = menu.item(
                MenuItem::new(action.label)
                    .key(format!("{key}-{}", action.key))
                    .on_select(move |ui: &mut Ui| (action.choose)(ui)),
            );
        }
    }
    menu.build(p.k, layer)
}

/// The kit's Field select trigger with a faint `detail` after its label,
/// which the kit's `Select` cannot show.
fn detailed_field(p: Paint, key: &str, label: &str, detail: &str, open: bool, width: f32) -> El {
    let c = &p.k.c;
    let chevron = if open {
        p.k.glyph.chevron_up
    } else {
        p.k.glyph.chevron_down
    };
    let mut field = row()
        .key(format!("{key}-field-trigger"))
        .role("combobox")
        .a11y_value(format!("{label}, {detail}"))
        .expanded(open)
        .center_y()
        .focusable(true)
        .focus_ring(1.0, 0.0, c.border_focus)
        .w(width)
        .h(28.0)
        .pr(6.0)
        .gap(8.0)
        .radius(p.k.radius.md)
        .fill(if open {
            source_over(c.hover, c.bg_base)
        } else {
            c.bg_base
        })
        .gradient(p.k.light(0.02), p.k.light(0.0))
        .child(
            row()
                .key("value")
                .grow(1.0)
                .shrink()
                .pl(8.0)
                .gap(6.0)
                .center_y()
                .child(
                    text(label)
                        .key("label")
                        .font(p.k.ty.ui_compact)
                        .color(c.text_base)
                        .truncate(),
                )
                .child(
                    text(detail)
                        .key("detail")
                        .font(p.k.ty.ui_compact)
                        .color(p.faint())
                        .shrink()
                        .truncate(),
                )
                // The field's value says the same.
                .a11y_hidden(),
        )
        .child(
            el().size(20.0, 20.0)
                .center()
                .child(rune::icon(chevron, 16.0).key("chevron").color(c.icon_muted))
                .a11y_hidden(),
        );
    for shadow in p.k.shadow_layers(&p.k.elevation.button_neutral) {
        field = field.box_shadow(shadow);
    }
    if !open {
        field = field.hover(c.hover);
    }
    field
}

/// Source-over of straight-alpha colours, for a forced hover fill.
fn source_over(top: Color, bottom: Color) -> Color {
    let a = top.a + bottom.a * (1.0 - top.a);
    if a <= 0.0 {
        return Color::TRANSPARENT;
    }
    let mix = |t: f32, b: f32| (t * top.a + b * bottom.a * (1.0 - top.a)) / a;
    Color {
        r: mix(top.r, bottom.r),
        g: mix(top.g, bottom.g),
        b: mix(top.b, bottom.b),
        a,
    }
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum ButtonKind {
    /// The one main action on screen: the kit's contrast button.
    Primary,
    Secondary,
    /// Destructive or armed confirmations.
    Danger,
}

/// Builds push buttons at Hex's sizes, which keep tighter padding and
/// corners than the kit's `ControlSize`s of the same height.
pub(super) trait PushSize {
    /// 28 pt, the kit's Large height.
    fn build_push(self, k: &Kit) -> El;
    /// 24 pt, for actions inside list rows.
    fn build_small_push(self, k: &Kit) -> El;
}

impl PushSize for Button {
    fn build_push(self, k: &Kit) -> El {
        self.control_size(ControlSize::Large)
            .build(k)
            .px(11.0)
            .radius(k.radius.md)
    }

    fn build_small_push(self, k: &Kit) -> El {
        self.control_size(ControlSize::Regular)
            .build(k)
            .px(9.0)
            .radius(k.radius.sm)
    }
}

pub(super) fn button(
    p: Paint,
    key: &str,
    label: &str,
    kind: ButtonKind,
    press: impl Fn(&mut Ui, &mut Tx) + 'static,
) -> El {
    button_enabled(p, key, label, kind, true, press)
}

/// A [`button`] that keeps its place but can't be pressed while `enabled` is
/// false, so an action with nothing to do never silently does nothing.
pub(super) fn button_enabled(
    p: Paint,
    key: &str,
    label: &str,
    kind: ButtonKind,
    enabled: bool,
    press: impl Fn(&mut Ui, &mut Tx) + 'static,
) -> El {
    let variant = match kind {
        ButtonKind::Primary => ButtonVariant::Contrast,
        ButtonKind::Secondary => ButtonVariant::Neutral,
        ButtonKind::Danger => ButtonVariant::Danger,
    };
    let button = Button::new(label)
        .variant(variant)
        .disabled(!enabled)
        .on_press(press)
        .build_push(p.k)
        .key(key);
    #[cfg(hex_live_knobs)]
    let button = p.action(button, false);
    button
}

/// An icon-only Secondary button the height of [`button`].
#[cfg(any(target_os = "macos", hex_capture))]
pub(super) fn icon_button(
    p: Paint,
    key: &str,
    icon: &'static rune::Icon,
    label: &str,
    press: impl Fn(&mut Ui) + 'static,
) -> El {
    rune_kit::IconButton::new(icon)
        .variant(rune_kit::IconButtonVariant::Neutral)
        .control_size(ControlSize::Large)
        .label(label)
        .on_press(press)
        .build(p.k)
        .key(key)
}

/// A quiet text action beside a row's control, such as a shortcut's Reset.
/// Assistive technology reads `label`, which says more than the short `text`.
pub(super) fn quiet_button(
    p: Paint,
    key: &str,
    text: &str,
    label: &str,
    press: impl Fn(&mut Ui) + 'static,
) -> El {
    Button::new(text)
        .variant(ButtonVariant::Ghost)
        .control_size(ControlSize::Small)
        .on_press(press)
        .build(p.k)
        .label(label)
        .key(key)
}

/// The type of a row's value: a borderless select's, a [`value_button`]'s.
pub(super) fn value_font(p: Paint) -> TextStyle {
    p.label()
}

/// A value that opens something, drawn like the kit's borderless select.
/// Assistive technology reads it as `name` with `label` as its value.
pub(super) fn value_button(
    p: Paint,
    key: &str,
    name: &str,
    label: &str,
    glyph: &'static rune::Icon,
    press: impl Fn(&mut Ui) + 'static,
) -> El {
    let c = &p.k.c;
    row()
        .key(key)
        .role("button")
        .label(name)
        .a11y_value(label)
        .focusable(true)
        .focus_ring(2.0, 0.0, c.border_focus)
        .h(24.0)
        .pl(8.0)
        .pr(4.0)
        .mr(-METRICS.value_bleed)
        .gap(4.0)
        .center_y()
        .radius(p.k.radius.sm)
        .hover(c.hover)
        .press(c.pressed)
        .on_press(press)
        .child(
            text(label.to_string())
                .key("value")
                .font(value_font(p))
                .color(c.text_base)
                .truncate()
                .a11y_hidden(),
        )
        .child(
            rune::icon(glyph, 16.0)
                .key("chevron")
                .color(c.icon_muted)
                .a11y_hidden(),
        )
}

/// The capsule confirmation block: no icon, title and detail on the 16 pt text
/// rail, equal-width Keep (neutral) and destructive (danger) buttons at inset
/// 8 so their radius-6 corners are concentric with the radius-14 shell.
/// `top` when the header sits above the block so the buttons sit on the free
/// edge.
pub(crate) fn capsule_confirm<S: 'static>(
    p: Paint,
    title: &str,
    detail: &str,
    top: bool,
    disabled: bool,
    keep: (&str, impl Fn(&mut S, &mut Tx) + 'static),
    act: (&str, impl Fn(&mut S, &mut Tx) + 'static),
) -> El {
    fn choice<S: 'static>(
        p: Paint,
        key: &'static str,
        label: &str,
        variant: ButtonVariant,
        disabled: bool,
        press: impl Fn(&mut S, &mut Tx) + 'static,
    ) -> El {
        let button = Button::new(label)
            .variant(variant)
            .build_push(p.k)
            .key(key)
            .grow(1.0)
            .shrink()
            .min_w(0.0);
        if disabled {
            button.disabled(true).opacity(0.5)
        } else {
            button
                .cursor(Cursor::Pointer)
                .no_window_drag()
                .on_press(press)
        }
    }
    let (keep_label, on_keep) = keep;
    let (act_label, on_act) = act;
    let block = col()
        .key("confirm")
        .role("alertdialog")
        .label(title)
        .w(CAPSULE.panel_w)
        .gap(12.0)
        .child(
            col()
                .key("copy")
                .px(CAPSULE.text_rail())
                .gap(2.0)
                .child(
                    text(title)
                        .key("title")
                        .font(p.strong())
                        .color(p.text())
                        .truncate(),
                )
                .child(
                    text(detail)
                        .key("detail")
                        .font(p.description())
                        .color(p.muted())
                        .truncate(),
                ),
        )
        .child(
            row()
                .key("actions")
                .w_full()
                .px(CAPSULE.button_inset)
                .gap(8.0)
                .child(choice(
                    p,
                    "keep",
                    keep_label,
                    ButtonVariant::Neutral,
                    disabled,
                    on_keep,
                ))
                .child(choice(
                    p,
                    "act",
                    act_label,
                    ButtonVariant::Danger,
                    disabled,
                    on_act,
                )),
        );
    // The buttons keep the panel's edge inset; the 4 pt the header leaves
    // goes between the question and the header.
    if top {
        block.pt(4.0).pb(CAPSULE.button_inset)
    } else {
        block.pt(CAPSULE.button_inset).pb(4.0)
    }
}

/// Decoration: the text beside it says what it means.
pub(super) fn status_dot(color: Color) -> El {
    el().key("dot")
        .size(8.0, 8.0)
        .radius(4.0)
        .fill(color)
        .a11y_hidden()
}

/// Breathes between full and this opacity every two seconds; full under
/// Reduce Motion.
const PULSE: LoopSpec = LoopSpec::opacity(2.0, 0.0, 1.0, 0.45);

/// A dot for something live: recording, listening, or waiting on macOS.
pub(super) fn pulsing_dot(color: Color) -> El {
    status_dot(color).looping(PULSE)
}

/// A one-line note inside a card, between rows.
pub(super) fn note(key: &str, copy: &str, color: Color) -> El {
    row().key(key).px(METRICS.row_px).py(8.0).child(
        text(copy)
            .key("copy")
            .font(DESCRIPTION)
            .color(color)
            .wrap()
            .grow(1.0),
    )
}

/// The keyboard highlight in a search popover's results: Up and Down move
/// it, Enter picks it, and it returns to the first result whenever the query
/// changes.
#[derive(Default)]
pub(super) struct Highlight {
    query: String,
    index: usize,
}

impl Highlight {
    /// The highlighted result among `count` for `query`.
    pub(super) fn index(&self, query: &str, count: usize) -> Option<usize> {
        if count == 0 {
            None
        } else if self.query == query {
            Some(self.index.min(count - 1))
        } else {
            Some(0)
        }
    }

    /// Moves the highlight for Up or Down; false for any other key.
    pub(super) fn key(&mut self, key: &rune::Key, query: &str, count: usize) -> bool {
        let down = match key {
            rune::Key::Down => true,
            rune::Key::Up => false,
            _ => return false,
        };
        let current = self.index(query, count).unwrap_or(0);
        self.query = query.to_string();
        self.index = if down {
            (current + 1).min(count.saturating_sub(1))
        } else {
            current.saturating_sub(1)
        };
        true
    }
}

pub(super) static PLAY: rune::Icon = rune::Icon {
    name: "hex-play",
    view: 20.0,
    body: r#"<path d="M6.5 5.1v9.8c0 .5.5.8.9.5l7.6-4.9c.4-.2.4-.8 0-1L7.4 4.6c-.4-.3-.9 0-.9.5Z" fill="currentColor"/>"#,
};

pub(super) static PAUSE: rune::Icon = rune::Icon {
    name: "hex-pause",
    view: 20.0,
    body: r#"<rect x="5.5" y="4.5" width="3" height="11" rx="1" fill="currentColor"/><rect x="11.5" y="4.5" width="3" height="11" rx="1" fill="currentColor"/>"#,
};
