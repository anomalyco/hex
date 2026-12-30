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
use super::marks::{self, CropHandle, Tool};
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
/// Extra room around the shot in v11 Crop so edge handles sit unclipped.
const CROP_PAD: f32 = space::S3;
/// The highlighter marker the pointer becomes over the shot, its chisel tip
/// (4, 20) pt from the top-left the hot spot.
static HIGHLIGHT_CURSOR: rune::CursorImage =
    rune::CursorImage::png(include_bytes!("view/highlight_cursor.png"), [4.0, 20.0]);

impl Editor {
    pub(super) fn layout(&self) -> Layout {
        let insets = if self.has_window() {
            self.effective_chrome_insets()
        } else {
            self.chrome_insets.get().unwrap_or_default()
        };
        self.layout_with(insets)
    }

    pub(super) fn layout_with(&self, insets: rune::ChromeInsets) -> Layout {
        #[cfg(any(target_os = "macos", all(test, target_os = "linux")))]
        if let (Some(recording), Some(_)) = (&self.recording, &self.clip) {
            let mut layout = recording.layout(self, insets);
            if self.has_window() {
                layout.panel[0] = 0.0;
                layout.panel[1] = 0.0;
            }
            return layout;
        }
        let markup = self.v11();
        let (bar_left, bar_right) = topbar::bar_edges(insets);
        if markup
            && (self.gesture.is_some()
                || self.image_drag.is_some()
                || self.pending_image_click.is_some())
            && let Some(layout) = self.idle_layout.get()
            && (layout.bar_left, layout.bar_right) == (bar_left, bar_right)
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
        let crop_pad = if markup && self.tool == Tool::Crop && self.clip.is_none() {
            CROP_PAD
        } else {
            0.0
        };
        let chrome_extra = (bar_left + bar_right - 2.0 * PAD).max(0.0);
        let room_w = (sw - 2.0 * (MARGIN + PAD)).max(1.0);
        let markup_w = MARKUP_W + topbar::extra_width(self);
        let min_panel = if markup {
            (sw - 2.0 * PAD)
                .clamp(MIN_W + chrome_extra, markup_w + chrome_extra)
                .min(sw)
        } else {
            (MIN_W + chrome_extra).min(sw.max(MIN_W))
        };
        let min_inner = (min_panel - 2.0 * PAD).max(1.0);
        let words_at = |width| {
            if self.shows_words() {
                words_height(&words, width)
            } else {
                0.0
            }
        };
        let banded = markup || self.clip.is_some();
        let bar_top = if banded { 0.0 } else { PAD };
        let room_h = sh - 2.0 * MARGIN - bar_top - PAD - 2.0 * GAP - strip_h;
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
        let mut fit = fit_at(if banded { TOOLS_H } else { CHIP_H });
        let (base_inner, rows) = loop {
            let inner = (extent(w * fit)).max(min_inner);
            let pw = inner + 2.0 * PAD;
            let rows = topbar::rows(self, pw, insets);
            fit = fit.min(fit_at(rows.height));
            if (extent(w * fit)).max(min_inner) == inner {
                break (inner, rows);
            }
        };
        let pw = base_inner + 2.0 * PAD;
        let base_ih = extent(h * fit);
        let canvas_top = bar_top + rows.height + GAP;
        // Keep handle clearance from consuming a tiny shot's whole height.
        let crop_pad = crop_pad
            .min(base_ih * 0.25)
            .min((pw - 2.0 * PAD) * 0.25)
            .max(0.0);
        // Crop absorbs its handle clearance inside the same panel box as the
        // uncropped editor, so entering Crop never resizes the window.
        let (fit, iw, ih, iy) = if crop_pad > 0.0 {
            let inner_w = (pw - 2.0 * PAD - 2.0 * crop_pad).max(1.0);
            let inner_h = (base_ih - 2.0 * crop_pad).max(1.0);
            let crop_fit = fit.min((inner_w / w).min(inner_h / h));
            let iw = extent(w * crop_fit);
            let ih = extent(h * crop_fit);
            (crop_fit, iw, ih, canvas_top + (base_ih - ih) * 0.5)
        } else {
            (fit, extent(w * fit), base_ih, canvas_top)
        };
        let words_h = words_at(base_inner);
        let sy = canvas_top + base_ih + GAP;
        let ph = sy + strip_h + words_h + PAD;
        let [x, y] = if self.has_window() {
            [0.0, 0.0]
        } else {
            let pos = self.pos.unwrap_or([(sw - pw) * 0.5, (sh - ph) * 0.5]);
            clamp_panel(pos, [pw, ph], self.screen)
        };
        let layout = Layout {
            panel: [x, y, pw, ph],
            bar_h: rows.height,
            bar_left: rows.left,
            bar_right: rows.right,
            crop_pad,
            actions: rows.actions,
            show_history: rows.show_history,
            show_narrate: rows.show_narrate,
            compact_copy: rows.compact_copy,
            options: rows.options,
            image: [((pw - iw) * 0.5).round(), iy, iw, ih],
            transport: [PAD, sy, clip::TRANSPORT_W, strip_h - GAP],
            strip: [
                PAD + clip::TRANSPORT_W + GAP,
                sy,
                base_inner - clip::TRANSPORT_W - GAP,
                strip_h - GAP,
            ],
            words: [PAD, sy + strip_h, base_inner, words_h],
            fit,
        };
        self.idle_layout.set(markup.then_some(layout));
        layout
    }
}

