//! Reading a shot in, and the edited shot out, as the editor draws it.

use std::sync::Arc;
#[cfg(target_os = "macos")]
use std::time::Duration;

use rune::{AppHandle, Cx, El, Tx, el};

use super::effects::{self, Region};
use super::image_layer;
use super::marks::{self, Ink, Mark, Rect, Tool};
use super::render;
use super::stack::{self, LayerKind, StackItem, layer_kind};
use super::{Dest, Editor, Out, Sessions, Shot};

#[cfg(target_os = "macos")]
mod movie;
#[cfg(target_os = "macos")]
pub(super) use movie::RemixScratch;
#[cfg(target_os = "macos")]
pub(crate) use movie::{MovieEdit, TrackEdit};

#[cfg(target_os = "macos")]
const SEND_TEXT: &str = "Screenshot";

/// The size in points of the display under the pointer.
pub(super) fn screen_under_pointer() -> [f32; 2] {
    use scrawl_capture::screens;
    let displays = screens::displays();
    let at = screens::pointer().unwrap_or_default();
    screens::index_at(&displays, at)
        .map(|i| displays[i].frame)
        .map_or([1440.0, 900.0], |[_, _, w, h]| [w as f32, h as f32])
}

/// The PNG or JPEG at `path`, as a shot: its pixels and its pixels per point.
#[cfg(test)]
pub(super) fn decode(path: &std::path::Path) -> anyhow::Result<Shot> {
    decode_bytes(&std::fs::read(path)?)
}

#[cfg(test)]
pub(super) fn decode_bytes(bytes: &[u8]) -> anyhow::Result<Shot> {
    decode_bytes_with_cache(bytes, None)
}

/// Decodes a PNG or JPEG into a shot, uploading it on `cache` when shared.
pub(super) fn decode_bytes_with_cache(
    bytes: &[u8],
    cache: Option<&rune::ImageCache>,
) -> anyhow::Result<Shot> {
    let (size, rgba, scale) = if super::image_layer::is_jpeg(bytes) {
        let decoded = super::image_layer::decode_jpeg_bytes(bytes)?;
        (
            [decoded.width, decoded.height],
            decoded.rgba,
            super::image_layer::jpeg_scale(bytes),
        )
    } else {
        decode_png(bytes)?
    };
    let rgba = Arc::new(rgba);
    let image = match cache {
        Some(cache) => cache.rgba(size[0], size[1], (*rgba).clone()),
        None => rune::ImageCache::new(Arc::new(|| {})).rgba(size[0], size[1], (*rgba).clone()),
    };
    image
        .wait()
        .map_err(|_| anyhow::anyhow!("could not decode the screenshot"))?;
    image.warm();
    Ok(Shot {
        image,
        rgba,
        size,
        scale,
    })
}

/// The PNG in `bytes`, as its pixels and its pixels per point.
fn decode_png(bytes: &[u8]) -> anyhow::Result<([u32; 2], Vec<u8>, f32)> {
    let mut decoder = png::Decoder::new(std::io::Cursor::new(bytes));
    decoder.set_transformations(png::Transformations::normalize_to_color8());
    let mut reader = decoder.read_info()?;
    let scale = reader
        .info()
        .pixel_dims
        .filter(|dims| dims.unit == png::Unit::Meter)
        .map_or(1.0, |dims| dims.xppu as f32 * 0.0254 / 72.0)
        .round()
        .clamp(1.0, 8.0);
    let mut buffer = vec![0; reader.output_buffer_size().unwrap_or(0)];
    let info = reader.next_frame(&mut buffer)?;
    buffer.truncate(info.buffer_size());
    let rgba = match info.color_type {
        png::ColorType::Rgba => buffer,
        png::ColorType::Rgb => buffer
            .as_chunks::<3>()
            .0
            .iter()
            .flat_map(|&[r, g, b]| [r, g, b, 255])
            .collect(),
        png::ColorType::GrayscaleAlpha => buffer
            .as_chunks::<2>()
            .0
            .iter()
            .flat_map(|&[v, a]| [v, v, v, a])
            .collect(),
        png::ColorType::Grayscale => buffer.iter().flat_map(|&v| [v, v, v, 255]).collect(),
        png::ColorType::Indexed => anyhow::bail!("an indexed PNG wasn't expanded"),
    };
    Ok(([info.width, info.height], rgba, scale))
}

/// What an export draws.
pub(super) struct Export {
    pub(super) image: rune::Image,
    pub(super) rgba: Arc<Vec<u8>>,
    pub(super) size: [u32; 2],
    pub(super) scale: f32,
    pub(super) marks: Vec<Mark>,
    pub(super) dim: u8,
    pub(super) crop: Option<Rect>,
}

/// The marks couldn't be drawn over the shot, so nothing left the editor:
/// a shot never goes out without the marks its preview shows.
#[derive(Debug)]
pub(super) struct MarksNotDrawn(pub(super) anyhow::Error);

impl std::fmt::Display for MarksNotDrawn {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "could not draw the marks: {:#}", self.0)
    }
}

impl std::error::Error for MarksNotDrawn {}

impl Editor {
    /// Whether an export or save panel already has the editor busy.
    pub(super) fn export_busy(&self) -> bool {
        self.exporting.is_some() || self.export_in_flight
    }

    /// Clears the in-flight export bookkeeping.
    pub(super) fn finish_export(&mut self) {
        self.exporting = None;
        self.export_in_flight = false;
    }

    /// Shows `note` only if the editor still shows the export's open shot.
    pub(super) fn note_if(&mut self, generation: u64, note: String, tx: &mut Tx) {
        if self.generation == generation {
            self.note(note, tx);
        }
    }

    /// Shows an export failure only if the editor still shows its shot.
    pub(super) fn failed_if(&mut self, generation: u64, note: String, out: Out, tx: &mut Tx) {
        if self.generation == generation {
            self.failed(note, out, tx);
        }
    }
}

/// Clears a worker's export state if it unwinds before finishing.
pub(super) struct ExportGuard {
    app: Option<AppHandle<Editor>>,
    generation: u64,
    armed: bool,
}

impl ExportGuard {
    pub(super) fn new(app: Option<AppHandle<Editor>>, generation: u64) -> Self {
        Self {
            app,
            generation,
            armed: true,
        }
    }

