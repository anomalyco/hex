//! The settings window's in-memory inspector. Only the window owns Knobs;
//! Paint carries a Copy snapshot for the current render, never a global theme.
use super::{El, METRICS, Paint, Ui, sidebar, sidebar_v2};
use rune_knobs::{Group, Knob, Knobs, Style};

#[cfg(all(target_os = "macos", hex_capture))]
pub(super) mod recording;

const fn points(name: &'static str, default: f32, min: f32, max: f32) -> Knob {
    Knob::new(name, min, max, default).step(1.0)
}

const fn title_type(name: &'static str) -> Knob {
    Knob::choice(
        name,
        &[
            "Default",
            "UI medium",
            "Body medium",
            "View title",
            "Display",
            "Headline",
        ],
        0,
    )
}

const fn corner(name: &'static str) -> Knob {
    Knob::choice(name, &["Default", "xs", "sm", "md", "lg", "xl"], 0)
}

// Declare each control once. Rune needs static group slices; the two layouts
// have different defaults and hit targets. Only resolve explicit edits:
// individual controls can have different defaults within the same layout.
macro_rules! catalog {
    ($v2:ident; $($group:literal, $region:expr => { $($field:ident: $def:expr),+ $(,)? }),+ $(,)?) => {
        #[derive(Clone, Copy)]
        pub(super) struct Values {
            $($(pub(super) $field: Option<f32>,)+)+
        }

        impl Values {
            fn read(k: &Knobs, $v2: bool) -> Self {
                Self { $($($field: k.values.get(($def).name).map(|_| k.get(&$def)),)+)+ }
            }
        }

        fn groups(_ui: &Ui, new_layout: bool) -> &'static [Group] {
            const CLASSIC: &[Group] = {
                #[allow(non_upper_case_globals)] const $v2: bool = false;
                &[$({
                    const KNOBS: &[Knob] = &[$($def),+];
                    Group::new($group, $region, KNOBS)
                },)+
                #[cfg(all(target_os = "macos", hex_capture))]
                recording::GROUP]
            };
            const NEW: &[Group] = {
                #[allow(non_upper_case_globals)] const $v2: bool = true;
                &[$({
                    const KNOBS: &[Knob] = &[$($def),+];
                    Group::new($group, $region, KNOBS)
                },)+
                #[cfg(all(target_os = "macos", hex_capture))]
                recording::GROUP]
            };
            let groups = if new_layout { NEW } else { CLASSIC };
            // Keep existing picker indices stable. The overlay group is panel-only.
            #[cfg(all(target_os = "macos", hex_capture))]
            if !recording::enabled(_ui) {
                return &groups[..groups.len() - 1];
            }
            groups
        }
    };
}

