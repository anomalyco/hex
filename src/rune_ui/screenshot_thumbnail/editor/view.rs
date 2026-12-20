//! The editor's panel: its toolbar, the shot with its marks and crop, and
//! the Send to… list.

mod sessions;

use std::time::Duration;

use rune::tok::space;
use rune::{
    Anim, Cursor, Cx, Drag, El, Phase, PopupMenu, Spring, SpringPair, Transition, Tx, el, row, text,
};
use rune_kit::{Button, ButtonVariant, ControlSize, IconButton, IconButtonVariant};

use super::clip::{Clip, Grip, duration_label, position_label, size_label};
use super::marks::Tool;
use super::{
    Editor, GAP, Layout, Listen, MARGIN, MARKUP_W, MIN_W, Out, PAD, Pressed, SendList, Sessions,
    Shot, TOOLS_H, clamp_panel, clip, layers, matching, notes, render, toolbar, topbar,
    words_height, zoom,
};
use crate::app_settings::ExportSize;
use crate::desktop::i18n::tr;
use crate::rune_ui::capture_capsule::surface::{self, CHIP_H, CHIP_PX, SHELL_RADIUS, medium};
use crate::rune_ui::controls::{METRICS, PAUSE, PLAY, Paint};

/// The panel's corner, the capsule's and the thumbnail's.
const RADIUS: f32 = SHELL_RADIUS;
/// The shot's and the chips' corners, concentric with the panel's.
const INNER_RADIUS: f32 = RADIUS - PAD;
/// The open Send to… list.
const LIST_W: f32 = 320.0;
const ROW_H: f32 = 32.0;
/// Calm critically-damped entrance (`SETTLE`) and faster exit (`SNAP_EXIT`).
/// Reduce Motion fades.
const ENTER: Spring = Spring::new(0.28, 0.0);
const LEAVE: Spring = Spring::new(0.20, 0.0);
const REDUCED: Spring =
    crate::rune_ui::capture_capsule::tuning::spring(crate::rune_hud::spring::REDUCED_FADE);
/// How small it grows from when opened directly (without a card zoom).
const ENTER_SCALE: f32 = 0.96;

impl Editor {
    pub(super) fn layout(&self) -> Layout {
        #[cfg(any(target_os = "macos", all(test, target_os = "linux")))]
        if let (Some(recording), Some(_)) = (&self.recording, &self.clip) {
            return recording.layout(self);
        }
        let markup = self.v11();
        if markup
            && (self.gesture.is_some()
                || self.image_drag.is_some()
                || self.pending_image_click.is_some())
            && let Some(layout) = self.idle_layout.get()
        {
            return layout;
        }
        let [sw, sh] = self.screen;
        let scale = self.picture().map_or(1.0, |shot| shot.scale);
        let [_, _, w, h] = self.viewport();
        let words = self.words();
        let strip_h = if self.clip.is_some() {
            clip::STRIP_H + GAP
        } else {
            0.0
        };
        let room_w = (sw - 2.0 * (MARGIN + PAD)).max(1.0);
        let min_panel = if markup {
            (sw - 2.0 * PAD).clamp(MIN_W, MARKUP_W).min(sw)
        } else {
            MIN_W
        };
        let min_inner = (min_panel - 2.0 * PAD).max(1.0);
        let words_at = |width| {
            if self.shows_words() {
                words_height(&words, width)
            } else {
                0.0
            }
        };
        let room_h = sh - 2.0 * (MARGIN + PAD + GAP) - strip_h;
        // Only a narrow crop may grow to twice its native size.
        let native = 1.0 / scale.max(1.0);
        let cap = if w * native < MIN_W * 0.5 {
            2.0 * native
        } else {
            native
        };
        let width_fit = (room_w / w).min(cap);
        let reserved = words_at(if markup { min_inner } else { room_w });
        // A one-pixel strip can shrink below half a point when fitted.
        // A rounded-up crop can reveal a sliver of the adjacent source pixels.
        let extent = |points: f32| {
            if markup && self.tool != Tool::Crop && self.crop.is_some() {
                points
            } else {
                points.round().max(1.0)
            }
        };
        // Try the widest possible image first. Each extra row can only shrink
        // the available width, so at most three row heights need measuring.
        let fit_at = |bar_h: f32| width_fit.min((room_h - bar_h - reserved).max(1.0) / h);
        let mut fit = fit_at(if markup { TOOLS_H } else { CHIP_H });
        let (inner, rows) = loop {
            let inner = extent(w * fit).max(min_inner);
            let rows = topbar::rows(self, inner);
            fit = fit.min(fit_at(rows.height));
            if extent(w * fit).max(min_inner) == inner {
                break (inner, rows);
            }
        };
        let iw = extent(w * fit);
        let ih = extent(h * fit);
        let pw = inner + 2.0 * PAD;
        let words_h = words_at(inner);
        let iy = PAD + rows.height + GAP;
        let sy = iy + ih + GAP;
        let ph = sy + strip_h + words_h + PAD;
        let pos = self.pos.unwrap_or([(sw - pw) * 0.5, (sh - ph) * 0.5]);
        let [x, y] = clamp_panel(pos, [pw, ph], self.screen);
        let layout = Layout {
            panel: [x, y, pw, ph],
            bar_h: rows.height,
            actions: rows.actions,
            history_above: rows.history_above,
            extras_above: rows.extras_above,
            options: rows.options,
            image: [((pw - iw) * 0.5).round(), iy, iw, ih],
            transport: [PAD, sy, clip::TRANSPORT_W, strip_h - GAP],
            strip: [
                PAD + clip::TRANSPORT_W + GAP,
                sy,
                inner - clip::TRANSPORT_W - GAP,
                strip_h - GAP,
            ],
            words: [PAD, sy + strip_h, inner, words_h],
            fit,
        };
        self.idle_layout.set(markup.then_some(layout));
        layout
    }
}