    pub(super) fn done(mut self) {
        self.armed = false;
    }
}

impl Drop for ExportGuard {
    fn drop(&mut self) {
        if !self.armed {
            return;
        }
        let Some(app) = self.app.take() else {
            return;
        };
        let generation = self.generation;
        app.update(move |s, tx| {
            if s.generation != generation {
                return;
            }
            s.finish_export();
            tx.animated();
        });
    }
}

impl Export {
    /// Cropped pixels with marks rendered as in preview; fails with
    /// [`MarksNotDrawn`] rather than export an unmarked shot.
    fn pixels(&self) -> anyhow::Result<([u32; 4], Vec<u8>)> {
        let rect = marks::pixel_rect(self.crop, self.size);
        let rgba = self.render(rect).map_err(MarksNotDrawn)?;
        Ok((rect, rgba))
    }

    /// The edited shot as a lossless PNG (Copy, Send, and Preview always use PNG).
    pub(super) fn png(&self) -> anyhow::Result<Vec<u8>> {
        let (rect, rgba) = self.pixels()?;
        encode(rect[2], rect[3], &rgba, self.scale)
    }

    /// The edited shot as a JPEG at `quality` (1–100), for JPEG Save.
    pub(super) fn jpeg(&self, quality: u32) -> anyhow::Result<Vec<u8>> {
        let (rect, rgba) = self.pixels()?;
        encode_jpeg(rect[2], rect[3], &rgba, self.scale, quality)
    }

    /// Shot inside `rect` in creation order; future redaction targets are
    /// blacked out before GPU upload and CPU redactions overwrite prior ink.
    pub(super) fn render(&self, rect: [u32; 4]) -> anyhow::Result<Vec<u8>> {
        let [x, y, w, h] = rect;
        if w == 0 || h == 0 {
            return Ok(Vec::new());
        }
        anyhow::ensure!(
            x.checked_add(w).is_some_and(|right| right <= self.size[0])
                && y.checked_add(h)
                    .is_some_and(|bottom| bottom <= self.size[1]),
            "the export rectangle lies outside the screenshot"
        );
        let expected = (self.size[0] as usize).saturating_mul(self.size[1] as usize * 4);
        anyhow::ensure!(
            self.rgba.len() >= expected,
            "the screenshot pixels are missing for export"
        );
        let stack: Vec<&Mark> = stack::build_marks(&self.marks)
            .into_iter()
            .filter_map(|item| match item {
                StackItem::Mark { index } => self.marks.get(index),
                _ => None,
            })
            .collect();
        let redact = stack
            .iter()
            .any(|mark| matches!(*mark, Mark::Ink(ink) if ink.tool == Tool::Redact));
        let mut raster = redact.then(|| self.rgba[..expected].to_vec());
        let mut display = marks::crop(&self.rgba, self.size[0], rect);
        let crop_size = [w, h];
        let crop_origin = [x as f32, y as f32];
        let mut drawer = None;
        let mut at = 0;
        while at < stack.len() {
            let mark = stack[at];
            at += 1;
            match (mark, layer_kind(mark)) {
                (_, LayerKind::Vector) => {
                    let start = at - 1;
                    while at < stack.len() && layer_kind(stack[at]) == LayerKind::Vector {
                        at += 1;
                    }
                    let inks: Vec<Ink> = stack[start..at]
                        .iter()
                        .filter_map(|mark| gpu_ink(mark).cloned())
                        .collect();
                    if inks.is_empty() {
                        continue;
                    }
                    if drawer.is_none() {
                        drawer = Some(GpuDrawer::new(self.size)?);
                    }
                    let future: Vec<[f32; 4]> = stack[at..]
                        .iter()
                        .filter_map(|mark| redact_bounds(mark, self.scale))
                        .collect();
                    let pixels = if future.is_empty() {
                        std::mem::take(&mut display)
                    } else {
                        let mut upload = display.clone();
                        for bounds in future {
                            premask_region(&mut upload, crop_size, bounds, rect);
                        }
                        upload
                    };
                    let image = rune::ImageCache::new(Arc::new(|| {})).rgba(w, h, pixels);
                    image
                        .wait()
                        .map_err(|_| anyhow::anyhow!("could not upload the edited shot"))?;
                    let view = ExportView {
                        image,
                        base_size: crop_size,
                        base_offset: [0.0, 0.0],
                        shot_size: self.size,
                        scale: self.scale,
                        inks,
                        origin: crop_origin,
                    };
                    display = drawer
                        .as_mut()
                        .expect("drawer exists")
                        .draw(view, crop_size);
                }
                (Mark::Image(img), _) => {
                    if let Some(raster) = &mut raster {
                        image_layer::composite_image(raster, self.size, [0.0; 2], img);
                    }
                    image_layer::composite_image(&mut display, crop_size, crop_origin, img);
                }
                (Mark::Ink(ink), LayerKind::Highlight) => {
                    let full = region(ink, self.scale, [0.0; 2]);
                    let crop = region(ink, self.scale, crop_origin);
                    if let Some(raster) = &mut raster {
                        effects::apply_highlight(raster, self.size, &full);
                    }
                    effects::apply_highlight(&mut display, crop_size, &crop);
                }
                (Mark::Ink(ink), LayerKind::Spotlight) => {
                    let full = region(ink, self.scale, [0.0; 2]);
                    let crop = region(ink, self.scale, crop_origin);
                    if let Some(raster) = &mut raster {
                        effects::apply_spotlight(raster, self.size, &full, self.dim);
                    }
                    effects::apply_spotlight(&mut display, crop_size, &crop, self.dim);
                }
                (Mark::Ink(ink), LayerKind::Redact) => {
                    if let Some(raster) = &mut raster {
                        effects::redact_region(
                            raster,
                            self.size,
                            &region(ink, self.scale, [0.0; 2]),
                        );
                        if let Some([tx, ty, tw, th]) = region_target(ink.bounds(self.scale), rect)
                        {
                            let src_stride = self.size[0] as usize * 4;
                            let dst_stride = w as usize * 4;
                            for row in ty..ty + th {
                                let from = row as usize * src_stride + tx as usize * 4;
                                let to = (row - y) as usize * dst_stride + (tx - x) as usize * 4;
                                display[to..to + tw as usize * 4]
                                    .copy_from_slice(&raster[from..from + tw as usize * 4]);
                            }
                        }
                    }
                }
                _ => {}
            }
        }
        Ok(display)
    }
}

