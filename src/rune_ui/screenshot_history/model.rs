//! Values shared by the worker, time rail and inspector. Keys are local to a
//! store; use the full identity when a callback can outlive the snapshot.
use std::path::PathBuf;

#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub(super) enum CaptureKey {
    Screenshot(u64),
    Recording(u64),
}

impl CaptureKey {
    pub(super) fn is_recording(self) -> bool {
        matches!(self, Self::Recording(_))
    }
}

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub(super) struct Identity {
    pub key: CaptureKey,
    pub at_ms: u64,
    pub original: PathBuf,
    pub file: Option<FileStamp>,
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub(super) struct FileStamp {
    pub device: u64,
    pub inode: u64,
    pub bytes: u64,
    pub modified: std::time::SystemTime,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct Shot {
    pub key: CaptureKey,
    pub at_ms: u64,
    pub original: PathBuf,
    pub thumbnail: PathBuf,
    pub duration_ms: u64,
    pub has_audio: bool,
    pub file: Option<FileStamp>,
}

impl Shot {
    pub(super) fn same_images(&self, other: &Self) -> bool {
        self.key == other.key
            && self.at_ms == other.at_ms
            && self.original == other.original
            && self.file == other.file
            && self.thumbnail == other.thumbnail
    }

    pub(super) fn matches(&self, target: &Identity) -> bool {
        self.key == target.key
            && self.at_ms == target.at_ms
            && self.original == target.original
            && self.file == target.file
    }

    pub(super) fn identity(&self) -> Identity {
        Identity {
            key: self.key,
            at_ms: self.at_ms,
            original: self.original.clone(),
            file: self.file,
        }
    }

    pub(super) fn is_recording(&self) -> bool {
        self.key.is_recording()
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(super) enum Filter {
    #[default]
    All,
    Screenshots,
    Recordings,
}

impl Filter {
    pub(super) fn includes(self, shot: &Shot) -> bool {
        match self {
            Self::All => true,
            Self::Screenshots => !shot.is_recording(),
            Self::Recordings => shot.is_recording(),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) enum Listing {
    #[default]
    Loading,
    Disabled,
    Failed,
    /// The private screenshot archive failed, but saved recordings loaded.
    RecordingsOnly(Vec<Shot>),
    Ready(Vec<Shot>),
}

impl Listing {
    pub(super) fn rows(&self) -> &[Shot] {
        match self {
            Self::Ready(rows) | Self::RecordingsOnly(rows) => rows,
            _ => &[],
        }
    }
}

/// Worker-only operations; the sender includes the exact snapshot row.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) enum Action {
    Copy,
    Annotate,
    Pin,
    Save(PathBuf),
    EditRecording,
    Reveal,
    Remove,
}

/// UI intent, always paired with a snapshot identity.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Command {
    Inspect,
    Copy,
    Annotate,
    Pin,
    SaveAs,
    EditRecording,
    Reveal,
    Remove,
    More,
}
