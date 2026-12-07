//! How long a bundled sound stays loud enough to reach the microphone.

use std::time::Duration;

/// Below this peak (in the file, before the volume and the trip from speaker
/// to microphone lower it further) a tone can't pass for speech.
const AUDIBLE_PEAK_DB: f32 = -40.0;

/// Where `sound` last peaks above [`AUDIBLE_PEAK_DB`], to the next 10 ms.
pub(super) fn length(sound: &[u8]) -> Duration {
    let Ok(mut reader) = hound::WavReader::new(std::io::Cursor::new(sound)) else {
        return Duration::from_millis(450);
    };
    let spec = reader.spec();
    let channels = usize::from(spec.channels.max(1));
    let samples: Vec<f32> = match spec.sample_format {
        hound::SampleFormat::Float => reader.samples::<f32>().filter_map(Result::ok).collect(),
        hound::SampleFormat::Int => {
            let scale = (1_u64 << (spec.bits_per_sample.max(1) - 1)) as f32;
            reader
                .samples::<i32>()
                .filter_map(Result::ok)
                .map(|sample| sample as f32 / scale)
                .collect()
        }
    };
    let threshold = 10_f32.powf(AUDIBLE_PEAK_DB / 20.0);
    let window = (spec.sample_rate as usize / 100).max(1) * channels;
    let windows = samples
        .chunks(window)
        .rposition(|chunk| chunk.iter().any(|sample| sample.abs() > threshold))
        .map_or(0, |index| index + 1);
    Duration::from_millis(windows as u64 * 10)
}
