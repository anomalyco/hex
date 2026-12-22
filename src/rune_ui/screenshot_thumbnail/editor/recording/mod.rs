//! macOS recording editor. The parent snapshots both effective Lab gates
//! when it attaches the player, including on the immediate card-preview path.

#[cfg(target_os = "macos")]
pub(super) mod audio;
mod controller;
mod delivery;
mod frames;
mod input;
#[cfg(test)]
mod integration_tests;
mod media_adapter;
mod panels;
mod render;
pub(super) mod shell;
// The platform-independent model also exposes worker APIs that the
// in-memory Linux fixture doesn't call.
#[cfg_attr(all(test, target_os = "linux"), allow(dead_code))]
pub(super) mod state;
mod timeline;
mod visibility;
#[cfg(target_os = "macos")]
pub(super) mod visual;

use rune::{AppHandle, TextEdit};

use self::state::EditState;
use super::{Clip, Editor, Shot};

pub(super) struct Recording {
    edit: EditState,
    draft: EditState,
    pan_us: u64,
    fps: u32,
    metadata_wait: u8,
    #[cfg(test)]
    fixture_peaks: Option<[Vec<f32>; 2]>,
    #[cfg(target_os = "macos")]
    sources: Option<std::sync::Arc<crate::screenshots::recording::Sources>>,
    #[cfg(target_os = "macos")]
    preview: Option<media_adapter::Preview>,
    dimensions: [u32; 2],
    pub(super) rename: shell::Rename,
    open: Option<shell::Action>,
    search: TextEdit,
    resolution_open: bool,
    hover: Option<u64>,
    keyboard: bool,
    /// Snapshot for native cancellation, including whether to resume playback.
    drag: Option<(EditState, bool)>,
    frames: Option<frames::Frames>,
    #[cfg(target_os = "macos")]
    picture: visual::Preview,
}

#[cfg(test)]
impl Editor {
    /// Attach in-memory data without probing a file, opening a player, or
    /// running the session loader. The fixture supplies its own SendList.
    pub(super) fn set_recording_fixture(
        &mut self,
        edit: EditState,
        fps: u32,
        peaks: [Vec<f32>; 2],
        open: Option<shell::Action>,
        hover: Option<u64>,
    ) {
        let clip = self.clip.as_mut().expect("fixture needs a clip");
        let mut recording = Recording::new(edit, clip.pixels, fps);
        recording.fixture_peaks = Some(peaks);
        recording.search.focused = open == Some(shell::Action::Send);
        recording.open = open;
        recording.hover = hover;
        recording.mirror(clip);
        self.recording = Some(recording);
    }
}

impl Recording {
    pub(super) fn blocking_close(&self) -> bool {
        self.rename.editing()
            || self.open.is_some()
            || self.resolution_open
            || self.search.focused
            || self.drag.is_some()
    }

    fn new(edit: EditState, dimensions: [u32; 2], fps: u32) -> Self {
        Self {
            draft: edit.clone(),
            edit,
            pan_us: 0,
            fps,
            metadata_wait: 60,
            #[cfg(test)]
            fixture_peaks: None,
            #[cfg(target_os = "macos")]
            sources: None,
            #[cfg(target_os = "macos")]
            preview: None,
            dimensions,
            rename: shell::Rename::default(),
            open: None,
            search: TextEdit::new(String::new()),
            resolution_open: false,
            hover: None,
            keyboard: false,
            drag: None,
            frames: None,
            #[cfg(target_os = "macos")]
            picture: visual::Preview::default(),
        }
    }

    #[cfg(target_os = "macos")]
    fn precision_center(&self) -> u64 {
        let [start, end] = self.edit.trim();
        self.edit
            .frame_time_us(self.edit.current_frame())
            .clamp(start, end.saturating_sub(1).max(start))
    }

    /// Filmstrip cell centre times intersecting the zoomed, panned viewport.
    /// Mirrors `timeline::filmstrip` so the decoder requests only drawn cells.
    fn visible_strip_times(&self, width: f32) -> Vec<u64> {
        let duration = self.edit.duration_us();
        if duration == 0 || !width.is_finite() || width <= 0.0 {
            return Vec::new();
        }
        let geometry = self.geometry(width);
        let full = geometry.x(duration) - geometry.x(0);
        if !full.is_finite() || full <= 0.0 {
            return Vec::new();
        }
        let count = (full / 106.0).round().max(4.0) as usize;
        if count == 0 {
            return Vec::new();
        }
        let span = ((duration as f64 / f64::from(self.edit.zoom())).round() as u64)
            .max(1)
            .min(duration);
        let left = self.pan_us.min(duration - span);
        let right = left.saturating_add(span);
        let mut times = Vec::new();
        let mut index = ((u128::from(left) * count as u128) / u128::from(duration)) as usize;
        index = index.min(count - 1);
        while index < count {
            let cell_start = index as u128 * u128::from(duration);
            if cell_start >= u128::from(right) * count as u128 {
                break;
            }
            let at = (duration as f64 * (index as f64 + 0.5) / count as f64) as u64;
            times.push(at);
            index += 1;
        }
        times
    }

