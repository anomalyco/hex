//! A Screenshots recording in the editor: a filmstrip under the picture
//! with a handle at each end of the span kept, the frame at the handle
//! being dragged shown above, and the words said inside the span under it.
//! The kept span saves as a movie, or goes to a session as a contact sheet
//! with its words and the movie's path. Nothing changes the recording.
#![cfg_attr(not(target_os = "macos"), allow(dead_code))]

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use super::Shot;
use crate::app_settings::{ExportSize, RecordingQuality};

mod progressive;
pub(crate) use progressive::update_recording_words;
#[cfg(target_os = "macos")]
pub(crate) use progressive::{DirectRecordingPreview, open_recording_progressive};
pub(super) use progressive::{Presented, finish_presented, shared_presented};

/// Frames along the filmstrip, read when the recording opens.
pub(super) const FRAMES: usize = 12;
/// Filmstrip frame long edge, in pixels (also used for 2×2 contact sheets).
pub(crate) const FRAME_PX: u32 = 960;
/// Full-resolution poster frame long edge for crisp Retina preview and zoom flight.
#[cfg(target_os = "macos")]
pub(super) const POSTER_PX: u32 = 2560;
/// The filmstrip's height.
pub(super) const STRIP_H: f32 = 44.0;
/// Play and the playhead's time, left of the filmstrip.
pub(super) const TRANSPORT_W: f32 = 108.0;
/// The shortest span a trim keeps.
const MIN_SPAN_MS: u64 = 500;
/// A playhead this close to the span's end starts over from its start.
const END_SLACK_MS: u64 = 100;
/// The most frames on a sent contact sheet.
const SHEET_FRAMES: usize = 4;
/// How much more a 60 fps encode takes than a 30 fps one: 1.27× on the
/// recording [`RecordingQuality`] was measured on.
const FPS_60_COST: f64 = 1.27;

/// A word said while recording, on the movie's clock.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Word {
    pub(crate) t0: u64,
    pub(crate) t1: u64,
    pub(crate) text: String,
}

/// An end of the span kept.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Handle {
    Start,
    End,
}

/// What a drag on the filmstrip moves: a handle, or the playhead.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Grip {
    Handle(Handle),
    Playhead,
}

/// A durable movie exported from this recording, keyed by its edit state.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct SavedMovie {
    pub(super) path: PathBuf,
    pub(super) trim: Option<[u64; 2]>,
    pub(super) shrink: Option<Shrink>,
}

pub(super) type SavedMovies = Arc<Mutex<Vec<SavedMovie>>>;

/// A recording open in the editor.
pub(crate) struct Clip {
    pub(crate) movie: PathBuf,
    pub(crate) duration_ms: u64,
    /// The filmstrip's frames and their times, in order.
    pub(crate) frames: Vec<(u64, Shot)>,
    /// High-resolution first frame for crisp Retina preview & zoom flight
    /// while `player` loads or sits at the start.
    pub(crate) poster: Option<Shot>,
    pub(crate) words: Vec<Word>,
    /// Live transcription replaced `words` after this clip opened.
    pub(super) words_updated: bool,
    /// The span kept, in ms.
    pub(crate) trim: [u64; 2],
    /// What a drag on the filmstrip holds.
    pub(crate) holding: Option<Grip>,
    /// The frame shown above the filmstrip.
    pub(crate) shown: usize,
    /// The playhead, in ms on the movie's clock.
    pub(crate) at_ms: u64,
    pub(crate) playing: bool,
    /// The animation seconds the playhead last moved while playing.
    ticked: Option<f64>,
    /// The movie itself (`live`), which plays over the frame from the first
    /// play or scrub (`moved`). Headless runs have none and step the
    /// filmstrip instead.
    pub(crate) player: Option<rune::Player>,
    pub(crate) live: bool,
    /// Played or scrubbed since it opened. Until then the frame is `poster`,
    /// which is sharper than the still a paused player shows of its start.
    pub(crate) moved: bool,
    /// The movie's size on disk, and its picture's in pixels (zero when
    /// unknown), for the export's estimate.
    pub(crate) bytes: u64,
    pub(crate) pixels: [u32; 2],
    /// Nominal movie rate until the player reports its frame duration.
    #[cfg(any(target_os = "macos", all(test, target_os = "linux")))]
    pub(super) probe_fps: Option<u32>,
    /// Keep temporary media alive until after the player drops.
    pub(super) guard: Option<std::sync::Arc<dyn Send + Sync>>,
    /// A card has neither a probe nor private sources until the filmstrip arrives.
    #[cfg(target_os = "macos")]
    pub(super) sources: Option<Arc<crate::screenshots::recording::Sources>>,
    #[cfg(target_os = "macos")]
    pub(super) visual: Option<Arc<super::recording::visual::Source>>,
    /// Keep the mounted private preview alive until its player is released.
    #[cfg(target_os = "macos")]
    pub(super) proxy: Option<Arc<super::recording::visual::Proxy>>,
    #[cfg(target_os = "macos")]
    pub(super) audio_tracks: Option<u32>,
    /// Closing, replacing and scrubbing all pause through Clip. The editor
    /// owns the output; keeping a clip alive must not extend its lifetime.
    #[cfg(target_os = "macos")]
    pub(super) preview: std::sync::Weak<super::recording::audio::RecordingAudio>,
    /// Durable exports already written for this open recording.
    pub(super) saved_movies: SavedMovies,
}

