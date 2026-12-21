//! Recording editor popovers. The shell positions the popovers, owns
//! focus on open, and keeps the export draft separate from the playback mix.

use rune::{El, Key, TextEdit, Tx, col, icon, row, rule, text};
use rune_kit::{
    Button, ButtonVariant, ControlSize, Kit, Menu, MenuItem, Placement, ScrollBar,
    SegmentedControl, SegmentedMetrics, Select, SelectAppearance, Slider, Switch, SwitchMetrics,
    TextInput,
};

use super::super::Dest;
use super::visibility::{Layer, Layers};
use crate::rune_ui::capture_capsule::surface::measure;
use crate::rune_ui::controls::{
    KeySize, METRICS, Paint, PushSize, card_surface, keycap, pressable_row,
};
use crate::rune_ui::icons::{MIC, VOLUME, WAVE};
use crate::rune_ui::list_detail::scroll_style;

pub(crate) const AUDIO_W: f32 = 292.0;
pub(crate) const SHORTCUTS_W: f32 = 318.0;
pub(crate) const SHORTCUTS_H: f32 = 320.0;
pub(crate) const SEND_W: f32 = 332.0;
pub(crate) const SEARCH_KEY: &str = "recording-session-search";
const ROW_H: f32 = METRICS.nav_h;
const AUDIO_VALUE_W: f32 = 42.0;
const AUDIO_GAP: f32 = 6.0;
const SUMMARY_LINE_H: f32 = 21.0;
const EXPORT_BUTTON_H: f32 = 30.0;
const AUDIO_ROW_H: f32 = 72.0;
// Reserve the five-row viewport even while loading or filtering. The search
// field sits at the top of a panel anchored by its bottom edge.
const SESSION_VIEWPORT_H: f32 = 5.0 * ROW_H;
const SEND_INSET: f32 = 4.0;
pub(super) const SEND_H: f32 = 3.0 * SEND_INSET + ROW_H + SESSION_VIEWPORT_H;
const SHEET_W: f32 = 390.0;
const INSET: f32 = 12.0;
const RESOLUTION_W: f32 = 218.0;

pub(crate) type Translate = fn(&'static str) -> String;
pub(crate) type Dispatch<S> = fn(&mut S, Action, &mut Tx);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Source {
    Microphone,
    System,
    Mixed,
}

impl Source {
    fn name(self, t: Translate) -> String {
        t(match self {
            Self::Microphone => "Microphone",
            Self::System => "System audio",
            Self::Mixed => "Mixed audio",
        })
    }

    fn volume_label(self, t: Translate) -> String {
        t(match self {
            Self::Microphone => "Microphone volume",
            Self::System => "System volume",
            Self::Mixed => "Mixed audio volume",
        })
    }
}

/// Supply only tracks present in the file. In the sheet `enabled` is the
/// draft's inclusion switch, independent of the live monitor switch.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Track {
    pub source: Source,
    pub enabled: bool,
    pub percent: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Quality {
    Low,
    Medium,
    Good,
    High,
    Maximum,
}

const LEVELS: [Quality; 5] = [
    Quality::Low,
    Quality::Medium,
    Quality::Good,
    Quality::High,
    Quality::Maximum,
];

#[derive(Clone, Debug)]
pub(crate) enum Action {
    Dismiss,
    Layer(Layer),
    Toggle(Source),
    /// Source, percent, and whether the gesture has finished.
    Volume(Source, u8, bool),
    Highlight(usize),
    Send(Dest),
    ResolutionOpen(bool),
    Resolution(usize),
    Quality(Quality),
    Include(Source),
    Cancel,
    Confirm,
}

fn surface(p: Paint, key: &str, width: f32) -> El {
    let mut body = col()
        .key(key)
        .w(width)
        .radius(p.k.radius.xl)
        .fill(p.k.c.bg_base)
        .border(p.hair, p.k.c.border_weak)
        .hit();
    for shadow in &p.k.elevation.overlay {
        body = body.box_shadow(*shadow);
    }
    body
}

fn popover<S: 'static>(p: Paint, key: &str, width: f32, label: String, send: Dispatch<S>) -> El {
    surface(p, key, width)
        .fill(if p.k.dark {
            p.k.c.surface_raised_base
        } else {
            p.k.c.bg_base
        })
        .role("dialog")
        .label(label)
        .modal_tx(true, move |s: &mut S, tx| send(s, Action::Dismiss, tx))
}

