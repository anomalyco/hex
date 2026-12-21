//! Public camera worker data.
//!
//! All timestamps are Mach host-clock nanoseconds (`mach_absolute_time` scaled
//! by the Mach timebase), matching `capture_core::HostTime` and the clean
//! movie's `capture.json` clock (`mach_host_ns`). Paths, device names and frames
//! never enter logs; preview frames live only in memory.

use std::fmt;
use std::path::PathBuf;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

/// No camera (settings vocabulary).
pub const CAMERA_NONE: &str = "none";
/// System default camera (settings vocabulary).
pub const CAMERA_DEFAULT: &str = "default";
/// Camera preview frames are JPEG, downscaled to at most this long edge.
pub const PREVIEW_MAX_EDGE: u32 = 384;
/// Minimum interval between emitted preview frames.
pub const PREVIEW_MIN_INTERVAL_NS: u64 = 100_000_000;
/// Hard cap on one memory-only preview JPEG.
pub const MAX_PREVIEW_BYTES: usize = 1_048_576;

/// `AVCaptureDevice.authorizationStatus(for: .video)` on the wire.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CameraAuthorization {
    Authorized,
    Denied,
    Restricted,
    NotDetermined,
    Unknown,
}

impl CameraAuthorization {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Authorized => "authorized",
            Self::Denied => "denied",
            Self::Restricted => "restricted",
            Self::NotDetermined => "not-determined",
            Self::Unknown => "unknown",
        }
    }

    pub fn from_wire(value: &str) -> Self {
        match value {
            "authorized" => Self::Authorized,
            "denied" => Self::Denied,
            "restricted" => Self::Restricted,
            "not-determined" | "not_determined" => Self::NotDetermined,
            _ => Self::Unknown,
        }
    }
}

/// Static failure codes. The helper never sends paths or names in an error,
/// and the host maps these codes to localized copy and message keys.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CameraErrorCode {
    PermissionDenied,
    PermissionRestricted,
    PermissionUnknown,
    NotAuthorized,
    NoCamera,
    DeviceUnavailable,
    ConfigurationFailed,
    StartFailed,
    OutputExists,
    InvalidOutput,
    InvalidState,
    InvalidCommand,
    Cancelled,
    WriteFailed,
    Stopped,
    Busy,
    HelperUnavailable,
    Timeout,
    Protocol,
    Unsupported,
    Unknown,
}

impl CameraErrorCode {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::PermissionDenied => "permission_denied",
            Self::PermissionRestricted => "permission_restricted",
            Self::PermissionUnknown => "permission_unknown",
            Self::NotAuthorized => "not_authorized",
            Self::NoCamera => "no_camera",
            Self::DeviceUnavailable => "device_unavailable",
            Self::ConfigurationFailed => "configuration_failed",
            Self::StartFailed => "start_failed",
            Self::OutputExists => "output_exists",
            Self::InvalidOutput => "invalid_output",
            Self::InvalidState => "invalid_state",
            Self::InvalidCommand => "invalid_command",
            Self::Cancelled => "cancelled",
            Self::WriteFailed => "write_failed",
            Self::Stopped => "stopped",
            Self::Busy => "busy",
            Self::HelperUnavailable => "helper_unavailable",
            Self::Timeout => "timeout",
            Self::Protocol => "protocol_error",
            Self::Unsupported => "unsupported",
            Self::Unknown => "unknown",
        }
    }

    pub fn from_wire(value: &str) -> Self {
        match value {
            "permission_denied" => Self::PermissionDenied,
            "permission_restricted" => Self::PermissionRestricted,
            "permission_unknown" => Self::PermissionUnknown,
            "not_authorized" => Self::NotAuthorized,
            "no_camera" => Self::NoCamera,
            "device_unavailable" => Self::DeviceUnavailable,
            "configuration_failed" => Self::ConfigurationFailed,
            "start_failed" => Self::StartFailed,
            "output_exists" => Self::OutputExists,
            "invalid_output" => Self::InvalidOutput,
            "invalid_state" => Self::InvalidState,
            "invalid_command" => Self::InvalidCommand,
            "cancelled" => Self::Cancelled,
            "write_failed" => Self::WriteFailed,
            "stopped" => Self::Stopped,
            "busy" => Self::Busy,
            "helper_unavailable" => Self::HelperUnavailable,
            "timeout" => Self::Timeout,
            "protocol_error" => Self::Protocol,
            "unsupported" => Self::Unsupported,
            _ => Self::Unknown,
        }
    }
}

