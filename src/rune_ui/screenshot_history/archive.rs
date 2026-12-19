//! The merged history loader. Private stills come only from the opt-in
//! archive; recordings come only from the mixed capture index's saved movies.
//! Neither history includes legacy stills, and removing a listing never deletes
//! the user's exported movie.

use super::recordings;
use super::{CaptureKey, FileStamp, Identity, Listing, Shot};
use crate::history::captures::{self, RecordingStamp};

fn to_stamp(stamp: RecordingStamp) -> FileStamp {
    FileStamp {
        device: stamp.device,
        inode: stamp.inode,
        bytes: stamp.bytes,
        modified: stamp.modified,
    }
}

fn stamp_matches(stamp: RecordingStamp, expected: FileStamp) -> bool {
    to_stamp(stamp) == expected
}

fn expected_stamp(stamp: FileStamp) -> RecordingStamp {
    RecordingStamp {
        device: stamp.device,
        inode: stamp.inode,
        bytes: stamp.bytes,
        modified: stamp.modified,
    }
}

fn sort_merged(rows: &mut [Shot]) {
    rows.sort_by(|left, right| {
        right
            .at_ms
            .cmp(&left.at_ms)
            .then_with(|| left.key.cmp(&right.key))
    });
}

fn private_shot(entry: captures::ArchiveEntry) -> Option<Shot> {
    let stamp = captures::regular_file_stamp(&entry.original)?;
    Some(Shot {
        key: CaptureKey::Screenshot(entry.id),
        at_ms: entry.at_ms,
        original: entry.original,
        thumbnail: entry.thumbnail,
        duration_ms: 0,
        has_audio: false,
        file: Some(to_stamp(stamp)),
    })
}

fn merge_listing(
    private: std::io::Result<Vec<captures::ArchiveEntry>>,
    mut recording_rows: Vec<Shot>,
) -> Listing {
    match private {
        Ok(entries) => {
            let mut rows: Vec<Shot> = entries.into_iter().filter_map(private_shot).collect();
            rows.append(&mut recording_rows);
            sort_merged(&mut rows);
            Listing::Ready(rows)
        }
        Err(_) if recording_rows.is_empty() => Listing::Failed,
        Err(_) => {
            sort_merged(&mut recording_rows);
            Listing::RecordingsOnly(recording_rows)
        }
    }
}

/// The merged, gated history: private stills and saved recording references
/// newest first, with a deterministic key tie-break.
pub(super) fn list() -> Listing {
    if !crate::labs::screenshots() {
        return Listing::Disabled;
    }
    let settings = crate::app_settings::screenshot_settings();
    if !settings.history_enabled {
        return Listing::Disabled;
    }
    merge_listing(
        captures::archive_list(settings.history_days),
        recordings::list(settings.history_days),
    )
}

fn resolve_private(target: &Identity, history_days: u32) -> Option<Shot> {
    let CaptureKey::Screenshot(id) = target.key else {
        return None;
    };
    let expected = target.file?;
    let entries = captures::archive_list(history_days).ok()?;
    let entry = entries.into_iter().find(|entry| {
        entry.id == id && entry.at_ms == target.at_ms && entry.original == target.original
    })?;
    let stamp = captures::regular_file_stamp(&entry.original)?;
    if !stamp_matches(stamp, expected) {
        return None;
    }
    Some(Shot {
        key: CaptureKey::Screenshot(id),
        at_ms: entry.at_ms,
        original: entry.original,
        thumbnail: entry.thumbnail,
        duration_ms: 0,
        has_audio: false,
        file: Some(to_stamp(stamp)),
    })
}

/// Revalidates a snapshot identity against the live history and the file on
/// disk. Raw: pending-removal suppression belongs to the caller.
pub(super) fn resolve(target: &Identity) -> Option<Shot> {
    if !crate::labs::screenshots() {
        return None;
    }
    let settings = crate::app_settings::screenshot_settings();
    if !settings.history_enabled {
        return None;
    }
    match target.key {
        CaptureKey::Screenshot(_) => resolve_private(target, settings.history_days),
        CaptureKey::Recording(_) => recordings::resolve(target),
    }
}

/// Removes the confirmed listing after exact live revalidation. Private stills
/// are removed only from the private archive. Recording removal forgets only
/// its index listing; the exported movie stays on disk. `expected_days` is the
/// retention when removal was staged. Raw: pending-removal suppression belongs
/// to the caller.
pub(super) fn remove(target: &Identity, expected_days: u32) -> anyhow::Result<()> {
    match target.key {
        CaptureKey::Screenshot(id) => {
            let stamp = target
                .file
                .ok_or_else(|| anyhow::anyhow!("Screenshot is no longer available"))?;
            let removal = captures::RecordingTarget {
                id,
                at_ms: target.at_ms,
                file: &target.original,
                stamp: expected_stamp(stamp),
            };
            anyhow::ensure!(
                captures::archive_remove_guarded(&removal, expected_days)?,
                "Screenshot is no longer available"
            );
            Ok(())
        }
        CaptureKey::Recording(_) => recordings::remove(target, expected_days),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn recording(id: u64, at_ms: u64) -> Shot {
        Shot {
            key: CaptureKey::Recording(id),
            at_ms,
            original: PathBuf::from(format!("{id}.mp4")),
            thumbnail: PathBuf::from(format!("{id}.png")),
            duration_ms: 0,
            has_audio: false,
            file: None,
        }
    }

    #[test]
    fn private_failure_keeps_available_recordings_newest_first() {
        let older = recording(1, 10);
        let newer = recording(2, 20);
        let listing = merge_listing(
            Err(std::io::Error::other("private archive unavailable")),
            vec![older.clone(), newer.clone()],
        );
        assert_eq!(listing, Listing::RecordingsOnly(vec![newer, older]));
        assert_eq!(listing.rows().len(), 2);
    }

    #[test]
    fn private_failure_without_recordings_stays_failed() {
        let listing = merge_listing(
            Err(std::io::Error::other("private archive unavailable")),
            Vec::new(),
        );
        assert_eq!(listing, Listing::Failed);
    }

    #[test]
    fn healthy_private_archive_without_stills_still_lists_recordings() {
        let older = recording(1, 10);
        let newer = recording(2, 20);
        let listing = merge_listing(Ok(Vec::new()), vec![older.clone(), newer.clone()]);
        assert_eq!(listing, Listing::Ready(vec![newer, older]));
    }
}