pub(crate) fn view(s: &Editor, cx: &mut Cx<Editor>) -> El {
    let p = Paint::new(cx.system_dark(), cx.env().scale);
    let root = el()
        .key("screenshot-editor")
        .w_full()
        .h_full()
        .hover_motion_within(Anim::INSTANT, Anim::INSTANT);
    let Some(shot) = s.picture().filter(|_| s.on || s.zooming_out()) else {
        return root;
    };
    let k = p.k;
    let markup = s.v11();
    if markup {
        s.format.set_paint(p);
        s.notes.set_paint(p);
    }
    let layout = s.layout();
    let [x, y, w, h] = layout.panel;
    let mut panel = el()
        .key("panel")
        .absolute(x, y)
        .size(w, h)
        .radius(RADIUS)
        .fill(k.c.bg_base)
        .role("dialog")
        .label(if s.clip.is_some() {
            tr("Screen recording")
        } else {
            tr("Screenshot")
        });
    for shadow in &k.elevation.overlay {
        panel = panel.box_shadow(*shadow);
    }
    // When zooming from a card, `zoom::chrome` is the single authority for the
    // panel's opacity reveal so no competing scale/opacity transition fights it.
    let travel = if s.zoom.is_some() && !cx.is_reduced_motion() {
        Transition::none()
    } else if cx.is_reduced_motion() {
        Transition::opacity().springs(SpringPair::new(REDUCED, REDUCED))
    } else {
        Transition::opacity()
            .combined(Transition::scale_anchor(
                ENTER_SCALE,
                rune::Vec2::new(0.5, 0.5),
            ))
            .springs(SpringPair::new(ENTER, LEAVE))
    };
    let mut panel = zoom::chrome(s, panel)
        .hit()
        .on_drag(|s: &mut Editor, d: &mut Drag, tx: &mut Tx| {
            match d.phase {
                Phase::Down => {
                    let [x, y, ..] = s.layout().panel;
                    s.grab = [x, y];
                    s.keys();
                }
                Phase::Move | Phase::Up => {
                    tx.instant();
                    let [.., w, h] = s.layout().panel;
                    s.pos = Some(clamp_panel(
                        [s.grab[0] + d.dx, s.grab[1] + d.dy],
                        [w, h],
                        s.screen,
                    ));
                    if let Some(list) = &s.send {
                        tx.scroll_into_view(send_key(list.selected));
                    }
                }
            }
            tx.wake_after(Duration::ZERO);
        })
        .transition(travel);
    #[cfg(any(target_os = "macos", all(test, target_os = "linux")))]
    if let (Some(recording), Some(clip)) = (&s.recording, &s.clip) {
        let panel = recording.view(p, s, clip, shot, panel, cx.is_reduced_motion());
        return root
            .child(panel)
            .children(zoom::flying(p, s))
            .children(recording.export_sheet(p, s));
    }
    panel = panel
        .child(
            el().absolute(0.0, 0.0)
                .size(w, h)
                .radius(RADIUS)
                .border(p.hair, k.c.border_weak),
        )
        .child(main_bar(p, s, &layout).absolute(PAD, PAD));
    if layout.options[3] > 0.0 {
        let options = toolbar::options(s, &layout);
        panel = panel.child(if layout.options[2] < toolbar::options_width(s) {
            options.scroll_x()
        } else {
            options
        });
    }
    panel = panel.child(canvas_el(p, s, shot, layout));
    if let Some(clip) = &s.clip {
        panel = panel
            .child(transport_el(p, clip, layout))
            .child(strip_el(p, clip, layout));
    }
    let mut panel =
        layers::panel_drop_target(panel.child(words_el(p, s, layout)), s.clip.is_none());
    if markup && s.send.is_none() {
        panel = panel
            .children(notes::overlay(s, &layout))
            .children(toolbar::popup(s, &layout));
    }
    if s.clip.is_some()
        && let Some(list) = &s.send
    {
        panel = panel.child(sessions::send_list(p, list, w));
    }
    root.child(panel)
        .children(
            s.send
                .as_ref()
                .filter(|_| s.clip.is_none())
                .map(|list| send_list(p, list, &layout, s.screen)),
        )
        .children(zoom::flying(p, s))
}