fn gpu_ink(mark: &Mark) -> Option<&Ink> {
    let Mark::Ink(ink) = mark else {
        return None;
    };
    (!matches!(ink.tool, Tool::Select | Tool::Crop)).then_some(ink)
}

fn redact_bounds(mark: &Mark, scale: f32) -> Option<[f32; 4]> {
    match mark {
        Mark::Ink(ink) if ink.tool == Tool::Redact => Some(ink.bounds(scale)),
        _ => None,
    }
}

fn region(ink: &Ink, scale: f32, offset: [f32; 2]) -> Region {
    let mut bounds = ink.bounds(scale);
    bounds[0] -= offset[0];
    bounds[2] -= offset[0];
    bounds[1] -= offset[1];
    bounds[3] -= offset[1];
    Region {
        bounds,
        style: ink.style,
        scale,
    }
}

fn region_target(bounds: [f32; 4], rect: [u32; 4]) -> Option<[u32; 4]> {
    bounds.iter().all(|value| value.is_finite()).then_some(())?;
    let (rx, ry) = (i64::from(rect[0]), i64::from(rect[1]));
    let (right, bottom) = (rx + i64::from(rect[2]), ry + i64::from(rect[3]));
    let x0 = (bounds[0].min(bounds[2]).floor() as i64).clamp(rx, right);
    let y0 = (bounds[1].min(bounds[3]).floor() as i64).clamp(ry, bottom);
    let x1 = (bounds[0].max(bounds[2]).ceil() as i64).clamp(rx, right);
    let y1 = (bounds[1].max(bounds[3]).ceil() as i64).clamp(ry, bottom);
    (x1 > x0 && y1 > y0).then_some([x0 as u32, y0 as u32, (x1 - x0) as u32, (y1 - y0) as u32])
}

fn premask_region(pixels: &mut [u8], size: [u32; 2], bounds: [f32; 4], rect: [u32; 4]) {
    let Some([x, y, w, h]) = region_target(bounds, rect) else {
        return;
    };
    let stride = size[0] as usize * 4;
    for row in y - rect[1]..y - rect[1] + h {
        let start = row as usize * stride + (x - rect[0]) as usize * 4;
        if let Some(slice) = pixels.get_mut(start..start + w as usize * 4) {
            slice.as_chunks_mut::<4>().0.fill([0, 0, 0, 255]);
        }
    }
}

#[cfg(target_os = "macos")]
fn encode(width: u32, height: u32, rgba: &[u8], scale: f32) -> anyhow::Result<Vec<u8>> {
    crate::screenshots::save::encode(width, height, rgba, f64::from(scale))
}

#[cfg(not(target_os = "macos"))]
fn encode(width: u32, height: u32, rgba: &[u8], _scale: f32) -> anyhow::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    let mut encoder = png::Encoder::new(&mut bytes, width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header()?;
    writer.write_image_data(rgba)?;
    writer.finish()?;
    Ok(bytes)
}

#[cfg(target_os = "macos")]
fn encode_jpeg(
    width: u32,
    height: u32,
    rgba: &[u8],
    scale: f32,
    quality: u32,
) -> anyhow::Result<Vec<u8>> {
    crate::screenshots::save::encode_jpeg(width, height, rgba, f64::from(scale), quality)
}

#[cfg(not(target_os = "macos"))]
fn encode_jpeg(
    _width: u32,
    _height: u32,
    _rgba: &[u8],
    _scale: f32,
    _quality: u32,
) -> anyhow::Result<Vec<u8>> {
    anyhow::bail!("the screenshot editor saves JPEG on macOS only")
}

/// `bytes` to `out`; a send says `words`, or [`SEND_TEXT`] without any.
#[cfg(target_os = "macos")]
pub(super) fn deliver(out: &Out, bytes: &[u8], words: &str) -> anyhow::Result<()> {
    use crate::screenshots::save;
    match out {
        Out::Copy => save::copy(bytes, None),
        Out::Save(path) => save::write_to(path, bytes),
        Out::Send(dest) => {
            let folder = scratch();
            let path = save::write(&folder, bytes)?;
            let text = if words.is_empty() { SEND_TEXT } else { words };
            crate::capture_host::send_image(&dest.session, text, &path)
        }
        Out::Preview => {
            let folder = scratch();
            let path = save::write(&folder, bytes)?;
            crate::rune_ui::screenshot_thumbnail::files::open_in_preview_sync(&path)
        }
    }
}

#[cfg(not(target_os = "macos"))]
pub(super) fn deliver(out: &Out, bytes: &[u8], _: &str) -> anyhow::Result<()> {
    match out {
        Out::Preview => {
            let folder = std::env::temp_dir().join("hex-screenshots");
            std::fs::create_dir_all(&folder)?;
            let stamp = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_millis());
            let path = folder.join(format!("hex-preview-{stamp}.png"));
            std::fs::write(&path, bytes)?;
            crate::rune_ui::screenshot_thumbnail::files::open_in_preview_sync(&path)
        }
        _ => anyhow::bail!("the screenshot editor exports on macOS only"),
    }
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(super) struct ClipExport {
    pub(super) movie: std::path::PathBuf,
    /// Holds the source through Copy's clipboard handoff.
    _guard: Option<Arc<dyn Send + Sync>>,
    /// The span kept, when it's less than the whole recording.
    pub(super) trim: Option<[u64; 2]>,
    /// How it's made smaller; none keeps it as recorded.
    pub(super) shrink: Option<super::clip::Shrink>,
    pub(super) length_ms: u64,
    /// The contact sheet's RGBA and size.
    pub(super) sheet: Option<(u32, u32, Vec<u8>)>,
    pub(super) words: String,
    saved_movies: super::clip::SavedMovies,
    /// Where explicit Send persists user-visible exports; tests override it.
    pub(super) folder: Option<std::path::PathBuf>,
    /// Opt-in v15 edit state; `None` keeps the legacy export path.
    #[cfg(target_os = "macos")]
    edits: Option<movie::MovieEdit>,
}