    pub(super) fn picture_current(&self, clip: &Clip) -> bool {
        #[cfg(target_os = "macos")]
        if let Some(proxy) = &clip.proxy {
            return proxy.edit.matches(clip, self.edit.layers.visible());
        }
        #[cfg(not(target_os = "macos"))]
        let _ = clip;
        !self.edit.layers.needs_clean_preview()
    }

    fn poll_frames(&mut self, clip: &Clip, width: f32, app: Option<&AppHandle<Editor>>) -> bool {
        if !self.picture_current(clip) {
            return false;
        }
        #[cfg(target_os = "macos")]
        {
            let movie = clip
                .proxy
                .as_ref()
                .map_or(&clip.movie, |proxy| &proxy.movie);
            let duration_us = self.edit.duration_us().max(1);
            let frame_us = if self.fps == 0 {
                0
            } else {
                (1_000_000.0 / f64::from(self.fps)).round().max(1.0) as u64
            };
            let current = self.frames.as_ref().is_some_and(|frames| {
                frames.movie() == movie.as_path()
                    && frames.duration_us() == duration_us
                    && frames.frame_us() == frame_us
            });
            if !current {
                let Some(app) = app else {
                    self.frames = None;
                    return false;
                };
                if !movie.is_file() {
                    self.frames = None;
                    return false;
                }
                self.frames = Some(frames::Frames::new(
                    movie.clone(),
                    match &clip.proxy {
                        Some(proxy) => Some(proxy.clone()),
                        None => clip.guard.clone(),
                    },
                    duration_us,
                    frame_us,
                    Self::frame_waker(app),
                ));
            }
            let strip = self.visible_strip_times(width);
            let precision = self.edit.precision() && !clip.playing;
            let center = self.precision_center();
            let hover = self.hover;
            let Some(decoder) = self.frames.as_mut() else {
                return false;
            };
            decoder.request_strip(&strip);
            decoder.request_hover(hover);
            if precision {
                decoder.request_precision(center);
            } else {
                decoder.cancel_precision();
            }
            decoder.poll()
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = (clip, width, app);
            false
        }
    }

    pub(super) fn filename(&self) -> String {
        self.edit.file_name()
    }

    fn step_us(&self) -> u64 {
        let [start, end] = self.edit.frame_span_us(self.edit.current_frame());
        (end - start).max(1)
    }

    #[cfg(target_os = "macos")]
    fn frame_waker(app: &AppHandle<Editor>) -> rune::Waker {
        let app = app.clone();
        std::sync::Arc::new(move || {
            app.update_if(|_, tx| {
                tx.request_poll();
                false
            });
        })
    }

    fn neighbors(&self) -> [u64; 7] {
        let [start, end] = self.edit.trim();
        let frame = self.edit.current_frame();
        std::array::from_fn(|i| {
            self.edit
                .frame_time_us((frame + i).saturating_sub(3))
                .clamp(start, end - 1)
        })
    }

    fn rate(&self) -> f32 {
        self.edit.speed().factor() as f32
    }

    fn geometry(&self, width: f32) -> timeline::Geometry {
        timeline::Geometry::new(
            width,
            self.edit.duration_us(),
            self.edit.zoom(),
            self.pan_us,
            self.tracks().len(),
            self.edit.precision(),
        )
    }

    fn frame<'a>(&'a self, clip: &'a Clip, at_us: u64) -> Option<&'a Shot> {
        if !self.picture_current(clip) {
            return None;
        }
        clip.frames
            .get(clip.frame_at(at_us / 1000))
            .map(|(_, shot)| shot)
    }

    fn shell_data<'a>(
        &'a self,
        editor: &Editor,
        clip: &Clip,
        selection: &'a str,
    ) -> shell::Data<'a> {
        shell::Data {
            stem: self.edit.file_stem(),
            rename: &self.rename,
            changed: self.edit.is_dirty(),
            dimensions: self.dimensions,
            audio: self.edit.audio_source().is_some(),
            playing: clip.playing,
            looping: self.edit.looping(),
            rate: self.rate(),
            zoom: self.edit.zoom(),
            at_ms: self.edit.time_us() / 1000,
            duration_ms: self.edit.duration_us().div_ceil(1000),
            selection,
            busy: editor.exporting.is_some() || editor.saving.is_some(),
            open: self.open.clone(),
        }
    }
}