/// The shot, its marks, and the crop, taking the drags that draw.
fn canvas_el(p: Paint, s: &Editor, shot: &Shot, layout: Layout) -> El {
    let k = p.k;
    let [ix, iy, iw, ih] = layout.image;
    let fit = layout.fit;
    let scale = shot.scale;
    let cursor = match (s.selected_image.is_some(), s.tool) {
        (true, _) | (_, Tool::Select) => Cursor::Default,
        (false, Tool::Text) => Cursor::Text,
        _ => Cursor::Crosshair,
    };
    let image = el()
        .key("shot")
        .absolute(ix, iy)
        .size(iw, ih)
        .radius(INNER_RADIUS)
        .fill(k.c.layer_02)
        .clip_rounded(INNER_RADIUS)
        .instant_changes();
    let mut image = zoom::panel_shot(s, image);
    if s.clip.is_some() {
        image = image.pixels_fit(shot.image.pixels(), rune::SurfaceFit::Fit);
    } else {
        let marks = render::canvas_marks(s, fit, scale, p);
        if s.v11() && s.tool != Tool::Crop && s.crop.is_some() {
            let [x, y, ..] = s.viewport();
            image = image.child(
                el().key("crop-source")
                    .absolute(-x * fit, -y * fit)
                    .size(shot.size[0] as f32 * fit, shot.size[1] as f32 * fit)
                    .instant_changes()
                    .children(marks),
            );
        } else {
            image = image.children(marks);
        }
    }
    if let Some(player) = s
        .clip
        .as_ref()
        .filter(|_| !s.zooming())
        .and_then(Clip::movie)
    {
        image = image.child(
            el().key("movie")
                .absolute(0.0, 0.0)
                .size(iw, ih)
                .radius(INNER_RADIUS)
                .video(player, rune::SurfaceFit::Fit),
        );
    }
    if s.drop_hover {
        image = image.child(layers::drop_hover_overlay(p, [iw, ih], INNER_RADIUS));
    }
    let crop = match s.cropping {
        Some((a, b)) => Some([
            a[0].min(b[0]),
            a[1].min(b[1]),
            (a[0] - b[0]).abs(),
            (a[1] - b[1]).abs(),
        ]),
        None if !s.v11() || s.tool == Tool::Crop => s.crop,
        None => None,
    };
    if let Some([cx, cy, cw, ch]) = crop {
        let [cx, cy, cw, ch] = [cx * fit, cy * fit, cw * fit, ch * fit];
        let shade = k.alpha(k.c.black, 0.55);
        for [x, y, w, h] in [
            [0.0, 0.0, iw, cy],
            [0.0, cy + ch, iw, ih - cy - ch],
            [0.0, cy, cx, ch],
            [cx + cw, cy, iw - cx - cw, ch],
        ] {
            if w > 0.0 && h > 0.0 {
                image = image.child(el().absolute(x, y).size(w, h).fill(shade));
            }
        }
        let line = if s.v11() { space::S1 * 0.5 } else { 1.0 };
        image = image.child(
            el().key("crop-outline")
                .absolute(cx, cy)
                .size(cw, ch)
                .border(line, k.c.white),
        );
        if s.v11() {
            let side = space::S2;
            for x in [cx, cx + cw] {
                for y in [cy, cy + ch] {
                    image = image.child(
                        el().absolute(x - side * 0.5, y - side * 0.5)
                            .size(side, side)
                            .fill(k.c.white)
                            .border(p.hair, shade),
                    );
                }
            }
        }
    }
    // Paint passive shading over the marks. Only the clipped viewport owns input.
    let image = image.child(
        el().absolute(0.0, 0.0)
            .size(iw, ih)
            .radius(INNER_RADIUS)
            .border(p.hair, k.alpha(k.c.text_base, 0.14)),
    );
    layers::attach_canvas_input(image, s.clip.is_none(), cursor, fit)
}

