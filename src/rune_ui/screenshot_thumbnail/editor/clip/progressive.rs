//! Opening a recording in the editor straight from its delivery and updating
//! its words after it opened.
#![cfg_attr(not(target_os = "macos"), allow(dead_code))]

use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use super::super::Shot;
use super::{Clip, Word};

/// An already-decoded first frame a recording delivery hands the editor so
/// the direct open draws at once, before probing or reading the filmstrip.
pub(crate) struct DirectRecordingPreview {
    pub(crate) rgba: Arc<[u8]>,
    pub(crate) width: u32,
    pub(crate) height: u32,
    /// Full unscaled movie dimensions in pixels (may exceed the sharp preview
    /// cap on displays wider than `SHARP_PX`).
    pub(crate) movie_pixels: [u32; 2],
    pub(crate) duration_ms: u64,
    pub(crate) has_audio: bool,
    /// Pixels per point the recording was captured at, so a small Retina
    /// recording opens at the point size it had on screen.
    pub(crate) scale: f32,
}

pub(crate) type PresentedCallback = Box<dyn FnOnce(Result<(), String>) + Send>;
pub(crate) type Presented = Arc<Mutex<Option<PresentedCallback>>>;

pub(crate) fn shared_presented(on_presented: Option<PresentedCallback>) -> Presented {
    Arc::new(Mutex::new(on_presented))
}

pub(crate) fn finish_presented(presented: &Presented, result: Result<(), String>) {
    let on_presented = presented.lock().unwrap_or_else(|e| e.into_inner()).take();
    if let Some(on_presented) = on_presented {
        on_presented(result);
    }
}

/// Opens a recording straight from its delivery: with `preview`, presents its
/// decoded first frame at once (no probe or filmstrip wait) and upgrades the
/// filmstrip and poster in the background; without, falls back to the full
/// decode. `on_presented` runs once the window is shown, or with an error if
/// the open fails.
#[allow(dead_code)]
pub(crate) fn open_recording_progressive(
    movie: PathBuf,
    words: Vec<Word>,
    preview: Option<DirectRecordingPreview>,
    guard: Option<Arc<dyn Send + Sync>>,
    on_presented: Option<PresentedCallback>,
) {
    let presented = shared_presented(on_presented);
    match preview {
        Some(preview) => open_with_preview(movie, words, preview, guard, presented),
        None => super::super::open_movie(movie, words, guard, presented),
    }
}

fn open_with_preview(
    movie: PathBuf,
    words: Vec<Word>,
    preview: DirectRecordingPreview,
    guard: Option<Arc<dyn Send + Sync>>,
    presented: Presented,
) {
    let Some(editor) = super::super::EDITOR.get().cloned() else {
        finish_presented(
            &presented,
            Err("the screenshot editor is unavailable".into()),
        );
        return;
    };
    if editor.window.is_closed() {
        finish_presented(&presented, Err("the screenshot editor is closed".into()));
        return;
    }
    let app = editor.app;
    let images = editor.images;
    let image = images.rgba(preview.width, preview.height, preview.rgba);
    if image.wait().is_err() {
        super::super::open_movie(movie, words, guard, presented);
        return;
    }
    image.warm();
    let generation = super::super::narration::GENERATION.fetch_add(1, Ordering::Relaxed);
    let scale = preview.scale.max(1.0);
    let movie_pixels = preview.movie_pixels;
    let poster = Shot {
        image: image.clone(),
        rgba: Arc::new(Vec::new()),
        size: movie_pixels,
        scale,
    };
    let screen = super::super::export::screen_under_pointer();
    let mut initial = Clip::new(
        movie.clone(),
        preview.duration_ms.max(1),
        vec![(
            0,
            Shot {
                image,
                rgba: Arc::new(Vec::new()),
                size: movie_pixels,
                scale,
            },
        )],
        words.clone(),
    );
    initial.guard = guard.clone();
    initial.poster = Some(poster);
    initial.pixels = movie_pixels;
    #[cfg(target_os = "macos")]
    {
        initial.audio_tracks = Some(u32::from(preview.has_audio));
    }
    #[cfg(not(target_os = "macos"))]
    let _ = preview.has_audio;
    let ui_presented = Arc::clone(&presented);
    let bg_app = app.clone();
    let (ready, started) = std::sync::mpsc::channel::<()>();
    let spawned = std::thread::Builder::new()
        .name("hex-recording-editor".into())
        .spawn(move || {
            if started.recv().is_err() {
                return;
            }
            let Ok(loaded) = Clip::decode_with_guard(guard, || {
                super::load_with_cache(movie, words, Some(images.as_ref()))
            }) else {
                tracing::warn!("could not load recording filmstrip");
                return;
            };
            bg_app.update(move |s, tx| {
                if !s.on || s.generation != generation {
                    return;
                }
                if let Some(existing) = &mut s.clip {
                    existing.upgrade(loaded);
                    tx.wake_after(Duration::ZERO);
                }
            });
        });
    if let Err(error) = spawned {
        tracing::warn!(%error, "could not spawn recording filmstrip loader");
        finish_presented(
            &presented,
            Err("could not start the recording editor".into()),
        );
        return;
    }
    app.update(move |s, tx| {
        *super::super::narration::OPEN
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = None;
        s.load_clip(initial, screen);
        s.generation = generation;
        s.attach_player();
        s.show_window();
        let _ = ready.send(());
        finish_presented(&ui_presented, Ok(()));
        tx.animated();
        tx.wake_after(Duration::ZERO);
    });
}

/// Updates the words of the recording open in the editor when they arrive
/// after it opened. Safe from any thread.
#[allow(dead_code)]
pub(crate) fn update_recording_words(movie: &Path, words: Vec<Word>) {
    let Some(editor) = super::super::EDITOR.get().cloned() else {
        return;
    };
    let movie = movie.to_path_buf();
    editor.app.update(move |s, tx| {
        if s.set_recording_words(&movie, words) {
            tx.wake_after(Duration::ZERO);
        }
    });
}

impl super::super::Editor {
    /// Replaces the open recording's words when `movie` names it.
    #[allow(dead_code)]
    pub(in crate::rune_ui::screenshot_thumbnail::editor) fn set_recording_words(
        &mut self,
        movie: &Path,
        words: Vec<Word>,
    ) -> bool {
        let Some(clip) = &mut self.clip else {
            return false;
        };
        if !super::super::super::same_recording(&clip.movie, movie) {
            return false;
        }
        clip.set_words(words);
        true
    }
}
