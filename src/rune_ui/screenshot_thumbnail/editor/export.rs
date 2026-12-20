//! Reading a shot in, and the edited shot out: drawn on the GPU as the
//! editor draws it, then copied, saved, or sent.

use std::sync::Arc;
#[cfg(target_os = "macos")]
use std::time::Duration;

use rune::{Cx, El, OverlayHandle, el};

use super::marks::{self, Ink, Mark, Rect};
use super::render;
use super::{Dest, Editor, Out, Sessions, Shot};

#[cfg(target_os = "macos")]
mod movie;
#[cfg(target_os = "macos")]
pub(super) use movie::RemixScratch;
#[cfg(target_os = "macos")]
pub(crate) use movie::{MovieEdit, TrackEdit};

/// What a sent shot says in the session.
#[cfg(target_os = "macos")]
const SEND_TEXT: &str = "Screenshot";

/// The size in points of the display under the pointer, where the overlay
/// opens.
pub(super) fn screen_under_pointer() -> [f32; 2] {
    use scrawl_capture::screens;
    let displays = screens::displays();
    let at = screens::pointer().unwrap_or_default();
    screens::index_at(&displays, at)
        .map(|i| displays[i].frame)
        .map_or([1440.0, 900.0], |[_, _, w, h]| [w as f32, h as f32])
}

/// The PNG or JPEG at `path`, as a shot: its pixels and its pixels per point.
pub(super) fn decode(path: &std::path::Path) -> anyhow::Result<Shot> {
    decode_bytes(&std::fs::read(path)?)
}