impl Clip {
    pub(crate) fn new(
        movie: PathBuf,
        duration_ms: u64,
        frames: Vec<(u64, Shot)>,
        words: Vec<Word>,
    ) -> Self {
        Self {
            movie,
            duration_ms,
            frames,
            poster: None,
            words,
            words_updated: false,
            trim: [0, duration_ms],
            holding: None,
            shown: 0,
            at_ms: 0,
            playing: false,
            ticked: None,
            player: None,
            live: false,
            moved: false,
            bytes: 0,
            pixels: [0, 0],
            #[cfg(any(target_os = "macos", all(test, target_os = "linux")))]
            probe_fps: None,
            guard: None,
            #[cfg(target_os = "macos")]
            sources: None,
            #[cfg(target_os = "macos")]
            visual: None,
            #[cfg(target_os = "macos")]
            proxy: None,
            #[cfg(target_os = "macos")]
            audio_tracks: None,
            #[cfg(target_os = "macos")]
            preview: std::sync::Weak::new(),
            saved_movies: Arc::new(Mutex::new(Vec::new())),
        }
    }

    /// Hold the source even while the decoder is probing it. On failure
    /// there is no clip to inherit the lease, so it drops here.
    pub(super) fn decode_with_guard(
        guard: Option<std::sync::Arc<dyn Send + Sync>>,
        decode: impl FnOnce() -> anyhow::Result<Self>,
    ) -> anyhow::Result<Self> {
        let mut clip = decode()?;
        clip.guard = guard;
        Ok(clip)
    }

    /// The frame above the filmstrip. Prefers the full-resolution `poster`
    /// while the live GPU player is mounted or on the opening frame so the
    /// editor layout and zoom flight never upscale a 960 px strip thumbnail.
    pub(crate) fn picture(&self) -> Option<&Shot> {
        if (self.live || self.shown == 0)
            && let Some(poster) = &self.poster
        {
            return Some(poster);
        }
        self.frames.get(self.shown).map(|(_, shot)| shot)
    }

    /// The movie to draw over the frame: none until it has played or been
    /// scrubbed, so a recording opens on its sharp `poster`.
    pub(crate) fn movie(&self) -> Option<&rune::Player> {
        self.player.as_ref().filter(|_| self.live && self.moved)
    }

