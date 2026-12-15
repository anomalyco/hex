//! Still-image output scale. OCR and recordings always use their own source.

use capture_core::Image;

/// Average one point's worth of source pixels, weighting colors by coverage
/// so a window's transparent corners don't get dark fringes. Include partial
/// blocks at the edges of odd-sized selections.
pub(super) fn output(image: Image, density: f64, one_x: bool) -> anyhow::Result<(Image, f64)> {
    if !one_x || density <= 1.0 {
        return Ok((image, density));
    }
    let step = density.round().clamp(1.0, 4.0) as usize;
    let w = image.width as usize;
    let h = image.height as usize;
    let (pixels, tail) = image.rgba.as_chunks::<4>();
    anyhow::ensure!(
        w > 0 && h > 0 && tail.is_empty() && pixels.len() == w * h,
        "invalid screenshot"
    );
    let width = w.div_ceil(step);
    let height = h.div_ceil(step);
    let mut rgba = Vec::with_capacity(width * height * 4);
    for y in (0..h).step_by(step) {
        let bottom = (y + step).min(h);
        for x in (0..w).step_by(step) {
            let right = (x + step).min(w);
            let count = ((bottom - y) * (right - x)) as u32;
            let mut rgb = [0u32; 3];
            let mut alpha = 0;
            for row in y..bottom {
                for pixel in &pixels[row * w + x..row * w + right] {
                    let a = u32::from(pixel[3]);
                    alpha += a;
                    for c in 0..3 {
                        rgb[c] += u32::from(pixel[c]) * a;
                    }
                }
            }
            rgba.extend(rgb.map(|value| ((value + alpha / 2) / alpha.max(1)) as u8));
            rgba.push(((alpha + count / 2) / count) as u8);
        }
    }
    Ok((
        Image {
            width: width as u32,
            height: height as u32,
            rgba,
        },
        1.0,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retina_output_keeps_native_pixels_by_default_and_preserves_translucent_edges_at_one_x() {
        let image = Image {
            width: 3,
            height: 2,
            rgba: [
                [255, 0, 0, 255],
                [0, 0, 0, 0],
                [10, 40, 80, 255],
                [0, 0, 0, 0],
                [0, 0, 0, 0],
                [20, 60, 90, 255],
            ]
            .concat(),
        };
        assert_eq!(
            output(image.clone(), 2.0, false).unwrap(),
            (image.clone(), 2.0)
        );
        assert_eq!(
            output(image.clone(), 1.0, true).unwrap(),
            (image.clone(), 1.0)
        );
        let (small, density) = output(image, 2.0, true).unwrap();
        assert_eq!((small.width, small.height, density), (2, 1, 1.0));
        assert_eq!(small.rgba, [255, 0, 0, 64, 15, 50, 85, 255]);
    }
}