/// Error returned by the camera worker; `Display` never includes user data.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CameraError {
    pub code: CameraErrorCode,
}

impl CameraError {
    pub const fn new(code: CameraErrorCode) -> Self {
        Self { code }
    }

    pub const fn code(self) -> CameraErrorCode {
        self.code
    }
}

impl From<CameraErrorCode> for CameraError {
    fn from(code: CameraErrorCode) -> Self {
        Self::new(code)
    }
}

impl fmt::Display for CameraError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.code.as_str())
    }
}

impl std::error::Error for CameraError {}

/// One authorized, normal Mac video device. `id` is AVFoundation's stable
/// `uniqueID`; `name` is its localized display name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CameraDevice {
    pub id: String,
    pub name: String,
    pub is_default: bool,
}

/// Explicit `camera-list` result. Devices are empty unless authorization is
/// already `.authorized`; listing never prompts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CameraDevices {
    pub authorization: CameraAuthorization,
    pub devices: Vec<CameraDevice>,
    pub default_id: Option<String>,
}

impl CameraDevices {
    pub fn is_authorized(&self) -> bool {
        self.authorization == CameraAuthorization::Authorized
    }

    /// Resolves a settings choice: `default` to the system default (then the
    /// first device), stable id before duplicate display name, `none`/empty to
    /// no device.
    pub fn find(&self, choice: &str) -> Option<&CameraDevice> {
        if choice.is_empty() || choice == CAMERA_NONE {
            return None;
        }
        if choice == CAMERA_DEFAULT {
            if let Some(id) = self.default_id.as_deref().or_else(|| {
                self.devices
                    .iter()
                    .find(|device| device.is_default)
                    .map(|device| device.id.as_str())
            }) && let Some(device) = self.devices.iter().find(|device| device.id.as_str() == id)
            {
                return Some(device);
            }
            return self.devices.first();
        }
        self.devices
            .iter()
            .find(|device| device.id == choice)
            .or_else(|| self.devices.iter().find(|device| device.name == choice))
    }
}

/// Successful explicit enable ack.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CameraEnable {
    pub device_id: String,
    pub device_name: String,
    /// Start of the active host span opened by this enable, when one opened.
    pub span_start_ns: u64,
    /// The camera was already on; the ack describes the existing capture.
    pub already_on: bool,
}

/// Successful disable ack. Disabling an already-off camera is idempotent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CameraDisable {
    pub was_on: bool,
    pub span_end_ns: Option<u64>,
}

/// Latest memory-only preview frame. Bounded: only one frame is retained and
/// overwritten; JPEG bytes are shared behind an `Arc`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CameraPreviewFrame {
    pub host_ns: u64,
    pub width: u32,
    pub height: u32,
    jpeg: Arc<[u8]>,
}

impl CameraPreviewFrame {
    pub fn new(host_ns: u64, width: u32, height: u32, jpeg: Vec<u8>) -> Option<Self> {
        if width == 0 || height == 0 || width > 8192 || height > 8192 {
            return None;
        }
        if jpeg.is_empty() || jpeg.len() > MAX_PREVIEW_BYTES {
            return None;
        }
        Some(Self {
            host_ns,
            width,
            height,
            jpeg: Arc::from(jpeg),
        })
    }

    pub fn jpeg(&self) -> &[u8] {
        &self.jpeg
    }

    pub fn jpeg_bytes(&self) -> usize {
        self.jpeg.len()
    }
}

/// One half-open active camera interval `[start_ns, end_ns)` on the Mach host
/// clock.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CameraSpan {
    pub start_ns: u64,
    pub end_ns: u64,
}

impl CameraSpan {
    pub fn new(start_ns: u64, end_ns: u64) -> Option<Self> {
        (start_ns < end_ns).then_some(Self { start_ns, end_ns })
    }