    /// Takes `loaded`'s frames, read from the movie since this opened from
    /// its card, keeping the player, the playhead, and the size the picture
    /// is shown at: the card knew the area recorded, which the movie doesn't
    /// say, so a small Retina recording stays the size it was on screen.
    pub(crate) fn upgrade(&mut self, mut loaded: Clip) {
        let points = self
            .poster
            .as_ref()
            .map(|poster| poster.size[0] as f32 / poster.scale.max(1.0));
        // A movie no larger than the strip's frames has no poster of its own:
        // its first frame is already every pixel.
        let mut poster = loaded.poster.take().or_else(|| {
            loaded.frames.first().map(|(_, first)| Shot {
                image: first.image.clone(),
                rgba: first.rgba.clone(),
                size: first.size,
                scale: first.scale,
            })
        });
        if let (Some(poster), Some(points)) = (&mut poster, points)
            && points >= 1.0
        {
            poster.scale = poster.size[0] as f32 / points;
        }
        loaded.poster = poster;
        loaded.player = self.player.take();
        loaded.guard = self.guard.take().or(loaded.guard);
        #[cfg(target_os = "macos")]
        {
            loaded.preview = std::mem::take(&mut self.preview);
            loaded.sources = loaded.sources.or_else(|| self.sources.take());
        }
        loaded.saved_movies = self.saved_movies.clone();
        if self.words_updated || (loaded.words.is_empty() && !self.words.is_empty()) {
            loaded.words = std::mem::take(&mut self.words);
        }
        loaded.words_updated |= self.words_updated;
        loaded.live = self.live;
        loaded.moved = self.moved;
        loaded.playing = self.playing;
        loaded.at_ms = self.at_ms.min(loaded.duration_ms);
        if self.movie == loaded.movie && loaded.duration_ms > 0 {
            #[cfg(any(target_os = "macos", all(test, target_os = "linux")))]
            {
                loaded.probe_fps = loaded.probe_fps.or(self.probe_fps);
            }
            loaded.holding = self.holding;
            if self.trimmed() {
                // Legacy handles keep 500 ms, but a v15 selection may already
                // be shorter. An untouched out point follows the real duration.
                let [start, end] = self.trim;
                let min = end
                    .saturating_sub(start)
                    .clamp(1, MIN_SPAN_MS)
                    .min(loaded.duration_ms);
                let start = start.min(loaded.duration_ms - min);
                let end = if end == self.duration_ms {
                    loaded.duration_ms
                } else {
                    end.clamp(start + min, loaded.duration_ms)
                };
                loaded.trim = [start, end];
                loaded.at_ms = loaded.at_ms.clamp(start, end);
            }
        }
        loaded.shown = loaded.frame_at(loaded.at_ms);
        *self = loaded;
    }

    /// About how many bytes the span kept takes exported at `size`,
    /// re-encoded at `quality` and `fps` when it's shrunk. As recorded,
    /// it's the movie's share; shrunk, that share scaled by the pixels
    /// left (an encode's size follows its pixels), and never more than the
    /// most `quality` was measured to take, since the recording may have
    /// been made finer.
    pub(crate) fn estimate(&self, size: ExportSize, quality: RecordingQuality, fps: u32) -> u64 {
        let [from, to] = self.trim;
        let kept = self.bytes as f64 * (to - from) as f64 / self.duration_ms.max(1) as f64;
        let ([w, h], Some(edge)) = (self.pixels, size.long_edge()) else {
            return kept.round() as u64;
        };
        if w == 0 || h == 0 {
            return kept.round() as u64;
        }
        let scale = (edge as f64 / w.max(h) as f64).min(1.0);
        let pixels = w as f64 * h as f64 * scale * scale;
        let rate = if fps > 45 { FPS_60_COST } else { 1.0 };
        let most = quality.bits_per_pixel_second() * pixels * rate * (to - from) as f64 / 8000.0;
        (kept * scale * scale).min(most).round() as u64
    }

    /// Whether the span kept is less than the whole recording.
    pub(crate) fn trimmed(&self) -> bool {
        self.trim != [0, self.duration_ms]
    }

    /// Replaces the words said over the movie (live transcription updates).
    #[allow(dead_code)]
    pub(crate) fn set_words(&mut self, words: Vec<Word>) {
        self.words = words;
        self.words_updated = true;
    }