catalog! { v2;
    "Sidebar", "sidebar" => {
        sidebar_w: points("Sidebar width", if v2 { sidebar_v2::WIDTH } else { METRICS.sidebar_w }, 176.0, 320.0),
        sidebar_pad: points("Sidebar padding", if v2 { sidebar_v2::EDGE } else { sidebar::SIDEBAR_PAD }, 4.0, 16.0),
        nav_h: points("Item height", if v2 { sidebar_v2::ITEM_H } else { METRICS.nav_h }, 28.0, 48.0),
        nav_pad: points("Item padding", if v2 { sidebar_v2::INSET } else { sidebar::SIDEBAR_PAD }, 2.0, 16.0),
        nav_gap: points("Item label gap", sidebar_v2::LABEL_GAP, 2.0, 16.0),
        nav_radius: corner("Item radius"),
    },
    "Settings rows", "dictation-shortcut" => {
        row_px: points("Row inset", METRICS.row_px, 4.0, 32.0),
        row_h: points("Minimum height", if v2 { 0.0 } else { METRICS.row_h }, 0.0, 80.0),
        described_h: points("Described minimum", if v2 { 0.0 } else { METRICS.row_h_described }, 0.0, 96.0),
        row_icon: points("Row icon size", METRICS.icon, 12.0, 20.0),
        row_ink: Knob::choice("Title color", &["Base", "Muted", "Faint", "Accent"], 0),
        icon_lead: points("Icon column", METRICS.icon_lead, METRICS.icon, 48.0),
        row_font: Knob::choice("Title type", &["Default", "UI medium", "Body", "Body medium"], 0),
    },
    "Section headings", "header" => {
        heading_pad: points("Heading inset", if v2 { 0.0 } else { METRICS.row_px }, 0.0, 32.0),
        heading_font: Knob::choice("Heading type", &["Default", "UI", "UI medium", "Body medium"], 0),
        heading_ink: Knob::choice("Heading color", &["Muted", "Base", "Faint", "Accent"], 0),
    },
    "Groups", if v2 { "shortcut" } else { "basics" } => {
        section_gap: points("Gap between groups", METRICS.section_gap + if v2 { 4.0 } else { 0.0 }, 4.0, 48.0),
        label_gap: points("Heading to group gap", if v2 { 12.0 } else { METRICS.label_gap }, 0.0, 24.0),
        title_gap: points("Gap below view title", super::list_detail::TITLE_GAP, 0.0, 48.0),
        group_radius: corner("Group radius"),
        group_fill: Knob::choice("Group fill", &["Default", "Surface", "Layer 01", "Layer 02", "Background"], 0),
        divider_ink: Knob::choice("Divider color", &["Muted", "Weak", "Base", "Hidden"], 0),
        divider: points("Divider inset", if v2 { METRICS.row_px } else { 0.0 }, 0.0, 40.0),
    },
    "Search", if v2 { "sidebar-search" } else { "find-settings" } => {
        search_h: points("Search height", if v2 { sidebar_v2::ITEM_H } else { METRICS.nav_h }, 28.0, 48.0),
        search_gap: points("Search bottom gap", if v2 { sidebar_v2::SEARCH_GAP } else { sidebar::SIDEBAR_PAD }, 0.0, 24.0),
        search_radius: corner("Search radius"),
        search_fill: Knob::choice("Search fill", &["Default", "Surface", "Layer 01", "Layer 02", "Background"], 0),
        palette_h: points("Palette input height", METRICS.row_h_compact, 24.0, 48.0),
    },
    // Panel only: no matching element for Rune's built-in region picker.
    "Window", "knobs-window-panel-only" => {
        panel_pad: points("Panel margin", 8.0, 0.0, 24.0),
        window_fill: Knob::choice("Window fill", &["Default", "Surface", "Layer 01", "Layer 02", "Background"], 0),
    },
    "View container", "panel" => {
        edge: points("Page edge", if v2 { 20.0 } else { METRICS.edge() }, 4.0, 40.0),
        panel_inset: points("Inner padding", 0.0, 0.0, 24.0),
        panel_fill: Knob::choice("View fill", &["Default", "Surface", "Layer 01", "Layer 02", "Background"], 0),
        panel_radius: corner("Panel radius"),
    },
    "View heading", "pane-title" => {
        header_h: points("Header height", METRICS.header_h - if v2 { 8.0 } else { 0.0 }, 44.0, 80.0),
        header_top: points("Header top", if v2 { 8.0 } else { 0.0 }, 0.0, 16.0),
        header_gap: points("Title to switch", 16.0, 8.0, 32.0),
        view_font: title_type("View type"),
        view_ink: Knob::choice("View color", &["Base", "Muted", "Faint", "Accent"], 0),
    },
    "Segmented controls", "meetings-view" => {
        segment_h: points("Track height", METRICS.row_h_compact, 24.0, 40.0),
        segment_pad: points("Segment padding", 12.0, 4.0, 24.0),
        segment_inset: points("Track inset", 2.0, 0.0, 4.0),
        segment_gap: points("Segment gap", 2.0, 0.0, 12.0),
        segment_radius: corner("Track radius"),
    },
    "Descriptions", "description" => {
        row_gap: points("Description gap", if v2 { 4.0 } else { 2.0 }, 0.0, 12.0),
        desc_font: Knob::choice("Description type", &["Default", "Small", "Description", "UI", "Body"], 0),
        desc_ink: Knob::choice("Description color", &["Muted", "Base", "Faint", "Accent"], 0),
    },
    "Buttons", "start-meeting" => {
        button_h: points("Extra height", 0.0, -2.0, 12.0),
        button_px: points("Extra side padding", 0.0, -4.0, 12.0),
        button_radius: corner("Button radius"),
    },
    "List rows", "meetings-list" => {
        list_h: points("List row height", METRICS.item_h, 40.0, 76.0),
        list_px: points("List row inset", super::list_detail::ROW_X, 4.0, 24.0),
        list_gap: points("List text gap", 2.0, 0.0, 10.0),
        list_radius: corner("Selection radius"),
        list_font: Knob::choice("List title type", &["Default", "UI medium", "Body", "Body medium"], 0),
        list_icon: points("List icon size", METRICS.icon, 12.0, 20.0),
    },
    "Reading panes", "list-column" => {
        list_w: points("List width", METRICS.list_w, 248.0, 440.0),
        detail_pad: points("Detail inset", METRICS.detail_pad, 8.0, 48.0),
        detail_font: title_type("Document type"),
        detail_ink: Knob::choice("Document title color", &["Base", "Muted", "Faint", "Accent"], 0),
    },
    "Empty states", "history-empty" => {
        badge_delta: points("Extra badge size", 0.0, -8.0, 24.0),
        badge_radius: corner("Badge radius"),
        empty_gap: points("Extra line gap", 0.0, -4.0, 12.0),
        empty_type: title_type("Empty title type"),
        hint_delta: points("Extra hint width", 0.0, -80.0, 32.0),
    },
    "Voice effects", "effects" => {
        effect_gap: points("Tile gap", 8.0, 0.0, 24.0),
        effect_w: points("Tile width", 180.0, 144.0, 280.0),
        effect_h: points("Tile height", METRICS.row_h, 32.0, 64.0),
        effect_pad: points("Effect padding", 12.0, 0.0, 24.0),
        effect_radius: corner("Tile radius"),
        effect_font: Knob::choice("Effect type", &["Default", "UI medium", "Body", "Body medium"], 0),
    },
    "Voice preview", "fun-try-it" => {
        preview_gap: points("Preview gap", 10.0, 0.0, 24.0),
        preview_pad: points("Preview padding", 10.0, 0.0, 24.0),
        source_gap: points("Control gap", 8.0, 0.0, 24.0),
        wave_pad: points("Waveform padding", 12.0, 0.0, 24.0),
        wave_radius: corner("Waveform radius"),
    },
    "Voice adjustments", "tuning" => {
        adjust_gap: points("Adjustment gap", 12.0, 0.0, 24.0),
        adjust_pad: points("Adjustment padding", 10.0, 0.0, 24.0),
        slider_gap: points("Slider gap", 16.0, 0.0, 32.0),
        slider_w: points("Slider width", super::fun::SLIDER_WIDTH, 180.0, 360.0),
    },
}

