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