    /// The words said inside the span kept, joined.
    pub(crate) fn words_in_trim(&self) -> String {
        let [from, to] = self.trim;
        self.words
            .iter()
            .filter(|word| word.t1 > from && word.t0 < to)
            .map(|word| word.text.trim())
            .filter(|text| !text.is_empty())
            .collect::<Vec<_>>()
            .join(" ")
    }

    /// What a press at `ms` takes: the handle within `reach` ms of it,
    /// the nearer if both are, else the playhead.
    pub(crate) fn grip(&self, ms: u64, reach: u64) -> Grip {
        let [from, to] = self.trim;
        let (start, end) = (ms.abs_diff(from), ms.abs_diff(to));
        if start.min(end) > reach {
            Grip::Playhead
        } else if start <= end {
            Grip::Handle(Handle::Start)
        } else {
            Grip::Handle(Handle::End)
        }
    }

    /// Plays from the playhead, or from the span's start once it's at the
    /// end; or pauses.
    pub(crate) fn toggle_play(&mut self) {
        if self.playing {
            self.pause();
            return;
        }
        let [from, to] = self.trim;
        if self.at_ms < from || self.at_ms + END_SLACK_MS >= to {
            self.at_ms = from;
        }
        self.playing = true;
        self.ticked = None;
        self.moved = true;
        if let Some(player) = &self.player {
            player.seek(self.at_ms as f64 / 1000.0);
            player.play();
            self.live = true;
        }
    }

    pub(crate) fn pause(&mut self) {
        self.playing = false;
        #[cfg(target_os = "macos")]
        if let Some(preview) = self.preview.upgrade() {
            preview.pause();
        }
        if let Some(player) = &self.player {
            player.pause();
        }
    }

    /// Moves the playhead with the movie, or by the time passed without
    /// one, and stops it at the span's end. Whether it moved.
    pub(crate) fn tick(&mut self, now: f64) -> bool {
        if !self.playing {
            return false;
        }
        let last = self.ticked.replace(now).unwrap_or(now);
        let [from, to] = self.trim;
        let at = match self
            .player
            .as_ref()
            .map(|player| (player.state(), player.time()))
        {
            Some((rune::PlayerState::Failed(error), _)) => {
                tracing::warn!(%error, "could not play the recording");
                self.live = false;
                self.pause();
                return true;
            }
            Some((rune::PlayerState::Ended, _)) => to,
            Some((_, seconds)) => (seconds * 1000.0).round() as u64,
            None => self.at_ms + ((now - last).max(0.0) * 1000.0).round() as u64,
        }
        .clamp(from, to);
        if at == to {
            self.pause();
        }
        let moved = at != self.at_ms;
        self.at_ms = at;
        self.shown = self.frame_at(at);
        moved
    }

    /// Puts the playhead at `ms` inside the span kept, paused, with the
    /// frame there shown. Keeps the live GPU player mounted when available so
    /// scrubbing stays at full native resolution.
    pub(crate) fn scrub(&mut self, ms: u64) {
        self.pause();
        self.moved = true;
        self.at_ms = ms.clamp(self.trim[0], self.trim[1]);
        self.shown = self.frame_at(self.at_ms);
        if let Some(player) = &self.player {
            player.seek(self.at_ms as f64 / 1000.0);
        }
    }

    /// Moves `handle` to `ms`, keeping at least [`MIN_SPAN_MS`] between
    /// the two (or the whole recording, if it's shorter), and shows the
    /// frame there.
    pub(crate) fn drag(&mut self, handle: Handle, ms: u64) {
        let span = MIN_SPAN_MS.min(self.duration_ms);
        let [from, to] = &mut self.trim;
        match handle {
            Handle::Start => *from = ms.min(to.saturating_sub(span)),
            Handle::End => *to = ms.clamp(*from + span, self.duration_ms),
        }
        let at = match handle {
            Handle::Start => self.trim[0],
            Handle::End => self.trim[1],
        };
        self.scrub(at);
    }