fn label(p: Paint, value: &str) -> El {
    text(value)
        .font(p.k.ty.text_small)
        .color(p.text())
        .single_line()
        .truncate()
        .min_w(0.0)
        .grow(1.0)
}

fn divider(p: Paint) -> El {
    rule(1.0, p.k.c.border_muted).a11y_hidden()
}

/// Reserve the track colours for the waveforms. The switch and gain control
/// share the editor's neutral ink in both themes.
fn audio_kit(p: Paint) -> Kit {
    let mut kit = p.k.clone();
    kit.c.bg_accent = kit.c.icon_base;
    kit.c.knob_on = kit.c.bg_base;
    kit.c.layer_03 = kit.c.layer_04;
    let mut sizes = kit.metrics.switch.unwrap_or(SwitchMetrics::NS_SWITCH);
    sizes.mini = SwitchMetrics {
        track_width: 34.0,
        track_height: 18.0,
        knob_width: 16.0,
        knob_height: 14.0,
        inset: 2.0,
    };
    kit.metrics.switch = Some(sizes);
    kit
}

/// Keep the label and the switch in one hit target and one AccessKit node.
fn source_row(k: &Kit, line: El, name: String, enabled: bool, available: bool) -> El {
    let toggle = Switch::new(enabled)
        .flat()
        .disabled(!available)
        .build(k)
        .key("switch")
        .focusable(false)
        .a11y_hidden();
    pressable_row(line.child(toggle), enabled)
        .label(name)
        .disabled(!available)
        .focusable(available)
        .radius(k.radius.md)
        .focus_ring(2.0, 0.0, k.c.border_focus)
}

pub(super) fn layers<S: 'static>(p: Paint, layers: Layers, t: Translate, send: Dispatch<S>) -> El {
    let kit = audio_kit(p);
    let inner = AUDIO_W - 2.0 * METRICS.row_px;
    let copy = |s: &str| text(s).font(p.description()).color(p.muted()).wrap();
    let mut body = popover(p, "recording-layers", AUDIO_W, t("Layers"), send)
        .focusable(layers.first_available().is_none())
        .px(METRICS.row_px)
        .py(4.0);
    for layer in Layer::ALL {
        let name = t(layer.title());
        let available = layers.available(layer);
        let ink = if available { p.text() } else { p.muted() };
        let title = copy(&name).font(p.k.ty.text_small).color(ink).grow(1.0);
        let mut line = row()
            .key(layer.key())
            .w(inner)
            .min_h(ROW_H)
            .py(4.0)
            .center_y()
            .gap(AUDIO_GAP)
            .child(title.min_w(0.0).shrink().a11y_hidden());
        let reason = (!available && !layers.baked_only()).then(|| t("Not captured"));
        if let Some(reason) = &reason {
            line = line.child(copy(reason).min_w(0.0).shrink().a11y_hidden());
        }
        let visible = layers.visible().contains(layer);
        let mut item = source_row(&kit, line, name, visible, available);
        if available {
            item = item.on_press(move |s: &mut S, tx: &mut Tx| send(s, Action::Layer(layer), tx));
        } else if let Some(reason) = reason {
            item = item.description(reason);
        }
        body = body.child(item);
    }
    if layers.baked_only() {
        let reason = t("Separate layers are unavailable for this recording");
        body = body
            .description(reason.clone())
            .child(divider(p))
            .child(copy(&reason).key("recording-layers-note").w(inner).py(8.0));
    }
    body
}

pub(crate) fn audio_height(count: usize) -> f32 {
    if count == 0 {
        return ROW_H;
    }
    AUDIO_ROW_H * count as f32 + (count - 1) as f32
}

