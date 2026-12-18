//! What an audio import asks the recorder for: the file, and for
//! `hex meetings import` (Labs › Import audio from the command line) the
//! meeting's id, title, and start time. The Meetings pane's Import audio…
//! sends the file alone. Shared by every OS so the control host can plan an
//! import before it reaches the macOS-only decoder.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// The extensions Import audio offers and the native decoder reads.
pub const EXTENSIONS: &[&str] = &["wav", "m4a", "mp3", "aiff", "aif", "caf"];

/// One audio file to import as a meeting.
#[derive(Clone, Debug)]
pub struct ImportRequest {
    pub path: PathBuf,
    /// The meeting's id, chosen up front so `hex meetings import --json` can
    /// print it before the decode finishes; `None` makes one at import time.
    pub id: Option<String>,
    /// Names the meeting instead of the file's name, as a title typed in
    /// Hex would (notes never rename it).
    pub title: Option<String>,
    /// Where the meeting sits in the list; `None` is the moment of import.
    /// Retention still counts from the import, so an old recording never
    /// expires the moment it arrives.
    pub started_at_ms: Option<u64>,
    /// The one-import-at-a-time claim `hex meetings import` took before
    /// sending; the pane's button sends none and the recorder claims one.
    pub claim: Option<Arc<ImportClaim>>,
}

/// Requests compare by what they ask for, never by their claim.
impl PartialEq for ImportRequest {
    fn eq(&self, other: &Self) -> bool {
        self.path == other.path
            && self.id == other.id
            && self.title == other.title
            && self.started_at_ms == other.started_at_ms
    }
}

impl Eq for ImportRequest {}

impl ImportRequest {
    /// The pane's Import audio…: the file alone.
    pub fn file(path: PathBuf) -> Self {
        Self {
            path,
            id: None,
            title: None,
            started_at_ms: None,
            claim: None,
        }
    }

    /// The title to keep, on one line with its whitespace collapsed as a
    /// rename's is; blank means none.
    pub fn chosen_title(&self) -> Option<String> {
        let title = self
            .title
            .as_deref()?
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        (!title.is_empty()).then_some(title)
    }
}

/// Whether Import audio could have offered this file.
pub fn is_supported(path: &Path) -> bool {
    path.extension()
        .and_then(std::ffi::OsStr::to_str)
        .is_some_and(|extension| {
            EXTENSIONS
                .iter()
                .any(|known| extension.eq_ignore_ascii_case(known))
        })
}

/// Held from the moment an import is accepted until its worker is done, so
/// only one import runs at a time however quickly requests arrive.
static IMPORTING: AtomicBool = AtomicBool::new(false);

/// One import's hold on [`IMPORTING`], released when dropped: once its
/// worker finishes, or on any refusal, failed send, or shutdown before.
#[derive(Debug)]
pub struct ImportClaim {
    held: bool,
}

impl ImportClaim {
    /// The claim, or `None` while another import holds it.
    pub fn try_claim() -> Option<Self> {
        IMPORTING
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .ok()
            .map(|_| Self { held: true })
    }

    /// A claim that holds nothing, for tests that must not touch the
    /// process-wide flag.
    #[cfg(test)]
    pub(crate) fn detached() -> Self {
        Self { held: false }
    }
}

impl Drop for ImportClaim {
    fn drop(&mut self) {
        if self.held {
            IMPORTING.store(false, Ordering::Release);
        }
    }
}

/// A fresh meeting id, in the form recordings use: the current time in
/// milliseconds and this process's id.
pub fn new_meeting_id(now_ms: u64) -> String {
    format!("{now_ms}-{}", std::process::id())
}

/// The first id from `now_ms` on that names no meeting yet.
pub fn unused_meeting_id(now_ms: u64, taken: impl Fn(&str) -> bool) -> String {
    let mut ms = now_ms;
    loop {
        let id = new_meeting_id(ms);
        if !taken(&id) {
            return id;
        }
        ms += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn supported_files_match_the_picker_case_insensitively() {
        assert!(is_supported(Path::new("/tmp/standup.M4A")));
        assert!(is_supported(Path::new("/tmp/memo.caf")));
        assert!(!is_supported(Path::new("/tmp/notes.txt")));
        assert!(!is_supported(Path::new("/tmp/no-extension")));
    }

    #[test]
    fn a_title_is_one_line_and_a_blank_one_is_none() {
        let mut request = ImportRequest::file("/tmp/a.wav".into());
        assert_eq!(request.chosen_title(), None);
        request.title = Some("  \n ".into());
        assert_eq!(request.chosen_title(), None);
        request.title = Some("  Weekly\r\n  standup\t".into());
        assert_eq!(request.chosen_title().as_deref(), Some("Weekly standup"));
    }

    #[test]
    fn one_claim_at_a_time_released_when_dropped() {
        let first = ImportClaim::try_claim().expect("nothing holds the claim");
        assert!(ImportClaim::try_claim().is_none(), "a second import waits");
        drop(first);
        let again = ImportClaim::try_claim().expect("the claim was released");
        drop(again);
    }

    #[test]
    fn an_id_already_taken_moves_to_the_next_millisecond() {
        let taken = new_meeting_id(1_000);
        let id = unused_meeting_id(1_000, |id| id == taken);
        assert_eq!(id, new_meeting_id(1_001));
    }
}
