//! Streams WAV frames from the source rate to 48 kHz stereo chunks on the movie clock.

use super::OUTPUT_SAMPLE_RATE;
use super::wav::{WavCursor, WavInfo};
use super::window::{CHUNK_FRAMES, Chunk};

/// Decodes one aligned chunk (`index * CHUNK_FRAMES ..`) for the movie clock. The source's
/// signed `offset_ms` shifts sample zero relative to the movie start; silence is produced before
/// a positive offset or after the source's end.
pub(super) fn decode_chunk(
    cursor: &mut WavCursor,
    info: WavInfo,
    index: i64,
    offset_ms: i64,
) -> Result<Chunk, String> {
    let start = index
        .checked_mul(CHUNK_FRAMES as i64)
        .ok_or_else(|| "audio chunk index overflow".to_owned())?;
    let mut pcm = vec![0.0_f32; CHUNK_FRAMES * 2].into_boxed_slice();
    let source_rate = i128::from(info.sample_rate);
    if source_rate <= 0 {
        return Err("audio has no sample rate".into());
    }
    // 1 ms at 48 kHz is exactly 48 frames.
    let offset_frames = i128::from(offset_ms) * (i128::from(OUTPUT_SAMPLE_RATE) / 1000);
    for local in 0..CHUNK_FRAMES {
        let movie_frame = start + local as i64;
        let relative = i128::from(movie_frame) - offset_frames;
        if relative < 0 {
            continue;
        }
        // Source sample position in Q32.32: relative (48 kHz movie frames) * source_rate / 48000.
        let position_q32 = ((relative * source_rate) << 32) / i128::from(OUTPUT_SAMPLE_RATE);
        let source_index = (position_q32 >> 32) as u64;
        if source_index >= info.frames {
            continue;
        }
        let frac = ((position_q32 & 0xffff_ffff) as f64 / 4_294_967_296.0) as f32;
        let sample = cursor.interpolated(source_index, frac)?;
        let base = local * 2;
        pcm[base] = sample[0];
        pcm[base + 1] = sample[1];
    }
    Ok(Chunk::new(start, pcm))
}