impl Paint {
    pub(super) fn description_type(self, n: f32, default: rune::TextStyle) -> rune::TextStyle {
        match n as usize {
            1 => self.k.ty.small,
            2 => self.description(),
            3 => self.k.ty.ui,
            4 => self.k.ty.body,
            _ => default,
        }
    }

    pub(super) fn divider_color(self, n: f32, default: rune::Color) -> rune::Color {
        match n as usize {
            1 => self.k.c.border_weak,
            2 => self.k.c.border_base,
            3 => self.k.alpha(default, 0.0),
            _ => default,
        }
    }

    pub(super) fn action(self, el: El, small: bool) -> El {
        let mut el = el.data(Part::Button);
        if let Some(v) = self.tuning {
            if let Some(delta) = v.button_h {
                el = el.h(delta
                    + if small {
                        super::lists::ROW_CONTROL_H
                    } else {
                        METRICS.row_h_compact
                    });
            }
            if let Some(delta) = v.button_px {
                el = el.px(delta + if small { 9.0 } else { 11.0 });
            }
            if let Some(n) = v.button_radius {
                el = el.radius(self.corner(
                    n,
                    if small {
                        self.k.radius.sm
                    } else {
                        self.k.radius.md
                    },
                ));
            }
        }
        el
    }

    pub(super) fn view_type(self, n: f32, default: rune::TextStyle) -> rune::TextStyle {
        match n as usize {
            1 => self.k.ty.ui_medium,
            2 => self.k.ty.body_medium,
            3 => super::controls::VIEW_TITLE,
            4 => self.display().tracking(-0.3),
            5 => super::controls::HEADLINE,
            _ => default,
        }
    }

