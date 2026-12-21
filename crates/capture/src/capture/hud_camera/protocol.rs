//! JSON-lines wire protocol between the Rust camera worker and
//! `scrawl-helper camera` / `scrawl-helper camera-list`.
//!
//! Commands (stdin, one JSON object per line):
//!   {"cmd":"begin","cmd_id":1,"out":"/abs/bundle/camera.mov"}
//!   {"cmd":"enable","cmd_id":2,"device":"default"|"<stable-id>"|"<name>"}
//!   {"cmd":"disable","cmd_id":3}
//!   {"cmd":"stop","cmd_id":4}
//!   {"cmd":"cancel","cmd_id":5}
//!
//! Events (stdout, one JSON object per line):
//!   {"event":"ack","cmd_id":N,"ok":true|false,"code":"...","state":"...",
//!    "device_id":..., "device_name":..., "span_start_ns":..., "span_end_ns":...,
//!    "was_on":..., "already_on":..., "track":{...}}
//!   {"event":"frame","host_ns":...,"width":...,"height":...,"jpeg_b64":"..."}
//!   {"event":"state","on":false,"reason":"disconnected"|"error"|"stopped",
//!    "device_id":..., "device_name":..., "span_end_ns":..., "code":...}
//!   {"event":"error","code":"..."}  (uncorrelated invalid input; ignored)
//!
//! `camera-list` is a one-shot command printing:
//!   {"authorization":"authorized|denied|restricted|not-determined|unknown",
//!    "default_id":"..."|null,"devices":[{"id":"...","name":"...","default":bool}]}

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use super::model::{
    CameraAuthorization, CameraDevice, CameraDevices, CameraError, CameraErrorCode, CameraSpan,
    CameraStateReason, CameraTrack, MAX_PREVIEW_BYTES,
};

pub(super) const MAX_PREVIEW_BASE64: usize = (MAX_PREVIEW_BYTES + 2) / 3 * 4;

#[derive(Debug, Serialize)]
#[serde(tag = "cmd", rename_all = "snake_case")]
pub(super) enum WireCommand {
    Begin { cmd_id: u64, out: String },
    Enable { cmd_id: u64, device: String },
    Disable { cmd_id: u64 },
    Stop { cmd_id: u64 },
    Cancel { cmd_id: u64 },
}

impl WireCommand {
    pub(super) fn cmd_id(&self) -> u64 {
        match self {
            Self::Begin { cmd_id, .. }
            | Self::Enable { cmd_id, .. }
            | Self::Disable { cmd_id }
            | Self::Stop { cmd_id }
            | Self::Cancel { cmd_id } => *cmd_id,
        }
    }

    pub(super) fn line(&self) -> Result<String, CameraError> {
        serde_json::to_string(self).map_err(|_| CameraError::new(CameraErrorCode::Protocol))
    }
}

#[derive(Debug, Deserialize)]
#[serde(tag = "event", rename_all = "snake_case")]
#[allow(clippy::large_enum_variant)]
pub(super) enum WireEvent {
    Ack {
        cmd_id: u64,
        #[serde(default)]
        ok: bool,
        #[serde(default)]
        code: Option<String>,
        #[serde(default)]
        state: Option<String>,
        #[serde(default)]
        device_id: Option<String>,
        #[serde(default)]
        device_name: Option<String>,
        #[serde(default)]
        span_start_ns: Option<u64>,
        #[serde(default)]
        span_end_ns: Option<u64>,
        #[serde(default)]
        was_on: Option<bool>,
        #[serde(default)]
        already_on: Option<bool>,
        #[serde(default)]
        track: Option<WireTrack>,
    },
    Frame {
        host_ns: u64,
        width: u32,
        height: u32,
        jpeg_b64: String,
    },
    State {
        #[serde(default)]
        on: bool,
        #[serde(default)]
        reason: String,
        #[serde(default)]
        device_id: Option<String>,
        #[serde(default)]
        device_name: Option<String>,
        #[serde(default)]
        host_ns: Option<u64>,
        #[serde(default)]
        span_end_ns: Option<u64>,
        #[serde(default)]
        code: Option<String>,
    },
    Error,
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Deserialize)]
pub(super) struct WireTrack {
    #[serde(default)]
    pub(super) path: Option<String>,
    #[serde(default)]
    pub(super) first_host_ns: Option<u64>,
    #[serde(default)]
    pub(super) active_spans: Vec<WireSpan>,
    #[serde(default)]
    pub(super) frame_count: u64,
    #[serde(default)]
    pub(super) width: Option<u32>,
    #[serde(default)]
    pub(super) height: Option<u32>,
    #[serde(default)]
    pub(super) dropped_frames: u64,
}

