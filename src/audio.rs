//! The microphone Hex captures from: the inputs Settings offers, the one
//! stream it keeps open and reopens, and the routes that say when the OS's
//! devices changed.

pub(crate) mod airpods_stereo;
mod backup;
#[cfg(target_os = "macos")]
pub(crate) mod browser_media;
mod call_input;
pub(crate) mod capture_marker;
#[cfg(target_os = "windows")]
mod default_endpoint;
mod devices;
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub(crate) mod direct_capture;
mod downmix;
pub(crate) mod effect_holds;
mod fixture;
#[cfg_attr(any(target_os = "linux", target_os = "windows"), allow(dead_code))]
pub(crate) mod hex_microphone;
pub(crate) mod idle_sleep;
mod input_format;
pub(crate) mod input_level;
pub(crate) mod instant;
mod interruption;
#[cfg(target_os = "macos")]
mod lid;
pub(crate) mod linger;
#[cfg(any(target_os = "windows", test))]
mod mix_format;
mod open;
pub(crate) mod output_ducking;
pub(crate) mod output_route;
mod overloads;
#[cfg(target_os = "macos")]
pub(crate) mod recording_environment;
mod recovering;
mod recovery;
mod routes;
#[cfg_attr(target_os = "macos", allow(dead_code))]
pub(crate) mod silent_stream;
mod stream;
#[cfg(any(target_os = "macos", test))]
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
mod stream_clock;
pub(crate) mod system_idle;
mod transport;
#[cfg_attr(any(target_os = "linux", target_os = "windows"), allow(dead_code))]
pub(crate) mod voice_filter;
#[cfg(target_os = "macos")]
mod voice_processing;
#[cfg(target_os = "windows")]
mod wasapi_capture;

use std::time::Duration;

#[cfg(target_os = "macos")]
pub(crate) use backup::take_stand_in as take_backup_stand_in;
#[cfg(any(target_os = "linux", target_os = "windows"))]
pub use devices::input_device_names;
pub use devices::{InputDevices, input_devices};
/// A dictation press kept across a microphone reopen (the Linux and Windows
/// listeners read it; macOS has no such reopen).
#[cfg(any(target_os = "linux", target_os = "windows"))]
pub(crate) use interruption::capture_idle;
#[cfg(target_os = "macos")]
pub(crate) use open::bluetooth_idle_device;
#[cfg(target_os = "macos")]
pub use open::open_dictation_input;
pub use open::open_meeting_input;
#[cfg(target_os = "macos")]
pub use open::open_named_input;
pub(crate) use open::{LID_CLOSED_ERROR, NO_MICROPHONE_ERROR};
pub use recovering::{RecoveringAudioInput, RecoveringAudioInputEvent};
#[cfg(target_os = "macos")]
pub use routes::notify_audio_service_restarted;
#[cfg_attr(not(target_os = "linux"), allow(unused_imports))]
pub(crate) use routes::notify_input_listing_changed;
#[cfg_attr(not(target_os = "linux"), allow(unused_imports))]
pub(crate) use routes::notify_input_route_changed;
pub use routes::{
    audio_service_restart_generation, input_listing_generation, input_route_generation,
    output_route_generation, set_avoid_bluetooth_microphone,
};

#[cfg(target_os = "windows")]
pub(crate) fn watching_endpoints() -> bool {
    default_endpoint::watching()
}
pub(crate) use stream::STREAM_STALL_TIMEOUT;
#[cfg(target_os = "linux")]
pub(crate) use stream::StreamError;
pub use stream::{AudioInput, AudioInputEvent, Opened, Selection};
#[cfg(all(test, target_os = "macos"))]
pub(crate) use transport::Transport;

pub use instant::{CaptureInstant, duration_for_frames};

