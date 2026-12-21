//! Clean-source ownership and background composition for the recording editor.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{Result, ensure};
use scrawl_capture::{helper, hud_fx};

use super::super::{Clip, Editor, clip, export};
use super::Recording;
use super::state::{Layers, Visibility};
use crate::history::captures::RecordingIdentity;
use crate::screenshots::recording::sources::{normalize_empty_camera, offset_ms_rounded};
use crate::screenshots::recording::{Sources, VisualKind};

pub(in super::super) struct Source {
    _lease: Arc<dyn Send + Sync>,
    clean: PathBuf,
    camera: Option<PathBuf>,
    timeline: hud_fx::Timeline,
    captured: Visibility,
    identity: RecordingIdentity,
    movie: RecordingIdentity,
}

impl Source {
    /// Called by the background filmstrip loader, including on card upgrade.
    pub(in super::super) fn open(
        clip: &Clip,
        movie: RecordingIdentity,
        lease: Arc<Sources>,
    ) -> Option<Arc<Self>> {
        let files = lease.visual();
        let clean = files.file(VisualKind::Clean)?;
        let effects = files.file(VisualKind::Effects)?;
        if clean.offset_ms != 0 || effects.offset_ms != 0 {
            return None;
        }
        let identity = RecordingIdentity::read(&clean.file)?;
        if identity == movie || RecordingIdentity::read(&effects.file).is_none() {
            return None;
        }
        let mut timeline: hud_fx::Timeline = serde_json::from_reader(std::io::BufReader::new(
            std::fs::File::open(&effects.file).ok()?,
        ))
        .ok()?;
        timeline.validate().ok()?;
        normalize_empty_camera(&mut timeline);
        let probe = helper::probe(&clean.file).ok()?;
        if [probe.width, probe.height] != [timeline.spec.width, timeline.spec.height]
            || clip.pixels != [probe.width, probe.height]
            || probe.duration_ms == 0
        {
            return None;
        }
        // Empty camera tracks and orphan camera files are no camera layer;
        // a nonempty track needs its regular source at the rounded worker
        // offset. Baking always starts from the clean source, never a baked
        // movie, so preview and export cannot composite the camera twice.
        let camera = match (&timeline.camera, files.file(VisualKind::Camera)) {
            (None, _) => None,
            (Some(track), Some(file)) => {
                let offset = offset_ms_rounded(track.start_ns, timeline.clean_start_ns);
                if offset != file.offset_ms || RecordingIdentity::read(&file.file).is_none() {
                    return None;
                }
                Some(file.file.clone())
            }
            (Some(_), None) => return None,
        };
        let captured = captured(
            &timeline,
            if probe.video_ms == 0 {
                probe.duration_ms
            } else {
                probe.video_ms
            },
        );
        Some(Arc::new(Self {
            clean: clean.file.clone(),
            camera,
            timeline,
            captured,
            identity,
            movie,
            _lease: lease,
        }))
    }

    pub(in super::super) fn edit(self: &Arc<Self>, visibility: Visibility) -> Edit {
        Edit {
            source: self.clone(),
            visibility,
        }
    }
}

fn captured(timeline: &hud_fx::Timeline, duration_ms: u64) -> Visibility {
    let start = timeline.clean_start_ns;
    let end = start.saturating_add(duration_ms.saturating_mul(1_000_000));
    // Match the compositor when an event begins before the first video
    // sample but its ink or pulse is still visible at movie time zero.
    let overlaps = |ns: u64, ttl_ms: u64| {
        ns < end && (ttl_ms == 0 || ns.saturating_add(ttl_ms.saturating_mul(1_000_000)) > start)
    };
    Visibility {
        camera: timeline.camera.as_ref().is_some_and(|track| {
            track
                .spans
                .iter()
                .any(|span| span.start_ns < end && span.end_ns > start)
        }),
        drawing: timeline
            .effects
            .strokes
            .iter()
            .any(|e| overlaps(e.host_ns, e.ttl_ms)),
        clicks: timeline
            .effects
            .clicks
            .iter()
            .any(|e| overlaps(e.host_ns, 520)),
        shortcuts: timeline
            .effects
            .keys
            .iter()
            .any(|e| overlaps(e.host_ns, 900)),
    }
}

pub(in super::super) struct Edit {
    source: Arc<Source>,
    visibility: Visibility,
}

impl Edit {
    fn mask(&self) -> hud_fx::Visibility {
        let v = self.visibility;
        hud_fx::Visibility::new(v.camera, v.drawing, v.clicks, v.shortcuts)
    }

    pub(in super::super) fn bake(&self, movie: &Path, output: &Path) -> Result<()> {
        let source = &self.source;
        ensure!(
            RecordingIdentity::read(&source.clean) == Some(source.identity)
                && RecordingIdentity::read(movie) == Some(source.movie),
            "the recording source changed"
        );
        hud_fx::bake(
            &source.clean,
            source.camera.as_deref(),
            &source.timeline,
            self.mask(),
            output,
        )
    }
}

