//! Stacked image-layer state, pointer manipulation, clipboard/file drop
//! handling, canvas context menu, and selection handles for image layers.

use std::path::PathBuf;

use rune::{El, Phase, PointerEvent, PopupItem, PopupMenu, Tx, el};

#[cfg(target_os = "macos")]
use super::image_layer::read_macos_clipboard_image;
use super::image_layer::{
    CASCADE_PT, Corner, DecodedImage, HANDLE_REACH_PT, IMAGE_EXTENSIONS, ImageDrag, ImageMark,
    build_image_mark_with_cache, decode_image_bytes, decode_image_file, hit_corner, initial_rect,
    initial_rect_in, is_image_path, move_rect, resize_rect, viewport_point,
};
use super::marks::{self, Mark, Rect, Tool};
use super::stack::{self, Hit};
use super::{Editor, Out};
use crate::desktop::i18n::tr;
use crate::rune_ui::controls::Paint;

/// Corner resize handle square size, in points.
const HANDLE_SIZE: f32 = 8.0;

// ─── Image-layer selection and manipulation ──────────────────────────────────

impl Editor {
    pub(super) fn selected_image_mark(&self) -> Option<&ImageMark> {
        let id = self.selected_image?;
        self.image_mark(id)
    }

    fn image_index(&self, id: u64) -> Option<usize> {
        self.marks
            .iter()
            .position(|m| matches!(m, Mark::Image(img) if img.id == id))
    }

    pub(super) fn image_mark(&self, id: u64) -> Option<&ImageMark> {
        self.marks.iter().find_map(|m| match m {
            Mark::Image(img) if img.id == id => Some(img),
            _ => None,
        })
    }

    pub(super) fn image_mark_mut(&mut self, id: u64) -> Option<&mut ImageMark> {
        self.marks.iter_mut().find_map(|m| match m {
            Mark::Image(img) if img.id == id => Some(img),
            _ => None,
        })
    }

    /// Marks and image layers share unified creation-order stacking via `stack::hit`.
    /// Selected ink resize handles remain UI chrome checked ahead of stack bodies.
    fn hits_selected_ink_handle(&self, at: [f32; 2], scale: f32) -> bool {
        if !self.v11() {
            return false;
        }
        let Some(index) = self.selected_index() else {
            return false;
        };
        let Some(Mark::Ink(ink)) = self.marks.get(index) else {
            return false;
        };
        if !matches!(ink.tool, Tool::Box | Tool::Redact | Tool::Spotlight) {
            return false;
        }
        let [left, top, right, bottom] = ink.bounds(scale);
        let reach = marks::CROP_HANDLE_REACH_PT * scale;
        [[left, top], [right, top], [right, bottom], [left, bottom]]
            .into_iter()
            .any(|[x, y]| (x - at[0]).hypot(y - at[1]) <= reach)
    }

    /// Abandon an image-layer move or resize without recording history,
    /// restoring the pre-drag mark order, geometry and image selection.
    /// A pending click-to-select image is cleared even when no drag began.
    pub(super) fn cancel_image_drag(&mut self) {
        self.pending_image_click = None;
        let Some(drag) = self.image_drag.take() else {
            return;
        };
        let before = match drag {
            ImageDrag::Move { before, .. } | ImageDrag::Resize { before, .. } => before,
        };
        self.restore_snapshot(before);
        if let Some(id) = self.selected_image
            && let Some(index) = self.image_index(id)
        {
            self.model.selected = Some(index);
        }
    }

    /// Moves image `id` to the top of the mark stack; returns true if its z-order changed.
    pub(super) fn bring_image_to_front(&mut self, id: u64) -> bool {
        let Some(pos) = self.image_index(id) else {
            return false;
        };
        if pos + 1 == self.marks.len() {
            return false;
        }
        let mark = self.marks.remove(pos);
        self.marks.push(mark);
        if self.selected_image == Some(id) {
            self.model.selected = Some(self.marks.len() - 1);
        } else if self.model.selected.is_some() {
            // Reordering invalidates every other index-based selection.
            self.model.selected = None;
        }
        true
    }

    /// Inserts a decoded image onto the canvas, selects it on top of the stack,
    /// and records an undo snapshot.
    pub(super) fn insert_decoded_image(
        &mut self,
        decoded: DecodedImage,
        drop_at: Option<[f32; 2]>,
    ) -> anyhow::Result<u64> {
        self.finish_typing();
        let Some(shot) = &self.shot else {
            anyhow::bail!("no screenshot open");
        };
        let (canvas, scale) = (shot.size, shot.scale);
        let existing: Vec<Rect> = self
            .marks
            .iter()
            .filter_map(|m| match m {
                Mark::Image(img) => Some(img.rect),
                _ => None,
            })
            .collect();
        let source = [decoded.width, decoded.height];
        let rect = if drop_at.is_none()
            && let Some(crop) = self.crop
        {
            initial_rect_in(crop, source, None, &existing, scale)
        } else {
            initial_rect(canvas, source, drop_at, &existing, scale)
        };
        self.next_image_id += 1;
        let id = self.next_image_id;
        let mark = build_image_mark_with_cache(id, rect, decoded, self.image_cache())?;
        let before = self.snapshot();
        self.send = None;
        self.image_drag = None;
        self.pending_image_click = None;
        self.marks.push(Mark::Image(mark));
        let index = self.marks.len() - 1;
        self.select_mark(Some(index));
        self.push_undo(before);
        Ok(id)
    }

    /// Removes image layer `id`, recording one undo snapshot.
    fn delete_image(&mut self, id: u64) -> bool {
        let Some(pos) = self.image_index(id) else {
            return false;
        };
        self.remove_mark(pos);
        true
    }

