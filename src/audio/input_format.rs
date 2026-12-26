//! Which format a microphone stream opens in: the device's default, else,
//! when the driver refuses it or cannot report one, the other formats the
//! device lists (and Windows' own WASAPI paths). A silence-triggered open
//! makes the device renegotiate its sample rate first.

use std::sync::mpsc::{self, Receiver};

use color_eyre::eyre::{Report, Result, WrapErr, eyre};
use cpal::traits::{DeviceTrait, StreamTrait};
use cpal::{
    BufferSize, Device, SampleFormat, Stream, StreamConfig, SupportedBufferSize,
    SupportedStreamConfig, SupportedStreamConfigRange,
};

use super::CaptureInstant;
use super::stream::{StreamError, StreamErrorReporter, build_stream};

/// A running microphone stream; dropping it stops capture.
pub(super) enum InputStream {
    Cpal {
        _stream: Stream,
    },
    #[cfg(target_os = "windows")]
    Wasapi {
        _capture: super::wasapi_capture::WasapiCapture,
    },
    #[cfg(target_os = "macos")]
    VoiceProcessing {
        _stream: super::voice_processing::VoiceProcessingStream,
    },
    #[cfg(target_os = "linux")]
    Doap {
        _stream: crate::linux::airpods::AirPodsDoapStream,
    },
}

impl InputStream {
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    pub(super) const fn has_hardware_pre_roll(&self) -> bool {
        #[cfg(target_os = "linux")]
        {
            matches!(self, Self::Doap { .. })
        }
        #[cfg(not(target_os = "linux"))]
        {
            false
        }
    }
}

/// A started microphone stream and the channels its callback feeds.
pub(super) struct StartedStream {
    pub stream: InputStream,
    pub chunks: Receiver<(Vec<f32>, CaptureInstant)>,
    pub stream_errors: Receiver<StreamError>,
    pub hex_microphone: crate::audio::hex_microphone::CaptureFeedSwitch,
    pub sample_rate: u32,
}

/// The default-format failure last warned about, by device and error.
static FORMAT_WARNING: RepeatWarning = RepeatWarning::new();

/// The refusals of the last open that failed, by device and refusals.
static OPEN_WARNING: RepeatWarning = RepeatWarning::new();

/// One format or buffer an open attempt refused, logged once the attempt
/// ends.
struct Refusal {
    message: &'static str,
    error: String,
    buffer: Option<BufferSize>,
}

/// The refusals of one open attempt. A microphone that stays unavailable is
/// retried every few seconds and refuses the same ~40 formats each time, so
/// an attempt that fails exactly like the last one logs them at debug rather
/// than warning on every retry (#4447).
#[derive(Default)]
struct Refusals(Vec<Refusal>);

impl Refusals {
    fn push(&mut self, message: &'static str, error: String, buffer: Option<BufferSize>) {
        self.0.push(Refusal {
            message,
            error,
            buffer,
        });
    }

    /// Everything refused, as one string to compare with the last attempt.
    fn signature(&self) -> String {
        self.0
            .iter()
            .map(|refusal| format!("{}|{}|{:?}", refusal.message, refusal.error, refusal.buffer))
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// Logs the refusals of an open that succeeded: they warn, and the next
    /// failure warns again.
    fn opened(self, device: &str) {
        OPEN_WARNING.clear(device);
        self.log(device, true);
    }

    /// Logs the refusals of an open that failed: they warn unless the last
    /// failed open on `device` refused the same way.
    fn failed(self, device: &str) {
        let warn = OPEN_WARNING.first(device, &self.signature());
        self.log(device, warn);
    }

    fn log(self, device: &str, warn: bool) {
        for Refusal {
            message,
            error,
            buffer,
        } in self.0
        {
            match (warn, buffer) {
                (true, Some(buffer)) => {
                    tracing::warn!(error = %error, device = %device, buffer = ?buffer, "{message}")
                }
                (true, None) => tracing::warn!(error = %error, device = %device, "{message}"),
                (false, Some(buffer)) => {
                    tracing::debug!(error = %error, device = %device, buffer = ?buffer, "{message}")
                }
                (false, None) => tracing::debug!(error = %error, device = %device, "{message}"),
            }
        }
    }
}

/// Remembers the failure last warned about, so a device that keeps failing
/// the same way warns once; a different device or error warns again.
struct RepeatWarning(std::sync::Mutex<Option<(String, String)>>);

impl RepeatWarning {
    const fn new() -> Self {
        Self(std::sync::Mutex::new(None))
    }