/// The tools and actions share one row when they fit. A recording shows
/// export size and trim duration in place of drawing tools.
fn main_bar(p: Paint, s: &Editor, layout: &Layout) -> El {
    let k = p.k;
    let [x, y, w, height] = layout.actions;
    let markup = s.v11();
    let action = |button: Button| {
        if markup {
            button
                .control_size(ControlSize::Regular)
                .build(k)
                .h(METRICS.row_h_compact)
        } else {
            push(k, button)
        }
    };
    let mut bar = row().center_y().gap(topbar::ACTION_GAP).size(w, height);
    if let Some(clip) = &s.clip {
        let [from, to] = clip.trim;
        bar = bar.child(export_size(k, s)).child(
            text(format!("{} – {}", position_label(from), duration_label(to)))
                .key("span")
                .font(medium())
                .color(p.muted())
                .single_line()
                .px(6.0),
        );
    } else if !markup {
        bar = topbar::legacy(bar, p, s);
    }
    bar = bar.child(topbar::status(p, s));
    if markup && !layout.history_above {
        bar = bar.child(topbar::history_group(p, s));
    }
    let extras = |mut bar: El| {
        if s.failed.is_some() {
            bar = bar.child(action(
                Button::new(tr("Retry"))
                    .variant(ButtonVariant::Ghost)
                    .on_press(|s: &mut Editor, tx: &mut Tx| s.retry(tx)),
            ));
        }
        if topbar::narrate(s) {
            bar = bar.child(action(
                Button::new(tr("Narrate"))
                    .variant(ButtonVariant::Ghost)
                    .on_press(|s: &mut Editor, tx: &mut Tx| s.annotate(tx)),
            ));
        }
        bar
    };
    if !layout.extras_above {
        bar = extras(bar);
    }
    bar = bar.child(action(
        Button::new(pressed_label(s, Pressed::Copy, tr("Copy")))
            .variant(ButtonVariant::Contrast)
            .on_press(|s: &mut Editor, tx: &mut Tx| s.deliver(Out::Copy, tx)),
    ));
    if s.clip.is_some() {
        bar = bar.child(push(
            k,
            Button::new(pressed_label(s, Pressed::Save, tr("Export")))
                .variant(ButtonVariant::Ghost)
                .on_press(|s: &mut Editor, tx: &mut Tx| s.choose_save(tx)),
        ));
    }
    bar = bar.child(action(
        Button::new(pressed_label(s, Pressed::Send, tr("Send to…")))
            .variant(ButtonVariant::Ghost)
            .expanded(s.send.is_some())
            .on_press(|s: &mut Editor, tx: &mut Tx| {
                tx.blur();
                s.open_send();
            }),
    ));
    let close = IconButton::new(k.glyph.close);
    let close = if markup {
        bar = bar.child(notes::more(p, s));
        close
            .control_size(ControlSize::Regular)
            .side(METRICS.row_h_compact)
    } else {
        close.control_size(ControlSize::Large)
    };
    let bar = bar.child(
        close
            .variant(IconButtonVariant::Ghost)
            .label(tr("Close"))
            .help(tr("Close"))
            .on_press(|s: &mut Editor, tx: &mut Tx| s.close(tx))
            .build(k)
            .key("close"),
    );
    if !markup {
        return bar;
    }
    let inner = layout.panel[2] - 2.0 * PAD;
    let inline = layout.options[0] > PAD;
    let mut result = el()
        .size(inner, layout.bar_h)
        .child(topbar::tools(p, s, inner, inline).absolute(0.0, 0.0));
    if layout.history_above {
        let start = if inline {
            layout.options[0] - PAD + layout.options[2]
        } else {
            topbar::TOOLS_W
        };
        let history = row()
            .absolute(start, 0.0)
            .size(inner - start, TOOLS_H)
            .center_y()
            .justify_end()
            .gap(topbar::ACTION_GAP)
            .child(topbar::history_group(p, s));
        result = result.child(if layout.extras_above {
            extras(history)
        } else {
            history
        });
    }
    let bar = bar.key("markup-actions").absolute(x - PAD, y - PAD);
    result.child(if layout.panel[2] < MIN_W {
        bar.scroll_x()
    } else {
        bar
    })
}