    /// Removes the currently selected image layer, recording an undo snapshot.
    pub(super) fn delete_selected_image(&mut self) -> bool {
        let Some(id) = self.selected_image else {
            return false;
        };
        if !self.delete_image(id) {
            self.select_mark(None);
            return false;
        }
        true
    }

    fn start_image_move(&mut self, id: u64, at: [f32; 2]) {
        let before = self.snapshot();
        if let Some(index) = self.image_index(id) {
            self.select_mark(Some(index));
        }
        self.bring_image_to_front(id);
        if let Some(img) = self.image_mark(id) {
            self.image_drag = Some(ImageDrag::Move {
                id,
                start_rect: img.rect,
                start_at: at,
                before,
            });
        }
    }

    /// Handles pointer gestures on the canvas: image corner resize, image body
    /// move, click-to-select image, or the active drawing/selection/crop tool.
    /// `at` is in original shot pixels; `fit` is the visible viewport's points
    /// per shot pixel.
    pub(super) fn handle_canvas_drag(&mut self, phase: Phase, at: [f32; 2], fit: f32) {
        let Some(shot) = &self.shot else {
            return;
        };
        let (size, scale) = (shot.size, shot.scale);
        let clamped = [
            at[0].clamp(0.0, size[0] as f32),
            at[1].clamp(0.0, size[1] as f32),
        ];

        match phase {
            Phase::Down => {
                self.pending_image_click = None;
                if self.note_open() {
                    self.close_note(true);
                }
                self.close_format();
                if let Some(side) = self.draft_text_width_handle(clamped, scale, fit) {
                    self.begin_draft_text_width(side, clamped);
                    return;
                }
                self.finish_typing();

                // The drawing/selection behavior follows the chosen tool, not
                // the mark kind shown in contextual options.
                let tool = self.tool;

                // Crop owns the pointer: pass raw coordinates so the radial
                // handle reach works outside the screenshot edges.
                if self.v11() && tool == Tool::Crop {
                    self.draw_tool(phase, at);
                    return;
                }

                // Selected mark resize handles are UI chrome and win over layer bodies.
                if let Some(selected) = self.selected_image_mark().cloned() {
                    let reach = HANDLE_REACH_PT / fit.max(0.01);
                    if let Some(corner) = hit_corner(selected.rect, at, reach) {
                        self.image_drag = Some(ImageDrag::Resize {
                            id: selected.id,
                            corner,
                            start_rect: selected.rect,
                            before: self.snapshot(),
                        });
                        return;
                    }
                }
                if let Some((index, side)) = self.text_width_handle(clamped, scale, fit) {
                    self.begin_text_width(index, side, clamped, scale);
                    return;
                }
                if self.hits_selected_ink_handle(clamped, scale) {
                    self.draw_tool(phase, clamped);
                    return;
                }

                let top = stack::hit(self, clamped, scale);
                if self.selected_image.is_some() {
                    if let Some(Hit::Image { id, .. }) = top {
                        self.start_image_move(id, at);
                        return;
                    }
                    // With Select, the click belongs to mark selection/moving
                    // after the image is deselected; other tools preserve the
                    // click-to-dismiss-then-draw behavior.
                    self.select_mark(None);
                    if tool == Tool::Select {
                        self.draw_tool(phase, clamped);
                    } else {
                        self.image_drag = None;
                    }
                    return;
                }

                if let Some(Hit::Image { id, .. }) = top {
                    if tool == Tool::Select {
                        self.start_image_move(id, at);
                        return;
                    }
                    // Drawing over an image works; a click without drag picks
                    // the image on release instead of leaving stray ink.
                    if tool != Tool::Crop && tool != Tool::Text {
                        self.pending_image_click = Some((id, clamped));
                    }
                }
                self.draw_tool(phase, clamped);
            }
            Phase::Move => {
                if let Some(drag) = self.image_drag.clone() {
                    match drag {
                        ImageDrag::Move {
                            id,
                            start_rect,
                            start_at,
                            ..
                        } => {
                            let next = move_rect(
                                start_rect,
                                [at[0] - start_at[0], at[1] - start_at[1]],
                                size,
                                scale,
                            );
                            if let Some(img) = self.image_mark_mut(id) {
                                img.rect = next;
                            }
                        }
                        ImageDrag::Resize {
                            id,
                            corner,
                            start_rect,
                            ..
                        } => {
                            let next = resize_rect(start_rect, corner, at, size, scale, false);
                            if let Some(img) = self.image_mark_mut(id) {
                                img.rect = next;
                            }
                        }
                    }
                    return;
                }
                self.draw_tool(phase, clamped);
            }
            Phase::Up => {
                if let Some(drag) = self.image_drag.take() {
                    let (id, start_rect, before) = match drag {
                        ImageDrag::Move {
                            id,
                            start_rect,
                            before,
                            ..
                        }
                        | ImageDrag::Resize {
                            id,
                            start_rect,
                            before,
                            ..
                        } => (id, start_rect, before),
                    };
                    let changed = self
                        .image_mark(id)
                        .is_some_and(|img| img.rect != start_rect)
                        || self.marks != before.marks;
                    if changed {
                        self.push_undo(before);
                    }
                    return;
                }
                if let Some((hit_id, down_at)) = self.pending_image_click.take()
                    && (clamped[0] - down_at[0]).hypot(clamped[1] - down_at[1])
                        < marks::MIN_PT * scale
                {
                    self.cancel_gesture();
                    self.draft = None;
                    let before = self.snapshot();
                    if let Some(index) = self.image_index(hit_id) {
                        self.select_mark(Some(index));
                    } else {
                        self.select_mark(None);
                    }
                    if self.bring_image_to_front(hit_id) {
                        self.push_undo(before);
                    }
                    return;
                }
                self.draw_tool(phase, clamped);
            }
        }
    }

