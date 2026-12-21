//! Recording panel contents. The host owns panel movement, zoom and popovers.
//! All slot coordinates are local to the panel, including during a card zoom.

mod transport;

use rune::tok::space;
use rune::{Anim, Cursor, El, Key, TextEdit, Tx, el, icon, row, text};
use rune_kit::{Button, ButtonVariant, ControlSize, IconButton, IconButtonVariant, TextInput};
use rune_theme_opencode::icons::{CHEVRON_DOWN, EYE, SLIDERS};

use crate::rune_ui::capture_capsule::surface::measure;
use crate::rune_ui::controls::{METRICS, Paint};
use crate::rune_ui::icons::KEYBOARD;

const BUTTON: f32 = METRICS.row_h_compact;
const TRANSPORT: f32 = METRICS.nav_h;
const COMPACT: f32 = 750.0;
const STACKED: f32 = 530.0;
const NARROW: f32 = 410.0;
const NAME_PAD: f32 = 6.0;
const HEADER_GAP: f32 = 6.0;
const HEADER_BUTTON_PAD: f32 = 10.0;
const NAME_LIMIT: usize = 100;
/// Clearance kept between OS window controls (macOS traffic lights or
/// Windows/Linux caption buttons) and row 1 header controls.
pub(super) const CHROME_GAP: f32 = space::S2;

/// Header-local horizontal insets `(lead, trail)` reserved on row 1 for OS
/// window controls, relative to `layout.header`'s edges (`[edge, width - edge]`).
pub(super) fn header_chrome_insets(edge: f32, insets: rune::ChromeInsets) -> (f32, f32) {
    let lead = if insets.leading > 0.0 {
        (insets.leading + CHROME_GAP - edge).max(0.0)
    } else {
        0.0
    };
    let trail = if insets.trailing > 0.0 {
        (insets.trailing + CHROME_GAP - edge).max(0.0)
    } else {
        0.0
    };
    (lead, trail)
}

fn effective_header_width(width: f32, edge: f32, insets: rune::ChromeInsets) -> f32 {
    let (lead, trail) = header_chrome_insets(edge, insets);
    (width - lead - trail).max(0.0)
}

#[derive(Clone, Copy)]
pub(crate) struct Metrics {
    pub edge: f32,
    pub header_pad: f32,
    #[cfg(all(hex_live_knobs, target_os = "macos"))]
    playback_delta: f32,
    pub transport_pad: f32,
    pub precision_gap: f32,
    pub footer_pad: f32,
}