/// `label`, or how far the export pressed on it is.
fn pressed_label(s: &Editor, pressed: Pressed, label: &str) -> String {
    match s.exporting {
        Some((on, done)) if on == pressed => format!("{}%", (done * 100.0).floor()),
        _ => label.to_owned(),
    }
}

/// The size a recording exports at and about how large it comes out; a
/// press picks another, each with its own estimate.
fn export_size(k: &rune_kit::Kit, s: &Editor) -> El {
    let size = s.export_size;
    let label = |size: ExportSize| match s.estimate(size) {
        Some(bytes) if bytes > 0 => {
            format!("{} · {}", tr(size.name()), estimate_label(size, bytes))
        }
        _ => tr(size.name()).to_owned(),
    };
    let title = label(size);
    let options: Vec<(String, String)> = ExportSize::ALL
        .into_iter()
        .map(|size| (size.id().to_owned(), label(size)))
        .collect();
    let shown = title.clone();
    let button = Button::new(title)
        .variant(ButtonVariant::Outline)
        .help(tr("Export size"))
        .label_with(move |font, ink| {
            row()
                .center_y()
                .gap(4.0)
                .child(text(shown).font(font).color(ink).single_line())
                .child(rune::icon(&rune_theme_opencode::icons::CHEVRON_DOWN, 10.0).color(ink))
        })
        .on_press(move |_: &mut Editor, tx: &mut Tx| {
            let menu = PopupMenu::picker(options.clone(), size.id());
            tx.popup_menu(menu, "export-size", |s: &mut Editor, picked, tx| {
                if let Some(size) = ExportSize::ALL
                    .into_iter()
                    .find(|size| Some(size.id()) == picked)
                {
                    s.pick_export_size(size);
                    tx.animated();
                }
            });
        });
    push(k, button).key("export-size")
}

/// An estimate as the picker shows it: as recorded it's the file's share,
/// close to exact; shrunk, it's a guess.
fn estimate_label(size: ExportSize, bytes: u64) -> String {
    match size {
        ExportSize::Original => size_label(bytes),
        _ => format!("~{}", size_label(bytes)),
    }
}

/// Under the shot: what was said over it. While a dictation goes the
/// words end with where it's at; with nothing said and nothing going, the
/// row is gone, leaving the shot the room.
fn words_el(p: Paint, s: &Editor, layout: Layout) -> El {
    let k = p.k;
    let [x, y, w, h] = layout.words;
    if s.clip.is_some() {
        let words = s.words();
        let words = if words.is_empty() {
            text(tr("Nothing was said")).color(p.faint())
        } else {
            text(words.into_owned()).color(p.text())
        };
        return row()
            .key("words")
            .absolute(x, y)
            .size(w, h)
            .py(space::S1)
            .center_y()
            .child(
                words
                    .font(medium())
                    .max_lines(super::WORDS_LINES)
                    .grow(1.0)
                    .min_w(0.0),
            );
    }
    if !s.shows_words() {
        return el().key("words").absolute(x, y).size(w, 0.0);
    }
    let status = match s.listen {
        Listen::Idle => None,
        Listen::Recording => Some(tr("Listening…")),
        Listen::Transcribing => Some(surface::processing()),
    };
    let mut line = row()
        .grow(1.0)
        .h_full()
        .py(space::S1)
        .center_y()
        .gap(space::S2);
    if s.words.is_empty() {
        if let Some(status) = status {
            line = line.child(
                text(status)
                    .font(medium())
                    .color(p.muted())
                    .max_lines(super::WORDS_LINES)
                    .grow(1.0)
                    .min_w(0.0),
            );
        }
    } else {
        line = line.child(
            text(&s.words)
                .font(medium())
                .color(p.text())
                .max_lines(super::WORDS_LINES)
                .grow(1.0)
                .min_w(0.0),
        );
        if let Some(status) = status {
            line = line.child(
                text(status)
                    .font(surface::small())
                    .color(p.muted())
                    .single_line(),
            );
        }
    }
    let mut bar = row().key("words").absolute(x, y).size(w, h).child(line);
    if !s.words.is_empty() && s.listen == Listen::Idle {
        bar = bar.child(
            IconButton::new(k.glyph.close)
                .variant(IconButtonVariant::Ghost)
                .control_size(ControlSize::Large)
                .label(tr("Clear words"))
                .help(tr("Clear words"))
                .on_press(|s: &mut Editor| s.words.clear())
                .build(k)
                .key("clear-words")
                .self_start(),
        );
    }
    bar
}