    /// Requests clipboard contents off the UI thread so `⌘V` / Paste can insert an image.
    pub(super) fn request_paste(&mut self, tx: &mut Tx) {
        if !self.on || self.clip.is_some() || self.shot.is_none() {
            return;
        }
        tx.read_clipboard(|s: &mut Editor, content, tx| s.handle_clipboard(content, tx));
    }

    /// Inserts an image from Rune's `ClipboardContent` (raw PNG/TIFF image or copied file URL).
    pub(super) fn handle_clipboard(&mut self, content: &rune::ClipboardContent, tx: &mut Tx) {
        if !self.on || self.clip.is_some() || self.shot.is_none() {
            return;
        }
        if let Some(img) = content.image() {
            let bytes = img.png().to_vec();
            self.spawn_decode_bytes(vec![bytes], None, tx);
            return;
        }
        let image_files: Vec<PathBuf> = content
            .files()
            .iter()
            .filter(|path| is_image_path(path))
            .cloned()
            .collect();
        if !image_files.is_empty() {
            self.drop_image_files(&image_files, None, tx);
            return;
        }
        #[cfg(target_os = "macos")]
        {
            if let Some(app) = self.app.clone() {
                let generation = self.generation;
                let spawned = std::thread::Builder::new()
                    .name("hex-editor-paste".into())
                    .spawn(move || {
                        let decoded = read_macos_clipboard_image();
                        app.update(move |s, tx| {
                            if s.generation != generation || !s.on {
                                return;
                            }
                            match decoded {
                                Some(img) => {
                                    if let Err(error) = s.insert_decoded_image(img, None) {
                                        tracing::warn!(%error, "could not paste clipboard image");
                                        s.note(tr("Couldn't paste image").to_owned(), tx);
                                    }
                                    tx.animated();
                                }
                                None => {
                                    s.note(tr("No image on clipboard").to_owned(), tx);
                                    tx.animated();
                                }
                            }
                        });
                    });
                if spawned.is_ok() {
                    return;
                }
            }
        }
        self.note(tr("No image on clipboard").to_owned(), tx);
        tx.animated();
    }

    fn insert_decoded_batch(
        &mut self,
        decoded: Vec<anyhow::Result<DecodedImage>>,
        drop_at: Option<[f32; 2]>,
        scale: f32,
        tx: &mut Tx,
    ) {
        let mut failed = false;
        for (i, res) in decoded.into_iter().enumerate() {
            let offset = drop_at.map(|[x, y]| {
                let bump = i as f32 * CASCADE_PT * scale;
                [x + bump, y + bump]
            });
            if let Err(error) = res.and_then(|img| self.insert_decoded_image(img, offset)) {
                tracing::warn!(%error, "could not insert image layer");
                failed = true;
            }
        }
        if failed {
            self.note(tr("Couldn't paste image").to_owned(), tx);
        }
        tx.animated();
    }

    /// Loads dropped image files onto the canvas at `drop_at` (in shot pixels, or centered).
    pub(super) fn drop_image_files(
        &mut self,
        paths: &[PathBuf],
        drop_at: Option<[f32; 2]>,
        tx: &mut Tx,
    ) {
        self.drop_hover = false;
        if !self.on || self.clip.is_some() || self.shot.is_none() {
            return;
        }
        let files: Vec<PathBuf> = paths
            .iter()
            .filter(|path| is_image_path(path))
            .cloned()
            .collect();
        if files.is_empty() {
            return;
        }
        let scale = self.scale();
        let Some(app) = self.app.clone() else {
            let decoded = files.iter().map(|p| decode_image_file(p)).collect();
            self.insert_decoded_batch(decoded, drop_at, scale, tx);
            return;
        };
        let generation = self.generation;
        let spawned = std::thread::Builder::new()
            .name("hex-editor-drop".into())
            .spawn(move || {
                let decoded = files.iter().map(|p| decode_image_file(p)).collect();
                app.update(move |s, tx| {
                    if s.generation == generation && s.on {
                        s.insert_decoded_batch(decoded, drop_at, scale, tx);
                    }
                });
            });
        if let Err(error) = spawned {
            tracing::warn!(%error, "could not start dropped image decode");
        }
    }

    /// Loads raw image byte payloads (from clipboard or macOS drag data) onto the canvas.
    pub(super) fn spawn_decode_bytes(
        &mut self,
        payloads: Vec<Vec<u8>>,
        drop_at: Option<[f32; 2]>,
        tx: &mut Tx,
    ) {
        self.drop_hover = false;
        if !self.on || self.clip.is_some() || self.shot.is_none() || payloads.is_empty() {
            return;
        }
        let scale = self.scale();
        let Some(app) = self.app.clone() else {
            let decoded = payloads.iter().map(|b| decode_image_bytes(b)).collect();
            self.insert_decoded_batch(decoded, drop_at, scale, tx);
            return;
        };
        let generation = self.generation;
        let spawned = std::thread::Builder::new()
            .name("hex-editor-image-decode".into())
            .spawn(move || {
                let decoded = payloads.iter().map(|b| decode_image_bytes(b)).collect();
                app.update(move |s, tx| {
                    if s.generation == generation && s.on {
                        s.insert_decoded_batch(decoded, drop_at, scale, tx);
                    }
                });
            });
        if let Err(error) = spawned {
            tracing::warn!(%error, "could not start image decode");
        }
    }