pub(crate) fn view(s: &Editor, cx: &mut Cx<Editor>) -> El {
    let p = Paint::new(cx.system_dark(), cx.env().scale);
    let insets = cx.chrome_insets();
    s.record_chrome_insets(insets);
    let gpu_live = s.has_window() && cx.renderer_kind().is_gpu();
    let root = el()
        .key("screenshot-editor")
        .w_full()
        .h_full()
        .hover_motion_within(Anim::INSTANT, Anim::INSTANT);
    let Some(shot) = s.picture().filter(|_| s.on || s.zooming_out()) else {
        return root;
    };
    if s.on {
        s.mark_zoom_seen();
    }
    let k = p.k;
    let markup = s.v11();
    if markup {
        s.format.set_paint(p);
        s.notes.set_paint(p);
    }
    let layout = s.layout_with(insets);
    let [x, y, w, h] = layout.panel;
    let has_window = s.has_window();
    if has_window {
        s.sync_window_size([w, h]);
    }
    let mut panel = el()
        .key("panel")
        .absolute(x, y)
        .size(w, h)
        .radius(if has_window { 0.0 } else { RADIUS })
        .fill(k.c.bg_base)
        .role("dialog")
        .label(if s.clip.is_some() {
            tr("Screen recording")
        } else {
            tr("Screenshot")
        });
    if !has_window {
        for shadow in &k.elevation.overlay {
            panel = panel.box_shadow(*shadow);
        }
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
    let mut panel = zoom::chrome(s, panel).hit();
    if !has_window {
        panel = panel.on_drag(|s: &mut Editor, d: &mut Drag, tx: &mut Tx| {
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
        });
    }
    let mut panel = panel.transition(travel);
    #[cfg(any(target_os = "macos", all(test, target_os = "linux")))]
    if let (Some(recording), Some(clip)) = (&s.recording, &s.clip) {
        let panel = recording.view(p, s, clip, shot, panel, cx.is_reduced_motion(), insets);
        return root.child(panel).children(recording.export_sheet(p, s));
    }
    let header_h = layout.actions[1] + layout.bar_h;
    if markup || s.clip.is_some() {
        panel = panel.child(
            el().key("panel-surface")
                .absolute(0.0, 0.0)
                .size(w, h)
                .clip_rounded(if has_window { 0.0 } else { RADIUS })
                .a11y_hidden()
                .child(
                    el().key("topbar-surface")
                        .absolute(0.0, 0.0)
                        .size(w, header_h)
                        .fill(k.c.bg_base)
                        .border_sides([0.0, 0.0, p.hair, 0.0], k.c.border_weak),
                )
                .child(
                    el().key("canvas-stage")
                        .absolute(0.0, header_h)
                        .size(w, (h - header_h).max(0.0))
                        .fill(k.c.bg_deep),
                ),
        );
    }
    if !has_window {
        panel = panel.child(
            el().absolute(0.0, 0.0)
                .size(w, h)
                .radius(RADIUS)
                .border(p.hair, k.c.border_weak),
        );
    }
    panel = panel
        .child(
            el().key("topbar-drag")
                .absolute(0.0, 0.0)
                .size(w, header_h)
                .window_drag(),
        )
        .child(main_bar(p, s, &layout));
    if layout.options[3] > 0.0 {
        let options = toolbar::options(s, &layout);
        panel = panel.child(if layout.options[2] < toolbar::options_width(s) {
            options.scroll_x()
        } else {
            options
        });
    }
    panel = panel.child(canvas_el(p, s, shot, layout, gpu_live));
    if markup && s.tool == Tool::Crop && s.clip.is_none() {
        panel = panel.child(crop_overlay(p, s, shot, layout));
    }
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
    let send_bounds = s.popup_bounds(&layout);
    root.child(panel).children(
        s.send
            .as_ref()
            .filter(|_| s.clip.is_none())
            .map(|list| send_list(p, list, &layout, send_bounds)),
    )
}

/// The shot, its marks, and the crop, taking the drags that draw.
fn canvas_el(p: Paint, s: &Editor, shot: &Shot, layout: Layout, gpu_live: bool) -> El {
    let k = p.k;
    let [ix, iy, iw, ih] = layout.image;
    let fit = layout.fit;
    let cursor = match (s.selected_image.is_some(), s.tool) {
        (true, _) | (_, Tool::Select) => Cursor::Default,
        (false, Tool::Text) => Cursor::Text,
        (false, Tool::Highlight) => Cursor::Image(HIGHLIGHT_CURSOR),
        _ => Cursor::Crosshair,
    };
    let mut image = el()
        .key("shot")
        .absolute(ix, iy)
        .size(iw, ih)
        .radius(INNER_RADIUS)
        .fill(k.c.layer_02)
        .clip_rounded(INNER_RADIUS)
        .instant_changes();
    if s.clip.is_some() {
        image = image.pixels_fit(shot.image.pixels(), rune::SurfaceFit::Fit);
    } else {
        let marks = render::canvas_marks(s, fit, gpu_live);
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
    if !s.v11() {
        let crop = match s.cropping {
            Some((a, b)) => Some([
                a[0].min(b[0]),
                a[1].min(b[1]),
                (a[0] - b[0]).abs(),
                (a[1] - b[1]).abs(),
            ]),
            None => s.crop,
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
            image = image.child(
                el().key("crop-outline")
                    .absolute(cx, cy)
                    .size(cw, ch)
                    .border(1.0, k.c.white),
            );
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

/// Unclipped v11 Crop frame overlay over the picture and its `crop_pad` margin.
fn crop_overlay(p: Paint, s: &Editor, shot: &Shot, layout: Layout) -> El {
    let k = p.k;
    let [ix, iy, iw, ih] = layout.image;
    let pad = layout.crop_pad;
    let fit = layout.fit;
    let frame = s.effective_crop();
    let [lx, ly, lw, lh] = [
        frame[0] * fit,
        frame[1] * fit,
        frame[2] * fit,
        frame[3] * fit,
    ];
    let [fx, fy, fw, fh] = [pad + lx, pad + ly, lw, lh];
    let shade = k.alpha(k.c.black, 0.55);
    let mut dim = el()
        .absolute(pad, pad)
        .size(iw, ih)
        .clip_rounded(INNER_RADIUS)
        .instant_changes();
    let left = lx.clamp(0.0, iw);
    let top = ly.clamp(0.0, ih);
    let right = (lx + lw).clamp(0.0, iw);
    let bottom = (ly + lh).clamp(0.0, ih);
    for [x, y, w, h] in [
        [0.0, 0.0, iw, top],
        [0.0, bottom, iw, ih - bottom],
        [0.0, top, left, bottom - top],
        [right, top, iw - right, bottom - top],
    ] {
        if w > 0.0 && h > 0.0 {
            dim = dim.child(el().absolute(x, y).size(w, h).fill(shade).instant_changes());
        }
    }
    let mut overlay = el()
        .key("crop-overlay")
        .absolute(
            ix - pad,
            (iy - pad).max(layout.actions[1] + layout.bar_h + GAP),
        )
        .size(iw + 2.0 * pad, ih + 2.0 * pad)
        .instant_changes()
        .child(dim)
        .child(
            el().key("crop-outline")
                .absolute(fx, fy)
                .size(fw, fh)
                .border(space::S1 * 0.5, k.c.white)
                .instant_changes(),
        );
    let side = space::S2;
    let handle_border = k.alpha(k.c.black, 0.45);
    for handle in marks::CROP_HANDLES {
        let [hx, hy] = marks::crop_handle_center(frame, handle);
        let (cx, cy) = (pad + hx * fit, pad + hy * fit);
        overlay = overlay.child(
            el().key(crop_handle_key(handle))
                .absolute(cx - side * 0.5, cy - side * 0.5)
                .size(side, side)
                .fill(k.c.white)
                .border(1.0, handle_border)
                .instant_changes(),
        );
    }
    overlay = overlay.child(
        el().absolute(fx, fy)
            .size(fw, fh)
            .cursor(Cursor::Move)
            .instant_changes(),
    );
    let zone = (2.0 * marks::CROP_HANDLE_REACH_PT * shot.scale.max(1.0) * fit)
        .clamp(side, (2.0 * pad).max(side));
    for handle in [
        CropHandle::Top,
        CropHandle::Right,
        CropHandle::Bottom,
        CropHandle::Left,
        CropHandle::TopLeft,
        CropHandle::TopRight,
        CropHandle::BottomRight,
        CropHandle::BottomLeft,
    ] {
        let [hx, hy] = marks::crop_handle_center(frame, handle);
        let (cx, cy) = (pad + hx * fit, pad + hy * fit);
        overlay = overlay.child(
            el().absolute(cx - zone * 0.5, cy - zone * 0.5)
                .size(zone, zone)
                .cursor(crop_handle_cursor(handle))
                .instant_changes(),
        );
    }
    layers::attach_crop_input(overlay, fit, pad)
}

fn crop_handle_key(handle: CropHandle) -> &'static str {
    match handle {
        CropHandle::TopLeft => "crop-handle-nw",
        CropHandle::Top => "crop-handle-n",
        CropHandle::TopRight => "crop-handle-ne",
        CropHandle::Right => "crop-handle-e",
        CropHandle::BottomRight => "crop-handle-se",
        CropHandle::Bottom => "crop-handle-s",
        CropHandle::BottomLeft => "crop-handle-sw",
        CropHandle::Left => "crop-handle-w",
        CropHandle::Interior => "crop-interior",
    }
}

fn crop_handle_cursor(handle: CropHandle) -> Cursor {
    match handle {
        CropHandle::TopLeft | CropHandle::BottomRight => Cursor::ResizeNwse,
        CropHandle::TopRight | CropHandle::BottomLeft => Cursor::ResizeNesw,
        CropHandle::Top | CropHandle::Bottom => Cursor::ResizeNs,
        CropHandle::Left | CropHandle::Right => Cursor::ResizeEw,
        CropHandle::Interior => Cursor::Move,
    }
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
                .radius(k.radius.lg)
        } else {
            push(k, button)
        }
    };
    let gap = if markup {
        topbar::ACTION_GAP
    } else {
        space::S1 * 0.5
    };
    let mut bar = row().center_y().gap(gap).size(w, height);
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
    if !markup {
        bar = bar.child(topbar::status(p, s));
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
        let bar = bar.absolute(x, y);
        return if w < MIN_W - 2.0 * PAD {
            bar.scroll_x()
        } else {
            bar
        };
    }
    bar = bar.child(topbar::status(p, s));
    if s.failed.is_some() {
        bar = bar.child(action(
            Button::new(tr("Retry"))
                .variant(ButtonVariant::Ghost)
                .on_press(|s: &mut Editor, tx: &mut Tx| s.retry(tx)),
        ));
    }
    if layout.show_history {
        bar = bar
            .child(topbar::history_group(p, s))
            .child(topbar::divider(p));
    }
    if layout.show_narrate {
        bar = bar.child(
            IconButton::new(&crate::rune_ui::icons::MIC)
                .variant(IconButtonVariant::Ghost)
                .control_size(ControlSize::Regular)
                .side(METRICS.row_h_compact)
                .label(tr("Narrate"))
                .help(tr("Narrate"))
                .on_press(|s: &mut Editor, tx: &mut Tx| s.annotate(tx))
                .build(k)
                .radius(k.radius.lg)
                .key("narrate"),
        );
    }
    bar = bar.child(
        IconButton::new(&topbar::SEND_ICON)
            .variant(IconButtonVariant::Ghost)
            .control_size(ControlSize::Regular)
            .side(METRICS.row_h_compact)
            .label(tr("Send to…"))
            .help(tr("Send to…"))
            .expanded(s.send.is_some())
            .on_press(|s: &mut Editor, tx: &mut Tx| {
                tx.blur();
                s.open_send();
            })
            .build(k)
            .radius(k.radius.lg)
            .key("send-to"),
    );
    bar = bar.child(topbar::copy_button(
        k,
        layout.compact_copy,
        pressed_label(s, Pressed::Copy, tr("Copy")),
    ));
    bar = bar.child(notes::more(p, s));
    let row1_w = (layout.panel[2] - layout.bar_left - layout.bar_right).max(1.0);
    let inline = toolbar::has_options(s) && layout.options[2] > 0.0;
    let bar_top = layout.actions[1];
    let result = el()
        .size(layout.panel[2], bar_top + layout.bar_h)
        .child(topbar::tools(p, s, row1_w, inline).absolute(layout.bar_left, bar_top));
    let bar = bar.key("markup-actions").absolute(x, y);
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
        let rows = topbar::rows(&s, l.panel[2], rune::ChromeInsets::default());
        assert_eq!(l.bar_h, rows.height);
        assert_eq!(l.bar_left, rows.left);
        assert_eq!(l.bar_right, rows.right);
        assert_eq!(l.actions, rows.actions);
        assert_eq!(l.options, rows.options);
        assert_eq!(l.show_history, rows.show_history);
        assert_eq!(l.show_narrate, rows.show_narrate);
        assert_eq!(l.compact_copy, rows.compact_copy);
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
                assert!(layout.options[2] <= toolbar::options_width(&s));
                assert!(layout.options[2] <= layout.actions[0] - layout.options[0] + 0.5);
                assert_eq!(layout.actions[1] + layout.actions[3], layout.bar_h);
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