    /// Whether this failure is new, remembering it.
    fn first(&self, device: &str, error: &str) -> bool {
        let mut last = self.0.lock().unwrap_or_else(|error| error.into_inner());
        let key = (device.to_owned(), error.to_owned());
        if last.as_ref() == Some(&key) {
            return false;
        }
        *last = Some(key);
        true
    }

    /// Forgets the failure once the device reports its format again.
    fn clear(&self, device: &str) {
        let mut last = self.0.lock().unwrap_or_else(|error| error.into_inner());
        if last.as_ref().is_some_and(|(warned, _)| warned == device) {
            *last = None;
        }
    }
}

/// The most formats tried after a device refuses its default one.
const MAX_ALTERNATIVE_INPUT_CONFIGS: usize = 12;

/// Starts a stream in the device's default format. Some drivers (Intel
/// Smart Sound on Windows, #988) refuse a stream in the format they report
/// as their default, so the other formats they list are tried before
/// failing with the default's error.
///
/// A device that will not report a default format at all is no reason to
/// stop (#1845: Windows' default-input handle activates through
/// `ActivateAudioInterfaceAsync` rather than the endpoint itself, and some
/// drivers refuse that while the same microphone by name opens). The direct
/// WASAPI paths and the formats the device lists are still tried, and the
/// read failure is kept, with the driver's reason, for the message if every
/// one of them refuses.
///
/// `renegotiate_rate` marks a silence recovery's open: the device's clock can
/// be stuck, so its rate changes before the real stream opens (#1575).
pub(super) fn start_stream_with_fallback(
    device: &Device,
    device_name: &str,
    default_name: Option<String>,
    renegotiate_rate: bool,
) -> Result<StartedStream> {
    let mut configuration_error: Option<Report> = None;
    let mut refusals = Refusals::default();
    let supported = match device.default_input_config() {
        Ok(supported) => {
            FORMAT_WARNING.clear(device_name);
            Some(supported)
        }
        Err(error) => {
            let message = format!("{error:#}");
            // A saved microphone something else holds is looked at again and
            // again; the same failure warns once, then logs at debug (#3559).
            if FORMAT_WARNING.first(device_name, &message) {
                tracing::warn!(
                    error = %message,
                    kind = ?error.kind(),
                    device = %device_name,
                    "could not read the microphone's default format; trying the others it lists"
                );
            } else {
                tracing::debug!(
                    error = %message,
                    device = %device_name,
                    "could not read the microphone's default format again"
                );
            }
            configuration_error = Some(eyre!(
                "could not read the input device configuration: {error:#}"
            ));
            None
        }
    };
    // A device a call app let go can stay on a clock that delivers only zeros
    // until its rate changes. A throwaway stream at another rate makes the
    // driver renegotiate; the real stream opens in the format remembered
    // before it, which sets the device back.
    #[cfg(target_os = "macos")]
    if renegotiate_rate && let Some(supported) = &supported {
        renegotiate_sample_rate(device, device_name, supported);
    }
    #[cfg(not(target_os = "macos"))]
    let _ = renegotiate_rate;
    // A Windows device can open cpal's stream in its default format and
    // deliver only zeros while its mix format captures (#3228). One whose
    // dictation came back silent through cpal opens through Hex's direct
    // WASAPI path first, since reopening cpal's stream as it was would only
    // bring the zeros back.
    #[cfg(target_os = "windows")]
    let mut wasapi_error = None;
    #[cfg(target_os = "windows")]
    if super::direct_capture::prefers_direct(device_name) {
        match super::wasapi_capture::start(device, device_name) {
            Ok(started) => {
                OPEN_WARNING.clear(device_name);
                tracing::info!(
                    device = %device_name,
                    "opened the microphone through direct wasapi after digital silence"
                );
                return Ok(started);
            }
            Err(error) => {
                tracing::warn!(
                    error = format!("{error:#}"),
                    device = %device_name,
                    "the silent microphone refused every direct wasapi path; using its formats"
                );
                wasapi_error = Some(error);
            }
        }
    }
    // ALSA's default period, PipeWire's included, can be large: about a
    // second of audio per chunk put speech from before the press into the
    // pre-roll (#1309). Ask for about 20 ms first.
    #[cfg(target_os = "linux")]
    if let Some(supported) = &supported
        && let Some(&period) =
            fixed_buffer_sizes(supported.sample_rate(), supported.buffer_size()).first()
    {
        match start_stream(device, supported, period, default_name.clone()) {
            Ok(started) => {
                refusals.opened(device_name);
                return Ok(started);
            }
            Err(error) => refusals.push(
                "the microphone refused a short period; using its default",
                format!("{error:#}"),
                Some(period),
            ),
        }
    }
    // WASAPI's default shared-mode buffer is about one device period
    // (~20 ms). A microphone whose packets arrive in bursts, like Remote
    // Desktop's Remote Audio, overflows it and drops 2-4% of the audio
    // (#4500). A longer buffer only adds headroom: the callback still runs
    // every device period, so chunks arrive as soon as before. A driver that
    // refuses it opens with the default below.
    #[cfg(target_os = "windows")]
    if let Some(supported) = &supported {
        let buffer = headroom_buffer(supported.sample_rate());
        match start_stream(device, supported, buffer, default_name.clone()) {
            Ok(started) => {
                refusals.opened(device_name);
                return Ok(started);
            }
            Err(error) => refusals.push(
                "the microphone refused a longer buffer; using its default",
                format!("{error:#}"),
                Some(buffer),
            ),
        }
    }
    let mut error = None;
    if let Some(supported) = &supported {
        match start_stream(device, supported, BufferSize::Default, default_name.clone()) {
            Ok(started) => {
                refusals.opened(device_name);
                return Ok(started);
            }
            Err(failure) => {
                refusals.push(
                    "the microphone refused its default format; trying the others it lists",
                    format!("{failure:#}"),
                    None,
                );
                error = Some(failure);
            }
        }
    }
    // Intel Smart Sound refused every stream cpal built, at any format and
    // buffer, so Hex tries its own WASAPI paths next (#988).
    #[cfg(target_os = "windows")]
    if wasapi_error.is_none() {
        match super::wasapi_capture::start(device, device_name) {
            Ok(started) => {
                refusals.opened(device_name);
                return Ok(started);
            }
            Err(error) => {
                tracing::warn!(
                    error = format!("{error:#}"),
                    device = %device_name,
                    cpal_thread_apartment = %super::wasapi_capture::apartment(),
                    "the microphone refused every direct wasapi path; trying the formats it lists"
                );
                wasapi_error = Some(error);
            }
        }
    }
    // Some drivers refuse every format with the backend's default buffer
    // (Intel Smart Sound answered E_INVALIDARG for each, #988) yet accept
    // the same format with an explicit buffer duration, so each format is
    // tried with explicit buffers too.
    let mut candidates = Vec::new();
    if let Some(supported) = &supported {
        candidates.extend(
            fixed_buffer_sizes(supported.sample_rate(), supported.buffer_size())
                .into_iter()
                .map(|buffer| (*supported, buffer)),
        );
    }
    for candidate in alternative_input_configs(device, supported.as_ref(), &mut refusals) {
        candidates.push((candidate, BufferSize::Default));
        for fixed in fixed_buffer_sizes(candidate.sample_rate(), candidate.buffer_size()) {
            candidates.push((candidate, fixed));
        }
    }
    for (candidate, buffer_size) in candidates {
        match start_stream(device, &candidate, buffer_size, default_name.clone()) {
            Ok(started) => {
                refusals.opened(device_name);
                tracing::info!(
                    device = %device_name,
                    format = %describe_config(&candidate),
                    buffer = ?buffer_size,
                    "opened the microphone in another format"
                );
                return Ok(started);
            }
            Err(error) => refusals.push(
                "the microphone refused another format",
                format!("{error:#}"),
                Some(buffer_size),
            ),
        }
    }
    refusals.failed(device_name);
    let error = error
        .or(configuration_error)
        .unwrap_or_else(|| eyre!("the microphone lists no format it will open"));
    // The direct WASAPI attempt is the most specific path Hex tries, so name
    // its failure in the surfaced error instead of leaving it in the log alone.
    #[cfg(target_os = "windows")]
    if let Some(wasapi_error) = wasapi_error {
        return Err(error.wrap_err(format!(
            "the microphone's direct wasapi path also refused it: {wasapi_error:#}"
        )));
    }
    Err(error)
}

/// Starts a stream through Apple's voice processing on the device with
/// `uid` (Labs › Voice isolation). The engine sets the device itself from
/// that UID, so cpal's handle only supplies it; `device_name` names the open
/// in the log.
#[cfg(target_os = "macos")]
pub(super) fn start_voice_processing(uid: &str, device_name: &str) -> Result<StartedStream> {
    let started = super::voice_processing::start(uid)?;
    tracing::info!(
        device = %device_name,
        sample_rate = started.sample_rate,
        channels = started.channels,
        "opened the microphone through voice processing"
    );
    Ok(StartedStream {
        stream: InputStream::VoiceProcessing {
            _stream: started.stream,
        },
        chunks: started.chunks,
        stream_errors: started.stream_errors,
        hex_microphone: started.hex_microphone,
        sample_rate: started.sample_rate,
    })
}

/// Explicit buffers to try at `rate`: about 20 ms within the range the
/// device reports, then 20 ms and 100 ms as they are. The reported range
/// can top out at the device's short default period, which the Intel Smart
/// Sound driver refuses in shared mode while it takes 20 ms or more (#988).
fn fixed_buffer_sizes(rate: u32, reported: &SupportedBufferSize) -> Vec<BufferSize> {
    let twenty_ms = (rate / 50).max(1);
    let clamped = match *reported {
        SupportedBufferSize::Range { min, max } if min <= max => twenty_ms.clamp(min, max),
        _ => twenty_ms,
    };
    let mut sizes = Vec::with_capacity(3);
    for frames in [clamped, twenty_ms, (rate / 10).max(1)] {
        let size = BufferSize::Fixed(frames);
        if !sizes.contains(&size) {
            sizes.push(size);
        }
    }
    sizes
}

/// The buffer a Windows microphone opens with first: 200 ms at `rate`,
/// enough to ride out Remote Audio's bursts with no lost audio (#4500).
#[cfg(target_os = "windows")]
fn headroom_buffer(rate: u32) -> BufferSize {
    BufferSize::Fixed((rate / 5).max(1))
}

fn is_supported_sample_format(format: SampleFormat) -> bool {
    matches!(
        format,
        SampleFormat::F32 | SampleFormat::I16 | SampleFormat::U16 | SampleFormat::I32
    )
}

/// Channels, rate, and sample format, for logs and errors.
fn describe_config(config: &SupportedStreamConfig) -> String {
    format!(
        "{} channels, {} Hz, {:?}",
        config.channels(),
        config.sample_rate(),
        config.sample_format()
    )
}

/// The other formats `device` lists, at the default rate where it allows
/// it, without `default` and duplicates. A failure to list them joins the
/// attempt's `refusals`.
fn alternative_input_configs(
    device: &Device,
    default: Option<&SupportedStreamConfig>,
    refusals: &mut Refusals,
) -> Vec<SupportedStreamConfig> {
    let ranges = match device.supported_input_configs() {
        Ok(ranges) => ranges,
        Err(error) => {
            refusals.push(
                "could not list the microphone's formats",
                format!("{error:#}"),
                None,
            );
            return Vec::new();
        }
    };
    alternative_configs(ranges, default)
}

/// The other formats `ranges` list, at `default`'s rate where they allow it,
/// else the range's own standard rate, without `default` and duplicates.
fn alternative_configs(
    ranges: impl Iterator<Item = SupportedStreamConfigRange>,
    default: Option<&SupportedStreamConfig>,
) -> Vec<SupportedStreamConfig> {
    let mut candidates: Vec<SupportedStreamConfig> = Vec::new();
    for range in ranges {
        if !is_supported_sample_format(range.sample_format()) {
            continue;
        }
        let (min, max) = (range.min_sample_rate(), range.max_sample_rate());
        if min > max {
            continue;
        }
        let candidate = match default {
            Some(default) => range.with_sample_rate(default.sample_rate().max(min).min(max)),
            // Nothing to match: 48 kHz, else 44.1 kHz, else the range's top.
            None => range
                .try_with_standard_sample_rate()
                .unwrap_or_else(|| range.with_max_sample_rate()),
        };
        let same = |other: &SupportedStreamConfig| {
            other.channels() == candidate.channels()
                && other.sample_rate() == candidate.sample_rate()
                && other.sample_format() == candidate.sample_format()
        };
        if default.is_some_and(same) || candidates.iter().any(same) {
            continue;
        }
        candidates.push(candidate);
        if candidates.len() >= MAX_ALTERNATIVE_INPUT_CONFIGS {
            break;
        }
    }
    candidates
}

/// Opens and starts a stream on `device` in `supported`'s format. The error
/// names the format the device refused.
fn start_stream(
    device: &Device,
    supported: &SupportedStreamConfig,
    buffer_size: BufferSize,
    default_name: Option<String>,
) -> Result<StartedStream> {
    let sample_format = supported.sample_format();
    let mut config: StreamConfig = (*supported).into();
    config.buffer_size = buffer_size;
    let sample_rate = config.sample_rate;
    let channels = usize::from(config.channels);
    let (sender, chunks) = mpsc::channel();
    let (error_sender, stream_errors) = mpsc::sync_channel(1);
    let reporter = StreamErrorReporter {
        sender: error_sender,
        default_name,
    };
    let (feed, hex_microphone) = crate::audio::hex_microphone::capture_feed(sample_rate);
    let stream = match sample_format {
        SampleFormat::F32 => build_stream(
            device,
            &config,
            channels,
            sender,
            reporter,
            feed,
            |sample: f32| sample,
        ),
        SampleFormat::I16 => build_stream(
            device,
            &config,
            channels,
            sender,
            reporter,
            feed,
            |sample: i16| sample as f32 / i16::MAX as f32,
        ),
        SampleFormat::U16 => build_stream(
            device,
            &config,
            channels,
            sender,
            reporter,
            feed,
            |sample: u16| sample as f32 / 32768.0 - 1.0,
        ),
        SampleFormat::I32 => build_stream(
            device,
            &config,
            channels,
            sender,
            reporter,
            feed,
            |sample: i32| sample as f32 / i32::MAX as f32,
        ),
        format => Err(eyre!("unsupported microphone sample format: {format:?}")),
    }
    .and_then(|stream| {
        stream
            .play()
            .wrap_err("could not start microphone capture")?;
        Ok(stream)
    })
    // One message, so a log line or status that shows only the outer error
    // still names the refused format and the driver's reason.
    .map_err(|error| {
        eyre!(
            "could not open the microphone ({}): {error:#}",
            describe_config(supported)
        )
    })?;
    Ok(StartedStream {
        stream: InputStream::Cpal { _stream: stream },
        chunks,
        stream_errors,
        hex_microphone,
        sample_rate,
    })
}

/// Opens and immediately stops a stream at another sample rate, so the device
/// renegotiates its clock before the real stream opens. A failure only logs:
/// the real open carries on as it is.
#[cfg(target_os = "macos")]
fn renegotiate_sample_rate(device: &Device, device_name: &str, supported: &SupportedStreamConfig) {
    let from_rate = supported.sample_rate();
    let Some(via_rate) = other_sample_rate(device, from_rate) else {
        tracing::debug!(
            device = %device_name,
            from_rate,
            "the microphone lists no other sample rate to renegotiate"
        );
        return;
    };
    let throwaway = SupportedStreamConfig::new(
        supported.channels(),
        via_rate,
        *supported.buffer_size(),
        supported.sample_format(),
    );
    match start_stream(device, &throwaway, BufferSize::Default, None) {
        Ok(started) => {
            drop(started);
            tracing::info!(
                device = %device_name,
                from_rate,
                via_rate,
                "renegotiated the microphone's sample rate after digital silence"
            );
        }
        Err(error) => tracing::warn!(
            error = format!("{error:#}"),
            device = %device_name,
            via_rate,
            "could not renegotiate the microphone's sample rate; opening it as it is"
        ),
    }
}

/// A sample rate `device` lists other than `current`: 44.1 kHz before 48 kHz
/// for a 48 kHz device and the reverse otherwise, then the bounds of the
/// formats it lists.
#[cfg(target_os = "macos")]
fn other_sample_rate(device: &Device, current: u32) -> Option<u32> {
    let ranges = match device.supported_input_configs() {
        Ok(ranges) => ranges.collect::<Vec<_>>(),
        Err(error) => {
            tracing::warn!(
                error = format!("{error:#}"),
                "could not list the microphone's formats"
            );
            return None;
        }
    };
    let listed = |rate: u32| {
        ranges.iter().any(|range| {
            is_supported_sample_format(range.sample_format())
                && range.min_sample_rate() <= rate
                && rate <= range.max_sample_rate()
        })
    };
    let preferred = [
        if current == 48_000 { 44_100 } else { 48_000 },
        44_100,
        48_000,
    ];
    preferred
        .into_iter()
        .chain(
            ranges
                .iter()
                .flat_map(|range| [range.min_sample_rate(), range.max_sample_rate()]),
        )
        .find(|rate| *rate != current && listed(*rate))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_repeated_format_failure_warns_once() {
        let warning = RepeatWarning::new();
        assert!(warning.first("USB Mic", "busy"));
        assert!(!warning.first("USB Mic", "busy"));
        assert!(warning.first("USB Mic", "gone"));
        assert!(warning.first("Other Mic", "gone"));
        warning.clear("Other Mic");
        assert!(warning.first("Other Mic", "gone"));
    }

    #[test]
    fn a_microphone_refusing_the_same_way_again_warns_once() {
        let refusals = |error: &str| {
            let mut refusals = Refusals::default();
            refusals.push("refused", error.to_owned(), Some(BufferSize::Fixed(960)));
            refusals.push("refused", error.to_owned(), None);
            refusals
        };
        let device = "Refusal Test Mic";
        let signature = refusals("gone").signature();
        assert!(OPEN_WARNING.first(device, &signature));
        assert!(!OPEN_WARNING.first(device, &refusals("gone").signature()));
        assert!(OPEN_WARNING.first(device, &refusals("busy").signature()));
        refusals("gone").opened(device);
        assert!(OPEN_WARNING.first(device, &signature));
    }

    #[test]
    fn fixed_buffers_go_past_a_short_reported_range() {
        // A range that tops out at a 10 ms period still gets 20 ms and 100 ms.
        let reported = SupportedBufferSize::Range { min: 144, max: 480 };
        assert_eq!(
            fixed_buffer_sizes(48_000, &reported),
            vec![
                BufferSize::Fixed(480),
                BufferSize::Fixed(960),
                BufferSize::Fixed(4_800),
            ]
        );
        assert_eq!(
            fixed_buffer_sizes(48_000, &SupportedBufferSize::Unknown),
            vec![BufferSize::Fixed(960), BufferSize::Fixed(4_800)]
        );
    }

    /// A listed format range as WASAPI reports one: 2 channels, a short
    /// period, and the given format and rates.
    fn range(format: SampleFormat, min: u32, max: u32) -> SupportedStreamConfigRange {
        SupportedStreamConfigRange::new(
            2,
            min,
            max,
            SupportedBufferSize::Range { min: 144, max: 480 },
            format,
        )
    }

    fn config(format: SampleFormat, rate: u32) -> SupportedStreamConfig {
        SupportedStreamConfig::new(
            2,
            rate,
            SupportedBufferSize::Range { min: 144, max: 480 },
            format,
        )
    }

    #[test]
    fn a_device_without_a_default_format_still_offers_the_formats_it_lists() {
        // #1845: a device whose default format cannot be read still opens in
        // one of the formats it lists, each at a rate it allows.
        let formats = vec![
            range(SampleFormat::F32, 44_100, 48_000),
            range(SampleFormat::I16, 48_000, 48_000),
            // Neither standard rate fits, so the range keeps its top.
            range(SampleFormat::I32, 8_000, 16_000),
            // Hex cannot decode 64-bit floats, so that range is skipped.
            range(SampleFormat::F64, 48_000, 48_000),
            // The first range again, at the rate it resolved to.
            range(SampleFormat::F32, 48_000, 48_000),
        ];
        assert_eq!(
            alternative_configs(formats.into_iter(), None),
            vec![
                config(SampleFormat::F32, 48_000),
                config(SampleFormat::I16, 48_000),
                config(SampleFormat::I32, 16_000),
            ]
        );
    }

    #[test]
    fn a_default_format_sets_the_rate_the_other_formats_are_tried_at() {
        let formats = vec![
            range(SampleFormat::F32, 44_100, 48_000),
            range(SampleFormat::I16, 44_100, 48_000),
            // A range that does not reach the default's rate keeps its top.
            range(SampleFormat::I32, 8_000, 16_000),
        ];
        let default = config(SampleFormat::F32, 44_100);
        assert_eq!(
            alternative_configs(formats.into_iter(), Some(&default)),
            vec![
                // The default's own format is not offered again.
                config(SampleFormat::I16, 44_100),
                config(SampleFormat::I32, 16_000),
            ]
        );
    }
}
