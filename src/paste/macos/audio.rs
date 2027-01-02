//! Labs › Paste dictation audio: when dictating into the OpenCode desktop app,
//! offer the dictation's 16 kHz mono 16-bit PCM WAV alongside the plain text on
//! one pasteboard item, in memory only.

use std::io::Cursor;

use color_eyre::eyre::{Result, eyre};
use objc2_app_kit::{NSPasteboard, NSPasteboardItem, NSPasteboardTypeString};
use objc2_foundation::{NSData, NSString};

use super::{CLIPBOARD_MANAGER_MARKERS, ClipboardFlavor, ClipboardSnapshot, write_items};

/// Bundle IDs of the OpenCode desktop app: the current `ai.opencode.desktop`
/// family (stable, beta, the blue Dev build) and the retired orange Rune app.
const OPENCODE_DESKTOP_BUNDLE_IDS: [&str; 2] = ["ai.opencode.desktop", "anomaly.opencode-rune"];
const WAV_PASTEBOARD_TYPE: &str = "com.microsoft.waveform-audio";
const WAV_HEADER_BYTES: usize = 44;
/// Skip attaching audio when the encoded WAV would exceed 20 MiB (~10.9 min at
/// 16 kHz mono 16-bit PCM).
const MAX_WAV_BYTES: usize = 20 * 1024 * 1024;

/// Whether `bundle_id` is the OpenCode desktop app: one of
/// [`OPENCODE_DESKTOP_BUNDLE_IDS`] or a build below it (`ai.opencode.desktop.dev`,
/// `anomaly.opencode-rune.pr-42`).
pub(super) fn is_opencode_desktop(bundle_id: Option<&str>) -> bool {
    let Some(id) = bundle_id else {
        return false;
    };
    OPENCODE_DESKTOP_BUNDLE_IDS.iter().any(|base| {
        id == *base
            || id
                .strip_prefix(base)
                .is_some_and(|rest| rest.starts_with('.'))
    })
}

/// Whether `sample_count` 16 kHz mono samples fit within [`MAX_WAV_BYTES`] as a
/// 16-bit PCM WAV.
pub(crate) fn fits_wav_cap(sample_count: usize) -> bool {
    sample_count > 0
        && WAV_HEADER_BYTES.saturating_add(sample_count.saturating_mul(2)) <= MAX_WAV_BYTES
}

/// Encodes 16 kHz mono `samples` into a RIFF/WAVE 16-bit PCM buffer in memory,
/// returning `None` when empty or over [`MAX_WAV_BYTES`].
fn encode_wav(samples: &[f32]) -> Option<Vec<u8>> {
    if !fits_wav_cap(samples.len()) {
        return None;
    }
    let capacity = WAV_HEADER_BYTES + samples.len() * 2;
    let mut cursor = Cursor::new(Vec::with_capacity(capacity));
    if let Err(error) = crate::history::recordings::write_pcm16_wav(&mut cursor, samples) {
        tracing::warn!(%error, "could not encode dictation audio for clipboard paste");
        return None;
    }
    let bytes = cursor.into_inner();
    (bytes.len() <= MAX_WAV_BYTES).then_some(bytes)
}

/// Returns encoded WAV bytes for a clipboard paste when Labs › Paste dictation
/// audio is on, OpenCode Desktop is frontmost, and the audio fits the cap.
pub(super) fn prepare_for_paste(
    bundle_id: Option<&str>,
    samples: Option<&[f32]>,
) -> Option<Vec<u8>> {
    if !crate::labs::paste_dictation_audio() || !is_opencode_desktop(bundle_id) {
        return None;
    }
    encode_wav(samples?)
}

/// Publishes one pasteboard item carrying both the WAV bytes and plain text
/// eagerly, plus the transient/auto-generated clipboard-manager markers.
pub(super) fn write_clipboard_audio_and_text(
    clipboard: &NSPasteboard,
    text: &str,
    wav: &[u8],
) -> Result<()> {
    let item = NSPasteboardItem::new();
    let marker_data = NSData::new();
    let markers_written = CLIPBOARD_MANAGER_MARKERS
        .iter()
        .all(|marker| item.setData_forType(&marker_data, &NSString::from_str(marker)));
    let wav_written = item.setData_forType(
        &NSData::with_bytes(wav),
        &NSString::from_str(WAV_PASTEBOARD_TYPE),
    );
    let text_written =
        item.setString_forType(&NSString::from_str(text), unsafe { NSPasteboardTypeString });
    if !(markers_written && wav_written && text_written) {
        return Err(eyre!(
            "could not prepare the transcript and audio for the clipboard"
        ));
    }
    super::this_mac::claim(clipboard);
    write_items(clipboard, &[item])?;
    tracing::debug!("offered dictation audio on clipboard");
    Ok(())
}