    /// Whether the shot has any visible edit, including a live draft/gesture.
    fn modified(&self) -> bool {
        !self.marks.is_empty()
            || self.crop.is_some()
            || self.draft.is_some()
            || self.gesture.is_some()
            || self.cropping.is_some()
    }

    /// Opens the screenshot in Preview (macOS) or the default viewer. If unmodified
    /// and backed by a file on disk, opens that file directly; otherwise exports
    /// the current composited edits to a temp PNG and opens it.
    pub(super) fn open_in_preview(&mut self, tx: &mut Tx) {
        self.finish_fields();
        self.send = None;
        if !self.on || self.clip.is_some() {
            return;
        }
        if !self.modified()
            && let Some(path) = self.file.clone().filter(|p| p.exists())
        {
            super::super::files::open_in_preview(path);
            return;
        }
        self.deliver(Out::Preview, tx);
    }

    /// Maps a point in overlay points to shot pixels if it falls inside the canvas.
    #[cfg(target_os = "macos")]
    pub(super) fn overlay_point_to_canvas(&self, point: [f32; 2]) -> Option<[f32; 2]> {
        let layout = self.layout();
        let [px, py, ..] = layout.panel;
        let [ix, iy, iw, ih] = layout.image;
        let cx = point[0] - (px + ix);
        let cy = point[1] - (py + iy);
        if cx >= 0.0 && cx <= iw && cy >= 0.0 && cy <= ih {
            let local = [cx / layout.fit.max(0.001), cy / layout.fit.max(0.001)];
            Some(viewport_point(self.viewport(), local))
        } else {
            None
        }
    }
}

// ─── Canvas UI helpers for image layers & context menu ───────────────────────

/// One stacked image layer positioned on the canvas at `fit` points a pixel.
pub(super) fn image_mark_el(img: &ImageMark, fit: f32) -> El {
    let [x, y, w, h] = img.rect;
    el().absolute(x * fit, y * fit)
        .size(w * fit, h * fit)
        .pixels_fit(img.image.pixels(), rune::SurfaceFit::Fill)
}

/// Selection outline and four corner resize handles for the active image layer.
pub(super) fn selection_overlay(p: Paint, rect: Rect, fit: f32) -> El {
    let k = p.k;
    let [x, y, w, h] = [rect[0] * fit, rect[1] * fit, rect[2] * fit, rect[3] * fit];
    let mut group = el().key("image-selection").absolute(0.0, 0.0).child(
        el().key("image-outline")
            .absolute(x, y)
            .size(w, h)
            .border(1.5, p.accent()),
    );
    let half = HANDLE_SIZE * 0.5;
    for (i, corner) in Corner::ALL.into_iter().enumerate() {
        let [cx, cy] = corner.position([x, y, w, h]);
        group = group.child(
            el().key(format!("image-handle-{i}"))
                .absolute(cx - half, cy - half)
                .size(HANDLE_SIZE, HANDLE_SIZE)
                .radius(k.radius.xs)
                .fill(k.c.white)
                .border(1.5, p.accent()),
        );
    }
    group
}

/// Accent outline and subtle tint drawn over the canvas while dragging an image file over it.
pub(super) fn drop_hover_overlay(p: Paint, size: [f32; 2], radius: f32) -> El {
    el().key("drop-hover")
        .absolute(0.0, 0.0)
        .size(size[0], size[1])
        .radius(radius)
        .fill(p.k.alpha(p.accent(), 0.08))
        .border(2.0, p.accent())
}

/// Attaches drop-file handlers onto `panel` so drops outside the canvas land centered.
pub(super) fn panel_drop_target(panel: El, is_shot: bool) -> El {
    if !is_shot {
        return panel;
    }
    panel
        .on_drop_files(|s: &mut Editor, files, tx| s.drop_image_files(files, None, tx))
        .accepts_extensions(IMAGE_EXTENSIONS)
        .on_drop_hover(|s: &mut Editor, over, tx| {
            if s.drop_hover != over {
                s.drop_hover = over;
                tx.instant();
            }
        })
}

fn dispatch_canvas_drag(s: &mut Editor, d: &mut rune::Drag, at: [f32; 2], fit: f32, tx: &mut Tx) {
    if d.phase == Phase::Down {
        s.send = None;
        s.keys();
    }
    if d.phase == Phase::Up && d.cancelled() {
        s.cancel_gesture();
        s.cancel_image_drag();
        tx.wake_after(std::time::Duration::ZERO);
        return;
    }
    s.update_modifiers(tx.mods());
    s.handle_canvas_drag(d.phase, at, fit);
    tx.wake_after(std::time::Duration::ZERO);
}

/// Attaches drag, right-click menu, and file-drop handlers onto the canvas element.
pub(super) fn attach_canvas_input(image: El, is_shot: bool, cursor: rune::Cursor, fit: f32) -> El {
    if !is_shot {
        return image
            .hit()
            .on_secondary_press_local(move |s: &mut Editor, press, tx| {
                canvas_menu(s, press, fit, tx);
            });
    }
    image
        .hit()
        .cursor(cursor)
        .on_drag(move |s: &mut Editor, d: &mut rune::Drag, tx: &mut Tx| {
            let at = viewport_point(s.viewport(), [d.x / fit, d.y / fit]);
            dispatch_canvas_drag(s, d, at, fit, tx);
        })
        .on_secondary_press_local(move |s: &mut Editor, press, tx| {
            canvas_menu(s, press, fit, tx);
        })
        .on_drop_files(move |s: &mut Editor, files, tx| {
            let point = tx.drop_point();
            let viewport = s.viewport();
            let at = point.map(|pt| viewport_point(viewport, [pt.x / fit, pt.y / fit]));
            s.drop_image_files(files, at, tx);
        })
        .accepts_extensions(IMAGE_EXTENSIONS)
        .on_drop_hover(move |s: &mut Editor, over, tx| {
            if s.drop_hover != over {
                s.drop_hover = over;
                tx.instant();
            }
        })
}

