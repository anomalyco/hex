//! Saved movie references from the mixed capture index. These are user-owned
//! exports: loading and removing a listing never deletes or rewrites a movie.

use std::collections::HashMap;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use super::{CaptureKey, FileStamp, Identity, Shot};
use crate::history::captures::{self, RecordingScript, RecordingStamp, SavedRecording};

/// The Screenshots Lab and private history opt-in gate the merged history.
/// Recording references remain visible when the recording Lab is off.
pub(super) fn enabled() -> bool {
    crate::labs::screenshots() && crate::app_settings::screenshot_settings().history_enabled
}

fn file_stamp(stamp: RecordingStamp) -> FileStamp {
    FileStamp {
        device: stamp.device,
        inode: stamp.inode,
        bytes: stamp.bytes,
        modified: stamp.modified,
    }
}

fn expected_stamp(stamp: FileStamp) -> RecordingStamp {
    RecordingStamp {
        device: stamp.device,
        inode: stamp.inode,
        bytes: stamp.bytes,
        modified: stamp.modified,
    }
}

const MAX_SCAN_BOXES: usize = 512;
const MAX_SCAN_IO: usize = 1024;

struct BoxHeader {
    kind: [u8; 4],
    header_bytes: u64,
    size: u64,
}

#[derive(Default)]
struct ScanBudget {
    boxes: usize,
    io: usize,
}

impl ScanBudget {
    fn box_header(&mut self) -> Option<()> {
        if self.boxes >= MAX_SCAN_BOXES {
            return None;
        }
        self.boxes += 1;
        Some(())
    }

    fn io(&mut self) -> Option<()> {
        if self.io >= MAX_SCAN_IO {
            return None;
        }
        self.io += 1;
        Some(())
    }
}

fn next_box<R: Read + Seek>(
    file: &mut R,
    offset: u64,
    len: u64,
    budget: &mut ScanBudget,
) -> Option<BoxHeader> {
    if len.checked_sub(offset)? < 8 {
        return None;
    }
    budget.io()?;
    file.seek(SeekFrom::Start(offset)).ok()?;
    budget.io()?;
    let mut bytes = [0u8; 8];
    file.read_exact(&mut bytes).ok()?;
    let kind = [bytes[4], bytes[5], bytes[6], bytes[7]];
    let size32 = u32::from_be_bytes(bytes[..4].try_into().ok()?);
    let (header_bytes, size) = if size32 == 0 {
        (8, len.checked_sub(offset)?)
    } else if size32 == 1 {
        if len.checked_sub(offset)? < 16 {
            return None;
        }
        budget.io()?;
        let mut large = [0u8; 8];
        file.read_exact(&mut large).ok()?;
        (16, u64::from_be_bytes(large))
    } else {
        (8, u64::from(size32))
    };
    if size < header_bytes || offset.checked_add(size)? > len {
        return None;
    }
    Some(BoxHeader {
        kind,
        header_bytes,
        size,
    })
}

fn scan_boxes<R: Read + Seek>(
    file: &mut R,
    start: u64,
    end: u64,
    depth: u8,
    budget: &mut ScanBudget,
) -> Option<bool> {
    if depth > 4 {
        return None;
    }
    let mut offset = start;
    let mut audio = false;
    while offset != end {
        budget.box_header()?;
        let header = next_box(file, offset, end, budget)?;
        let payload = offset.checked_add(header.header_bytes)?;
        let box_end = offset.checked_add(header.size)?;
        if header.kind == *b"hdlr" {
            if box_end.checked_sub(payload)? < 12 {
                return None;
            }
            budget.io()?;
            file.seek(SeekFrom::Start(payload.checked_add(8)?)).ok()?;
            budget.io()?;
            let mut handler = [0u8; 4];
            file.read_exact(&mut handler).ok()?;
            if handler == *b"soun" {
                audio = true;
            }
        } else if [*b"moov", *b"trak", *b"mdia"].contains(&header.kind)
            && scan_boxes(file, payload, box_end, depth + 1, budget)?
        {
            audio = true;
        }
        offset = box_end;
    }
    Some(audio)
}