/// A movie written for Copy or Preview; scratch exports can be removed.
#[cfg(target_os = "macos")]
struct Written {
    path: std::path::PathBuf,
    scratch: bool,
}

impl ClipExport {
    pub(super) fn new(clip: &super::Clip, shrink: Option<super::clip::Shrink>) -> Self {
        Self::capture(clip, shrink, true)
    }

    fn capture(
        clip: &super::Clip,
        shrink: Option<super::clip::Shrink>,
        include_sheet: bool,
    ) -> Self {
        Self {
            movie: clip.movie.clone(),
            _guard: clip.guard.clone(),
            trim: clip.trimmed().then_some(clip.trim),
            shrink,
            length_ms: clip.trim[1] - clip.trim[0],
            saved_movies: clip.saved_movies.clone(),
            folder: None,
            sheet: if include_sheet {
                super::clip::sheet(&clip.sheet_frames())
            } else {
                None
            },
            words: clip.words_in_trim(),
            #[cfg(target_os = "macos")]
            edits: None,
        }
    }

    /// Remember an export only after it exists, per edit state.
    #[cfg(target_os = "macos")]
    fn remember_saved(&self, path: &std::path::Path) {
        if self.edits.is_some() {
            return;
        }
        let mut saved = self
            .saved_movies
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        Self::record_saved(&mut saved, self.trim, self.shrink, path);
    }

    #[cfg(target_os = "macos")]
    fn record_saved(
        saved: &mut Vec<super::clip::SavedMovie>,
        trim: Option<[u64; 2]>,
        shrink: Option<super::clip::Shrink>,
        path: &std::path::Path,
    ) {
        saved.retain(|entry| !(entry.trim == trim && entry.shrink == shrink) && entry.path != path);
        saved.push(super::clip::SavedMovie {
            path: path.to_path_buf(),
            trim,
            shrink,
        });
    }

    /// Explicit Send reuses a durable export for the same edit state, or
    /// persists one in the screenshots folder before the message names it.
    #[cfg(target_os = "macos")]
    pub(super) fn sent_movie(
        &self,
        progress: &mut dyn FnMut(f64),
    ) -> anyhow::Result<std::path::PathBuf> {
        if self.edits.is_some() {
            return self.sent_movie_edited(progress);
        }
        let mut saved = self
            .saved_movies
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if let Some(path) = saved
            .iter()
            .rev()
            .find(|entry| {
                entry.trim == self.trim && entry.shrink == self.shrink && entry.path.is_file()
            })
            .map(|entry| entry.path.clone())
        {
            return Ok(path);
        }
        saved.retain(|entry| entry.path.is_file());
        if self.trim.is_none() && self.shrink.is_none() && !self.private_source() {
            anyhow::ensure!(self.movie.is_file(), "the recording is no longer available");
            return Ok(self.movie.clone());
        }
        let folder = self
            .folder
            .clone()
            .unwrap_or_else(|| crate::app_settings::screenshot_settings().folder());
        let movie = if self.trim.is_none() && self.shrink.is_none() {
            crate::screenshots::save::copy_recording(&folder, &self.movie)?
        } else {
            let movie = crate::screenshots::save::recording_path(&folder);
            super::clip::write_span(&self.movie, self.trim, self.shrink, &movie, progress)?;
            movie
        };
        Self::record_saved(&mut saved, self.trim, self.shrink, &movie);
        Ok(movie)
    }

    /// Whether the source path is leased or in the private temporary store.
    #[cfg(target_os = "macos")]
    fn private_source(&self) -> bool {
        if self._guard.is_some() {
            return true;
        }
        crate::app_paths::support_dir().is_ok_and(|support| {
            let root = support.join("screenshots").join("tmp");
            self.movie.starts_with(&root)
                || std::fs::canonicalize(&root).is_ok_and(|root| self.movie.starts_with(root))
        })
    }

    /// The span kept, as a movie: copied, saved, or sent as its sheet.
    #[cfg(target_os = "macos")]
    pub(super) fn deliver(&self, out: &Out, progress: &mut dyn FnMut(f64)) -> anyhow::Result<()> {
        use crate::screenshots::save;
        match out {
            Out::Copy => {
                let written = self.written(progress)?;
                let result = save::copy_saved(&written.path, true);
                if result.is_err() && written.scratch {
                    let _ = std::fs::remove_file(&written.path);
                }
                result
            }
            Out::Save(path) => {
                anyhow::ensure!(
                    !same_path(path, &self.movie),
                    "the export cannot replace the source movie"
                );
                let result = self.write_to(path, progress);
                if result.is_ok() {
                    self.remember_saved(path);
                }
                result
            }
            Out::Send(dest) => {
                let movie = self.sent_movie(progress)?;
                let rendered = self.rendered_sheet(&movie)?;
                let (w, h, rgba) = rendered
                    .as_ref()
                    .or(self.sheet.as_ref())
                    .ok_or_else(|| anyhow::anyhow!("the recording has no frames"))?;
                let sheet = save::write(&scratch(), &encode(*w, *h, rgba, 1.0)?)?;
                let text = clip_text(&self.words, &movie, self.length_ms);
                let result = crate::capture_host::send_image(&dest.session, &text, &sheet);
                if result.is_err() {
                    let _ = std::fs::remove_file(&sheet);
                }
                result
            }
            Out::Preview => {
                let written = self.written(progress)?;
                let result = crate::rune_ui::screenshot_thumbnail::files::open_in_preview_sync(
                    &written.path,
                );
                if result.is_err() && written.scratch {
                    let _ = std::fs::remove_file(&written.path);
                }
                result
            }
        }
    }

    /// Writes the edited movie to `out`, before trim, quality and size.
    #[cfg(target_os = "macos")]
    fn write_to(&self, out: &std::path::Path, progress: &mut dyn FnMut(f64)) -> anyhow::Result<()> {
        if self.edits.is_some() {
            return self.write_edited(out, progress);
        }
        super::clip::write_span(&self.movie, self.trim, self.shrink, out, progress)
    }