    /// The filmstrip frame nearest `ms`.
    pub(crate) fn frame_at(&self, ms: u64) -> usize {
        self.frames
            .iter()
            .enumerate()
            .min_by_key(|(_, (t, _))| t.abs_diff(ms))
            .map_or(0, |(i, _)| i)
    }

    /// Up to [`SHEET_FRAMES`] frames spread over the span kept, for the
    /// contact sheet.
    pub(crate) fn sheet_frames(&self) -> Vec<&Shot> {
        let [from, to] = self.trim;
        let inside: Vec<&Shot> = self
            .frames
            .iter()
            .filter(|(t, _)| (from..=to).contains(t))
            .map(|(_, shot)| shot)
            .collect();
        if inside.is_empty() {
            return self.picture().into_iter().collect();
        }
        let n = inside.len().min(SHEET_FRAMES);
        (0..n).map(|i| inside[i * inside.len() / n]).collect()
    }
}

/// `ms` as `0:07` or `12:03`, rounded up: a length.
pub(crate) fn duration_label(ms: u64) -> String {
    clock(ms.div_ceil(1000))
}

/// The playhead at `ms` as `0:03`, the seconds already played.
pub(crate) fn position_label(ms: u64) -> String {
    clock(ms / 1000)
}

fn clock(seconds: u64) -> String {
    format!("{}:{:02}", seconds / 60, seconds % 60)
}

/// `bytes` as a person reads a file's size: `820 KB`, `24 MB`, `1.3 GB`.
pub(crate) fn size_label(bytes: u64) -> String {
    const MB: f64 = 1_000_000.0;
    let mb = bytes as f64 / MB;
    if mb < 1.0 {
        format!("{} KB", (bytes as f64 / 1000.0).ceil().max(1.0))
    } else if mb < 1000.0 {
        format!("{} MB", mb.round())
    } else {
        format!("{:.1} GB", mb / 1000.0)
    }
}

/// `frames`, all one size, laid out as one, two side by side, or two by
/// two, as RGBA; none without a frame.
pub(super) fn sheet(frames: &[&Shot]) -> Option<(u32, u32, Vec<u8>)> {
    let pixels: Vec<_> = frames
        .iter()
        .map(|frame| (frame.size, frame.rgba.as_slice()))
        .collect();
    sheet_pixels(&pixels)
}

pub(super) fn sheet_pixels(frames: &[([u32; 2], &[u8])]) -> Option<(u32, u32, Vec<u8>)> {
    let [w, h] = frames.first()?.0;
    if w == 0 || h == 0 {
        return None;
    }
    let columns = if frames.len() == 1 { 1 } else { 2 };
    let rows = u32::try_from(frames.len().div_ceil(columns)).ok()?;
    let sw = w.checked_mul(columns as u32)?;
    let sh = h.checked_mul(rows)?;
    let (sw_usize, sh_usize) = (sw as usize, sh as usize);
    let len = sw_usize.checked_mul(sh_usize)?.checked_mul(4)?;
    let row_bytes = (w as usize).checked_mul(4)?;
    let frame_bytes = (h as usize).checked_mul(row_bytes)?;
    if !frames
        .iter()
        .any(|(size, rgba)| *size == [w, h] && rgba.len() >= frame_bytes)
    {
        return None;
    }
    let mut out = vec![0; len];
    let mut wrote = 0;
    for (i, (size, rgba)) in frames.iter().enumerate() {
        if *size != [w, h] || rgba.len() < frame_bytes {
            continue;
        }
        let cx = (i % columns) * (w as usize);
        let cy = (i / columns) * (h as usize);
        for y in 0..h as usize {
            let from = y * row_bytes;
            let to = ((cy + y) * sw_usize + cx) * 4;
            out[to..to + row_bytes].copy_from_slice(&rgba[from..from + row_bytes]);
        }
        wrote += 1;
    }
    if wrote == 0 {
        return None;
    }
    Some((sw, sh, out))
}