    pub(super) fn segment_kit(self) -> Option<rune_kit::Kit> {
        let v = self.tuning?;
        if v.segment_h.is_none()
            && v.segment_pad.is_none()
            && v.segment_radius.is_none()
            && v.segment_inset.is_none()
            && v.segment_gap.is_none()
        {
            return None;
        }
        let mut kit = self.k.clone();
        let m = kit
            .metrics
            .segmented
            .unwrap_or_else(|| rune_kit::SegmentedMetrics::kit(&kit));
        kit.metrics.segmented = Some(rune_kit::SegmentedMetrics {
            height: v.segment_h.unwrap_or(m.height),
            padding_x: v.segment_pad.unwrap_or(m.padding_x),
            radius: tune!(self, segment_radius, corner, m.radius),
            inset: v.segment_inset.unwrap_or(m.inset),
            gap: v.segment_gap.unwrap_or(m.gap),
        });
        Some(kit)
    }

    pub(super) fn heading_type(self, n: f32, default: rune::TextStyle) -> rune::TextStyle {
        match n as usize {
            1 => self.k.ty.ui,
            2 => self.k.ty.ui_medium,
            3 => self.k.ty.body_medium,
            _ => default,
        }
    }

    pub(super) fn row_type(self, n: f32, default: rune::TextStyle) -> rune::TextStyle {
        match n as usize {
            1 => self.k.ty.ui_medium,
            2 => self.k.ty.body,
            3 => self.k.ty.body_medium,
            _ => default,
        }
    }

    pub(super) fn heading_color(self, n: f32, default: rune::Color) -> rune::Color {
        match n as usize {
            1 if default == self.text() => self.muted(),
            1 => self.text(),
            2 => self.faint(),
            3 => self.accent(),
            _ => default,
        }
    }

    pub(super) fn corner(self, n: f32, default: f32) -> f32 {
        let r = &self.k.radius;
        match n as usize {
            1 => r.xs,
            2 => r.sm,
            3 => r.md,
            4 => r.lg,
            5 => r.xl,
            _ => default,
        }
    }

    pub(super) fn surface(self, n: f32, default: rune::Color) -> rune::Color {
        let c = &self.k.c;
        match n as usize {
            1 => c.surface_base,
            2 => c.layer_01,
            3 => c.layer_02,
            4 => c.bg_base,
            _ => default,
        }
    }
}

pub(super) fn paint(mut p: Paint, ui: &Ui) -> Paint {
    // Publish even when resetting the last knob emptied the map.
    #[cfg(all(target_os = "macos", hex_capture))]
    recording::publish(ui);
    if !ui.knobs.values.is_empty() && crate::dev_build::is_local_build() {
        p.tuning = Some(Values::read(&ui.knobs, p.rows_v2));
    }
    p
}