fn mp4_has_audio_in<R: Read + Seek>(file: &mut R, len: u64) -> Option<bool> {
    let mut budget = ScanBudget::default();
    let mut offset = 0u64;
    while len.checked_sub(offset)? >= 8 {
        budget.box_header()?;
        let header = next_box(file, offset, len, &mut budget)?;
        let payload = offset.checked_add(header.header_bytes)?;
        let box_end = offset.checked_add(header.size)?;
        if header.kind == *b"moov" {
            return scan_boxes(file, payload, box_end, 0, &mut budget);
        }
        offset = box_end;
    }
    None
}

/// Reads only MP4 box headers to find an audio handler. Unknown or malformed
/// files stay `None` rather than guessing a track is present.
fn mp4_has_audio(path: &Path) -> Option<bool> {
    let mut file = File::open(path).ok()?;
    let len = file.metadata().ok()?.len();
    mp4_has_audio_in(&mut file, len)
}

/// Audio presence is read locally once per file identity, without launching a
/// helper process. Unknown stays unbadged; playback still opens the movie.
fn has_audio(recording: &SavedRecording) -> bool {
    type Key = (PathBuf, RecordingStamp);
    static AUDIO: OnceLock<Mutex<HashMap<Key, Option<bool>>>> = OnceLock::new();
    let key = (recording.file.clone(), recording.stamp);
    let cache = AUDIO.get_or_init(|| Mutex::new(HashMap::new()));
    if let Some(audio) = cache
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .get(&key)
        .copied()
    {
        return audio.unwrap_or(false);
    }
    let audio = mp4_has_audio(&recording.file)
        .filter(|_| captures::regular_file_stamp(&recording.file) == Some(recording.stamp));
    let mut entries = cache.lock().unwrap_or_else(|error| error.into_inner());
    if entries.len() >= 1024 {
        entries.clear();
    }
    entries.insert(key, audio);
    audio.unwrap_or(false)
}

fn to_shot(recording: SavedRecording) -> Shot {
    let audio = has_audio(&recording);
    Shot {
        key: CaptureKey::Recording(recording.id),
        at_ms: recording.at_ms,
        original: recording.file,
        thumbnail: recording.thumbnail,
        duration_ms: recording.duration_ms,
        has_audio: audio,
        file: Some(file_stamp(recording.stamp)),
    }
}

/// The saved recording references currently listed under the effective
/// screenshot history duration. The caller has already checked `enabled()`.
pub(super) fn list(history_days: u32) -> Vec<Shot> {
    captures::list_recordings(history_days)
        .into_iter()
        .map(to_shot)
        .collect()
}

fn resolve_entry(target: &Identity) -> Option<SavedRecording> {
    let CaptureKey::Recording(id) = target.key else {
        return None;
    };
    let stamp = expected_stamp(target.file?);
    let settings = crate::app_settings::screenshot_settings();
    captures::resolve_recording(
        id,
        target.at_ms,
        &target.original,
        stamp,
        settings.history_days,
    )
}

/// Revalidates a saved recording against the live index and file identity.
/// This path is uncached, unlike the periodic list revalidation.
pub(super) fn resolve(target: &Identity) -> Option<Shot> {
    if !enabled() {
        return None;
    }
    resolve_entry(target).map(to_shot)
}

/// Removes one listing from the mixed capture index after exact
/// revalidation under the store lock, including the live Lab/opt-in gate and
/// matching expected retention. The exported movie is never deleted.
pub(super) fn remove(target: &Identity, expected_days: u32) -> anyhow::Result<()> {
    let CaptureKey::Recording(id) = target.key else {
        anyhow::bail!("Not a recording");
    };
    let stamp = target
        .file
        .ok_or_else(|| anyhow::anyhow!("Recording is no longer available"))?;
    let removal = captures::RecordingTarget {
        id,
        at_ms: target.at_ms,
        file: &target.original,
        stamp: expected_stamp(stamp),
    };
    let forgotten = captures::forget_recording_guarded(&removal, expected_days)?;
    anyhow::ensure!(forgotten, "Recording is no longer available");
    Ok(())
}