/// The movie in the Annotate capture `bundle` a recording was written to,
/// and the words said over it on the movie's clock.
#[cfg(target_os = "macos")]
pub(crate) fn recorded(bundle: &std::path::Path) -> anyhow::Result<(PathBuf, Vec<Word>)> {
    let (_, loaded) = scrawl_capture::bundle::load_bundle_in(None, bundle)?;
    let movie = bundle.join(
        loaded
            .video
            .as_deref()
            .ok_or_else(|| anyhow::anyhow!("the recording has no movie"))?,
    );
    anyhow::ensure!(
        movie.is_file(),
        "The annotation’s movie is no longer available"
    );
    let offset = loaded.video_offset_ms;
    let words = loaded
        .transcript
        .words
        .into_iter()
        .map(|word| Word {
            t0: word.t0.saturating_sub(offset),
            t1: word.t1.saturating_sub(offset),
            text: word.text,
        })
        .collect();
    Ok((movie, words))
}

/// Reads the recording `movie` with `cache` for its decoded filmstrip and poster
/// images, or a local throwaway cache when `None`.
/// `recorded` above only resolves the package, without starting a helper.
/// Takes a second or so; off the main thread.
#[cfg(target_os = "macos")]
pub(super) fn load_with_cache(
    movie: PathBuf,
    words: Vec<Word>,
    cache: Option<&rune::ImageCache>,
) -> anyhow::Result<Clip> {
    use crate::history::captures::RecordingIdentity;
    // Acquire the independent reader lease before the slower filmstrip decode.
    let (identity, sources) =
        if crate::labs::screenshots() && crate::app_settings::screen_recording_on() {
            (
                RecordingIdentity::read(&movie),
                crate::screenshots::recording::lookup(&movie),
            )
        } else {
            (None, None)
        };
    let mut clip = load_media_with_cache(movie, words, cache)?;
    if let (Some(identity), Some(sources)) = (identity, sources)
        && RecordingIdentity::read(&clip.movie) == Some(identity)
    {
        clip.visual = super::recording::visual::Source::open(&clip, identity, sources.clone());
        clip.sources = Some(sources);
    }
    Ok(clip)
}

/// Decode a private preview's filmstrip and poster with `cache`, or a local
/// throwaway cache when `None`.
#[cfg(target_os = "macos")]
pub(super) fn load_media_with_cache(
    movie: PathBuf,
    words: Vec<Word>,
    cache: Option<&rune::ImageCache>,
) -> anyhow::Result<Clip> {
    use scrawl_capture::helper::{self, FrameTimes};
    let probe = helper::probe(&movie)?;
    let duration_ms = probe.duration_ms.max(1);
    let bytes = std::fs::metadata(&movie).map_or(0, |meta| meta.len());
    let last = duration_ms.saturating_sub(100);
    let times: Vec<u64> = (0..FRAMES as u64)
        .map(|i| last * i / (FRAMES as u64 - 1))
        .collect();
    let display_scale = {
        use scrawl_capture::screens;
        let displays = screens::displays();
        let at = screens::pointer().unwrap_or_default();
        screens::index_at(&displays, at)
            .map_or(2.0_f32, |i| (displays[i].scale as f32).clamp(1.0, 3.0))
    };
    let poster_edge = probe.width.max(probe.height).min(POSTER_PX);
    let decode_shot =
        |frame: scrawl_capture::model::RgbaFrame, scale: f32| -> anyhow::Result<Shot> {
            let rgba = frame.rgba;
            let image = match cache {
                Some(cache) => cache.rgba(frame.width, frame.height, (*rgba).clone()),
                None => rune::ImageCache::new(std::sync::Arc::new(|| {})).rgba(
                    frame.width,
                    frame.height,
                    (*rgba).clone(),
                ),
            };
            image
                .wait()
                .map_err(|_| anyhow::anyhow!("could not decode a frame"))?;
            // Start GPU upload now so filmstrip frames and the poster never
            // cold-flash by being deferred past their first draw.
            image.warm();
            Ok(Shot {
                image,
                rgba,
                size: [frame.width, frame.height],
                scale,
            })
        };
    let (raw_frames, raw_poster) = std::thread::scope(|scope| {
        let poster_task = (poster_edge > FRAME_PX).then(|| {
            let movie = &movie;
            scope.spawn(move || helper::frames(movie, FrameTimes::At(&[0]), poster_edge))
        });
        let strip = helper::frames(&movie, FrameTimes::At(&times), FRAME_PX);
        let poster = poster_task.and_then(|h| h.join().ok().and_then(Result::ok));
        (strip, poster)
    });
    let frames = raw_frames?
        .into_iter()
        .map(|frame| {
            let t_ms = frame.t_ms;
            decode_shot(frame, 1.0).map(|shot| (t_ms, shot))
        })
        .collect::<anyhow::Result<Vec<_>>>()?;
    anyhow::ensure!(!frames.is_empty(), "the recording has no frames");
    let poster = raw_poster
        .and_then(|mut list| list.pop())
        .and_then(|frame| {
            let scale = if frame.width.max(frame.height) > FRAME_PX {
                display_scale
            } else {
                1.0
            };
            decode_shot(frame, scale).ok()
        });
    let mut clip = Clip::new(movie, duration_ms, frames, words);
    clip.probe_fps =
        (probe.fps.is_finite() && probe.fps > 0.0).then(|| probe.fps.round().max(1.0) as u32);
    clip.audio_tracks = Some(probe.audio_tracks);
    clip.poster = poster;
    clip.bytes = bytes;
    clip.pixels = [probe.width, probe.height];
    Ok(clip)
}

