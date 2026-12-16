//! Screen recording for macOS on `ScreenCaptureKit`.
//!
//! A host describes a recording with a [`Plan`] and starts it with [`Recorder::start`]. Each
//! display, window or region source records to its own MP4: H.264 through an
//! `SCRecordingOutput`, or H.264 or HEVC at a quality sized for text through Hex's own
//! `AVAssetWriter` ([`Encoder`]).
//! [`Recording::stop`] returns at once; the files are finished on the recording's own thread and
//! come back from [`Finishing::wait`] along with a versioned [`Manifest`] that places every file
//! on one clock: Mach host time in nanoseconds.
//!
//! The crate holds no global state and starts nothing that outlives a recording.
#![cfg(target_os = "macos")]

use hound as _;

mod av_writer;
mod desktop_icons;
mod error;
mod final_frame_hold;
mod manifest;
mod native;
mod plan;
mod probe;
mod screenshot;
mod session;
mod system_audio;
#[cfg(test)]
mod test_dir;
mod time;
mod video_writer;

pub use error::Error;
pub use final_frame_hold::{FinalFrameHold, FinalFrameHoldError, hold_final_video_frame};
pub use manifest::{
    AudioGap, Clock, FileEntry, FileKind, MANIFEST_VERSION, Manifest, Marker, Permission,
    SourceEntry, TrackKind,
};
pub use native::Recorder;
pub use plan::{
    AudioPlan, CursorDrawing, Encoder, Exclusions, HEVC_QUALITY, MANIFEST_NAME, MIC_WARMUP, Mic,
    Names, Plan, Rect, Source, SourcePlan,
};
pub use screenshot::{
    Image, ScreenshotOptions, ScreenshotSession, screenshot, screenshot_with,
    screenshot_with_options,
};
pub use session::{Finished, Finishing, Recording};
pub use time::{HostTime, MediaTime, Timebase};