/// A handle's width, at each end of the span kept.
const HANDLE_W: f32 = 12.0;
const PLAYHEAD_W: f32 = 3.0;
/// How near a handle, in points, a press takes it rather than the playhead.
const HANDLE_REACH: f32 = 16.0;

/// Play or Pause, and where the playhead is of the whole recording.
fn transport_el(p: Paint, clip: &Clip, layout: Layout) -> El {
    let k = p.k;
    let [x, y, w, h] = layout.transport;
    let name = if clip.playing {
        tr("Pause")
    } else {
        tr("Play")
    };
    let play = IconButton::new(if clip.playing { &PAUSE } else { &PLAY })
        .variant(IconButtonVariant::Ghost)
        .control_size(ControlSize::Large)
        .label(name)
        .help(name)
        .shortcut("Space")
        .on_press(|s: &mut Editor, tx: &mut Tx| {
            if let Some(clip) = &mut s.clip {
                clip.toggle_play();
            }
            tx.wake_after(Duration::ZERO);
        })
        .build(k)
        .key("play");
    row()
        .key("transport")
        .absolute(x, y)
        .size(w, h)
        .center_y()
        .gap(4.0)
        .child(play)
        .child(
            text(format!(
                "{} / {}",
                position_label(clip.at_ms),
                duration_label(clip.duration_ms)
            ))
            .key("time")
            .font(surface::small())
            .color(p.muted())
            .single_line(),
        )
}

/// A recording's filmstrip: its frames side by side, the span kept framed
/// between two handles with the rest dimmed, and the playhead. A press
/// near a handle drags it; anywhere else it moves the playhead. Either
/// shows the frame there above.
fn strip_el(p: Paint, clip: &Clip, layout: Layout) -> El {
    let k = p.k;
    let [x, y, w, h] = layout.strip;
    let duration = clip.duration_ms.max(1) as f32;
    let at = |ms: u64| (ms as f32 / duration * w).clamp(0.0, w).round();
    // Cells keep the movie's shape at any strip width, each showing the
    // frame nearest its middle, so a narrow editor still shows whole frames.
    let aspect = clip
        .frames
        .first()
        .map(|(_, shot)| shot.size[0] as f32 / shot.size[1].max(1) as f32)
        .unwrap_or(16.0 / 10.0);
    let cells = ((w / (h * aspect)).round() as usize).max(1);
    let cell = w / cells as f32;
    let mut strip = el()
        .key("strip")
        .absolute(x, y)
        .size(w, h)
        .radius(INNER_RADIUS)
        .fill(k.c.layer_02)
        .clip_rounded(INNER_RADIUS)
        .instant_changes();
    for i in 0..cells {
        let Some((_, frame)) = clip
            .frames
            .get((i * 2 + 1) * clip.frames.len() / (cells * 2))
        else {
            continue;
        };
        strip = strip.child(
            el().absolute((i as f32 * cell).floor(), 0.0)
                .size(cell.ceil() + 1.0, h)
                .pixels_fit(frame.image.pixels(), rune::SurfaceFit::Fill),
        );
    }
    let (a, b) = (at(clip.trim[0]), at(clip.trim[1]));
    let shade = k.alpha(k.c.bg_base, 0.72);
    if a > 0.0 {
        strip = strip.child(el().absolute(0.0, 0.0).size(a, h).fill(shade));
    }
    if b < w {
        strip = strip.child(el().absolute(b, 0.0).size(w - b, h).fill(shade));
    }
    let span_w = (b - a).max(2.0 * HANDLE_W);
    let a = a.min(w - span_w);
    strip = strip.child(
        el().key("span")
            .absolute(a, 0.0)
            .size(span_w, h)
            .radius(INNER_RADIUS)
            .border(2.0, p.text()),
    );
    for (key, left) in [("start", a), ("end", a + span_w - HANDLE_W)] {
        strip = strip.child(
            el().key(key)
                .absolute(left, 0.0)
                .size(HANDLE_W, h)
                .radius(INNER_RADIUS)
                .fill(p.text())
                .child(
                    el().absolute(HANDLE_W * 0.5 - 1.0, h * 0.5 - 7.0)
                        .size(2.0, 14.0)
                        .radius(1.0)
                        .fill(k.c.bg_base),
                ),
        );
    }
    let head = at(clip.at_ms).clamp(a + HANDLE_W, (a + span_w - HANDLE_W).max(a + HANDLE_W));
    // White in a dark halo, so it reads over any frame in either theme.
    strip = strip.child(
        el().key("playhead")
            .absolute(head - PLAYHEAD_W * 0.5 - 1.0, 0.0)
            .size(PLAYHEAD_W + 2.0, h)
            .radius(PLAYHEAD_W * 0.5 + 1.0)
            .fill(k.alpha(k.c.black, 0.5))
            .child(
                el().absolute(1.0, 1.0)
                    .size(PLAYHEAD_W, h - 2.0)
                    .radius(PLAYHEAD_W * 0.5)
                    .fill(k.c.white),
            ),
    );
    let reach = (HANDLE_REACH / w.max(1.0) * duration).round() as u64;
    strip
        .child(
            el().absolute(0.0, 0.0)
                .size(w, h)
                .radius(INNER_RADIUS)
                .border(p.hair, k.alpha(k.c.text_base, 0.14)),
        )
        .hit()
        .cursor(Cursor::ResizeColumn)
        .role("slider")
        .label(tr("Trim"))
        .on_drag(move |s: &mut Editor, d: &mut Drag, tx: &mut Tx| {
            s.send = None;
            if let Some(clip) = &mut s.clip {
                let ms = ((d.x / w).clamp(0.0, 1.0) * clip.duration_ms as f32).round() as u64;
                let grip = match (d.phase, clip.holding) {
                    (Phase::Down, _) | (_, None) => clip.grip(ms, reach),
                    (_, Some(grip)) => grip,
                };
                clip.holding = (d.phase != Phase::Up).then_some(grip);
                match grip {
                    Grip::Handle(handle) => clip.drag(handle, ms),
                    Grip::Playhead => clip.scrub(ms),
                }
            }
            tx.instant();
            tx.wake_after(Duration::ZERO);
        })
}