#[derive(Debug, Deserialize)]
pub(super) struct WireSpan {
    pub(super) start_ns: u64,
    pub(super) end_ns: u64,
}

pub(super) struct WireAck {
    pub(super) device_id: Option<String>,
    pub(super) device_name: Option<String>,
    pub(super) span_start_ns: Option<u64>,
    pub(super) span_end_ns: Option<u64>,
    pub(super) was_on: Option<bool>,
    pub(super) already_on: Option<bool>,
    pub(super) track: Option<CameraTrack>,
}

pub(super) struct WireAckData {
    pub(super) cmd_id: u64,
    pub(super) ok: bool,
    pub(super) code: Option<String>,
    pub(super) ack: WireAck,
}

impl WireAckData {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn from_fields(
        cmd_id: u64,
        ok: bool,
        code: Option<String>,
        _state: Option<String>,
        device_id: Option<String>,
        device_name: Option<String>,
        span_start_ns: Option<u64>,
        span_end_ns: Option<u64>,
        was_on: Option<bool>,
        already_on: Option<bool>,
        track: Option<WireTrack>,
    ) -> Result<Self, CameraError> {
        let track = match track {
            Some(track) => Some(parse_track(track)?),
            None => None,
        };
        Ok(Self {
            cmd_id,
            ok,
            code,
            ack: WireAck {
                device_id,
                device_name,
                span_start_ns,
                span_end_ns,
                was_on,
                already_on,
                track,
            },
        })
    }
}

pub(super) fn parse_track(wire: WireTrack) -> Result<CameraTrack, CameraError> {
    let path = match wire.path {
        Some(path) if !path.is_empty() => Some(PathBuf::from(path)),
        Some(_) => return Err(CameraError::new(CameraErrorCode::Protocol)),
        None => None,
    };
    if path.is_some() != wire.first_host_ns.is_some() {
        return Err(CameraError::new(CameraErrorCode::Protocol));
    }
    let mut spans = Vec::with_capacity(wire.active_spans.len());
    for span in wire.active_spans {
        let valid = CameraSpan::new(span.start_ns, span.end_ns)
            .ok_or(CameraError::new(CameraErrorCode::Protocol))?;
        spans.push(valid);
    }
    let mut previous_end: Option<u64> = None;
    for span in &spans {
        if let Some(first) = wire.first_host_ns
            && span.start_ns < first
        {
            return Err(CameraError::new(CameraErrorCode::Protocol));
        }
        if let Some(end) = previous_end
            && span.start_ns < end
        {
            return Err(CameraError::new(CameraErrorCode::Protocol));
        }
        previous_end = Some(span.end_ns);
    }
    if let Some(width) = wire.width
        && (width == 0 || width > 8192)
    {
        return Err(CameraError::new(CameraErrorCode::Protocol));
    }
    if let Some(height) = wire.height
        && (height == 0 || height > 8192)
    {
        return Err(CameraError::new(CameraErrorCode::Protocol));
    }
    match (&path, wire.first_host_ns) {
        (Some(_), Some(_)) => {
            if wire.frame_count == 0 || wire.width.is_none() || wire.height.is_none() {
                return Err(CameraError::new(CameraErrorCode::Protocol));
            }
        }
        (None, None) => {
            if !spans.is_empty()
                || wire.frame_count != 0
                || wire.width.is_some()
                || wire.height.is_some()
            {
                return Err(CameraError::new(CameraErrorCode::Protocol));
            }
        }
        _ => return Err(CameraError::new(CameraErrorCode::Protocol)),
    }
    Ok(CameraTrack {
        path,
        first_host_ns: wire.first_host_ns,
        active_spans: spans,
        frame_count: wire.frame_count,
        width: wire.width,
        height: wire.height,
        dropped_frames: wire.dropped_frames,
    })
}