pub(super) fn decode_bytes(bytes: &[u8]) -> anyhow::Result<Shot> {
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
    let image = rune::ImageCache::new(Arc::new(|| {})).rgba(size[0], size[1], (*rgba).clone());
    image
        .wait()
        .map_err(|_| anyhow::anyhow!("could not decode the screenshot"))?;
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
        .max(1.0);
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

impl Export {
    /// The edited shot as pixels: cropped, with its marks drawn as the
    /// editor draws them, at the shot's own pixels, and the rectangle of the
    /// shot those pixels came from. When the marks can't be drawn it fails
    /// with [`MarksNotDrawn`] rather than give the shot without them.
    fn pixels(&self) -> anyhow::Result<([u32; 4], Vec<u8>)> {
        let rect = marks::pixel_rect(self.crop, self.size);
        let rgba = self.render(rect).map_err(MarksNotDrawn)?;
        Ok((rect, rgba))
    }

    /// The edited shot as a PNG.
    pub(super) fn png(&self) -> anyhow::Result<Vec<u8>> {
        let (rect, rgba) = self.pixels()?;
        encode(rect[2], rect[3], &rgba, self.scale)
    }

    /// The edited shot as a JPEG at `quality` (1–100), for a save in the
    /// still settings' JPEG format.
    pub(super) fn jpeg(&self, quality: u32) -> anyhow::Result<Vec<u8>> {
        let (rect, rgba) = self.pixels()?;
        encode_jpeg(rect[2], rect[3], &rgba, self.scale, quality)
    }

    /// The shot inside `rect` with its image layers, effects, ink and
    /// redactions, rendered as the editor preview shows them. CPU-only edits
    /// never need a GPU; vector ink is drawn over the composited pixels and
    /// redactions are written back from the CPU pass as a final fail-closed
    /// step.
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
        let full_rect = [0, 0, self.size[0], self.size[1]];
        let regions = render::regions_for(&self.marks, None, self.scale);
        let has_images = self.marks.iter().any(|mark| matches!(mark, Mark::Image(_)));
        let underlay_active =
            (!regions.lights.is_empty() && self.dim > 0) || !regions.highlights.is_empty();
        let has_redactions = !regions.redactions.is_empty();
        let inks: Vec<Ink> = self
            .marks
            .iter()
            .filter_map(|mark| match mark {
                Mark::Ink(ink) if render::is_gpu_ink(ink) => Some(ink.clone()),
                _ => None,
            })
            .collect();
        let needs_gpu = !inks.is_empty();
        let gpu = if needs_gpu {
            let gpu = rune::render::Gpu::try_new(rune::render::Gpu::instance(), None)
                .map_err(|error| anyhow::anyhow!("no GPU for the export: {error:?}"))?;
            let max = gpu.device.limits().max_texture_dimension_2d;
            anyhow::ensure!(
                self.size[0].max(self.size[1]) <= max,
                "the shot is larger than the GPU draws ({max} px)"
            );
            Some(gpu)
        } else {
            None
        };

        if !needs_gpu {
            let (raw, redacted) = if has_redactions {
                let full_raw = render::compose_base(&self.rgba, self.size, full_rect, &self.marks)?;
                let redacted_full =
                    render::apply_redactions(&full_raw, full_rect, &regions.redactions);
                let redacted = marks::crop(&redacted_full, self.size[0], rect);
                let raw = if rect == full_rect {
                    full_raw
                } else {
                    marks::crop(&full_raw, self.size[0], rect)
                };
                (raw, Some(redacted))
            } else {
                (
                    render::compose_base(&self.rgba, self.size, rect, &self.marks)?,
                    None,
                )
            };
            if let Some(redacted) = redacted {
                let mut output = if underlay_active {
                    render::apply_underlay(
                        &raw,
                        rect,
                        &regions.lights,
                        &regions.highlights,
                        self.dim,
                    )
                } else {
                    raw
                };
                render::blit_redactions(&mut output, &redacted, rect, &regions.redactions);
                return Ok(output);
            }
            if underlay_active {
                return Ok(render::apply_underlay(
                    &raw,
                    rect,
                    &regions.lights,
                    &regions.highlights,
                    self.dim,
                ));
            }
            return Ok(raw);
        }
        let gpu = gpu.expect("a GPU was created for vector ink");
        let cpu_layers = has_images || underlay_active || has_redactions;
        if !cpu_layers {
            let fallback = self.image.clone();
            let (image, base_size, base_offset) =
                match render::compose_base(&self.rgba, self.size, rect, &self.marks) {
                    Ok(raw) => {
                        let image = rune::ImageCache::new(Arc::new(|| {})).rgba(w, h, raw);
                        image
                            .wait()
                            .map_err(|_| anyhow::anyhow!("could not upload the edited shot"))?;
                        (image, [w, h], [0.0, 0.0])
                    }
                    Err(error) => {
                        if fallback.pixels().size() != (self.size[0], self.size[1]) {
                            return Err(error);
                        }
                        (fallback, self.size, [-(x as f32), -(y as f32)])
                    }
                };
            let view = ExportView {
                image,
                base_size,
                base_offset,
                shot_size: self.size,
                scale: self.scale,
                inks,
                origin: [x as f32, y as f32],
            };
            return Ok(render_offscreen(&gpu, view, [w, h]));
        }

        let (raw, redacted) = if has_redactions {
            let full_raw = render::compose_base(&self.rgba, self.size, full_rect, &self.marks)?;
            let redacted_full = render::apply_redactions(&full_raw, full_rect, &regions.redactions);
            let redacted = marks::crop(&redacted_full, self.size[0], rect);
            let raw = if rect == full_rect {
                full_raw
            } else {
                marks::crop(&full_raw, self.size[0], rect)
            };
            (raw, Some(redacted))
        } else {
            (
                render::compose_base(&self.rgba, self.size, rect, &self.marks)?,
                None,
            )
        };
        let mut base = if underlay_active {
            render::apply_underlay(&raw, rect, &regions.lights, &regions.highlights, self.dim)
        } else {
            raw
        };
        // Never upload source pixels that a redaction is meant to hide.
        if has_redactions {
            render::premask_all(&mut base, rect, &regions.redactions);
        }
        let image = rune::ImageCache::new(Arc::new(|| {})).rgba(w, h, base);
        image
            .wait()
            .map_err(|_| anyhow::anyhow!("could not upload the edited shot"))?;
        let view = ExportView {
            image,
            base_size: [w, h],
            base_offset: [0.0, 0.0],
            shot_size: self.size,
            scale: self.scale,
            inks,
            origin: [x as f32, y as f32],
        };
        let mut output = render_offscreen(&gpu, view, [w, h]);
        if let Some(redacted) = redacted {
            render::blit_redactions(&mut output, &redacted, rect, &regions.redactions);
        }
        Ok(output)
    }
}

/// The PNG `screenshots` writes, marked with its pixels per point.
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

/// The JPEG `screenshots` writes, marked with its pixels per point.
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

/// `bytes` to `out`, as the still's format names them; a send says `words`,
/// or [`SEND_TEXT`] without any. Copying, sending, and previewing always
/// write PNG, so the clipboard and a chat get the lossless picture; a save
/// writes the format the still settings chose.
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

