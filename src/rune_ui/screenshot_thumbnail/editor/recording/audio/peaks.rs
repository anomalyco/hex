//! Background peak extraction. Peaks are absolute full-scale amplitudes in 0..=1, one maximum
//! per uniform bucket covering the whole movie duration, with each source's signed offset applied.

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

use super::PEAK_BUCKETS;
use super::wav::WavCursor;

/// Scans a WAV into `PEAK_BUCKETS` uniform buckets over `[0, duration_us)` on the movie clock.
/// Source frames before the movie or after its end are ignored; quiet buckets stay zero.
pub(super) fn scan_peaks(
    path: &Path,
    offset_ms: i64,
    duration_us: u64,
    stop: &AtomicBool,
) -> Result<Vec<f32>, String> {
    if duration_us == 0 {
        return Ok(Vec::new());
    }
    let mut cursor = WavCursor::open(path)?;
    let info = cursor.info();
    let rate = i128::from(info.sample_rate);
    if rate <= 0 {
        return Err("audio has no sample rate".into());
    }
    let duration = i128::from(duration_us);
    let offset_us = i128::from(offset_ms) * 1000;
    // Sample time is frame * 1_000_000 / rate + offset_us on the movie clock (microseconds).
    let start = ceil_div(-offset_us * rate, 1_000_000)
        .max(0)
        .min(i128::from(info.frames)) as u64;
    let end = ceil_div((duration - offset_us) * rate, 1_000_000)
        .max(0)
        .min(i128::from(info.frames)) as u64;
    let mut peaks = vec![0.0_f32; PEAK_BUCKETS];
    if end <= start {
        return Ok(peaks);
    }
    cursor.seek_frame(start)?;
    let sample_rate = f64::from(info.sample_rate);
    let duration = duration_us as f64;
    let offset_us = offset_ms as f64 * 1000.0;
    let mut frame = start;
    while frame < end {
        if (frame - start) & 0x0fff == 0 && stop.load(Ordering::Acquire) {
            return Err("stopped".into());
        }
        let Some(sample) = cursor.read_frame()? else {
            break;
        };
        let peak = sample[0].abs().max(sample[1].abs());
        if peak.is_finite() && peak > 0.0 {
            let movie_us = frame as f64 * 1_000_000.0 / sample_rate + offset_us;
            let position = movie_us / duration * PEAK_BUCKETS as f64;
            if position >= 0.0 {
                let bucket = (position.floor() as usize).min(PEAK_BUCKETS - 1);
                let normalized = peak.min(1.0);
                if normalized > peaks[bucket] {
                    peaks[bucket] = normalized;
                }
            }
        }
        frame += 1;
    }
    Ok(peaks)
}

fn ceil_div(numerator: i128, denominator: i128) -> i128 {
    if numerator >= 0 {
        (numerator + denominator - 1) / denominator
    } else {
        numerator / denominator
    }
}