    /// The movie to copy or preview: the recording itself, or a scratch span.
    #[cfg(target_os = "macos")]
    fn written(&self, progress: &mut dyn FnMut(f64)) -> anyhow::Result<Written> {
        if self.edits.is_some() {
            return self.written_edited(progress);
        }
        if self.trim.is_none() && self.shrink.is_none() {
            return Ok(Written {
                path: self.movie.clone(),
                scratch: false,
            });
        }
        let movie = crate::screenshots::save::recording_path(&scratch());
        super::clip::write_span(&self.movie, self.trim, self.shrink, &movie, progress)?;
        Ok(Written {
            path: movie,
            scratch: true,
        })
    }

    #[cfg(not(target_os = "macos"))]
    pub(super) fn deliver(&self, _: &Out, _: &mut dyn FnMut(f64)) -> anyhow::Result<()> {
        anyhow::bail!("recordings export on macOS only")
    }
}

/// Whether a chosen Save path names the source movie itself.
#[cfg(target_os = "macos")]
fn same_path(path: &std::path::Path, movie: &std::path::Path) -> bool {
    if path == movie {
        return true;
    }
    let resolve = |path: &std::path::Path| -> Option<std::path::PathBuf> {
        if let Ok(resolved) = std::fs::canonicalize(path) {
            return Some(resolved);
        }
        let parent = path.parent().unwrap_or_else(|| std::path::Path::new(""));
        let parent = std::fs::canonicalize(parent).ok()?;
        Some(parent.join(path.file_name()?))
    };
    if let (Some(path), Some(movie)) = (resolve(path), resolve(movie))
        && path == movie
    {
        return true;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if let (Ok(path), Ok(movie)) = (std::fs::metadata(path), std::fs::metadata(movie)) {
            return path.dev() == movie.dev() && path.ino() == movie.ino();
        }
    }
    false
}