// The dock shares the sidebar background; the floating inspector sits one
// level above it. Keep the controls legible while tuning the page beneath.
fn panel_style(p: Paint, docked: bool) -> Style {
    let c = &p.k.c;
    let fill = if docked { c.bg_base } else { c.layer_01 };
    // Rune uses one shadow colour for both passes of its popover.
    let shadow =
        p.k.elevation
            .overlay
            .iter()
            .find(|s| s.blur > 0.0 && !s.inset)
            .map_or(c.border_base, |s| s.color);
    Style {
        bg: if docked { c.bg_deep } else { c.bg_base },
        inset: if p.k.dark && docked {
            c.layer_01
        } else {
            c.layer_02
        },
        raised: if p.k.dark { c.layer_03 } else { c.bg_base },
        fg: p.text(),
        fg2: p.text(),
        fg3: p.muted(),
        fill,
        fill_hover: c.hover,
        fill_selected: p.selection(),
        slider: c.layer_03,
        slider_hover: c.layer_04,
        slider_active: fill.mix(c.icon_accent, 0.24),
        handle: c.icon_accent,
        border: c.border_base,
        rule: c.border_muted,
        rim: c.border_muted,
        shadow,
        outline: c.border_focus,
    }
}

// A Rune group has one representative key, but Hex repeats these controls
// throughout the scroll view. Pick the drawn instance, including its children.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Part {
    Row,
    Heading,
    Group,
    Page { inset: f32, gap: f32 },
    Section { gap: f32 },
    Segmented,
    Effects,
    Preview,
    Adjustments,
    Description,
    Button,
    ListRow,
    Empty,
}

#[derive(Clone, Copy, PartialEq)]
pub(super) struct Target {
    name: &'static str,
    rect: [f32; 4],
}

fn target(hits: &[rune::Picked]) -> Option<Target> {
    let mut result = None;
    // Leave a grab area for the group inside the row's horizontal padding.
    let mut edge = false;
    for hit in hits {
        let name = match hit.key() {
            Some("sidebar-search" | "find-settings") => "Search",
            Some("sidebar") => "Sidebar",
            Some("list-column" | "detail-card" | "split-rule") => "Reading panes",
            Some("pane-title") => "View heading",
            Some("panel") => "View container",
            Some("advanced-toggle") => "Section headings",
            _ => match hit.data::<Part>() {
                Some(Part::Description) => "Descriptions",
                Some(Part::Button) => "Buttons",
                Some(Part::ListRow) => "List rows",
                Some(Part::Empty) => "Empty states",
                Some(Part::Effects) => "Voice effects",
                Some(Part::Preview) => "Voice preview",
                Some(Part::Adjustments) => "Voice adjustments",
                Some(Part::Segmented) => "Segmented controls",
                Some(Part::Page { .. } | Part::Section { .. }) => continue,
                Some(Part::Row) => "Settings rows",
                Some(Part::Heading) => "Section headings",
                Some(Part::Group) => "Groups",
                None => continue,
            },
        };
        // Data is inherited. Walk back to the outer bounds of the nearest
        // part, stopping before the card containing a row.
        if result.is_some_and(|t: Target| t.name != name)
            && !(edge && matches!(name, "Groups" | "Settings rows"))
        {
            break;
        }
        let x = hit.local()[0];
        edge = matches!(
            name,
            "Settings rows" | "Voice effects" | "Voice preview" | "Voice adjustments"
        ) && x.min(hit.rect()[2] - x) < 8.0;
        result = Some(Target {
            name,
            rect: hit.rect(),
        });
    }
    result
}

fn highlight(ui: &mut Ui, next: Option<Target>, tx: &mut rune::Tx) {
    if ui.knob_target == next {
        tx.live_only();
    } else {
        tx.instant();
        ui.knob_target = next;
    }
}