/// Attaches drag and right-click handlers onto the padded v11 Crop overlay,
/// translating padded local points into raw shot pixels so edge handles work
/// beyond the screenshot border.
pub(super) fn attach_crop_input(overlay: El, fit: f32, pad: f32) -> El {
    overlay
        .hit()
        .cursor(rune::Cursor::Default)
        .on_drag(move |s: &mut Editor, d: &mut rune::Drag, tx: &mut Tx| {
            dispatch_canvas_drag(s, d, [(d.x - pad) / fit, (d.y - pad) / fit], fit, tx);
        })
        .on_secondary_press_local(move |s: &mut Editor, mut press, tx| {
            press.x -= pad;
            press.y -= pad;
            canvas_menu(s, press, fit, tx);
        })
}

/// Right-click context menu for the screenshot editor canvas.
pub(super) fn canvas_menu(s: &mut Editor, press: PointerEvent, fit: f32, tx: &mut Tx) {
    // Commit active text/comment/format UI before resolving the target, so a
    // late mark insertion or selection restore cannot drift the image index.
    s.finish_fields();
    let is_shot = s.clip.is_none();
    let mut target_image = None;
    let mut hit_ink = false;
    if is_shot {
        let local = [press.x / fit.max(0.001), press.y / fit.max(0.001)];
        let at = viewport_point(s.viewport(), local);
        match stack::hit(s, at, s.scale()) {
            Some(Hit::Image { index, id }) => {
                s.select_mark(Some(index));
                target_image = Some(id);
            }
            Some(Hit::Ink(_)) => hit_ink = true,
            None => {}
        }
    }
    let has_source = s.source().is_some();
    let has_selected_image =
        is_shot && (target_image.is_some() || (!hit_ink && s.selected_image_mark().is_some()));
    let mut menu = PopupMenu::new();
    if is_shot {
        menu = menu.item(PopupItem::new(
            "preview",
            super::super::files::preview_label(),
        ));
    }
    menu = menu.item(PopupItem::new("copy", tr("Copy")));
    if is_shot {
        menu = menu.item(PopupItem::new("paste", tr("Paste")));
    }
    menu = menu.item(PopupItem::new(
        "save",
        if is_shot {
            tr("Save as…")
        } else {
            tr("Export")
        },
    ));
    if has_source {
        menu = menu.item(PopupItem::new("reveal", tr("Show in Finder")));
    }
    if has_selected_image {
        menu = menu
            .separator()
            .item(PopupItem::new("delete-image", tr("Delete image")));
    }
    tx.popup_menu(
        menu,
        press.window(),
        move |s: &mut Editor, picked, tx| match picked {
            Some("preview") => s.open_in_preview(tx),
            Some("copy") => s.deliver(Out::Copy, tx),
            Some("paste") => s.request_paste(tx),
            Some("save") => s.choose_save(tx),
            Some("reveal") => {
                if let Some(path) = s.source().map(std::path::Path::to_path_buf) {
                    super::super::files::reveal(&path);
                }
            }
            Some("delete-image") => {
                s.finish_fields();
                if let Some(id) = target_image {
                    s.delete_image(id);
                } else {
                    s.delete_selected_image();
                }
                tx.animated();
            }
            _ => {}
        },
    );
}

#[cfg(test)]
mod tests {
    use super::super::image_layer::hit_body;
    use super::super::marks::Ink;
    use super::super::style::Style;
    use super::super::tests::shot;
    use super::*;

    impl Editor {
        /// Topmost image layer containing `at` (in shot pixels).
        pub(in super::super) fn image_at(&self, at: [f32; 2]) -> Option<u64> {
            self.marks.iter().rev().find_map(|m| match m {
                Mark::Image(img) if hit_body(img.rect, at) => Some(img.id),
                _ => None,
            })
        }
    }

    fn decoded(width: u32, height: u32, rgba: [u8; 4]) -> DecodedImage {
        DecodedImage {
            width,
            height,
            rgba: rgba.repeat((width * height) as usize),
        }
    }

    fn editor_with_arrow_over_image() -> (Editor, u64) {
        let mut s = Editor::still(shot([200, 100], 1.0), [900.0, 600.0]);
        let image = s
            .insert_decoded_image(decoded(80, 40, [20, 80, 200, 255]), Some([100.0, 50.0]))
            .unwrap();
        let mut arrow = Ink::new(Tool::Arrow, [70.0, 40.0], Style::default());
        arrow.points = vec![[70.0, 40.0], [90.0, 40.0]];
        s.marks.push(Mark::Ink(arrow));
        s.pick(Tool::Select);
        (s, image)
    }