impl Default for Metrics {
    fn default() -> Self {
        Self {
            edge: 6.0,
            header_pad: 6.0,
            #[cfg(all(hex_live_knobs, target_os = "macos"))]
            playback_delta: 0.0,
            transport_pad: space::S2,
            precision_gap: METRICS.row_px,
            footer_pad: space::S3,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Layout {
    pub size: [f32; 2],
    pub insets: rune::ChromeInsets,
    pub header: [f32; 4],
    pub preview: [f32; 4],
    pub transport: [f32; 4],
    pub precision: Option<[f32; 4]>,
    pub timeline: [f32; 4],
    pub footer: [f32; 4],
}

impl Metrics {
    pub(super) fn current() -> Self {
        #[cfg(all(hex_live_knobs, target_os = "macos"))]
        if let Some(tuning) = crate::rune_ui::knobs::recording::current() {
            return Self {
                edge: tuning.edge,
                header_pad: tuning.header,
                playback_delta: tuning.playback_delta,
                transport_pad: tuning.transport,
                precision_gap: tuning.precision,
                footer_pad: tuning.footer,
            };
        }
        Self::default()
    }

    /// Supply the timeline's full well height and the precision strip's height
    /// without its trailing gap. With zero preview height this measures chrome.
    pub(crate) fn layout(
        self,
        width: f32,
        preview_h: f32,
        precision_h: Option<f32>,
        timeline_h: f32,
        insets: rune::ChromeInsets,
    ) -> Layout {
        let inner = (width - self.edge * 2.0).max(0.0);
        let mut y = 0.0;
        let mut slot = |pad: f32, height: f32, after: f32| {
            let rect = [self.edge, y + pad, inner, height.max(0.0)];
            y = rect[1] + rect[3] + after;
            rect
        };
        let effective_w = effective_header_width(width, self.edge, insets);
        let header_h = if effective_w <= STACKED {
            2.0 * BUTTON + 2.0
        } else {
            BUTTON
        };
        let header = slot(self.header_pad, header_h, self.header_pad);
        let preview = slot(0.0, preview_h, 0.0);
        let transport = slot(self.transport_pad, TRANSPORT, self.transport_pad);
        #[cfg(all(hex_live_knobs, target_os = "macos"))]
        let transport = {
            let [x, y, w, h] = transport;
            let delta = self.playback_delta.min(w * 0.5);
            [x + delta, y, w - 2.0 * delta, h]
        };
        let precision = precision_h.map(|h| slot(0.0, h, self.precision_gap));
        let timeline = slot(0.0, timeline_h, 0.0);
        let footer = slot(self.footer_pad, BUTTON, self.footer_pad);
        Layout {
            size: [width, y],
            insets,
            header,
            preview,
            transport,
            precision,
            timeline,
            footer,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Action {
    Close,
    Rename(String),
    Reset,
    Audio,
    Layers,
    Rate,
    Loop,
    Previous,
    PlayPause,
    Next,
    Zoom(f32),
    Precision,
    Shortcuts,
    Copy,
    Send,
    Export,
}

pub(crate) struct Bindings<S> {
    pub tr: fn(&str) -> &str,
    pub dispatch: fn(&mut S, Action, &mut Tx),
    pub rename: fn(&mut S) -> &mut Rename,
}

#[derive(Default)]
pub(crate) struct Rename {
    field: TextEdit,
    editing: bool,
}

impl Rename {
    pub(crate) fn editing(&self) -> bool {
        self.editing
    }

    fn finish(&mut self) -> Option<String> {
        if !std::mem::take(&mut self.editing) {
            return None;
        }
        self.field.focused = false;
        let raw = self.field.text.trim();
        let stem = match raw.rsplit_once('.') {
            Some((stem, ext)) if ext.eq_ignore_ascii_case("mp4") => stem.trim(),
            _ => raw,
        };
        (!stem.is_empty()).then(|| stem.to_owned())
    }
}

pub(crate) struct Data<'a> {
    /// Extension-free, committed name. Rename actions also omit the extension.
    pub stem: &'a str,
    pub rename: &'a Rename,
    pub changed: bool,
    pub dimensions: [u32; 2],
    pub audio: bool,
    pub playing: bool,
    pub looping: bool,
    pub rate: f32,
    pub zoom: f32,
    pub at_ms: u64,
    pub duration_ms: u64,
    /// Localized selection duration, or a status message during delivery.
    pub selection: &'a str,
    pub busy: bool,
    pub open: Option<Action>,
}

pub(crate) struct Slots {
    pub preview: El,
    pub precision: Option<El>,
    pub timeline: El,
}

fn place(element: El, [x, y, w, h]: [f32; 4]) -> El {
    element.absolute(x, y).size(w, h)
}

pub(crate) fn view<S: 'static>(
    p: Paint,
    layout: Layout,
    data: Data<'_>,
    slots: Slots,
    bindings: Bindings<S>,
) -> El {
    let [width, height] = layout.size;
    let radius = p.k.radius.lg;
    let preview = el()
        .key("recording-preview")
        .radius(radius)
        .clip_rounded(radius)
        .fill(p.k.c.layer_02)
        .child(slots.preview)
        .child(
            el().w_full()
                .h_full()
                .absolute(0.0, 0.0)
                .radius(radius)
                .border(p.hair, p.k.c.border_muted),
        );
    let mut panel = el()
        .key("recording-shell")
        .size(width, height)
        .hover_motion_within(Anim::INSTANT, Anim::INSTANT)
        .child(
            el().key("recording-header-drag")
                .absolute(0.0, 0.0)
                .size(width, layout.preview[1])
                .window_drag(),
        )
        .child(place(header(p, layout, &data, &bindings), layout.header))
        .child(place(preview, layout.preview))
        .child(place(
            transport::view(p, layout, &data, &bindings),
            layout.transport,
        ));
    if let (Some(rect), Some(strip)) = (layout.precision, slots.precision) {
        panel = panel.child(place(strip, rect));
    }
    panel
        .child(place(slots.timeline, layout.timeline))
        .child(place(footer(p, width, &data, &bindings), layout.footer))
}

fn filename<S: 'static>(p: Paint, data: &Data<'_>, b: &Bindings<S>, available: f32) -> El {
    let lens = b.rename;
    let label = (b.tr)("Recording filename");
    let font = p.k.ty.ui_compact;
    let width = |s: &str| {
        (measure(s, font).ceil() + 2.0 * NAME_PAD + 2.0)
            .max(BUTTON)
            .min(available.max(0.0))
    };
    if !data.rename.editing() {
        let stem = data.stem.to_owned();
        let name = format!("{stem}.mp4");
        let w = width(&name);
        return Button::new(&name)
            .variant(ButtonVariant::Ghost)
            .label_with(move |_, ink| {
                text(name)
                    .font(font)
                    .color(ink)
                    .single_line()
                    .truncate()
                    .min_w(0.0)
                    .shrink()
            })
            .on_press(move |s: &mut S, tx: &mut Tx| {
                let edit = lens(s);
                edit.field = TextEdit::new(stem.clone());
                edit.field.set_selection(0, stem.len());
                edit.field.focused = true;
                edit.editing = true;
                tx.focus_when_shown("recording-name-edit", false);
            })
            .build(p.k)
            .key("recording-name")
            .label(format!("{label}: {}.mp4", data.stem))
            .cursor(Cursor::Text)
            .size(w, BUTTON)
            .px(NAME_PAD);
    }
    let dispatch = b.dispatch;
    let commit = move |s: &mut S, tx: &mut Tx| {
        if let Some(stem) = lens(s).finish() {
            dispatch(s, Action::Rename(stem), tx);
        }
    };
    let field = &data.rename.field;
    // Plain TextInput still reserves its own insets and caret space.
    let w = (width(&field.text) + space::S2).min(available.max(0.0));
    row()
        .key("recording-name-edit")
        .size(w, BUTTON)
        .radius(p.k.radius.md)
        .fill(p.k.c.hover)
        .box_shadow(rune::Shadow {
            spread: 2.0,
            color: p.k.c.border_focus,
            ..Default::default()
        })
        .child(
            TextInput::new(field)
                .plain()
                .text_style(font)
                .height(BUTTON)
                .width(Some(w))
                .label(label)
                .max_len(NAME_LIMIT)
                .on_edit(move |s: &mut S| &mut lens(s).field)
                .on_key(move |s: &mut S, e, tx| {
                    if e.key != Key::Escape {
                        return false;
                    }
                    *lens(s) = Rename::default();
                    tx.blur();
                    true
                })
                .on_submit(move |s: &mut S, tx| {
                    commit(s, tx);
                    tx.blur();
                })
                .on_blur(commit)
                .build(p.k),
        )
}

static RESET: rune::Icon = rune::Icon {
    name: "recording-reset",
    view: 24.0,
    body: r#"<path d="M3 5v6h6M4 10a8.5 8.5 0 1 1 1 7" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"/>"#,
};

fn header<S: 'static>(p: Paint, layout: Layout, d: &Data<'_>, b: &Bindings<S>) -> El {
    let tr = b.tr;
    let dispatch = b.dispatch;
    let width = layout.size[0];
    let [edge, header_top, w, h] = layout.header;
    let (lead, trail) = header_chrome_insets(edge, layout.insets);
    let effective_w = (width - lead - trail).max(0.0);
    let stacked = effective_w <= STACKED;
    let compact = effective_w <= COMPACT;
    let [x, y] = d.dimensions;
    let dimensions = format!("{x} × {y}");
    let meta = p.tabular(if compact && !stacked {
        p.meta()
    } else {
        p.k.ty.text_xsmall
    });
    // Row 1 (`y_local = 0`) clears OS window controls on both sides (`lead` on
    // the left, `trail` on the right). In stacked 2-row mode (`h = 58`), row 2
    // sits below the macOS traffic-light band and uses the full header width;
    // if trailing caption buttons extend into row 2's top edge, clear `trail`
    // on row 2 too.
    let row2_top = header_top + (h - BUTTON);
    let row2_trail = if stacked && layout.insets.trailing > 0.0 && layout.insets.height > row2_top {
        trail
    } else {
        0.0
    };
    let mut right = if stacked { w - row2_trail } else { w - trail };
    let row2_panel_w = (w - row2_trail) + 2.0 * edge;
    let mut bar = el().key("recording-header").window_drag();
    for (action, key, title, help, glyph) in [
        (
            Action::Audio,
            "recording-audio-button",
            tr("Audio"),
            tr("Audio controls"),
            &SLIDERS,
        ),
        (
            Action::Layers,
            "recording-layers-button",
            tr("Layers"),
            tr("Layers"),
            &EYE,
        ),
    ] {
        if action == Action::Audio && !d.audio {
            continue;
        }
        let show_label = !compact || (stacked && row2_panel_w > NARROW);
        let mut button = Button::new(title)
            .variant(ButtonVariant::Ghost)
            .disabled(action == Action::Layers && d.busy)
            .expanded(d.open.as_ref() == Some(&action))
            .on_press(move |s: &mut S, tx: &mut Tx| dispatch(s, action.clone(), tx));
        let mut size = 2.0 * HEADER_BUTTON_PAD + METRICS.icon;
        if show_label {
            let font = p.k.ty.ui_compact;
            size += space::S1 + measure(title, font).ceil();
            button = button
                .label_with(move |_, ink| text(title).font(font).color(ink).single_line())
                .leading(icon(glyph, METRICS.icon).color(p.muted()));
        } else {
            button = button.label_with(move |_, ink| icon(glyph, METRICS.icon).color(ink));
        }
        if !compact {
            size += space::S1 + 14.0;
            button = button.trailing(icon(&CHEVRON_DOWN, 14.0).color(p.muted()));
        }
        right -= size;
        bar = bar.child(
            button
                .build(p.k)
                .key(key)
                .label(help)
                .help(help)
                .px(HEADER_BUTTON_PAD)
                .gap(space::S1)
                .absolute(right, h - BUTTON)
                .size(size, BUTTON),
        );
        right -= HEADER_GAP;
    }
    let dim_w = measure(&dimensions, meta).ceil();
    right -= dim_w;
    bar = bar.child(
        row()
            .center_y()
            .absolute(right, h - BUTTON)
            .size(dim_w, BUTTON)
            .child(text(dimensions).font(meta).color(p.muted()).single_line()),
    );
    if d.changed {
        let reset = tr("Reset");
        let mut button = Button::new(reset)
            .variant(ButtonVariant::GhostMuted)
            .help(tr("Reset clip"))
            .shortcut("R")
            .on_press(move |s: &mut S, tx: &mut Tx| dispatch(s, Action::Reset, tx));
        let mut size = 2.0 * HEADER_BUTTON_PAD + METRICS.icon;
        if compact {
            button = button.label_with(|_, ink| icon(&RESET, METRICS.icon).color(ink));
        } else {
            size += space::S1 + measure(reset, p.label()).ceil();
            button = button.leading_with(|ink| icon(&RESET, METRICS.icon).color(ink));
        }
        right -= size + HEADER_GAP;
        bar = bar.child(
            button
                .build(p.k)
                .key("recording-reset")
                .label(tr("Reset clip"))
                .gap(space::S1)
                .px(HEADER_BUTTON_PAD)
                .absolute(if stacked { 0.0 } else { right }, h - BUTTON)
                .size(size, BUTTON),
        );
    }
    let row1_right = if stacked {
        w - trail
    } else {
        right - HEADER_GAP
    };
    let available = (row1_right - lead).max(0.0);
    bar.child(filename(p, d, b, available).absolute(lead, 0.0))
}

fn footer<S: 'static>(p: Paint, width: f32, d: &Data<'_>, b: &Bindings<S>) -> El {
    let tr = b.tr;
    let dispatch = b.dispatch;
    let shortcuts = tr("Keyboard shortcuts");
    let compact = width <= STACKED;
    let narrow = width <= NARROW;
    let mut bar = row()
        .key("recording-footer")
        .center_y()
        .child(
            IconButton::from_el(icon(&KEYBOARD, 18.0).color(
                if d.open == Some(Action::Shortcuts) {
                    p.text()
                } else {
                    p.muted()
                },
            ))
            .variant(IconButtonVariant::GhostMuted)
            .side(BUTTON)
            .label(shortcuts)
            .help(shortcuts)
            .expanded(d.open == Some(Action::Shortcuts))
            .on_press(move |s: &mut S, tx: &mut Tx| dispatch(s, Action::Shortcuts, tx))
            .build(p.k)
            .key("recording-shortcuts-button"),
        )
        .child(el().w(space::S2))
        .child(
            text(d.selection)
                .font(p.tabular(if narrow { p.meta() } else { p.k.ty.text_xsmall }))
                .color(p.muted())
                .single_line()
                .truncate()
                .min_w(0.0)
                .grow(1.0)
                .shrink(),
        );
    for (key, label, action) in [
        ("recording-copy", tr("Copy"), Action::Copy),
        ("recording-send-button", tr("Send to"), Action::Send),
        ("recording-export-button", tr("Export"), Action::Export),
    ] {
        let export = action == Action::Export;
        let pad = match (export, compact, narrow) {
            (_, _, true) => 6.0,
            (true, true, false) => 10.0,
            (true, false, false) => METRICS.row_px,
            _ => space::S3,
        };
        let mut button = Button::new(label)
            .control_size(ControlSize::Large)
            .variant(ButtonVariant::Ghost)
            .disabled(d.busy);
        if export {
            bar = bar.child(el().w(space::S2));
        }
        if action == Action::Send {
            button = button.expanded(d.open == Some(Action::Send));
        }
        let font = if compact && export {
            p.k.ty.text_xsmall_medium
        } else if compact {
            p.k.ty.text_xsmall
        } else if export {
            p.label()
        } else {
            p.k.ty.ui
        };
        let shown = label.to_owned();
        let ink = if export { p.k.c.bg_base } else { p.text() };
        let mut button = button
            .label_with(move |_, _| text(shown).font(font).color(ink).single_line())
            .on_press(move |s: &mut S, tx: &mut Tx| dispatch(s, action.clone(), tx))
            .build(p.k)
            .key(key)
            .px(pad)
            .h(BUTTON);
        if export {
            // The recording action uses a flat inverse surface in both themes.
            let fill = p.text();
            button = button.fill(fill);
            if !d.busy {
                button = p.k.interactive_with(
                    button,
                    p.k.on(p.k.c.contrast_hover, fill),
                    p.k.on(p.k.c.contrast_pressed, fill),
                );
            }
        }
        bar = bar.child(button);
    }
    bar
}