pub(crate) fn audio<S: 'static>(p: Paint, tracks: &[Track], t: Translate, send: Dispatch<S>) -> El {
    let mut body = popover(p, "recording-audio", AUDIO_W, t("Audio"), send)
        .h(audio_height(tracks.len()))
        .px(METRICS.row_px);
    if tracks.is_empty() {
        return body.child(
            row()
                .h(ROW_H)
                .center_y()
                .child(label(p, &t("None recorded"))),
        );
    }
    let kit = audio_kit(p);
    for (i, &track) in tracks.iter().enumerate() {
        if i > 0 {
            body = body.child(divider(p));
        }
        let source = track.source;
        let name = source.name(t);
        let glyph = match source {
            Source::Microphone => &MIC,
            Source::System => &VOLUME,
            Source::Mixed => &WAVE,
        };
        let level = track.percent.min(100);
        let value = if track.enabled {
            format!("{level}%")
        } else {
            t("Off")
        };
        let heading = row()
            .key(format!("monitor-{source:?}"))
            .h(ROW_H)
            .center_y()
            .gap(AUDIO_GAP)
            .child(icon(glyph, 16.0).color(p.muted()).a11y_hidden())
            .child(label(p, &name).a11y_hidden());
        let heading = source_row(&kit, heading, name, track.enabled, true)
            .on_press(move |s: &mut S, tx: &mut Tx| send(s, Action::Toggle(source), tx));
        let slider = Slider::new(format!("volume-{source:?}"), f32::from(level))
            .control_size(ControlSize::Small)
            .range(0.0..=100.0)
            .step(1.0)
            .keyboard_step(1.0)
            .width(AUDIO_W - 2.0 * METRICS.row_px - AUDIO_VALUE_W)
            .label(source.volume_label(t))
            .hide_label()
            .value_text(value.clone())
            .disabled(!track.enabled)
            .on_change_tx(move |s: &mut S, v, done, tx| {
                send(s, Action::Volume(source, v.round() as u8, done), tx)
            })
            .build(&kit)
            .py(2.0);
        body = body.child(
            col()
                .key(format!("track-{source:?}"))
                .h(AUDIO_ROW_H)
                .pt(AUDIO_GAP)
                .gap(4.0)
                .child(heading)
                .child(
                    row().h(24.0).center_y().child(slider).child(
                        row().w(AUDIO_VALUE_W).justify_end().child(
                            text(value)
                                .font(p.tabular(p.k.ty.text_xsmall))
                                .color(p.muted())
                                .a11y_hidden(),
                        ),
                    ),
                ),
        );
    }
    body
}

pub(crate) fn shortcuts<S: 'static>(p: Paint, t: Translate, send: Dispatch<S>) -> El {
    let title = t("Keyboard shortcuts");
    let mut body = popover(p, "recording-shortcuts", SHORTCUTS_W, title.clone(), send)
        .h(SHORTCUTS_H)
        .padding(METRICS.row_px)
        .child(
            row()
                .h(21.0)
                .center_y()
                .justify_between()
                .child(text(title).font(p.title()).color(p.text()))
                .child(text("?").font(p.description()).color(p.muted())),
        );
    let playback = [
        ("Play or pause", vec![t("Space")]),
        ("Loop selection", vec!["L".into()]),
        ("Precision", vec!["P".into()]),
    ];
    let edit = [
        ("Step one frame", vec!["←".into(), "→".into()]),
        ("Jump one second", vec![t("Shift"), "← / →".into()]),
        ("Set start or end", vec!["I".into(), "O".into()]),
        ("Reset edits", vec!["R".into()]),
    ];
    for (group, rows) in [("Playback", &playback[..]), ("Edit", &edit[..])] {
        body = body.child(
            row()
                .mt(12.0)
                .h(20.0)
                .center_y()
                .child(text(t(group)).font(p.description()).color(p.muted())),
        );
        for (i, (name, keys)) in rows.iter().enumerate() {
            let title = t(name);
            let mut line = row()
                .role("group")
                .label(format!("{title}: {}", keys.join(" ")))
                .h(29.0)
                .center_y()
                .gap(4.0)
                .child(label(p, &title).a11y_hidden());
            for (j, key) in keys.iter().enumerate() {
                line = line.child(keycap(p, j, key, KeySize::Small, false).a11y_hidden());
            }
            if i + 1 < rows.len() {
                line = line.h(28.0);
                body = body.child(line).child(divider(p));
            } else {
                body = body.child(line);
            }
        }
    }
    body
}

pub(crate) enum Sessions<'a> {
    Loading,
    Failed,
    Ready(&'a [Dest]),
}

pub(crate) struct Search<'a> {
    pub field: &'a TextEdit,
    pub sessions: Sessions<'a>,
    /// Index in filtered results; initialize to zero on open.
    pub selected: usize,
}

impl<'a> Search<'a> {
    fn results(&self) -> Vec<&'a Dest> {
        let Sessions::Ready(items) = self.sessions else {
            return Vec::new();
        };
        let q = self.field.text.trim().to_lowercase();
        items
            .iter()
            .filter(|d| {
                q.is_empty()
                    || format!("{} {}", d.name, d.folder.as_deref().unwrap_or_default())
                        .to_lowercase()
                        .contains(&q)
            })
            .collect()
    }
}