    fn image_order(s: &Editor) -> Vec<u64> {
        s.marks
            .iter()
            .filter_map(|mark| match mark {
                Mark::Image(image) => Some(image.id),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn image_selection_uses_the_stable_id_and_history_restores_it() {
        let mut s = Editor::still(shot([200, 100], 1.0), [900.0, 600.0]);
        let first = s
            .insert_decoded_image(decoded(4, 4, [200, 20, 20, 255]), Some([100.0, 50.0]))
            .unwrap();
        assert_eq!(s.selected_image, Some(first));
        assert_eq!(s.selected_index(), Some(0));
        assert_eq!(s.selected_image_mark().map(|image| image.id), Some(first));

        s.select_mark(None);
        assert_eq!(s.selected_image, None);
        assert_eq!(s.selected_index(), None);
        s.select_mark(Some(0));
        assert_eq!(s.selected_image, Some(first));
        assert_eq!(s.selected_index(), Some(0));

        let second = s
            .insert_decoded_image(decoded(4, 4, [20, 200, 20, 255]), Some([80.0, 40.0]))
            .unwrap();
        assert_eq!(s.selected_image, Some(second));
        assert_eq!(s.selected_index(), Some(1));
        s.select_mark(Some(0));
        assert!(s.bring_image_to_front(first));
        assert_eq!(s.selected_image, Some(first));
        assert_eq!(s.selected_index(), Some(1));
        let order: Vec<u64> = s
            .marks
            .iter()
            .filter_map(|mark| match mark {
                Mark::Image(image) => Some(image.id),
                _ => None,
            })
            .collect();
        assert_eq!(order, [second, first]);

        assert!(s.delete_selected_image());
        assert_eq!(s.selected_image, None);
        assert_eq!(s.selected_index(), None);
        assert_eq!(s.marks.len(), 1);
        s.undo();
        assert_eq!(s.marks.len(), 2);
        assert_eq!(s.selected_image, Some(first));
        assert_eq!(s.selected_index(), Some(1));
    }

    #[test]
    fn select_tool_moves_an_image_without_invoking_markup_drawing() {
        let mut s = Editor::still(shot([200, 100], 1.0), [900.0, 600.0]);
        let id = s
            .insert_decoded_image(decoded(20, 10, [20, 80, 200, 255]), Some([100.0, 50.0]))
            .unwrap();
        let start = s.image_mark(id).unwrap().rect;
        s.pick(Tool::Select);
        assert_eq!(s.selected_index(), None);
        let at = [start[0] + 5.0, start[1] + 4.0];
        s.handle_canvas_drag(Phase::Down, at, 1.0);
        assert!(s.image_drag.is_some());
        s.handle_canvas_drag(Phase::Move, [at[0] + 12.0, at[1] + 6.0], 1.0);
        assert_eq!(
            s.image_mark(id).unwrap().rect,
            [start[0] + 12.0, start[1] + 6.0, start[2], start[3]]
        );
        s.handle_canvas_drag(Phase::Up, [at[0] + 12.0, at[1] + 6.0], 1.0);
        assert_eq!(s.selected_image, Some(id));
        assert_eq!(s.selected_index(), Some(0));
        assert!(s.image_drag.is_none());
        assert_eq!(s.marks.len(), 1, "no ink mark was added");
    }

    #[test]
    fn select_prefers_ink_over_an_unselected_image_body() {
        let (mut s, image) = editor_with_arrow_over_image();
        s.select_mark(None);
        let image_rect = s.image_mark(image).unwrap().rect;
        s.handle_canvas_drag(Phase::Down, [80.0, 40.0], 1.0);
        assert_eq!(s.selected_index(), Some(1), "ink selected over image body");
        assert_eq!(s.selected_image, None);
        assert!(s.image_drag.is_none(), "image body was not grabbed");
        assert!(s.gesture.is_some(), "input tool takes the Select gesture");
        s.handle_canvas_drag(Phase::Move, [90.0, 40.0], 1.0);
        s.handle_canvas_drag(Phase::Up, [90.0, 40.0], 1.0);
        assert_eq!(s.image_mark(image).unwrap().rect, image_rect);
        let Mark::Ink(arrow) = &s.marks[1] else {
            panic!("expected arrow ink");
        };
        assert_eq!(arrow.points, vec![[80.0, 40.0], [100.0, 40.0]]);
    }

    #[test]
    fn select_prefers_ink_over_a_selected_image_body() {
        let (mut s, image) = editor_with_arrow_over_image();
        s.select_mark(Some(0));
        assert_eq!(s.selected_image, Some(image));
        s.handle_canvas_drag(Phase::Down, [80.0, 40.0], 1.0);
        assert_eq!(s.selected_index(), Some(1));
        assert_eq!(s.selected_image, None);
        assert!(s.image_drag.is_none());
        assert!(s.gesture.is_some());
    }

    #[test]
    fn cancel_image_drag_restores_snapshot_without_history() {
        let mut s = Editor::still(shot([200, 100], 1.0), [900.0, 600.0]);
        let a = s
            .insert_decoded_image(decoded(20, 10, [200, 20, 20, 255]), Some([80.0, 40.0]))
            .unwrap();
        let b = s
            .insert_decoded_image(decoded(20, 10, [20, 200, 20, 255]), Some([120.0, 60.0]))
            .unwrap();
        assert_eq!(s.selected_image, Some(b));
        let a_rect = s.image_mark(a).unwrap().rect;
        let b_rect = s.image_mark(b).unwrap().rect;
        let history = s.undo_stack.len();

        // Drag A (below B) so it is brought to the front and moved.
        let grab = [a_rect[0] + 5.0, a_rect[1] + 4.0];
        s.handle_canvas_drag(Phase::Down, grab, 1.0);
        assert!(s.image_drag.is_some());
        assert_eq!(s.selected_image, Some(a));
        s.handle_canvas_drag(Phase::Move, [grab[0] + 10.0, grab[1] + 10.0], 1.0);
        assert_ne!(s.image_mark(a).unwrap().rect, a_rect);
        assert_eq!(image_order(&s), [b, a]);

        s.cancel_image_drag();
        assert!(s.image_drag.is_none());
        assert!(s.pending_image_click.is_none());
        assert_eq!(s.image_mark(a).unwrap().rect, a_rect, "geometry restored");
        assert_eq!(s.image_mark(b).unwrap().rect, b_rect);
        assert_eq!(image_order(&s), [a, b], "z-order restored");
        assert_eq!(s.selected_image, Some(b), "pre-drag selection restored");
        assert_eq!(s.selected_index(), Some(1));
        assert_eq!(s.undo_stack.len(), history, "cancel records no history");
    }

    #[test]
    fn cancel_image_drag_clears_pending_click_without_a_drag() {
        let mut s = Editor::still(shot([200, 100], 1.0), [900.0, 600.0]);
        let image = s
            .insert_decoded_image(decoded(40, 20, [20, 80, 200, 255]), Some([100.0, 50.0]))
            .unwrap();
        let rect = s.image_mark(image).unwrap().rect;
        s.pick(Tool::Pen);
        s.handle_canvas_drag(Phase::Down, [rect[0] + 5.0, rect[1] + 4.0], 1.0);
        assert!(s.pending_image_click.is_some());
        assert!(s.image_drag.is_none());
        let marks = s.marks.clone();
        let history = s.undo_stack.len();

        s.cancel_image_drag();
        assert!(s.pending_image_click.is_none());
        assert!(s.image_drag.is_none());
        assert_eq!(s.marks, marks);
        assert_eq!(s.undo_stack.len(), history);
        s.cancel_gesture();
    }

    #[test]
    fn preview_modified_predicate_counts_live_draft_and_gesture() {
        let mut s = Editor::still(shot([200, 100], 1.0), [900.0, 600.0]);
        assert!(!s.modified(), "untouched shot can open its original");
        let mut draft = Ink::new(Tool::Redact, [20.0, 20.0], Style::default());
        draft.points = vec![[20.0, 20.0], [90.0, 60.0]];
        s.draft = Some(Mark::Ink(draft));
        assert!(s.modified(), "live redaction draft is a modification");
        s.draft = None;
        assert!(!s.modified());

        s.pick(Tool::Crop);
        s.handle_canvas_drag(Phase::Down, [10.0, 10.0], 1.0);
        assert!(s.gesture.is_some() && s.crop.is_none());
        assert!(s.modified(), "active crop gesture is a modification");
        s.cancel_gesture();
        assert!(!s.modified());
    }

    #[test]
    fn crop_drag_ignores_selected_handles_and_underlying_images() {
        let mut s = Editor::still(shot([200, 100], 1.0), [900.0, 600.0]);
        let id = s
            .insert_decoded_image(decoded(80, 40, [20, 80, 200, 255]), Some([40.0, 20.0]))
            .unwrap();
        let rect = s.image_mark(id).unwrap().rect;
        assert_eq!(rect, [0.0, 0.0, 80.0, 40.0]);
        s.pick(Tool::Crop);
        s.select_mark(Some(0));
        assert_eq!(
            s.viewport(),
            [0.0, 0.0, 200.0, 100.0],
            "Crop shows the full shot"
        );

        // Start just outside the top-left screenshot corner, within both Crop's
        // 10 pt radial reach and the selected image's corner handle at (0, 0).
        s.handle_canvas_drag(Phase::Down, [-4.0, -4.0], 1.0);
        assert!(s.gesture.is_some());
        assert!(
            s.image_drag.is_none(),
            "crop was not stolen by image resize"
        );
        s.handle_canvas_drag(Phase::Move, [40.0, 20.0], 1.0);
        s.handle_canvas_drag(Phase::Up, [40.0, 20.0], 1.0);
        assert_eq!(s.crop, Some([40.0, 20.0, 160.0, 80.0]));
        assert_eq!(s.image_mark(id).unwrap().rect, rect);

        // Re-entering Crop shows the full shot and drags its handle over an image body.
        s.pick(Tool::Crop);
        assert_eq!(s.viewport(), [0.0, 0.0, 200.0, 100.0]);
        s.handle_canvas_drag(Phase::Down, [40.0, 20.0], 1.0);
        s.handle_canvas_drag(Phase::Move, [60.0, 30.0], 1.0);
        s.handle_canvas_drag(Phase::Up, [60.0, 30.0], 1.0);
        assert_eq!(s.crop, Some([60.0, 30.0, 140.0, 70.0]));
        assert_eq!(s.image_mark(id).unwrap().rect, rect);
        assert!(s.image_drag.is_none());
    }

    #[test]
    fn newer_image_over_arrow_wins_drag_and_context_menu_and_ink_blocks_buried_menu() {
        let (mut s, image) = editor_with_arrow_over_image();
        // Initially marks = [Image(0), Arrow(1)] overlapping at [80.0, 40.0].
        // Right-clicking the arrow over the buried image must not target the image.
        s.select_mark(None);
        let mut press = PointerEvent::default();
        press.x = 80.0;
        press.y = 40.0;
        let mut tx = Tx::default();
        canvas_menu(&mut s, press, 1.0, &mut tx);
        assert_eq!(
            s.selected_image, None,
            "ink covering an image prevents right-click from targeting the buried image"
        );

        // Bringing the image to the front places it above the arrow in stack order.
        assert!(s.bring_image_to_front(image));
        s.select_mark(None);
        let start = s.image_mark(image).unwrap().rect;

        // Right-clicking at the overlap now targets the image on top.
        canvas_menu(&mut s, press, 1.0, &mut tx);
        assert_eq!(s.selected_image, Some(image));
        assert_eq!(s.selected_index(), Some(1));

        // Select dragging at the overlap moves the top image, not the older arrow beneath it.
        s.select_mark(None);
        s.handle_canvas_drag(Phase::Down, [80.0, 40.0], 1.0);
        assert!(s.image_drag.is_some(), "top image grabbed over older arrow");
        assert_eq!(s.selected_image, Some(image));
        assert!(s.gesture.is_none(), "arrow beneath image was not grabbed");
        s.handle_canvas_drag(Phase::Move, [92.0, 46.0], 1.0);
        s.handle_canvas_drag(Phase::Up, [92.0, 46.0], 1.0);
        assert_eq!(
            s.image_mark(image).unwrap().rect,
            [start[0] + 12.0, start[1] + 6.0, start[2], start[3]]
        );
        let Mark::Ink(arrow) = &s.marks[0] else {
            panic!("expected older arrow beneath the image");
        };
        assert_eq!(arrow.points, vec![[70.0, 40.0], [90.0, 40.0]]);
    }

    #[test]
    fn cropped_view_maps_pointer_context_and_drag_to_original_shot_pixels() {
        let mut s = Editor::still(shot([200, 100], 1.0), [900.0, 600.0]);
        let id = s
            .insert_decoded_image(decoded(40, 20, [20, 80, 200, 255]), Some([120.0, 60.0]))
            .unwrap();
        let rect = s.image_mark(id).unwrap().rect;
        s.crop = Some([70.0, 35.0, 100.0, 50.0]);
        s.pick(Tool::Select);
        assert_eq!(s.viewport(), [70.0, 35.0, 100.0, 50.0]);
        assert_eq!(viewport_point(s.viewport(), [30.0, 15.0]), [100.0, 50.0]);

        // Right-click context targeting uses visible viewport-local points.
        let local_center = [
            rect[0] - 70.0 + rect[2] * 0.5,
            rect[1] - 35.0 + rect[3] * 0.5,
        ];
        let mut press = PointerEvent::default();
        press.x = local_center[0];
        press.y = local_center[1];
        let mut tx = Tx::default();
        canvas_menu(&mut s, press, 1.0, &mut tx);
        assert_eq!(s.selected_image, Some(id), "cropped context target");

        // Pointer drag through the same mapping moves in original shot pixels.
        let start = viewport_point(s.viewport(), local_center);
        assert!((start[0] - rect[0] - rect[2] * 0.5).abs() < 0.001);
        assert!((start[1] - rect[1] - rect[3] * 0.5).abs() < 0.001);
        s.handle_canvas_drag(Phase::Down, start, 1.0);
        assert!(s.image_drag.is_some());
        let end = viewport_point(
            s.viewport(),
            [local_center[0] + 12.0, local_center[1] + 8.0],
        );
        s.handle_canvas_drag(Phase::Move, end, 1.0);
        assert_eq!(
            s.image_mark(id).unwrap().rect,
            [rect[0] + 12.0, rect[1] + 8.0, rect[2], rect[3]]
        );
        s.handle_canvas_drag(Phase::Up, end, 1.0);
        assert_eq!(s.selected_image, Some(id));
    }

    #[test]
    fn cropped_view_drop_maps_to_original_shot_coordinates() {
        let dir = std::env::temp_dir().join(format!("hex-drop-crop-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("sticker.png");
        let mut png = Vec::new();
        let mut encoder = png::Encoder::new(&mut png, 20, 10);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().unwrap();
        writer
            .write_image_data(&[20u8, 120, 220, 255].repeat(200))
            .unwrap();
        writer.finish().unwrap();
        std::fs::write(&file, png).unwrap();

        let mut editor = Editor::still(shot([800, 600], 1.0), [1000.0, 700.0]);
        editor.crop = Some([100.0, 80.0, 400.0, 300.0]);
        editor.pick(Tool::Select);
        let mut rt = crate::rune_ui::offscreen::runtime(
            editor,
            super::super::view::view,
            (1000.0, 700.0),
            rune::Env {
                system_dark: true,
                scale: 1.0,
            },
            rune::text::TextSystem::new(rune_theme_opencode::FONTS, rune_theme_opencode::FAMILIES),
        );
        rt.frame(0.0);
        let layout = rt.state.layout();
        let [vx, vy, ..] = rt.state.viewport();
        let local = [200.0, 150.0];
        let point = (
            layout.panel[0] + layout.image[0] + local[0] * layout.fit,
            layout.panel[1] + layout.image[1] + local[1] * layout.fit,
        );
        rt.drag_files(vec![file.clone()], Some(point));
        rt.drop_files(vec![file], Some(point));
        rt.frame(1.0 / 60.0);
        let Some(Mark::Image(layer)) = rt.state.marks.last() else {
            panic!("expected dropped image layer");
        };
        let center = [
            layer.rect[0] + layer.rect[2] * 0.5,
            layer.rect[1] + layer.rect[3] * 0.5,
        ];
        assert!((center[0] - (vx + local[0])).abs() <= 1.0, "{center:?}");
        assert!((center[1] - (vy + local[1])).abs() <= 1.0, "{center:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn context_menu_finishes_fields_before_targeting_the_image() {
        let mut s = Editor::still(shot([200, 100], 1.0), [900.0, 600.0]);
        let image = s
            .insert_decoded_image(decoded(80, 40, [20, 80, 200, 255]), Some([100.0, 50.0]))
            .unwrap();
        s.pick(Tool::Text);
        s.start_text([10.0, 10.0], None);
        s.typing = Some(([10.0, 10.0], "Hi".to_owned()));
        assert!(s.typing.is_some());

        let mut press = PointerEvent::default();
        press.x = 100.0;
        press.y = 50.0;
        let mut tx = Tx::default();
        canvas_menu(&mut s, press, 1.0, &mut tx);

        assert!(s.typing.is_none(), "active text finished before targeting");
        assert_eq!(s.marks.len(), 2, "text mark committed before targeting");
        assert_eq!(s.selected_image, Some(image));
        assert_eq!(s.selected_index(), Some(0), "image stayed targeted");
    }
}