/// The outputs the tone and playback paths try on Windows, best first: the
/// default endpoint's listed device, then every other listed output. Never
/// cpal's default handle, whose monitor leaves thread-pool threads STA
/// (`default_endpoint`).
#[cfg(target_os = "windows")]
pub(crate) fn default_output_candidates() -> Vec<cpal::Device> {
    use cpal::traits::{DeviceTrait, HostTrait};

    let host = cpal::default_host();
    let mut devices = Vec::new();
    if let Some(device) = default_endpoint::default_output(&host) {
        devices.push(device);
    }
    let Ok(listed) = host.output_devices() else {
        return devices;
    };
    for device in listed {
        let id = device.id().ok().map(|id| id.id().to_owned());
        let duplicate = id.as_deref().is_some_and(|id| {
            devices
                .iter()
                .any(|chosen| chosen.id().is_ok_and(|chosen| chosen.id() == id))
        });
        if !duplicate {
            devices.push(device);
        }
    }
    devices
}

fn env_disables_audio_output(value: Option<&std::ffi::OsStr>) -> bool {
    let Some(value) = value else {
        return false;
    };
    !value.is_empty()
        && !value
            .to_str()
            .is_some_and(|text| text == "0" || text.eq_ignore_ascii_case("false"))
}

/// Whether live speaker output is disabled (`#[cfg(test)]` or `HEX_NO_AUDIO`).
pub(crate) fn audio_output_disabled() -> bool {
    cfg!(test) || env_disables_audio_output(std::env::var_os("HEX_NO_AUDIO").as_deref())
}

/// Opens the system default output as a rodio sink. Windows tries the
/// endpoint's listed device and then every other listed output, never cpal's
/// default handle, whose monitor leaves thread-pool threads STA; every other
/// OS asks the default device for its own buffer size before rodio's default
/// handle and fallback.
///
/// Rodio's default handle always asks for a fixed 50 ms buffer rounded to a
/// power of two (2048 frames at 44.1 kHz). A device with a smaller supported
/// range, such as a Bluetooth headset that takes 14..=1024 frames, rejects
/// that configuration and the handle cannot fall back. The device's own
/// default buffer size is always within its range.
pub(crate) fn open_default_output_sink()
-> std::result::Result<rodio::MixerDeviceSink, rodio::DeviceSinkError> {
    if audio_output_disabled() {
        return Err(rodio::DeviceSinkError::NoDevice);
    }
    #[cfg(target_os = "windows")]
    {
        let mut last_error = None;
        for device in default_output_candidates() {
            match rodio::DeviceSinkBuilder::from_device(device)
                .and_then(|builder| builder.open_stream())
            {
                Ok(sink) => return Ok(sink),
                Err(error) => last_error = Some(error),
            }
        }
        Err(last_error.unwrap_or(rodio::DeviceSinkError::NoDevice))
    }
    #[cfg(not(target_os = "windows"))]
    {
        rodio::DeviceSinkBuilder::from_default_device()
            .and_then(|builder| {
                builder
                    .with_buffer_size(cpal::BufferSize::Default)
                    .open_sink_or_fallback()
            })
            .or_else(|_| rodio::DeviceSinkBuilder::open_default_sink())
    }
}

/// Whether `HEX_AUDIO_FIXTURE` names a WAV file that stands in for every
/// microphone (benchmarks and tests; see `audio/fixture.rs`).
pub fn uses_fixture() -> bool {
    fixture::path().is_some()
}

/// How long ago a microphone stream last reported an overload it continued
/// through, for diagnosing captures.
pub fn since_last_stream_glitch() -> Option<Duration> {
    overloads::since_last()
}

#[cfg(test)]
mod tests {
    use std::ffi::OsStr;

    use super::*;

    #[test]
    fn audio_output_is_disabled_in_tests_and_honors_hex_no_audio_values() {
        assert!(audio_output_disabled());
        assert!(matches!(
            open_default_output_sink(),
            Err(rodio::DeviceSinkError::NoDevice)
        ));

        assert!(!env_disables_audio_output(None));
        assert!(!env_disables_audio_output(Some(OsStr::new(""))));
        assert!(!env_disables_audio_output(Some(OsStr::new("0"))));
        assert!(!env_disables_audio_output(Some(OsStr::new("false"))));
        assert!(!env_disables_audio_output(Some(OsStr::new("FALSE"))));
        assert!(env_disables_audio_output(Some(OsStr::new("1"))));
        assert!(env_disables_audio_output(Some(OsStr::new("true"))));
        assert!(env_disables_audio_output(Some(OsStr::new("yes"))));
    }
}