/// What a recording's export needs, taken from the editor.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(super) struct ClipExport {
    pub(super) movie: std::path::PathBuf,
    /// An export can outlive its panel. Copy holds this through the
    /// clipboard's own handoff in save::copy_saved.
    _guard: Option<Arc<dyn Send + Sync>>,
    /// The span kept, when it's less than the whole recording.
    pub(super) trim: Option<[u64; 2]>,
    /// How it's made smaller; none keeps it as recorded.
    pub(super) shrink: Option<super::clip::Shrink>,
    pub(super) length_ms: u64,
    /// The contact sheet's RGBA and size.
    pub(super) sheet: Option<(u32, u32, Vec<u8>)>,
    pub(super) words: String,
    /// Durable exports from this open recording.
    saved_movies: super::clip::SavedMovies,
    /// Where explicit Send persists user-visible exports; tests override it.
    pub(super) folder: Option<std::path::PathBuf>,
    /// Opt-in v15 edit state; `None` keeps the legacy export path.
    #[cfg(target_os = "macos")]
    edits: Option<movie::MovieEdit>,
}

/// A movie written for Copy or Preview. A scratch export can be removed when
/// its handoff fails; the source movie never can.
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

    /// Remember an export only after it exists, keeping one durable path for
    /// each edit state so a later Send reuses the newest Save.
    #[cfg(target_os = "macos")]
    fn remember_saved(&self, path: &std::path::Path) {
        // Edited exports are not cached: a later Send publishes a fresh durable
        // path instead of ever reusing a path from a different edit.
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

    /// Explicit Send must publish a path that survives this panel and any
    /// private temporary lease. Reuse an existing export for the same edit
    /// state, or a durable unedited recording; otherwise persist one in the
    /// screenshots folder before the session message names it.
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

    /// Whether the source path is leased or lives in the private temporary
    /// artifact store, rather than a user export or capture package.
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

    /// The span kept, as a movie: copied as a file, saved in the
    /// screenshots folder, or sent as its contact sheet with its words and
    /// the movie's path. `progress` hears how far a shrink is.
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

    /// Writes the edited movie to `out` (a Save path or scratch output), after
    /// any private temporary remix and before trim, quality and size.
    #[cfg(target_os = "macos")]
    fn write_to(&self, out: &std::path::Path, progress: &mut dyn FnMut(f64)) -> anyhow::Result<()> {
        if self.edits.is_some() {
            return self.write_edited(out, progress);
        }
        super::clip::write_span(&self.movie, self.trim, self.shrink, out, progress)
    }

    /// The movie to copy or preview: the recording itself when kept whole,
    /// else a scratch export beside the editor's other temporary files.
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

/// Whether a chosen Save path names the source movie itself (including
/// symlinked parent directories and hard links).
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

/// Scratch space for edited previews and clipboard copies.
#[cfg(target_os = "macos")]
fn scratch() -> std::path::PathBuf {
    std::env::temp_dir().join("hex-screenshots")
}

/// What a sent recording says: its words, then where its movie is.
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

/// Reads the open sessions into the list, on its own thread.
pub(super) fn load_sessions(overlay: Option<OverlayHandle<Editor>>) {
    let Some(overlay) = overlay else {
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
            overlay.update(move |s, tx| {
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

/// What the export's offscreen view draws: the composited base at its pixels,
/// shifted so the crop's corner is the output's origin, with vector ink in
/// shot coordinates over it.
struct ExportView {
    image: rune::Image,
    base_size: [u32; 2],
    base_offset: [f32; 2],
    shot_size: [u32; 2],
    scale: f32,
    inks: Vec<Ink>,
    origin: [f32; 2],
}

fn render_offscreen(gpu: &rune::render::Gpu, state: ExportView, size: [u32; 2]) -> Vec<u8> {
    let [w, h] = size;
    let mut rt = crate::rune_ui::offscreen::runtime(
        state,
        export_view,
        (w as f32, h as f32),
        rune::Env {
            system_dark: true,
            scale: 1.0,
        },
        rune::text::TextSystem::new(rune_theme_opencode::FONTS, rune_theme_opencode::FAMILIES),
    );
    crate::rune_ui::offscreen::draw(gpu, &mut rt, w, h)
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
    use super::super::marks::Tool;
    use super::super::style::{Redaction, Style};
    use super::*;

    fn redact_mark(from: [f32; 2], to: [f32; 2], style: Style) -> Mark {
        let mut ink = Ink::new(Tool::Redact, from, style);
        ink.points = vec![from, to];
        Mark::Ink(ink)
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
}