static SESSION: rune::Icon = rune::Icon {
    name: "recording-session",
    view: 24.0,
    body: r#"<path d="M5 4h14a2 2 0 0 1 2 2v10a2 2 0 0 1-2 2H9l-5 3V6a2 2 0 0 1 1-2Z" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linejoin="round"/>"#,
};

fn option_key(index: usize) -> String {
    format!("recording-session-{index}")
}

/// Focus `SEARCH_KEY` on open. Let the field handle typing, IME, arrows and
/// Return before dispatching editor shortcuts.
pub(crate) fn send_to<S: 'static>(
    p: Paint,
    data: Search<'_>,
    edit: fn(&mut S) -> Option<&mut TextEdit>,
    t: Translate,
    send: Dispatch<S>,
) -> El {
    let hits = data.results();
    let count = hits.len();
    let selected = data.selected.min(count.saturating_sub(1));
    let current = hits.get(selected).copied().cloned();
    let search = TextInput::new(data.field)
        .text_style(p.k.ty.text_small)
        .placeholder(t("Search sessions"))
        .label(t("Search sessions"))
        .leading_icon(p.k.glyph.search)
        .width(None)
        .height(ROW_H)
        .auto_complete(rune::AutoComplete::List)
        .active_descendant(current.as_ref().map(|_| option_key(selected)))
        .on_edit_opt(edit)
        .on_change(move |s: &mut S, tx| {
            send(s, Action::Highlight(0), tx);
            tx.scroll_into_view(option_key(0));
        })
        .on_key(move |s: &mut S, event, tx| {
            let next = match event.key {
                Key::Down | Key::Up if count == 0 => return true,
                Key::Down => (selected + 1) % count,
                Key::Up => (selected + count - 1) % count,
                _ => return false,
            };
            send(s, Action::Highlight(next), tx);
            tx.scroll_into_view(option_key(next));
            true
        })
        .on_submit(move |s: &mut S, tx| {
            if let Some(dest) = &current {
                send(s, Action::Send(dest.clone()), tx);
            }
        })
        .build(p.k)
        .key(SEARCH_KEY);
    let body = popover(p, "recording-send", SEND_W, t("Send to"), send)
        .transition(rune::Transition::none())
        .h(SEND_H)
        .padding(SEND_INSET)
        .gap(SEND_INSET)
        .child(search);
    if hits.is_empty() {
        let message = t(match data.sessions {
            Sessions::Loading => "Looking for sessions…",
            Sessions::Failed => "Couldn't reach OpenCode",
            Sessions::Ready(_) => "No sessions match",
        });
        return body.child(
            row()
                .role("status")
                .h(ROW_H)
                .px(8.0)
                .center_y()
                .child(text(message).font(p.description()).color(p.muted())),
        );
    }
    let mut results = col()
        .key("recording-sessions")
        .role("listbox")
        .label(t("Sessions"));
    for (i, dest) in hits.into_iter().enumerate() {
        let dest = dest.clone();
        let mut item = row()
            .key(option_key(i))
            .h(ROW_H)
            .px(8.0)
            .gap(8.0)
            .center_y()
            .radius(p.k.radius.md)
            .role("option")
            .label(dest.name.clone())
            .checked(i == selected)
            .tab_index(-1)
            .press(p.k.c.pressed)
            .child(icon(&SESSION, 15.0).color(p.muted()).a11y_hidden())
            .child(label(p, &dest.name).a11y_hidden());
        if let Some(folder) = &dest.folder {
            item = item.label(format!("{} · {folder}", dest.name)).child(
                text(folder)
                    .font(p.meta())
                    .color(p.muted())
                    .single_line()
                    .truncate()
                    .max_w(120.0)
                    .a11y_hidden(),
            );
        }
        if i == selected {
            item = item.fill(p.k.c.hover);
        } else {
            item = item
                .on_pointer_move_local(move |s: &mut S, _, tx| send(s, Action::Highlight(i), tx));
        }
        results = results.child(
            item.on_press(move |s: &mut S, tx: &mut Tx| send(s, Action::Send(dest.clone()), tx)),
        );
    }
    body.child(
        col()
            .key("recording-session-scroll")
            .h(SESSION_VIEWPORT_H)
            .scroll(rune::ScrollSpec {
                stick_bottom: false,
            })
            .child(results)
            .scroll_bar_styled(scroll_style(p.k)),
    )
}