fn hover(ui: &mut Ui, hits: Vec<rune::Picked>, tx: &mut rune::Tx) {
    // The whitespace spans the fixed header and the scrolling inset. Read
    // both edges as presented, so scrolled content retires the target.
    if let Some(hit) = hits.first()
        && matches!(
            hit.key(),
            Some(
                "pane-header"
                    | "header-spacer"
                    | "header-rule"
                    | "inset"
                    | "chips"
                    | "search-row"
                    | "detail-card"
            )
        )
        && let Some(panel) = hits.iter().find(|h| h.key() == Some("panel"))
    {
        use super::{Pane, meetings};
        // Measure the first visible control, including pinned rows outside
        // the scroll area. The pane title is independent of section labels.
        let first_key = match ui.pane {
            _ if ui.labs_open => "chips/chip-all",
            Pane::Output => "inset/output-content",
            Pane::WhatsNew => "inset/whats-new-feed",
            Pane::History => "search-row/history-search",
            Pane::Meetings
                if meetings::available(ui) && ui.meetings.view == meetings::View::Recordings =>
            {
                "meetings-search"
            }
            #[cfg(all(target_os = "macos", hex_capture))]
            Pane::Screenshots => "inset/screenshots",
            #[cfg(hex_capture)]
            Pane::Annotate
                if super::scrawl::has_list(ui)
                    && ui.captures.view == super::scrawl::View::Annotations =>
            {
                "inset/captures-list"
            }
            _ => "inset/content",
        };
        let fallback = target(&hits);
        let [left, _, width, _] = panel.rect();
        let x = hit.rect()[0] + hit.local()[0];
        let y = hit.rect()[1] + hit.local()[1];
        tx.read_presented("pane-title", move |ui: &mut Ui, title, tx| {
            let Some(([start, top, _, height], _)) = title else {
                return highlight(ui, fallback, tx);
            };
            let end = top + height;
            let w = width - 2.0 * (start - left);
            tx.read_presented(first_key, move |ui: &mut Ui, page, tx| {
                let band = page.and_then(|([_, first, _, _], _)| {
                    ((start..start + w).contains(&x) && (end..first).contains(&y)).then_some(
                        Target {
                            name: "Groups",
                            rect: [start, end, w, first - end],
                        },
                    )
                });
                highlight(ui, band.or(fallback), tx);
            });
        });
        return;
    }
    // Measure from the actual card, so wrapped headings and taller header
    // actions leave the same pickable strip across the entire group.
    if let Some(section) = hits.first()
        && let Some(&Part::Section { gap }) = section.data::<Part>()
        && !hits
            .get(1)
            .is_some_and(|parent| matches!(parent.data::<Part>(), Some(Part::Section { .. })))
    {
        let y = section.rect()[1] + section.local()[1];
        tx.read_presented(
            format!("{}/card", section.path()),
            move |ui: &mut Ui, card, tx| {
                let next = card.and_then(|([x, top, w, _], _)| {
                    (top - gap..top).contains(&y).then_some(Target {
                        name: "Groups",
                        rect: [x, top - gap, w, gap],
                    })
                });
                highlight(ui, next, tx);
            },
        );
        return;
    }
    // Only the page itself is under a gap. Look one gap above the pointer
    // to find the preceding group's bottom, even after a scroll or resize.
    if let Some(page) = hits.first()
        && let Some(&Part::Page { inset, gap }) = page.data::<Part>()
        && hits
            .iter()
            .skip(1)
            .all(|h| !matches!(h.data::<Part>(), Some(Part::Page { .. })))
    {
        let [x, y, w, _] = page.rect();
        let [dx, dy] = page.local();
        if dx.min(w - dx) >= inset {
            tx.elements_at_in(
                page.path(),
                x + w / 2.0,
                y + dy - gap,
                move |ui: &mut Ui, above, tx| {
                    // When the preceding group has scrolled out, keep the gap
                    // selectable even though its boundary is clipped.
                    let top = above
                        .iter()
                        .rev()
                        .nth(1)
                        .map(|h| {
                            let [_, top, _, height] = h.rect();
                            top + height
                        })
                        .filter(|bottom| (y + dy - gap..=y + dy).contains(bottom))
                        .unwrap_or(y + dy - gap / 2.0);
                    highlight(
                        ui,
                        Some(Target {
                            name: "Groups",
                            rect: [x + inset, top, w - inset * 2.0, gap],
                        }),
                        tx,
                    );
                },
            );
            return;
        }
    }
    highlight(ui, target(&hits), tx);
}