/// The cache is local to one open recording. The source owns its validated
/// timeline and lease, so two timelines cannot share a proxy by pathname.
pub(in super::super) struct Proxy {
    pub(super) edit: Edit,
    pub(super) movie: PathBuf,
    _scratch: export::RemixScratch,
}

impl Proxy {
    fn build(
        edit: Edit,
        movie: &Path,
        sound: bool,
        cache: Option<&rune::ImageCache>,
    ) -> Result<(Arc<Self>, Clip)> {
        let (scratch, output) = export::RemixScratch::new()?;
        let video = output.with_file_name("video.mp4");
        edit.bake(movie, &video)?;
        // Preserve the player's backing mix for mixed-only clips and while
        // the separate live streams load. Their gains stay interactive.
        let movie = if sound {
            helper::remix(
                &video,
                &[helper::MixInput {
                    file: movie,
                    offset_ms: 0,
                    gain: 1.0,
                }],
                &output,
            )?;
            crate::screenshots::save::restrict_to_owner(&output)?;
            std::fs::remove_file(video)?;
            output
        } else {
            video
        };
        let decoded = clip::load_media_with_cache(movie.clone(), Vec::new(), cache)?;
        Ok((
            Arc::new(Self {
                edit,
                movie,
                _scratch: scratch,
            }),
            decoded,
        ))
    }
}

#[derive(Default)]
pub(super) struct Preview {
    revision: u64,
    running: bool,
    pub(super) failed: bool,
}

impl Preview {
    pub(super) fn invalidate(&mut self) {
        self.revision = self.revision.wrapping_add(1);
        self.failed = false;
    }

    fn finish(&mut self, revision: u64) -> bool {
        self.running = false;
        revision == self.revision
    }
}

impl Recording {
    /// A card can acquire the lease after the user has begun trimming or
    /// opened the export sheet. Preserve every other setting in all copies.
    pub(super) fn attach_visual(&mut self, clip: &Clip) -> bool {
        let Some(source) = &clip.visual else {
            return false;
        };
        if !self.edit.layers.baked_only() {
            return false;
        }
        let layers = Layers::new(Some(source.captured));
        self.edit.layers = layers;
        self.draft.layers = layers;
        if let Some((before, _)) = &mut self.drag {
            before.layers = layers;
        }
        self.frames = None;
        true
    }
}

impl Editor {
    /// At most one transcode per editor. A newer choice supersedes the
    /// running request; completion schedules only the latest choice.
    pub(super) fn poll_picture(&mut self) -> bool {
        let (Some(r), Some(clip)) = (&mut self.recording, &self.clip) else {
            return false;
        };
        let attached = r.attach_visual(clip);
        if r.picture_current(clip) || r.picture.running || r.picture.failed {
            return attached;
        }
        let (Some(source), Some(app)) = (&clip.visual, self.app.clone()) else {
            return attached;
        };
        let generation = self.generation;
        let revision = r.picture.revision;
        let edit = source.edit(r.edit.layers.visible());
        let movie = clip.movie.clone();
        let guard = clip.guard.clone();
        let sound = clip.audio_tracks.is_some_and(|count| count > 0);
        let cache = self.images.clone();
        r.picture.running = true;
        let spawned = std::thread::Builder::new()
            .name("hex-recording-picture".into())
            .spawn(move || {
                let _guard = guard;
                let result = Proxy::build(edit, &movie, sound, cache.as_deref());
                let waker = Recording::frame_waker(&app);
                app.update_if(move |s, tx| {
                    if !s.on || generation != s.generation {
                        return false;
                    }
                    let (Some(r), Some(clip)) = (&mut s.recording, &mut s.clip) else {
                        return false;
                    };
                    tx.request_poll();
                    if !r.picture.finish(revision) {
                        return false;
                    }
                    let Ok((proxy, decoded)) = result else {
                        r.picture.failed = true;
                        return true;
                    };
                    if !proxy.edit.matches(clip, r.edit.layers.visible()) {
                        return false;
                    }
                    r.install_picture(clip, proxy, decoded, waker);
                    true
                });
            });
        if spawned.is_err() {
            r.picture.running = false;
            r.picture.failed = true;
            return true;
        }
        attached
    }
}

impl Edit {
    pub(super) fn matches(&self, clip: &Clip, visibility: Visibility) -> bool {
        self.visibility == visibility
            && clip
                .visual
                .as_ref()
                .is_some_and(|s| Arc::ptr_eq(s, &self.source))
    }
}

impl Recording {
    fn install_picture(
        &mut self,
        clip: &mut Clip,
        proxy: Arc<Proxy>,
        decoded: Clip,
        waker: rune::Waker,
    ) {
        let playing = clip.playing;
        self.sync_playhead(clip);
        clip.pause();
        self.frames = None;
        let player = rune::Player::file(proxy.movie.clone());
        player.set_waker(waker);
        player.set_muted(true);
        player.preload();
        clip.player = Some(player);
        clip.proxy = Some(proxy);
        clip.poster = decoded.poster;
        clip.frames = decoded.frames;
        clip.live = true;
        self.apply_audio(clip);
        if playing {
            self.play(clip);
        } else {
            self.seek(clip);
        }
    }
}

#[cfg(test)]
mod tests;