/// A toolbar button, the kit's own: Copy, the one main action, is its
/// contrast button.
fn push(k: &rune_kit::Kit, button: Button) -> El {
    button.control_size(ControlSize::Large).build(k)
}

pub(super) fn send_key(index: usize) -> String {
    format!("send-session-{index}")
}

/// Use display coordinates so a short or moved panel needn't contain the menu.
/// Prefer below the trigger, flip above when there's more room there.
fn send_rect(l: &Layout, [sw, sh]: [f32; 2], rows: usize) -> [f32; 4] {
    let [x, y, w, _] = l.panel;
    let width = LIST_W.min((sw - 2.0 * PAD).max(1.0));
    let left = (x + w - PAD - width).clamp(PAD, (sw - PAD - width).max(PAD));
    let below = y + l.actions[1] + l.actions[3] + space::S1;
    let above = y + l.actions[1] - space::S1;
    let free = sh - PAD - below;
    let header = ROW_H + 2.0 * space::S1;
    let desired = header + ROW_H * rows.max(1) as f32;
    let flip = desired > free && above - PAD > free;
    let available = if flip { above - PAD } else { free };
    let visible = ((available - header) / ROW_H).floor().max(1.0);
    let height = desired.min(header + visible * ROW_H);
    let top = if flip { above - height } else { below };
    [
        left,
        top.clamp(PAD, (sh - PAD - height).max(PAD)),
        width,
        height,
    ]
}