#[cfg(not(target_os = "macos"))]
pub(super) fn load_with_cache(
    _: PathBuf,
    _: Vec<Word>,
    _: Option<&rune::ImageCache>,
) -> anyhow::Result<Clip> {
    anyhow::bail!("recordings open on macOS only")
}

/// How an export shrinks the span kept: its picture's longest side, and
/// the quality and frames a second it's encoded at.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Shrink {
    pub(crate) max_edge: u32,
    pub(crate) quality: f64,
    pub(crate) fps: u32,
}

impl Shrink {
    /// How `size` shrinks a recording, at Labs › Screenshots' quality and
    /// frame rate; none when `size` keeps it as recorded.
    pub(crate) fn of(
        size: ExportSize,
        settings: &crate::app_settings::ScreenshotSettings,
    ) -> Option<Self> {
        Some(Self {
            max_edge: size.long_edge()?,
            quality: f64::from(settings.quality.hundredths()) / 100.0,
            fps: settings.fps(),
        })
    }
}

/// Exercises the editor's media reader without opening a window. Requires
/// the helper built *by this Hex checkout*, not the standalone app's.
#[cfg(all(test, target_os = "macos"))]
#[test]
#[ignore = "run with bash scripts/test-annotation-files.sh --editor-media"]
fn annotation_packages_open_in_the_editor_with_hexs_own_decoder() {
    use scrawl_capture::bundle::{publish, read_manifest};
    use std::fs;
    let tmp = std::env::temp_dir().join(scrawl_capture::pipeline::make_bundle_id());
    fs::create_dir(&tmp).unwrap();
    let old = tmp.join("legacy.scrawl");
    let new = tmp.join("hex.hexannotation");
    let bytes = include_bytes!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/annotations/marked-v1.json"
    ));
    let movie = include_bytes!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/media/rgbw.mp4"
    ));
    fs::create_dir(&old).unwrap();
    fs::write(old.join("scrawl.json"), bytes).unwrap();
    fs::create_dir(&new).unwrap();
    publish(&new, &read_manifest(&old).unwrap()).unwrap();
    for dir in [&old, &new] {
        let video = dir.join("recording.mp4");
        fs::write(&video, movie).unwrap();
        let (file, words) = recorded(dir).unwrap();
        assert_eq!(words[0].t0, 280, "on the movie's clock");
        let clip = load_with_cache(file, words, None).unwrap();
        assert!(!clip.frames.is_empty());
        assert!(clip.picture().is_some());
        assert_eq!(clip.words[1].text, "this");
        let copy = tmp.join("export.mp4");
        write_span(&clip.movie, None, None, &copy, &mut |_| {}).unwrap();
        assert_eq!(fs::read(&copy).unwrap(), movie);
        fs::remove_file(&video).unwrap();
        assert!(recorded(dir).is_err());
        assert_eq!(read_manifest(dir).unwrap().marks[0].t0, 600);
    }
    assert_eq!(fs::read(old.join("scrawl.json")).unwrap(), bytes);
    fs::remove_dir_all(tmp).unwrap();
}
/// The span kept of `movie` written to `out`: copied when it's the whole
/// recording, else cut without re-encoding, or re-encoded smaller as
/// `shrink` says, at utility priority, handing `progress` the share done.
#[cfg(target_os = "macos")]
pub(super) fn write_span(
    movie: &std::path::Path,
    trim: Option<[u64; 2]>,
    shrink: Option<Shrink>,
    out: &std::path::Path,
    progress: &mut dyn FnMut(f64),
) -> anyhow::Result<()> {
    use scrawl_capture::helper;
    if let Some(parent) = out.parent() {
        std::fs::create_dir_all(parent)?;
    }
    // Written beside it under a hidden name and renamed once whole, so a
    // failed or interrupted export never leaves half a movie in the folder.
    let partial = partial_path(out);
    let written = match (shrink, trim) {
        (Some(how), span) => {
            let how = helper::Reencode {
                max_edge: how.max_edge,
                quality: how.quality,
                fps: how.fps,
                span,
            };
            helper::reencode(movie, &partial, how, progress).map(|_| ())
        }
        (None, Some([from, to])) => helper::trim(movie, &partial, from, to).map(|_| ()),
        (None, None) => std::fs::copy(movie, &partial)
            .map(|_| ())
            .map_err(Into::into),
    }
    .and_then(|()| std::fs::rename(&partial, out).map_err(Into::into));
    if written.is_err() {
        let _ = std::fs::remove_file(&partial);
    }
    written
}

