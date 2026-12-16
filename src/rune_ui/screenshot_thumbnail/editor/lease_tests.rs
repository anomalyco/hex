use super::{Clip, Editor, LEAVE_S, Tx, export::ClipExport, poll, tests::shot};
use std::sync::Arc;

const SCREEN: [f32; 2] = [960.0, 640.0];

fn movie() -> Clip {
    Clip::new(
        "temporary.mp4".into(),
        1000,
        vec![(0, shot([8, 6], 1.0))],
        vec![],
    )
}

#[test]
fn failed_decode_releases_the_only_guard() {
    let guard = Arc::new(());
    let weak = Arc::downgrade(&guard);
    let result = Clip::decode_with_guard(Some(guard), || {
        assert!(weak.upgrade().is_some());
        anyhow::bail!("fixture decode failed")
    });
    assert!(result.is_err());
    assert!(weak.upgrade().is_none());
}

#[test]
fn recording_survives_the_handoff_and_drops_when_the_panel_closes() {
    let guard = Arc::new(());
    let weak = Arc::downgrade(&guard);
    let clip = Clip::decode_with_guard(Some(guard), || Ok(movie())).unwrap();
    assert!(weak.upgrade().is_some());

    let mut editor = Editor::default();
    editor.load_clip(clip, SCREEN);
    editor.clip.as_mut().unwrap().upgrade(movie());
    assert!(weak.upgrade().is_some());

    let mut tx = Tx::default();
    editor.close(&mut tx);
    poll(&mut editor, LEAVE_S + 0.01, &mut tx);
    assert!(weak.upgrade().is_none());
}

#[test]
fn export_and_copy_each_hold_the_source_after_replacement() {
    let guard = Arc::new(());
    let weak = Arc::downgrade(&guard);
    let clip = Clip::decode_with_guard(Some(guard), || Ok(movie())).unwrap();
    let mut editor = Editor::default();
    editor.load_clip(clip, SCREEN);
    let clip = editor.clip.as_ref().unwrap();
    let export = ClipExport::new(clip, None);
    let copy = ClipExport::new(clip, None);
    editor.load(shot([8, 6], 1.0), SCREEN);
    assert_eq!(weak.strong_count(), 2);
    drop(export);
    assert!(weak.upgrade().is_some());
    drop(copy);
    assert!(weak.upgrade().is_none());
}

#[cfg(target_os = "macos")]
struct PrivateMovieLease {
    dir: std::path::PathBuf,
}

#[cfg(target_os = "macos")]
impl Drop for PrivateMovieLease {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

#[cfg(target_os = "macos")]
#[test]
fn send_persists_a_durable_movie_before_the_private_lease_is_released() {
    let base = std::env::temp_dir().join(format!("hex-editor-send-{}", std::process::id()));
    let source_dir = base.join("private");
    let export_dir = base.join("exports");
    std::fs::create_dir_all(&source_dir).unwrap();
    std::fs::create_dir_all(&export_dir).unwrap();
    let source = source_dir.join("temporary.mp4");
    std::fs::write(&source, b"private movie").unwrap();
    let lease = Arc::new(PrivateMovieLease {
        dir: source_dir.clone(),
    });
    let weak = Arc::downgrade(&lease);
    let guard: Arc<dyn Send + Sync> = lease;
    let clip = Clip::decode_with_guard(Some(guard), || {
        Ok(Clip::new(
            source.clone(),
            1000,
            vec![(0, shot([8, 6], 1.0))],
            vec![],
        ))
    })
    .unwrap();
    let mut job = ClipExport::new(&clip, None);
    job.folder = Some(export_dir.clone());
    let movie = job.sent_movie(&mut |_| {}).unwrap();
    assert!(movie.starts_with(&export_dir), "{movie:?}");
    assert_ne!(movie, source, "the session must not receive a private path");
    assert_eq!(std::fs::read(&movie).unwrap(), b"private movie");
    let text = super::export::clip_text("words", &movie, 1000);
    assert!(text.contains(&movie.display().to_string()));
    assert!(!text.contains(&source.display().to_string()));
    assert_eq!(
        job.sent_movie(&mut |_| {}).unwrap(),
        movie,
        "a repeated Send reuses its durable export"
    );
    assert_eq!(
        std::fs::read_dir(&export_dir).unwrap().count(),
        1,
        "Send writes only one durable copy"
    );
    assert!(weak.upgrade().is_some());
    drop(clip);
    assert!(
        weak.upgrade().is_some(),
        "the export job still owns the temporary source while sending"
    );
    drop(job);
    assert!(weak.upgrade().is_none(), "the lease drops after sending");
    assert!(!source_dir.exists(), "private temporary is released");
    assert_eq!(
        std::fs::read(&movie).unwrap(),
        b"private movie",
        "the published durable file survives lease release"
    );
    std::fs::remove_dir_all(&base).unwrap();
}

#[cfg(target_os = "macos")]
#[test]
fn send_reuses_a_movie_saved_from_the_editor_and_save_keeps_its_path() {
    let base = std::env::temp_dir().join(format!("hex-editor-saved-send-{}", std::process::id()));
    let source_dir = base.join("source");
    let save_dir = base.join("saved");
    let export_dir = base.join("exports");
    std::fs::create_dir_all(&source_dir).unwrap();
    std::fs::create_dir_all(&save_dir).unwrap();
    std::fs::create_dir_all(&export_dir).unwrap();
    let source = source_dir.join("source.mp4");
    std::fs::write(&source, b"saved movie").unwrap();
    let clip = Clip::new(source, 1000, vec![(0, shot([8, 6], 1.0))], vec![]);
    let chosen = save_dir.join("Chosen.mp4");
    ClipExport::new(&clip, None)
        .deliver(&super::Out::Save(chosen.clone()), &mut |_| {})
        .unwrap();
    assert_eq!(std::fs::read(&chosen).unwrap(), b"saved movie");
    let mut job = ClipExport::new(&clip, None);
    job.folder = Some(export_dir.clone());
    assert_eq!(
        job.sent_movie(&mut |_| {}).unwrap(),
        chosen,
        "Send reuses the export the user saved for this edit state"
    );
    assert_eq!(std::fs::read_dir(&export_dir).unwrap().count(), 0);
    std::fs::remove_dir_all(&base).unwrap();
}

#[cfg(target_os = "macos")]
#[test]
fn send_reuses_a_durable_export_for_the_same_edited_state() {
    let base = std::env::temp_dir().join(format!("hex-editor-reuse-send-{}", std::process::id()));
    let export_dir = base.join("exports");
    std::fs::create_dir_all(&export_dir).unwrap();
    let source = base.join("already-saved.mp4");
    std::fs::write(&source, b"already durable").unwrap();
    let mut clip = Clip::new(source.clone(), 1000, vec![(0, shot([8, 6], 1.0))], vec![]);
    clip.trim = [0, 500];
    clip.saved_movies
        .lock()
        .unwrap()
        .push(super::clip::SavedMovie {
            path: source.clone(),
            trim: Some([0, 500]),
            shrink: None,
        });
    let mut job = ClipExport::new(&clip, None);
    job.folder = Some(export_dir.clone());
    assert_eq!(job.sent_movie(&mut |_| {}).unwrap(), source);
    assert_eq!(std::fs::read_dir(&export_dir).unwrap().count(), 0);
    std::fs::remove_dir_all(&base).unwrap();
}