/// Resolution labels (including “Original”), estimate, media details and
/// output filename come from the current draft, formatted by the caller.
pub(crate) struct Export<'a> {
    pub resolutions: &'a [String],
    pub resolution: usize,
    pub resolution_open: bool,
    pub quality: Quality,
    pub tracks: &'a [Track],
    pub estimate: &'a str,
    pub details: &'a str,
    pub filename: &'a str,
    pub can_confirm: bool,
}

fn resolution<S: 'static>(
    p: Paint,
    draft: &Export<'_>,
    t: Translate,
    send: Dispatch<S>,
    layer: &mut Vec<El>,
) -> El {
    let open = draft.resolution_open;
    let current = draft.resolutions.get(draft.resolution).map(String::as_str);
    let trigger = Select::new::<&str>("recording-resolution-field", &[])
        .appearance(SelectAppearance::Inline)
        .current(current)
        .open(open)
        .disabled(draft.resolutions.is_empty())
        .trigger(p.k)
        .on_press(move |s: &mut S, tx: &mut Tx| send(s, Action::ResolutionOpen(!open), tx))
        .label(t("Resolution"))
        .a11y_value(current.unwrap_or_default());
    let mut menu = Menu::new("recording-resolution")
        .trigger(trigger)
        .placement(Placement::BottomEnd)
        .gutter(4.0)
        .min_width(RESOLUTION_W)
        .open(open)
        .on_close_tx(move |s: &mut S, tx| send(s, Action::ResolutionOpen(false), tx));
    for (i, name) in draft.resolutions.iter().enumerate() {
        menu = menu.item(
            MenuItem::new(name.clone())
                .checked(i == draft.resolution)
                .on_select_tx(move |s: &mut S, tx| send(s, Action::Resolution(i), tx)),
        );
    }
    row()
        .h(44.0)
        .px(INSET)
        .center_y()
        .gap(8.0)
        .child(label(p, &t("Resolution")))
        .child(menu.build(p.k, layer))
}

fn quality<S: 'static>(p: Paint, current: Quality, t: Translate, send: Dispatch<S>) -> El {
    let names = ["Low", "Medium", "Good", "High", "Maximum"].map(t);
    let selected = LEVELS.iter().position(|&level| level == current);
    // Equal fifths truncate Medium and Maximum. Give the kit a point width
    // so it can redistribute unused space from the shorter labels.
    let mut kit = p.k.clone();
    kit.ty.ui = kit.ty.text_xsmall;
    kit.c.layer_01 = if kit.dark {
        kit.c.bg_base
    } else {
        kit.c.layer_03
    };
    if kit.dark {
        kit.c.bg_base = kit.c.layer_03;
    }
    kit.segments_fit_labels = true;
    kit.metrics.segmented = Some(SegmentedMetrics {
        height: ROW_H,
        padding_x: 4.0,
        radius: kit.radius.md,
        inset: kit.radius.md - kit.radius.sm,
        gap: 2.0,
    });
    let title = t("Quality");
    let full = SHEET_W - 4.0 * INSET;
    let width = (full - measure(&title, p.k.ty.text_small).ceil() - INSET).clamp(0.0, 280.0);
    let segments = SegmentedControl::new(&names, selected)
        .width(Some(width))
        .label(title.clone())
        .on_pick(move |s: &mut S, i, tx| send(s, Action::Quality(LEVELS[i]), tx));
    let caption = label(p, &title).a11y_hidden();
    if segments.labels_fit(&kit) {
        row()
            .h(48.0)
            .px(INSET)
            .center_y()
            .gap(8.0)
            .child(caption)
            .child(segments.build(&kit).key("recording-quality"))
    } else {
        let segments = segments.width(Some(full));
        let segments = if segments.labels_fit(&kit) {
            segments
        } else {
            segments.fit().scrolls(true)
        };
        col()
            .px(INSET)
            .py(8.0)
            .gap(4.0)
            .child(caption)
            .child(segments.build(&kit).key("recording-quality"))
    }
}