    /// Half-open membership: `[start_ns, end_ns)`.
    pub fn contains(&self, host_ns: u64) -> bool {
        (self.start_ns..self.end_ns).contains(&host_ns)
    }
}

/// Exact metadata shape for the effects timeline's camera track: `start_ns` is
/// the host time of camera movie PTS 0 (`first_host_ns`), and `spans` are
/// sorted, non-overlapping active spans clipped to `[start_ns, ..)`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CameraTrackMetadata {
    pub start_ns: u64,
    pub spans: Vec<CameraSpan>,
}

/// Finished camera recording result. `first_host_ns` is the host time of the
/// first written frame (the camera movie's PTS 0); `active_spans` are the exact
/// active host intervals clipped to `[first_host_ns, ..)` in half-open form.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CameraTrack {
    pub path: Option<PathBuf>,
    pub first_host_ns: Option<u64>,
    pub active_spans: Vec<CameraSpan>,
    pub frame_count: u64,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub dropped_frames: u64,
}

impl CameraTrack {
    /// The camera timeline metadata for `effects.json`'s `timeline.camera`,
    /// when a movie was written.
    pub fn metadata(&self) -> Option<CameraTrackMetadata> {
        if self.path.is_none() {
            return None;
        }
        let start_ns = self.first_host_ns?;
        Some(CameraTrackMetadata {
            start_ns,
            spans: self.active_spans.clone(),
        })
    }

    /// Sorted non-overlapping non-empty spans, none before camera time zero.
    pub fn spans_are_valid(&self) -> bool {
        let mut previous_end: Option<u64> = None;
        for span in &self.active_spans {
            if span.start_ns >= span.end_ns {
                return false;
            }
            if let Some(first) = self.first_host_ns
                && span.start_ns < first
            {
                return false;
            }
            if let Some(end) = previous_end
                && span.start_ns < end
            {
                return false;
            }
            previous_end = Some(span.end_ns);
        }
        self.path.is_some() == self.first_host_ns.is_some()
    }

    /// Signed movie-relative offset in milliseconds for visual source
    /// placement/capture.json, rounded half away from zero.
    pub fn offset_ms_from(&self, clean_start_ns: u64) -> Option<i64> {
        let first = self.first_host_ns?;
        let delta = i128::from(first) - i128::from(clean_start_ns);
        let magnitude = delta.unsigned_abs();
        let rounded = i128::try_from((magnitude + 500_000) / 1_000_000).ok()?;
        let signed = if delta < 0 { -rounded } else { rounded };
        i64::try_from(signed).ok()
    }

    /// Whether `host_ns` falls in any delivered active span. Half-open
    /// `[start_ns, end_ns)`.
    pub fn is_active_at(&self, host_ns: u64) -> bool {
        self.active_spans.iter().any(|span| span.contains(host_ns))
    }

    /// Host time of `movie_pts_ns` (camera movie PTS 0 maps to `first_host_ns`).
    pub fn host_at_movie_pts(&self, movie_pts_ns: u64) -> Option<u64> {
        self.first_host_ns?.checked_add(movie_pts_ns)
    }
}

/// Why the helper reported an unsolicited camera state change.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CameraStateReason {
    Disconnected,
    Error,
    Stopped,
    Unknown(String),
}

impl CameraStateReason {
    pub fn from_wire(value: &str) -> Self {
        match value {
            "disconnected" => Self::Disconnected,
            "error" => Self::Error,
            "stopped" => Self::Stopped,
            other => Self::Unknown(other.to_owned()),
        }
    }

    pub fn as_str(&self) -> &str {
        match self {
            Self::Disconnected => "disconnected",
            Self::Error => "error",
            Self::Stopped => "stopped",
            Self::Unknown(value) => value.as_str(),
        }
    }
}

/// Unsolicited camera state (disconnect auto-off, writer error stop). On
/// disconnect the recording keeps running; the saved device choice is not
/// silently switched.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CameraStateEvent {
    pub on: bool,
    pub reason: CameraStateReason,
    pub device_id: Option<String>,
    pub device_name: Option<String>,
    pub host_ns: Option<u64>,
    pub span_end_ns: Option<u64>,
    pub code: Option<CameraErrorCode>,
}