fn picker(ui: &Ui, p: Paint, width: f32) -> El {
    let mut layer = rune::el()
        .key("settings-picker")
        .absolute(0.0, 0.0)
        .w(width)
        .h_full()
        .on_pointer_move_local(|_: &mut Ui, e, tx| {
            tx.elements_at_in("knobs-content", e.window_x, e.window_y, hover);
        })
        .on_hover_change(|ui: &mut Ui, inside, tx| {
            if !inside {
                tx.instant();
                ui.knob_target = None;
            }
        })
        .on_press(move |ui: &mut Ui, tx: &mut rune::Tx| {
            if let Some(t) = ui.knob_target.take() {
                tx.instant();
                ui.knobs.pick(t.name);
                if let Some(i) = groups(ui, p.rows_v2).iter().position(|g| g.name == t.name) {
                    tx.scroll_into_view(format!("knobs-sec-{i}"));
                }
            }
        });
    if let Some(Target {
        name,
        rect: [x, y, w, h],
    }) = ui.knob_target
    {
        layer = layer
            .child(
                rune::el()
                    .key("settings-outline")
                    .absolute(x, y)
                    .w(w)
                    .h(h)
                    .radius(p.k.radius.md)
                    .border(1.0, p.k.c.border_focus),
            )
            .child(
                rune::row()
                    .key("settings-tag")
                    .absolute(x, (y - 24.0).max(0.0))
                    .px(8.0)
                    .h(24.0)
                    .center_y()
                    .radius(p.k.radius.sm)
                    .fill(p.k.c.layer_02)
                    .child(rune::text(name).font(p.k.ty.ui_medium).color(p.text())),
            );
    }
    layer
}

pub(super) fn root(ui: &Ui, p: Paint, width: f32, window: El, layers: Vec<El>) -> El {
    let k = &ui.knobs;
    if !k.open || !crate::dev_build::is_local_build() {
        return rune_kit::root(window, layers);
    }
    let groups = groups(ui, p.rows_v2);
    // A settings sheet traps input in Hex, leaving the inspector interactive.
    let page = rune_kit::root(window, layers).key("knobs-content");
    // Dock only when Hex still fits at its minimum width. Keep the threshold
    // independent of the splitter so dragging it can't detach its own panel.
    let docked = width >= super::MIN_WINDOW_SIZE.0 + rune_knobs::SIDE_W;
    let style = panel_style(p, docked);
    if docked {
        let side = rune_knobs::side(page, k, groups, style, |ui: &mut Ui| &mut ui.knobs);
        return side.children(k.picking.then(|| picker(ui, p, width - k.side_w())));
    }
    // Move the floating panel out of the way so it can't hide a target.
    if k.picking {
        return rune_kit::root(page, [picker(ui, p, width)]);
    }
    let layer = rune_knobs::layer(k, groups, style, |ui: &mut Ui| &mut ui.knobs);
    rune_kit::root(page, [layer])
}

pub(super) fn key(ui: &mut Ui, event: &rune::KeyEvent, tx: &mut rune::Tx) -> bool {
    let v2 = crate::labs::Feature::NewSettingsWindow.on(&ui.settings);
    let groups = groups(ui, v2);
    crate::dev_build::is_local_build() && rune_knobs::key_groups(&mut ui.knobs, groups, event, tx)
}