fn sources<S: 'static>(p: Paint, tracks: &[Track], t: Translate, send: Dispatch<S>) -> El {
    let mut heading = row().h(28.0).center_y().child(label(p, &t("Audio")));
    if tracks.is_empty() {
        heading = heading.child(
            text(t("None recorded"))
                .font(p.row_title())
                .color(p.muted()),
        );
    }
    let mut body = card_surface(p, "recording-export-audio")
        .px(INSET)
        .pt(8.0)
        .child(heading);
    if tracks.is_empty() {
        return body.pb(8.0);
    }
    let kit = audio_kit(p);
    for track in tracks {
        let source = track.source;
        let name = format!("{} · {}%", source.name(t), track.percent.min(100));
        let line = row()
            .key(format!("include-{source:?}"))
            .h(36.0)
            .center_y()
            .child(label(p, &name).a11y_hidden());
        body = body.child(divider(p)).child(
            source_row(&kit, line, name, track.enabled, true)
                .on_press(move |s: &mut S, tx: &mut Tx| send(s, Action::Include(source), tx)),
        );
    }
    body
}

fn summary(p: Paint, draft: &Export<'_>, t: Translate) -> El {
    col()
        .key("recording-export-summary")
        .role("status")
        .px(2.0)
        .py(INSET)
        .gap(2.0)
        .child(
            row()
                .h(SUMMARY_LINE_H)
                .center_y()
                .justify_between()
                .child(label(p, &t("Estimated file size")).color(p.muted()))
                .child(
                    text(draft.estimate)
                        .font(p.tabular(p.k.ty.text_small))
                        .color(p.muted()),
                ),
        )
        .child(
            text(draft.details)
                .font(p.k.ty.text_xsmall)
                .color(p.muted())
                .min_h(SUMMARY_LINE_H),
        )
        .child(
            text(draft.filename)
                .font(p.k.ty.text_small)
                .color(p.text())
                .single_line()
                .truncate()
                .min_h(SUMMARY_LINE_H),
        )
}

/// Append the returned layers last at the window root. The menu needs to
/// follow the sheet so its own dismissal and keyboard scope take precedence.
pub(crate) fn export<S: 'static>(
    p: Paint,
    draft: Export<'_>,
    t: Translate,
    send: Dispatch<S>,
) -> Vec<El> {
    let mut menu = Vec::new();
    let settings = card_surface(p, "recording-export-settings")
        .child(resolution(p, &draft, t, send, &mut menu))
        .child(divider(p))
        .child(quality(p, draft.quality, t, send));
    let actions = row()
        .center_y()
        .justify_between()
        .child(
            Button::new(t("Cancel"))
                .variant(ButtonVariant::Neutral)
                .on_press(move |s: &mut S, tx: &mut Tx| send(s, Action::Cancel, tx))
                .build_push(p.k)
                .h(EXPORT_BUTTON_H)
                .px(METRICS.row_px)
                .key("recording-export-cancel"),
        )
        .child(
            Button::new(t("Export"))
                .variant(ButtonVariant::Contrast)
                .disabled(!draft.can_confirm || draft.resolution >= draft.resolutions.len())
                .on_press(move |s: &mut S, tx: &mut Tx| send(s, Action::Confirm, tx))
                .build_push(p.k)
                .h(EXPORT_BUTTON_H)
                .px(METRICS.row_px)
                .key("recording-export-confirm")
                .default_button(),
        );
    let title = t("Export recording");
    let sheet = surface(p, "recording-export", SHEET_W)
        .w_full()
        .max_w(SHEET_W)
        .padding(INSET)
        .shrink()
        .min_h(0.0)
        .role("dialog")
        .label(title.clone())
        .modal_tx(true, move |s: &mut S, tx| send(s, Action::Cancel, tx))
        .child(
            row()
                .h(26.0)
                .center_y()
                .child(text(title).font(p.display()).color(p.text())),
        )
        .child(
            col()
                .key("recording-export-body")
                .shrink()
                .min_h(0.0)
                .scroll(rune::ScrollSpec {
                    stick_bottom: false,
                })
                .child(col().pt(INSET).gap(INSET).child(settings).child(sources(
                    p,
                    draft.tracks,
                    t,
                    send,
                )))
                .child(summary(p, &draft, t))
                .scroll_bar_styled(scroll_style(p.k))
                .shrink()
                .min_h(0.0),
        )
        .child(actions);
    let layer = || col().absolute(0.0, 0.0).w_full().h_full().role("none");
    let mut layers = vec![
        layer()
            .key("recording-export-scrim")
            .fill(p.k.c.scrim)
            .on_press(move |s: &mut S, tx: &mut Tx| send(s, Action::Cancel, tx)),
        layer()
            .key("recording-export-layer")
            .center()
            .padding(INSET)
            .child(sheet),
    ];
    layers.append(&mut menu);
    layers
}