/// Where `out` is written until it's whole: a hidden sibling that keeps its
/// extension, which tells the helper the container.
#[cfg(target_os = "macos")]
fn partial_path(out: &std::path::Path) -> std::path::PathBuf {
    let name = out
        .file_name()
        .map_or_else(|| "export".into(), |name| name.to_string_lossy());
    out.with_file_name(format!(".partial-{name}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn word(text: &str) -> Word {
        Word {
            t0: 0,
            t1: 100,
            text: text.into(),
        }
    }

    #[test]
    fn upgrading_keeps_live_words_that_arrived_before_a_nonempty_snapshot() {
        let mut live = Clip::new(
            "recording.mp4".into(),
            1_000,
            Vec::new(),
            vec![word("older")],
        );
        live.set_words(vec![word("newer")]);
        let loaded = Clip::new(
            "recording.mp4".into(),
            1_000,
            Vec::new(),
            vec![word("older")],
        );
        live.upgrade(loaded);
        assert_eq!(live.words, vec![word("newer")]);
        assert!(live.words_updated);
    }

    #[test]
    fn a_contact_sheet_without_a_matching_pixel_frame_is_none() {
        assert!(sheet_pixels(&[]).is_none());
        assert!(sheet_pixels(&[([0, 10], &[])]).is_none());
        assert!(sheet_pixels(&[([10, 10], &[])]).is_none());
        assert!(sheet_pixels(&[([u32::MAX, u32::MAX], &[])]).is_none());
        let pixels = [1u8, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16];
        let (w, h, out) = sheet_pixels(&[([2, 2], &pixels)]).unwrap();
        assert_eq!((w, h), (2, 2));
        assert_eq!(out, pixels);
        let (w, h, out) = sheet_pixels(&[([2, 2], &pixels), ([2, 2], &pixels)]).unwrap();
        assert_eq!((w, h), (4, 2));
        assert_eq!(out.len(), 32);
        assert!(sheet_pixels(&[([2, 2], &pixels[..8])]).is_none());
    }
}