fn editor_words(
    script: &RecordingScript,
) -> Vec<crate::rune_ui::screenshot_thumbnail::editor::clip::Word> {
    use crate::rune_ui::screenshot_thumbnail::editor::clip::Word;
    if !script.timed.is_empty() {
        return script
            .timed
            .iter()
            .map(|word| Word {
                t0: word.t0,
                t1: word.t1,
                text: word.text.clone(),
            })
            .collect();
    }
    scrawl_capture::transcribe::spread_words(&script.words, 0, script.duration_ms)
        .1
        .into_iter()
        .map(|word| Word {
            t0: word.t0,
            t1: word.t1,
            text: word.text,
        })
        .collect()
}

/// Hands a live, identity-checked saved recording to the trim editor with its
/// timed words. Returns false without opening anything when the gates are off
/// or the snapshot no longer matches the index and file on disk.
pub(super) fn edit(shot: &Shot) -> bool {
    if !enabled() {
        return false;
    }
    let target = shot.identity();
    let CaptureKey::Recording(id) = target.key else {
        return false;
    };
    let Some(stamp) = target.file else {
        return false;
    };
    let settings = crate::app_settings::screenshot_settings();
    let Some(script) = captures::recording_script(
        id,
        target.at_ms,
        &target.original,
        expected_stamp(stamp),
        settings.history_days,
    ) else {
        return false;
    };
    let words = editor_words(&script);
    crate::rune_ui::screenshot_thumbnail::editor::open_recording(target.original, words);
    true
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use std::io::Cursor;

    use super::*;

    fn boxed(kind: &[u8; 4], payload: &[u8]) -> Vec<u8> {
        let size = u32::try_from(8 + payload.len()).unwrap();
        let mut bytes = size.to_be_bytes().to_vec();
        bytes.extend_from_slice(kind);
        bytes.extend_from_slice(payload);
        bytes
    }

    fn track(handler: &[u8; 4]) -> Vec<u8> {
        let mut hdlr = vec![0u8; 8];
        hdlr.extend_from_slice(handler);
        boxed(b"trak", &boxed(b"mdia", &boxed(b"hdlr", &hdlr)))
    }

    fn movie(handlers: &[&[u8; 4]]) -> Vec<u8> {
        let mut moov = Vec::new();
        for handler in handlers {
            moov.extend(track(handler));
        }
        let mut bytes = boxed(b"ftyp", b"isom\0\0\0\0");
        bytes.extend(boxed(b"moov", &moov));
        bytes
    }

    fn inspect(bytes: &[u8]) -> Option<bool> {
        let mut cursor = Cursor::new(bytes);
        mp4_has_audio_in(&mut cursor, u64::try_from(bytes.len()).unwrap())
    }

    #[test]
    fn finds_audio_handlers_and_keeps_silent_movies_unbadged() {
        assert_eq!(inspect(&movie(&[b"vide", b"soun"])), Some(true));
        assert_eq!(inspect(&movie(&[b"soun"])), Some(true));
        assert_eq!(inspect(&movie(&[b"vide"])), Some(false));
        assert_eq!(inspect(&[]), None);
    }

    #[test]
    fn malformed_or_truncated_boxes_stay_unknown() {
        assert_eq!(inspect(&[0, 0, 0, 4, b'f', b'r', b'e', b'e']), None);
        let mut truncated = movie(&[b"vide", b"soun"]);
        truncated.pop();
        assert_eq!(inspect(&truncated), None);
        let mut short_handler = boxed(b"ftyp", b"isom\0\0\0\0");
        short_handler.extend(boxed(
            b"moov",
            &boxed(b"trak", &boxed(b"mdia", &boxed(b"hdlr", &[0u8; 8]))),
        ));
        assert_eq!(inspect(&short_handler), None);
    }

    #[test]
    fn metadata_scan_stops_at_the_box_budget() {
        let mut bytes = Vec::new();
        for _ in 0..=MAX_SCAN_BOXES {
            bytes.extend(boxed(b"free", &[]));
        }
        bytes.extend(boxed(b"moov", &track(b"soun")));
        assert_eq!(inspect(&bytes), None);
    }
}