pub(super) fn parse_state(
    on: bool,
    reason: String,
    device_id: Option<String>,
    device_name: Option<String>,
    host_ns: Option<u64>,
    span_end_ns: Option<u64>,
    code: Option<String>,
) -> super::model::CameraStateEvent {
    super::model::CameraStateEvent {
        on,
        reason: CameraStateReason::from_wire(&reason),
        device_id,
        device_name,
        host_ns,
        span_end_ns,
        code: code.as_deref().map(CameraErrorCode::from_wire),
    }
}

#[derive(Debug, Deserialize)]
struct WireListing {
    #[serde(default)]
    authorization: String,
    #[serde(default)]
    default_id: Option<String>,
    #[serde(default)]
    devices: Vec<WireDevice>,
}

#[derive(Debug, Deserialize)]
struct WireDevice {
    id: String,
    name: String,
    #[serde(default, rename = "default")]
    is_default: bool,
}

pub(super) fn parse_listing(bytes: &[u8]) -> Result<CameraDevices, CameraError> {
    let wire: WireListing =
        serde_json::from_slice(bytes).map_err(|_| CameraError::new(CameraErrorCode::Protocol))?;
    let authorization = CameraAuthorization::from_wire(&wire.authorization);
    if authorization != CameraAuthorization::Authorized {
        return Ok(CameraDevices {
            authorization,
            devices: Vec::new(),
            default_id: None,
        });
    }
    let mut seen = std::collections::HashSet::new();
    let mut devices: Vec<CameraDevice> = Vec::new();
    for device in wire.devices {
        if device.id.is_empty() || !seen.insert(device.id.clone()) {
            continue;
        }
        devices.push(CameraDevice {
            id: device.id,
            name: device.name,
            is_default: device.is_default,
        });
    }
    let default_id = wire
        .default_id
        .filter(|id| devices.iter().any(|device| &device.id == id))
        .or_else(|| {
            devices
                .iter()
                .find(|device| device.is_default)
                .map(|device| device.id.clone())
        })
        .or_else(|| devices.first().map(|device| device.id.clone()));
    for device in &mut devices {
        device.is_default = default_id.as_deref() == Some(device.id.as_str());
    }
    Ok(CameraDevices {
        authorization,
        devices,
        default_id,
    })
}

/// Strict standard base64 decoder for preview JPEGs. Rejects non-ASCII and bad
/// padding; input is bounded before allocation.
pub(super) fn decode_base64(input: &str) -> Option<Vec<u8>> {
    let bytes = input.as_bytes();
    if bytes.is_empty() {
        return Some(Vec::new());
    }
    if bytes.len() % 4 != 0 || bytes.len() > MAX_PREVIEW_BASE64 {
        return None;
    }
    let chunks = bytes.len() / 4;
    let mut output = Vec::with_capacity(chunks * 3);
    for (index, chunk) in bytes.chunks_exact(4).enumerate() {
        let last = index + 1 == chunks;
        let a = base64_value(chunk[0])?;
        let b = base64_value(chunk[1])?;
        if !last {
            let c = base64_value(chunk[2])?;
            let d = base64_value(chunk[3])?;
            output.push((a << 2) | (b >> 4));
            output.push(((b & 0x0f) << 4) | (c >> 2));
            output.push(((c & 0x03) << 6) | d);
        } else {
            match (chunk[2], chunk[3]) {
                (b'=', b'=') => {
                    output.push((a << 2) | (b >> 4));
                }
                (c, b'=') => {
                    let c = base64_value(c)?;
                    output.push((a << 2) | (b >> 4));
                    output.push(((b & 0x0f) << 4) | (c >> 2));
                }
                (c, d) => {
                    let c = base64_value(c)?;
                    let d = base64_value(d)?;
                    output.push((a << 2) | (b >> 4));
                    output.push(((b & 0x0f) << 4) | (c >> 2));
                    output.push(((c & 0x03) << 6) | d);
                }
            }
        }
    }
    Some(output)
}

fn base64_value(byte: u8) -> Option<u8> {
    match byte {
        b'A'..=b'Z' => Some(byte - b'A'),
        b'a'..=b'z' => Some(byte - b'a' + 26),
        b'0'..=b'9' => Some(byte - b'0' + 52),
        b'+' => Some(62),
        b'/' => Some(63),
        _ => None,
    }
}