#[cfg(target_os = "macos")]
fn scratch() -> std::path::PathBuf {
    std::env::temp_dir().join("hex-screenshots")
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(super) fn clip_text(words: &str, movie: &std::path::Path, length_ms: u64) -> String {
    let line = format!(
        "Screen recording ({}): {}",
        super::clip::duration_label(length_ms),
        movie.display()
    );
    if words.trim().is_empty() {
        line
    } else {
        format!("{}\n\n{line}", words.trim())
    }
}

pub(super) fn load_sessions(app: Option<AppHandle<Editor>>) {
    let Some(app) = app else {
        return;
    };
    let spawned = std::thread::Builder::new()
        .name("hex-screenshot-sessions".into())
        .spawn(move || {
            let sessions = match recent_sessions() {
                Ok(dests) => Sessions::Ready(dests),
                Err(error) => {
                    tracing::warn!(%error, "could not list OpenCode sessions");
                    Sessions::Failed
                }
            };
            app.update(move |s, tx| {
                if let Some(list) = &mut s.send {
                    list.sessions = sessions;
                    list.selected = 0;
                    tx.animated();
                }
            });
        });
    if let Err(error) = spawned {
        tracing::warn!(%error, "could not list OpenCode sessions");
    }
}

#[cfg(target_os = "macos")]
fn recent_sessions() -> anyhow::Result<Vec<Dest>> {
    let dests = crate::capture_host::recent_sessions(Duration::from_secs(2))?;
    Ok(dests
        .into_iter()
        .map(|dest| Dest {
            folder: dest
                .directory
                .as_deref()
                .and_then(|directory| directory.file_name())
                .map(|name| name.to_string_lossy().into_owned()),
            session: dest.session,
            name: dest.name,
        })
        .collect())
}

#[cfg(not(target_os = "macos"))]
fn recent_sessions() -> anyhow::Result<Vec<Dest>> {
    anyhow::bail!("sending a screenshot works on macOS only")
}

/// The export's offscreen view: base pixels with vector ink over them.
struct ExportView {
    image: rune::Image,
    base_size: [u32; 2],
    base_offset: [f32; 2],
    shot_size: [u32; 2],
    scale: f32,
    inks: Vec<Ink>,
    origin: [f32; 2],
}

/// The GPU and text system vector ink is drawn with, made once per export.
struct GpuDrawer {
    gpu: rune::render::Gpu,
    text: Option<rune::text::TextSystem>,
}

impl GpuDrawer {
    fn new(size: [u32; 2]) -> anyhow::Result<Self> {
        let gpu = rune::render::Gpu::try_new(rune::render::Gpu::instance(), None)
            .map_err(|error| anyhow::anyhow!("no GPU for the export: {error:?}"))?;
        let max = gpu.device.limits().max_texture_dimension_2d;
        anyhow::ensure!(
            size[0].max(size[1]) <= max,
            "the shot is larger than the GPU draws ({max} px)"
        );
        let text =
            rune::text::TextSystem::new(rune_theme_opencode::FONTS, rune_theme_opencode::FAMILIES);
        let mut drawer = Self { gpu, text: None };
        drawer.text = Some(text);
        Ok(drawer)
    }

    fn draw(&mut self, state: ExportView, size: [u32; 2]) -> Vec<u8> {
        let [w, h] = size;
        let text = self.text.take().expect("one text system for the export");
        let env = rune::Env::new(true, 1.0);
        let mut rt =
            crate::rune_ui::offscreen::runtime(state, export_view, (w as f32, h as f32), env, text);
        let pixels = crate::rune_ui::offscreen::draw(&self.gpu, &mut rt, w, h);
        self.text = Some(rt.text);
        pixels
    }
}

fn export_view(s: &ExportView, _: &mut Cx<ExportView>) -> El {
    let base = el()
        .absolute(s.base_offset[0], s.base_offset[1])
        .size(s.base_size[0] as f32, s.base_size[1] as f32)
        .pixels_fit(s.image.pixels(), rune::SurfaceFit::Fit);
    let mut marks = el()
        .absolute(-s.origin[0], -s.origin[1])
        .size(s.shot_size[0] as f32, s.shot_size[1] as f32);
    for ink in &s.inks {
        marks = marks.child(render::ink_el(ink, 1.0, s.scale));
    }
    el().w_full().h_full().child(base).child(marks)
}

#[cfg(test)]
mod tests {
    use super::super::marks::{ImageMark, Tool};
    use super::super::style::{Redaction, Shape, Style};
    use super::*;

    fn redact_mark(from: [f32; 2], to: [f32; 2], style: Style) -> Mark {
        let mut ink = Ink::new(Tool::Redact, from, style);
        ink.points = vec![from, to];
        Mark::Ink(ink)
    }

    fn ink_mark(tool: Tool, from: [f32; 2], to: [f32; 2], style: Style) -> Mark {
        let mut ink = Ink::new(tool, from, style);
        ink.points = vec![from, to];
        Mark::Ink(ink)
    }

    fn image_mark(id: u64, rect: [f32; 4], color: [u8; 4]) -> Mark {
        let rgba = Arc::new(color.repeat(16));
        let image = rune::ImageCache::new(Arc::new(|| {})).rgba(4, 4, (*rgba).clone());
        image.wait().unwrap();
        Mark::Image(ImageMark {
            id,
            rect,
            rgba,
            source_size: [4, 4],
            image,
        })
    }

    fn gpu_available() -> bool {
        if rune::render::Gpu::try_new(rune::render::Gpu::instance(), None).is_err() {
            eprintln!("skipping GPU export test: no GPU adapter");
            return false;
        }
        true
    }

    fn pixel_at(rgba: &[u8], width: u32, x: u32, y: u32) -> [u8; 4] {
        let at = ((y * width + x) * 4) as usize;
        rgba[at..at + 4].try_into().unwrap()
    }

    fn solid_export(size: [u32; 2], color: [u8; 4], marks: Vec<Mark>, dim: u8) -> Export {
        let rgba = Arc::new(color.repeat((size[0] * size[1]) as usize));
        let image = rune::ImageCache::new(Arc::new(|| {})).rgba(size[0], size[1], (*rgba).clone());
        image.wait().unwrap();
        Export {
            image,
            rgba,
            size,
            scale: 1.0,
            marks,
            dim,
            crop: None,
        }
    }

    #[test]
    fn a_cropped_png_replaces_every_pixel_touched_by_a_redaction() {
        let size = [40, 30];
        let rgba = Arc::new([40, 120, 200, 255].repeat(40 * 30));
        let image = rune::ImageCache::new(Arc::new(|| {})).rgba(size[0], size[1], (*rgba).clone());
        image.wait().unwrap();
        let export = Export {
            image,
            rgba,
            size,
            scale: 1.0,
            marks: vec![redact_mark([29.2, 21.7], [10.8, 8.5], Style::default())],
            dim: 0,
            crop: Some([5.0, 4.0, 30.0, 24.0]),
        };
        let png = export.png().unwrap();
        let back = super::super::image_layer::decode_png_bytes(&png).unwrap();
        assert_eq!([back.width, back.height], [30, 24]);
        let at = |x: u32, y: u32| -> [u8; 4] {
            let start = ((y * back.width + x) * 4) as usize;
            back.rgba[start..start + 4].try_into().unwrap()
        };
        // The crop's redaction is shot [10..30) x [8..22) at crop [5..25) x [4..18).
        for y in 0..24 {
            for x in 0..30 {
                let expected = if (5..25).contains(&x) && (4..18).contains(&y) {
                    [0, 0, 0, 255]
                } else {
                    [40, 120, 200, 255]
                };
                assert_eq!(at(x, y), expected, "({x}, {y})");
            }
        }
    }

    /// Writes `jpeg` to a temp file and opens it as the editor does.
    fn open_jpeg(tag: &str, jpeg: &[u8]) -> Shot {
        let path =
            std::env::temp_dir().join(format!("hex-editor-{tag}-{}.jpg", std::process::id()));
        std::fs::write(&path, jpeg).unwrap();
        let shot = decode(&path).unwrap();
        std::fs::remove_file(&path).unwrap();
        shot
    }

    #[test]
    fn a_jpeg_opens_at_the_pixels_per_point_it_was_saved_with() {
        let mut jpeg = Vec::new();
        let mut encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, 90);
        encoder.set_pixel_density(image::codecs::jpeg::PixelDensity::dpi(144));
        let rgb: Vec<u8> = (0..8 * 2 * 3).map(|n| (n * 13 % 256) as u8).collect();
        encoder
            .encode(&rgb, 8, 2, image::ExtendedColorType::Rgb8)
            .unwrap();
        let shot = open_jpeg("jpeg-open", &jpeg);
        assert_eq!((shot.size, shot.scale), ([8, 2], 2.0));
        assert_eq!(shot.rgba.len(), 8 * 2 * 4);
        assert!(
            shot.rgba
                .as_chunks::<4>()
                .0
                .iter()
                .all(|pixel| pixel[3] == 255),
            "the JPEG has no transparency"
        );
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn a_jpeg_export_keeps_the_density_and_flattens_transparency_onto_white() {
        let size = [32, 16];
        let rgba = Arc::new([0u8, 0, 0, 0].repeat(32 * 16));
        let image = rune::ImageCache::new(Arc::new(|| {})).rgba(size[0], size[1], (*rgba).clone());
        image.wait().unwrap();
        let export = Export {
            image,
            rgba,
            size,
            scale: 2.0,
            marks: Vec::new(),
            dim: 0,
            crop: None,
        };
        let jpeg = export.jpeg(90).unwrap();
        assert_eq!(super::super::image_layer::jpeg_scale(&jpeg), 2.0);
        let shot = open_jpeg("jpeg-export", &jpeg);
        assert_eq!(shot.size, size);
        assert_eq!(shot.scale, 2.0, "it keeps the shot's pixels per point");
        let white = &shot.rgba[..3];
        assert!(
            white.iter().all(|channel| *channel > 240),
            "transparent became white: {white:?}"
        );
    }

    #[test]
    fn an_extreme_png_density_clamps_the_shot_scale() {
        let mut bytes = Vec::new();
        let mut encoder = png::Encoder::new(&mut bytes, 1, 1);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        encoder.set_pixel_dims(Some(png::PixelDimensions {
            xppu: u32::MAX,
            yppu: u32::MAX,
            unit: png::Unit::Meter,
        }));
        let mut writer = encoder.write_header().unwrap();
        writer.write_image_data(&[255u8; 4]).unwrap();
        writer.finish().unwrap();
        let (_, _, scale) = decode_png(&bytes).unwrap();
        assert_eq!(scale, 8.0);
    }

    #[test]
    fn the_shared_spotlight_dim_reaches_the_export() {
        let mut spotlight = Ink::new(Tool::Spotlight, [10.0, 10.0], Style::default());
        spotlight.points = vec![[10.0, 10.0], [30.0, 20.0]];
        let export = solid_export(
            [40, 30],
            [200, 200, 200, 255],
            vec![Mark::Ink(spotlight)],
            40,
        );
        let rgba = export.render([0, 0, 40, 30]).unwrap();
        let at = |x: usize, y: usize| &rgba[(y * 40 + x) * 4..(y * 40 + x) * 4 + 4];
        assert_eq!(at(20, 15), [200, 200, 200, 255], "inside the opening");
        let outside = at(2, 2);
        assert!(
            outside[..3]
                .iter()
                .all(|channel| channel.abs_diff(120) <= 1),
            "outside is dimmed by 40%: {outside:?}"
        );
        assert_eq!(outside[3], 255, "dimming stays opaque: {outside:?}");
    }

    #[test]
    fn secure_redaction_export_is_opaque_and_independent_of_the_shot() {
        let style = Style {
            redaction: Redaction::Secure,
            strength: 40,
            ..Style::default()
        };
        let make = |color: [u8; 4]| {
            solid_export(
                [24, 16],
                color,
                vec![redact_mark([2.0, 2.0], [22.0, 14.0], style)],
                0,
            )
            .render([0, 0, 24, 16])
            .unwrap()
        };
        let bright = make([240, 240, 240, 255]);
        let dark = make([10, 20, 30, 255]);
        for y in 2..14 {
            for x in 2..22 {
                let at = (y * 24 + x) * 4;
                assert_eq!(
                    &bright[at..at + 4],
                    &dark[at..at + 4],
                    "secure pattern must not depend on the shot at ({x}, {y})"
                );
                assert_eq!(bright[at + 3], 255, "opaque at ({x}, {y})");
            }
        }
        assert_ne!(&bright[..4], &dark[..4], "outside stays the shot");
    }

    fn patterned_export(redaction: Redaction, crop: Option<[f32; 4]>) -> Export {
        let size = [72, 48];
        let width = size[0];
        let height = size[1];
        let mut rgba = Vec::with_capacity((width * height * 4) as usize);
        for y in 0..height {
            for x in 0..width {
                rgba.extend_from_slice(&[
                    ((x * 13 + y * 7) % 256) as u8,
                    ((x * 5 + y * 11) % 256) as u8,
                    ((x * 17 + y * 3) % 256) as u8,
                    255,
                ]);
            }
        }
        let rgba = Arc::new(rgba);
        let image = rune::ImageCache::new(Arc::new(|| {})).rgba(width, height, (*rgba).clone());
        image.wait().unwrap();
        let style = Style {
            redaction,
            strength: 60,
            ..Style::default()
        };
        Export {
            image,
            rgba,
            size,
            scale: 1.0,
            marks: vec![redact_mark([6.0, 5.0], [58.0, 40.0], style)],
            dim: 0,
            crop,
        }
    }

    fn assert_cropped_redaction_matches_full(redaction: Redaction) {
        let size = [72, 48];
        let crop = [12, 10, 40, 28];
        let full = patterned_export(redaction, None)
            .render([0, 0, size[0], size[1]])
            .unwrap();
        let expected = marks::crop(&full, size[0], crop);
        let cropped = patterned_export(
            redaction,
            Some([
                crop[0] as f32,
                crop[1] as f32,
                crop[2] as f32,
                crop[3] as f32,
            ]),
        )
        .render(crop)
        .unwrap();
        assert_eq!(cropped, expected);
    }

    #[test]
    fn a_cropped_smooth_redaction_matches_the_full_source_render() {
        assert_cropped_redaction_matches_full(Redaction::Smooth);
    }

    #[test]
    fn a_cropped_pixelate_redaction_matches_the_full_source_render() {
        assert_cropped_redaction_matches_full(Redaction::Pixelate);
    }

    #[test]
    fn redactions_then_vector_ink_exports_on_top() {
        if !gpu_available() {
            return;
        }
        let ink = Style {
            color: [255, 0, 0],
            size: 6,
            ..Style::default()
        };
        for kind in [Redaction::Black, Redaction::Pixelate, Redaction::Secure] {
            let redaction = Style {
                redaction: kind,
                strength: 60,
                ..Style::default()
            };
            let marks = vec![
                redact_mark([4.0, 4.0], [56.0, 36.0], redaction),
                ink_mark(Tool::Box, [10.0, 10.0], [50.0, 30.0], ink),
                ink_mark(Tool::Arrow, [12.0, 22.0], [48.0, 22.0], ink),
            ];
            let rgba = solid_export([60, 40], [40, 120, 200, 255], marks, 0)
                .render([0, 0, 60, 40])
                .unwrap();
            let corner = pixel_at(&rgba, 60, 7, 7);
            assert_eq!(corner[3], 255, "{kind:?} stays opaque");
            if kind == Redaction::Black {
                assert_eq!(corner, [0, 0, 0, 255]);
            }
            let box_edge = pixel_at(&rgba, 60, 30, 10);
            assert!(
                box_edge[0] > 180 && box_edge[1] < 90,
                "{kind:?} box over redaction: {box_edge:?}"
            );
            let arrow = pixel_at(&rgba, 60, 30, 22);
            assert!(
                arrow[0] > 180 && arrow[1] < 90,
                "{kind:?} arrow over redaction: {arrow:?}"
            );
        }
    }

    #[test]
    fn text_after_a_redaction_exports_on_top() {
        if !gpu_available() {
            return;
        }
        let mut text = Ink::new(
            Tool::Text,
            [10.0, 10.0],
            Style {
                color: [255, 255, 255],
                size: 36,
                ..Style::text()
            },
        );
        text.text = "AB".into();
        let marks = vec![
            redact_mark([0.0, 0.0], [120.0, 60.0], Style::default()),
            Mark::Ink(text),
        ];
        let rgba = solid_export([120, 60], [20, 40, 80, 255], marks, 0)
            .render([0, 0, 120, 60])
            .unwrap();
        assert_eq!(pixel_at(&rgba, 120, 1, 1), [0, 0, 0, 255]);
        let bright = (0..120u32)
            .flat_map(|x| (0..60u32).map(move |y| (x, y)))
            .filter(|&(x, y)| {
                let pixel = pixel_at(&rgba, 120, x, y);
                pixel[0] > 180 && pixel[1] > 180 && pixel[2] > 180
            })
            .count();
        assert!(
            bright > 20,
            "text over redaction drew {bright} bright pixels"
        );
    }

    #[test]
    fn vector_ink_before_a_redaction_is_covered() {
        if !gpu_available() {
            return;
        }
        let ink = Style {
            color: [255, 0, 0],
            size: 6,
            ..Style::default()
        };
        let marks = vec![
            ink_mark(Tool::Box, [10.0, 10.0], [50.0, 30.0], ink),
            redact_mark([20.0, 5.0], [40.0, 35.0], Style::default()),
        ];
        let rgba = solid_export([60, 40], [40, 120, 200, 255], marks, 0)
            .render([0, 0, 60, 40])
            .unwrap();
        assert_eq!(pixel_at(&rgba, 60, 30, 10), [0, 0, 0, 255]);
        let red = pixel_at(&rgba, 60, 15, 10);
        assert!(red[0] > 180 && red[1] < 90, "{red:?}");
        assert_eq!(pixel_at(&rgba, 60, 5, 5), [40, 120, 200, 255]);
    }

    #[test]
    fn an_image_after_a_box_exports_over_the_box() {
        if !gpu_available() {
            return;
        }
        let ink = Style {
            color: [255, 0, 0],
            size: 6,
            ..Style::default()
        };
        let marks = vec![
            ink_mark(Tool::Box, [5.0, 15.0], [55.0, 35.0], ink),
            image_mark(1, [10.0, 10.0, 30.0, 20.0], [20, 220, 40, 255]),
        ];
        let rgba = solid_export([60, 40], [10, 20, 40, 255], marks, 0)
            .render([0, 0, 60, 40])
            .unwrap();
        let covered = pixel_at(&rgba, 60, 30, 15);
        assert!(
            covered[1] > 200 && covered[0] < 60,
            "image over box: {covered:?}"
        );
        let red = pixel_at(&rgba, 60, 7, 15);
        assert!(red[0] > 180 && red[1] < 90, "{red:?}");
    }

    #[test]
    fn a_step_marker_exports_as_a_filled_circle_with_its_number() {
        if !gpu_available() {
            return;
        }
        let style = Style {
            color: [36, 119, 237],
            size: 24,
            ..Style::text()
        };
        let mut ink = Ink::new(Tool::Step, [30.0, 30.0], style);
        ink.text = "1".into();
        let rgba = solid_export([60, 60], [200, 200, 200, 255], vec![Mark::Ink(ink)], 0)
            .render([0, 0, 60, 60])
            .unwrap();
        assert_eq!(pixel_at(&rgba, 60, 15, 30), [36, 119, 237, 255]);
        assert_eq!(pixel_at(&rgba, 60, 13, 13), [200, 200, 200, 255]);
        let white = (20..40).any(|y| pixel_at(&rgba, 60, 31, y) == [255, 255, 255, 255]);
        assert!(white, "the number reads on the fill");
    }

    #[test]
    fn a_highlight_after_a_box_exports_over_the_box() {
        if !gpu_available() {
            return;
        }
        let box_style = Style {
            color: [255, 0, 0],
            size: 6,
            ..Style::default()
        };
        let highlight = Style {
            color: [255, 255, 255],
            opacity: 100,
            shape: Shape::Rectangle,
            ..Style::default()
        };
        let marks = vec![
            ink_mark(Tool::Box, [5.0, 15.0], [55.0, 35.0], box_style),
            ink_mark(Tool::Highlight, [10.0, 10.0], [50.0, 30.0], highlight),
        ];
        let rgba = solid_export([60, 40], [200, 200, 200, 255], marks, 0)
            .render([0, 0, 60, 40])
            .unwrap();
        assert_eq!(pixel_at(&rgba, 60, 30, 15), [255, 255, 255, 255]);
        let red = pixel_at(&rgba, 60, 7, 15);
        assert!(red[0] > 180 && red[1] < 90, "{red:?}");
        assert_eq!(pixel_at(&rgba, 60, 30, 25), [255, 255, 255, 255]);
    }

    #[test]
    fn an_earlier_hard_redaction_hides_pixels_from_a_later_soft_redaction() {
        let make_base = |hidden: [u8; 3]| -> Arc<Vec<u8>> {
            let (width, height) = (40u32, 30u32);
            let mut rgba = Vec::with_capacity((width * height * 4) as usize);
            for y in 0..height {
                for x in 0..width {
                    let color = if (10..30).contains(&x) && (8..22).contains(&y) {
                        [hidden[0], hidden[1], hidden[2], 255]
                    } else {
                        [
                            ((x * 13 + y * 7) % 256) as u8,
                            ((x * 5 + y * 11) % 256) as u8,
                            ((x * 17 + y * 3) % 256) as u8,
                            255,
                        ]
                    };
                    rgba.extend_from_slice(&color);
                }
            }
            Arc::new(rgba)
        };
        let render = |hidden: [u8; 3], hard: Redaction, soft: Redaction| -> Vec<u8> {
            let rgba = make_base(hidden);
            let image = rune::ImageCache::new(Arc::new(|| {})).rgba(40, 30, (*rgba).clone());
            image.wait().unwrap();
            let hard_style = Style {
                redaction: hard,
                strength: 40,
                ..Style::default()
            };
            let soft_style = Style {
                redaction: soft,
                strength: 60,
                ..Style::default()
            };
            let export = Export {
                image,
                rgba,
                size: [40, 30],
                scale: 1.0,
                marks: vec![
                    redact_mark([10.0, 8.0], [30.0, 22.0], hard_style),
                    redact_mark([2.0, 1.0], [38.0, 29.0], soft_style),
                ],
                dim: 0,
                crop: None,
            };
            export.render([0, 0, 40, 30]).unwrap()
        };
        for hard in [Redaction::Black, Redaction::Secure] {
            for soft in [Redaction::Smooth, Redaction::Pixelate] {
                let first = render([255, 0, 0], hard, soft);
                let second = render([0, 255, 0], hard, soft);
                assert_eq!(first, second, "{hard:?} then {soft:?}");
                assert!(first.chunks_exact(4).all(|pixel| pixel[3] == 255));
            }
        }
    }
}