/// Keep the query fixed while the matched sessions scroll underneath.
fn send_list(p: Paint, list: &SendList, l: &Layout, screen: [f32; 2]) -> El {
    let k = p.k;
    let dests = match &list.sessions {
        Sessions::Ready(dests) => matching(dests, &list.query),
        _ => Vec::new(),
    };
    let [x, y, w, h] = send_rect(l, screen, dests.len());
    let mut body = rune::col()
        .key("send-list")
        .absolute(x, y)
        .size(w, h)
        .padding(space::S1)
        .radius(INNER_RADIUS + 4.0)
        .fill(k.c.bg_base)
        .border(p.hair, k.c.border_weak)
        .hit()
        .role("listbox")
        .label(tr("Send to…"));
    for shadow in &k.elevation.overlay {
        body = body.box_shadow(*shadow);
    }
    let caret = el().size(1.5, 16.0).radius(0.75).fill(p.accent());
    let field = if list.query.is_empty() {
        row()
            .center_y()
            .gap(1.0)
            .child(caret)
            .child(text(tr("Search sessions")).font(medium()).color(p.faint()))
    } else {
        row()
            .center_y()
            .gap(1.0)
            .child(
                text(&list.query)
                    .font(medium())
                    .color(p.text())
                    .min_w(0.0)
                    .shrink()
                    .truncate()
                    .single_line(),
            )
            .child(caret)
    };
    body = body.child(
        row()
            .h(ROW_H)
            .px(CHIP_PX - 4.0)
            .center_y()
            .child(field)
            .role("textbox"),
    );
    let quiet = |message: &str| {
        row()
            .h(ROW_H)
            .px(CHIP_PX - 4.0)
            .center_y()
            .child(text(message).font(medium()).color(p.faint()))
    };
    if dests.is_empty() {
        return body.child(quiet(match &list.sessions {
            Sessions::Loading => tr("Looking for sessions…"),
            Sessions::Failed => tr("Couldn't reach OpenCode"),
            Sessions::Ready(_) => tr("No sessions"),
        }));
    }
    let mut results = rune::col()
        .key("send-results")
        .size(w - 2.0 * space::S1, h - ROW_H - 2.0 * space::S1)
        .scroll(rune::ScrollSpec::default());
    for (i, dest) in dests.into_iter().enumerate() {
        let dest = dest.clone();
        let mut entry = row()
            .key(send_key(i))
            .h(ROW_H)
            .px(CHIP_PX - 4.0)
            .gap(8.0)
            .center_y()
            .radius(INNER_RADIUS)
            .hover(k.c.hover)
            .press(k.c.pressed)
            .role("option")
            .checked(i == list.selected)
            .label(dest.name.clone())
            .child(
                text(&dest.name)
                    .font(medium())
                    .color(p.text())
                    .single_line()
                    .truncate()
                    .grow(1.0),
            );
        if let Some(folder) = &dest.folder {
            entry = entry.child(
                text(folder)
                    .font(surface::small())
                    .color(p.faint())
                    .single_line()
                    .truncate()
                    .max_w(120.0),
            );
        }
        if i == list.selected {
            entry = entry.fill(k.c.hover);
        }
        results =
            results.child(entry.on_press(move |s: &mut Editor, tx: &mut Tx| {
                s.deliver(Out::Send(dest.clone()), tx)
            }));
    }
    body.child(results)
}

#[cfg(test)]
mod tests {
    use super::super::{Ink, LIST_ROWS, Mark, Style, tests::shot};
    use super::*;

    #[test]
    fn wide_shots_measure_the_toolbar_at_the_fitted_image_width() {
        let mut s = Editor::still(shot([1600, 800], 1.0), [1920.0, 1080.0]);
        s.pick(Tool::Highlight);
        let l = s.layout();
        let inner = l.panel[2] - 2.0 * PAD;
        assert!(inner > MARKUP_W);
        assert_eq!(inner, l.image[2]);
        let rows = topbar::rows(&s, inner);
        assert_eq!(l.bar_h, rows.height);
        assert_eq!(l.actions, rows.actions);
        assert_eq!(l.options, rows.options);
        assert_eq!(l.history_above, rows.history_above);
        assert_eq!(l.extras_above, rows.extras_above);
    }

    #[test]
    fn send_fits_above_or_below_a_short_panel_on_narrow_screens() {
        for width in [300.0, 420.0, 559.0, 960.0] {
            let screen = [width, 320.0];
            let mut s = Editor::still(shot([60, 30], 2.0), screen);
            for pos in [[0.0, 0.0], screen] {
                s.pos = Some(pos);
                let layout = s.layout();
                assert!(layout.panel[2] <= width);
                assert_eq!(layout.options[2], toolbar::options_width(&s));
                assert_eq!(layout.actions[1] + layout.actions[3], PAD + layout.bar_h);
                let [x, y, w, h] = send_rect(&layout, screen, LIST_ROWS);
                assert!(x >= PAD && x + w <= width - PAD);
                assert!(y >= PAD && y + h <= screen[1] - PAD);
                assert!(h >= ROW_H * 2.0 && h < ROW_H * (LIST_ROWS + 1) as f32);
            }
        }
    }

    #[test]
    fn opening_send_closes_an_arrow_comment() {
        let mut s = Editor::still(shot([100, 80], 1.0), [480.0, 640.0]);
        s.commit_mark(Mark::Ink(Ink::new(
            Tool::Arrow,
            [8.0, 8.0],
            Style::default(),
        )));
        s.open_note(0);
        assert!(s.note_open());
        s.open_send();
        assert!(s.send.is_some() && !s.note_open());
    }
}