/// A plain-text-only clipboard snapshot (no audio, no transient markers) used
/// to replace the transient audio+text paste when Labs › Keep dictation on
/// clipboard is on.
pub(super) fn text_only_snapshot(text: &str) -> ClipboardSnapshot {
    ClipboardSnapshot {
        items: vec![vec![ClipboardFlavor {
            data_type: "public.utf8-plain-text".to_string(),
            data: text.as_bytes().to_vec(),
        }]],
    }
}

#[cfg(test)]
mod tests {
    use hound::{SampleFormat, WavReader};

    use super::*;
    use crate::paste::macos::{capture_clipboard, restore_clipboard};

    #[test]
    fn recognizes_every_opencode_desktop_build() {
        for id in [
            "ai.opencode.desktop",
            "ai.opencode.desktop.beta",
            "ai.opencode.desktop.dev",
            "anomaly.opencode-rune",
            "anomaly.opencode-rune.pr-42",
        ] {
            assert!(is_opencode_desktop(Some(id)), "{id}");
        }
        for id in [
            "ai.opencode",
            "ai.opencode.desktopx",
            "ai.opencode.hex",
            "ai.opencode.mobilecode",
            "anomaly.opencode-rune-other",
            "com.apple.TextEdit",
        ] {
            assert!(!is_opencode_desktop(Some(id)), "{id}");
        }
        assert!(!is_opencode_desktop(None));
    }

    #[test]
    fn writes_one_item_with_valid_wav_text_and_transient_markers() {
        assert!(encode_wav(&[]).is_none());
        assert!(!fits_wav_cap(MAX_WAV_BYTES / 2));

        let samples: Vec<f32> = (0..160).map(|i| ((i as f32) * 0.1).sin() * 0.5).collect();
        let wav = encode_wav(&samples).expect("short clip encodes within cap");
        let clipboard = NSPasteboard::pasteboardWithUniqueName();
        let text = "hello OpenCode";
        write_clipboard_audio_and_text(&clipboard, text, &wav).unwrap();

        let snapshot = capture_clipboard(&clipboard).unwrap();
        assert_eq!(snapshot.items.len(), 1, "one pasteboard item");
        let flavors = &snapshot.items[0];
        let find = |kind: &str| flavors.iter().find(|flavor| flavor.data_type == kind);

        for marker in CLIPBOARD_MANAGER_MARKERS {
            assert!(find(marker).is_some(), "missing marker {marker}");
        }
        let text_flavor = find("public.utf8-plain-text").expect("plain text flavor");
        assert_eq!(text_flavor.data, text.as_bytes());
        assert_eq!(
            clipboard
                .stringForType(unsafe { NSPasteboardTypeString })
                .map(|s| s.to_string())
                .as_deref(),
            Some(text)
        );

        let wav_flavor = find(WAV_PASTEBOARD_TYPE).expect("WAV flavor");
        assert!(wav_flavor.data.len() >= WAV_HEADER_BYTES);
        assert_eq!(&wav_flavor.data[0..4], b"RIFF");
        assert_eq!(&wav_flavor.data[8..12], b"WAVE");
        let mut reader = WavReader::new(Cursor::new(&wav_flavor.data)).expect("valid WAV");
        let spec = reader.spec();
        assert_eq!(spec.channels, 1);
        assert_eq!(spec.sample_rate, 16_000);
        assert_eq!(spec.bits_per_sample, 16);
        assert_eq!(spec.sample_format, SampleFormat::Int);
        assert_eq!(reader.samples::<i16>().count(), samples.len());
    }

    #[test]
    fn keep_on_clipboard_restore_replaces_audio_item_with_text_only() {
        let wav = encode_wav(&[0.0; 160]).expect("short clip encodes");
        let clipboard = NSPasteboard::pasteboardWithUniqueName();
        let text = "kept text only";
        write_clipboard_audio_and_text(&clipboard, text, &wav).unwrap();

        restore_clipboard(&clipboard, &text_only_snapshot(text)).unwrap();

        let snapshot = capture_clipboard(&clipboard).unwrap();
        assert_eq!(snapshot.items.len(), 1);
        let flavors = &snapshot.items[0];
        assert!(
            flavors
                .iter()
                .all(|flavor| flavor.data_type != WAV_PASTEBOARD_TYPE),
            "audio must not remain on the clipboard"
        );
        for marker in CLIPBOARD_MANAGER_MARKERS {
            assert!(
                flavors.iter().all(|flavor| flavor.data_type != marker),
                "kept text must not carry transient marker {marker}"
            );
        }
        assert_eq!(
            clipboard
                .stringForType(unsafe { NSPasteboardTypeString })
                .map(|s| s.to_string())
                .as_deref(),
            Some(text)
        );
    }
}
