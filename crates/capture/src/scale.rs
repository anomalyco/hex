//! Bilinear RGBA scaling for one captured frame.
//!
//! Screenshot backends capture at native size and bound the long edge before
//! JPEG encoding; this interpolates with premultiplied alpha so a translucent
//! edge pixel does not bleed its color.

use crate::model::RgbaFrame;

/// Scales `frame` to `width` x `height` with bilinear sampling. A target
/// with a zero side keeps no pixels and returns a transparent frame of that
/// size; callers bound the target before calling.
pub fn resize(frame: &RgbaFrame, width: u32, height: u32) -> RgbaFrame {
    if width == 0 || height == 0 || frame.width == 0 || frame.height == 0 {
        return RgbaFrame::new(
            frame.t_ms,
            width,
            height,
            vec![0; (width as usize) * (height as usize) * 4],
        );
    }
    let source_width = frame.width as usize;
    let source_height = frame.height as usize;
    let target_width = width as usize;
    let target_height = height as usize;
    let last_source_x = f64::from(frame.width - 1);
    let last_source_y = f64::from(frame.height - 1);
    let mut pixels = vec![0; target_width * target_height * 4];
    let pixel = |x: usize, y: usize| -> [f64; 4] {
        let offset = (y * source_width + x) * 4;
        [
            f64::from(frame.rgba[offset]),
            f64::from(frame.rgba[offset + 1]),
            f64::from(frame.rgba[offset + 2]),
            f64::from(frame.rgba[offset + 3]),
        ]
    };
    for target_y in 0..target_height {
        let source_y = ((target_y as f64 + 0.5) * f64::from(frame.height) / target_height as f64
            - 0.5)
            .clamp(0.0, last_source_y);
        let y0 = source_y.floor() as usize;
        let y1 = (y0 + 1).min(source_height - 1);
        let fy = source_y - y0 as f64;
        for target_x in 0..target_width {
            let source_x = ((target_x as f64 + 0.5) * f64::from(frame.width) / target_width as f64
                - 0.5)
                .clamp(0.0, last_source_x);
            let x0 = source_x.floor() as usize;
            let x1 = (x0 + 1).min(source_width - 1);
            let fx = source_x - x0 as f64;
            let weights = [
                (1.0 - fx) * (1.0 - fy),
                fx * (1.0 - fy),
                (1.0 - fx) * fy,
                fx * fy,
            ];
            let samples = [pixel(x0, y0), pixel(x1, y0), pixel(x0, y1), pixel(x1, y1)];
            let alpha = samples
                .iter()
                .zip(weights)
                .map(|(sample, weight)| sample[3] * weight)
                .sum::<f64>();
            let offset = (target_y * target_width + target_x) * 4;
            for channel in 0..3 {
                let premultiplied = samples
                    .iter()
                    .zip(weights)
                    .map(|(sample, weight)| sample[channel] * sample[3] / 255.0 * weight)
                    .sum::<f64>();
                pixels[offset + channel] = if alpha > 0.0 {
                    (premultiplied * 255.0 / alpha).round().clamp(0.0, 255.0) as u8
                } else {
                    0
                };
            }
            pixels[offset + 3] = alpha.round().clamp(0.0, 255.0) as u8;
        }
    }
    RgbaFrame::new(frame.t_ms, width, height, pixels)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn downsamples_opaque_rgba_to_the_average_color() {
        let pixels = vec![
            255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 255, 255, 0, 255,
        ];
        let frame = RgbaFrame::new(0, 2, 2, pixels.clone());
        let scaled = resize(&frame, 1, 1);
        assert_eq!((scaled.width, scaled.height), (1, 1));
        assert_eq!(*scaled.rgba, vec![128, 128, 64, 255]);
        let same = resize(&frame, 2, 2);
        assert_eq!(*same.rgba, pixels);
    }
}
