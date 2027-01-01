//! Synthetic-testable SHM pixel conversion, orientation, scaling, and JPEG.

use wayland_client::protocol::wl_output;
use wayland_client::protocol::wl_shm;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum ShmFormat {
    Argb8888,
    Xrgb8888,
    Abgr8888,
    Xbgr8888,
    Bgr888,
    Rgb888,
}

impl ShmFormat {
    pub(super) fn from_wayland(format: wl_shm::Format) -> Option<Self> {
        match format {
            wl_shm::Format::Argb8888 => Some(Self::Argb8888),
            wl_shm::Format::Xrgb8888 => Some(Self::Xrgb8888),
            wl_shm::Format::Abgr8888 => Some(Self::Abgr8888),
            wl_shm::Format::Xbgr8888 => Some(Self::Xbgr8888),
            wl_shm::Format::Bgr888 => Some(Self::Bgr888),
            wl_shm::Format::Rgb888 => Some(Self::Rgb888),
            _ => None,
        }
    }

    pub(super) fn wayland(self) -> wl_shm::Format {
        match self {
            Self::Argb8888 => wl_shm::Format::Argb8888,
            Self::Xrgb8888 => wl_shm::Format::Xrgb8888,
            Self::Abgr8888 => wl_shm::Format::Abgr8888,
            Self::Xbgr8888 => wl_shm::Format::Xbgr8888,
            Self::Bgr888 => wl_shm::Format::Bgr888,
            Self::Rgb888 => wl_shm::Format::Rgb888,
        }
    }

    /// Prefer opaque, RGB-ordered formats when the compositor offers a choice.
    /// wlroots 0.20 offers a toplevel session exactly one format, its
    /// renderer's preferred read format, which can be packed 24-bit.
    pub(super) fn preference(self) -> u8 {
        match self {
            Self::Xrgb8888 => 0,
            Self::Argb8888 => 1,
            Self::Xbgr8888 => 2,
            Self::Abgr8888 => 3,
            Self::Bgr888 => 4,
            Self::Rgb888 => 5,
        }
    }

    pub(super) fn bytes_per_pixel(self) -> usize {
        match self {
            Self::Argb8888 | Self::Xrgb8888 | Self::Abgr8888 | Self::Xbgr8888 => 4,
            Self::Bgr888 | Self::Rgb888 => 3,
        }
    }

    /// One pixel as exactly `bytes_per_pixel` bytes. 32-bit wl_shm formats
    /// are native-endian packed u32 values; reading the packed value instead of
    /// assuming little-endian byte positions also works on big-endian Linux.
    /// The packed 24-bit formats are little-endian on every host, and their
    /// names list channels from the highest bits down, so the last letter is
    /// the first byte: bgr888 is R, G, B in memory and rgb888 is B, G, R.
    /// Alpha-bearing wl_shm pixels are premultiplied; JPEG is straight-alpha,
    /// so those channels are unpremultiplied exactly once.
    fn rgba(self, pixel: &[u8]) -> [u8; 4] {
        // Only the 32-bit arms read the fourth byte.
        let channel = |shift| {
            ((u32::from_ne_bytes([pixel[0], pixel[1], pixel[2], pixel[3]]) >> shift) & 0xff_u32)
                as u8
        };
        let mut rgba = match self {
            Self::Argb8888 => [channel(16), channel(8), channel(0), channel(24)],
            Self::Xrgb8888 => [channel(16), channel(8), channel(0), 255],
            Self::Abgr8888 => [channel(0), channel(8), channel(16), channel(24)],
            Self::Xbgr8888 => [channel(0), channel(8), channel(16), 255],
            Self::Bgr888 => [pixel[0], pixel[1], pixel[2], 255],
            Self::Rgb888 => [pixel[2], pixel[1], pixel[0], 255],
        };
        if matches!(self, Self::Argb8888 | Self::Abgr8888) {
            let alpha = rgba[3];
            if alpha == 0 {
                return [0, 0, 0, 0];
            }
            if alpha < 255 {
                for channel in &mut rgba[..3] {
                    *channel = ((u32::from(*channel) * 255 + u32::from(alpha) / 2)
                        / u32::from(alpha))
                    .min(255) as u8;
                }
            }
        }
        rgba
    }
}

/// Converts one SHM frame to upright, bounded RGBA for the shared JPEG
/// encoder. No image bytes leave this module except through the returned Vec.
/// An error names the check that failed; it never carries image content.
pub(super) fn rgba(
    bytes: &[u8],
    width: u32,
    height: u32,
    stride: usize,
    format: ShmFormat,
    transform: wl_output::Transform,
    long_edge: u32,
) -> Result<(u32, u32, Vec<u8>), &'static str> {
    if long_edge == 0 {
        return Err("zero long edge");
    }
    let image = rgba_from_shm(bytes, width, height, stride, format, transform)?;
    let (width, height) = fit(image.width, image.height, long_edge)?;
    let image = resize(image, width, height)?;
    let expected = (width as usize)
        .checked_mul(height as usize)
        .and_then(|pixels| pixels.checked_mul(4))
        .ok_or("scaled size overflows")?;
    if image.pixels.len() != expected {
        return Err("scaled length does not match its size");
    }
    Ok((width, height, image.pixels))
}

struct RgbaImage {
    width: u32,
    height: u32,
    pixels: Vec<u8>,
}

fn rgba_from_shm(
    bytes: &[u8],
    width: u32,
    height: u32,
    stride: usize,
    format: ShmFormat,
    transform: wl_output::Transform,
) -> Result<RgbaImage, &'static str> {
    if width == 0 || height == 0 {
        return Err("zero frame size");
    }
    let width_usize = usize::try_from(width).map_err(|_| "width out of range")?;
    let height_usize = usize::try_from(height).map_err(|_| "height out of range")?;
    let bytes_per_pixel = format.bytes_per_pixel();
    let row_bytes = width_usize
        .checked_mul(bytes_per_pixel)
        .ok_or("row bytes overflow")?;
    if stride < row_bytes {
        return Err("stride is below one row");
    }
    let required = stride
        .checked_mul(height_usize - 1)
        .and_then(|prefix| prefix.checked_add(row_bytes))
        .ok_or("frame bytes overflow")?;
    if bytes.len() < required {
        return Err("mapping is shorter than the frame");
    }

    // The event reports what the compositor already applied to the buffer;
    // upright output needs its inverse, not a second application of the same
    // transform.
    let transform = inverse_transform(transform);
    let swaps = matches!(
        transform,
        wl_output::Transform::_90
            | wl_output::Transform::_270
            | wl_output::Transform::Flipped90
            | wl_output::Transform::Flipped270
    );
    let (out_width, out_height) = if swaps {
        (height, width)
    } else {
        (width, height)
    };
    let out_len = (out_width as usize)
        .checked_mul(out_height as usize)
        .and_then(|pixels| pixels.checked_mul(4))
        .ok_or("upright size overflows")?;
    let mut pixels = vec![0; out_len];
    for source_y in 0..height_usize {
        for source_x in 0..width_usize {
            let offset = source_y * stride + source_x * bytes_per_pixel;
            let rgba = format.rgba(&bytes[offset..offset + bytes_per_pixel]);
            let (target_x, target_y) =
                destination(transform, source_x, source_y, width_usize, height_usize);
            let target = (target_y * out_width as usize + target_x) * 4;
            pixels[target..target + 4].copy_from_slice(&rgba);
        }
    }
    Ok(RgbaImage {
        width: out_width,
        height: out_height,
        pixels,
    })
}

/// wlroots' wlr_output_transform_invert swaps unflipped 90 and 270; all
/// flipped transforms are their own inverse (including flipped-90/270).
fn inverse_transform(transform: wl_output::Transform) -> wl_output::Transform {
    match transform {
        wl_output::Transform::_90 => wl_output::Transform::_270,
        wl_output::Transform::_270 => wl_output::Transform::_90,
        _ => transform,
    }
}

/// Apply one transform in wlroots' wlr_box_transform coordinate convention.
fn destination(
    transform: wl_output::Transform,
    x: usize,
    y: usize,
    width: usize,
    height: usize,
) -> (usize, usize) {
    match transform {
        wl_output::Transform::Normal => (x, y),
        wl_output::Transform::_90 => (height - 1 - y, x),
        wl_output::Transform::_180 => (width - 1 - x, height - 1 - y),
        wl_output::Transform::_270 => (y, width - 1 - x),
        wl_output::Transform::Flipped => (width - 1 - x, y),
        wl_output::Transform::Flipped90 => (y, x),
        wl_output::Transform::Flipped180 => (x, height - 1 - y),
        wl_output::Transform::Flipped270 => (height - 1 - y, width - 1 - x),
        _ => (x, y),
    }
}

fn fit(width: u32, height: u32, long_edge: u32) -> Result<(u32, u32), &'static str> {
    super::super::fit::long_edge(width, height, long_edge).ok_or("zero size or long edge")
}

/// Bilinear scaling with premultiplied-alpha interpolation. Captures are never
/// upscaled, and the computed output dimensions are the JPEG dimensions.
fn resize(image: RgbaImage, width: u32, height: u32) -> Result<RgbaImage, &'static str> {
    if (image.width, image.height) == (width, height) {
        return Ok(image);
    }
    if width == 0 || height == 0 || width > image.width || height > image.height {
        return Err("scaled size is zero or larger than the frame");
    }
    let source_width = image.width as usize;
    let source_height = image.height as usize;
    let target_width = width as usize;
    let target_height = height as usize;
    let length = target_width
        .checked_mul(target_height)
        .and_then(|pixels| pixels.checked_mul(4))
        .ok_or("scaled size overflows")?;
    let mut pixels = vec![0; length];
    let pixel = |x: usize, y: usize| -> [f64; 4] {
        let offset = (y * source_width + x) * 4;
        [
            f64::from(image.pixels[offset]),
            f64::from(image.pixels[offset + 1]),
            f64::from(image.pixels[offset + 2]),
            f64::from(image.pixels[offset + 3]),
        ]
    };

    for target_y in 0..target_height {
        let source_y = ((target_y as f64 + 0.5) * f64::from(image.height) / f64::from(height)
            - 0.5)
            .clamp(0.0, f64::from(image.height - 1));
        let y0 = source_y.floor() as usize;
        let y1 = (y0 + 1).min(source_height - 1);
        let fy = source_y - y0 as f64;
        for target_x in 0..target_width {
            let source_x = ((target_x as f64 + 0.5) * f64::from(image.width) / f64::from(width)
                - 0.5)
                .clamp(0.0, f64::from(image.width - 1));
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
    Ok(RgbaImage {
        width,
        height,
        pixels,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn packed_image(values: &[u32], width: u32, height: u32) -> Vec<u8> {
        let stride = width as usize * 4 + 4;
        let mut bytes = vec![0xa5; stride * height as usize];
        for (index, value) in values.iter().enumerate() {
            let x = index % width as usize;
            let y = index / width as usize;
            let offset = y * stride + x * 4;
            bytes[offset..offset + 4].copy_from_slice(&value.to_ne_bytes());
        }
        bytes
    }

    #[test]
    fn formats_stride_and_transform_make_upright_rgba() {
        let width = 2;
        let height = 3;
        let values = [
            0xff22_3344_u32,
            0xff66_7788,
            0xffaa_bbcc,
            0xffee_ff00,
            0xff23_4567,
            0xffab_cdef,
        ];
        let bytes = packed_image(&values, width, height);
        let image = rgba_from_shm(
            &bytes,
            width,
            height,
            12,
            ShmFormat::Argb8888,
            wl_output::Transform::Normal,
        )
        .unwrap();
        assert_eq!((image.width, image.height), (2, 3));
        for y in 0..height as usize {
            for x in 0..width as usize {
                let source = values[y * width as usize + x];
                let expected = ShmFormat::Argb8888.rgba(&source.to_ne_bytes());
                let offset = (y * 2 + x) * 4;
                assert_eq!(&image.pixels[offset..offset + 4], &expected);
            }
        }

        let xrgb = rgba_from_shm(
            &bytes,
            width,
            height,
            12,
            ShmFormat::Xrgb8888,
            wl_output::Transform::Normal,
        )
        .unwrap();
        assert_eq!(&xrgb.pixels[..4], &[0x22, 0x33, 0x44, 255]);
        let abgr = rgba_from_shm(
            &bytes,
            width,
            height,
            12,
            ShmFormat::Abgr8888,
            wl_output::Transform::Normal,
        )
        .unwrap();
        assert_eq!(&abgr.pixels[..4], &[0x44, 0x33, 0x22, 255]);
        let xbgr = rgba_from_shm(
            &bytes,
            width,
            height,
            12,
            ShmFormat::Xbgr8888,
            wl_output::Transform::Normal,
        )
        .unwrap();
        assert_eq!(&xbgr.pixels[..4], &[0x44, 0x33, 0x22, 255]);
        assert_eq!(
            ShmFormat::Argb8888.rgba(&0x8080_4000_u32.to_ne_bytes()),
            [255, 128, 0, 128]
        );
        assert_eq!(ShmFormat::Abgr8888.rgba(&0_u32.to_ne_bytes()), [0, 0, 0, 0]);
        assert!(
            rgba_from_shm(
                &bytes,
                width,
                height,
                7,
                ShmFormat::Argb8888,
                wl_output::Transform::Normal,
            )
            .is_err()
        );
    }

    #[test]
    fn upright_transforms_have_exact_wlroots_orientation() {
        let values: Vec<u32> = (1..=6).map(|id| 0xff00_0000 | id).collect();
        let bytes = packed_image(&values, 2, 3);
        let cases: [(wl_output::Transform, (u32, u32), &[u8]); 8] = [
            (wl_output::Transform::Normal, (2, 3), &[1, 2, 3, 4, 5, 6]),
            (wl_output::Transform::_90, (3, 2), &[2, 4, 6, 1, 3, 5]),
            (wl_output::Transform::_180, (2, 3), &[6, 5, 4, 3, 2, 1]),
            (wl_output::Transform::_270, (3, 2), &[5, 3, 1, 6, 4, 2]),
            (wl_output::Transform::Flipped, (2, 3), &[2, 1, 4, 3, 6, 5]),
            (wl_output::Transform::Flipped90, (3, 2), &[1, 3, 5, 2, 4, 6]),
            (
                wl_output::Transform::Flipped180,
                (2, 3),
                &[5, 6, 3, 4, 1, 2],
            ),
            (
                wl_output::Transform::Flipped270,
                (3, 2),
                &[6, 4, 2, 5, 3, 1],
            ),
        ];
        for (transform, dimensions, expected) in cases {
            let image = rgba_from_shm(&bytes, 2, 3, 12, ShmFormat::Argb8888, transform).unwrap();
            assert_eq!((image.width, image.height), dimensions, "{transform:?}");
            let actual: Vec<u8> = image
                .pixels
                .as_chunks::<4>()
                .0
                .iter()
                .map(|pixel| pixel[2])
                .collect();
            assert_eq!(actual, expected, "{transform:?}");
        }
    }

    #[test]
    fn packed_24_bit_rows_become_opaque_rgba() {
        // Sway 1.12 (wlroots 0.20) offers a toplevel session one SHM format. On
        // an NVIDIA desktop that is bgr888, so no 32-bit format can be chosen.
        for (format, wayland) in [
            (ShmFormat::Bgr888, wl_shm::Format::Bgr888),
            (ShmFormat::Rgb888, wl_shm::Format::Rgb888),
        ] {
            assert_eq!(ShmFormat::from_wayland(wayland), Some(format));
            assert_eq!(format.wayland(), wayland);
            assert_eq!(format.bytes_per_pixel(), 3);
            assert!(format.preference() > ShmFormat::Xrgb8888.preference());
        }
        // wl_shm defines bgr888 as [23:0] B:G:R little endian: red comes first.
        assert_eq!(ShmFormat::Bgr888.rgba(&[1, 2, 3]), [1, 2, 3, 255]);
        assert_eq!(ShmFormat::Rgb888.rgba(&[1, 2, 3]), [3, 2, 1, 255]);

        // A 2x2 bgr888 frame whose stride pads one byte past each row.
        let bytes = [10, 20, 30, 40, 50, 60, 0, 70, 80, 90, 100, 110, 120, 0, 0];
        let image = rgba_from_shm(
            &bytes,
            2,
            2,
            7,
            ShmFormat::Bgr888,
            wl_output::Transform::Normal,
        )
        .unwrap();
        assert_eq!((image.width, image.height), (2, 2));
        assert_eq!(
            image.pixels,
            [
                10, 20, 30, 255, 40, 50, 60, 255, 70, 80, 90, 255, 100, 110, 120, 255
            ]
        );
        let normal = wl_output::Transform::Normal;
        assert!(rgba_from_shm(&bytes, 2, 2, 5, ShmFormat::Bgr888, normal).is_err());
        assert!(rgba_from_shm(&bytes[..12], 2, 2, 7, ShmFormat::Bgr888, normal).is_err());
    }

    #[test]
    fn a_synthetic_frame_becomes_bounded_rgba() {
        let values: Vec<u32> = (0..16)
            .map(|value| 0xff00_0000 | (value * 0x0011_0101))
            .collect();
        let bytes = packed_image(&values, 4, 4);
        let (width, height, rgba) = rgba(
            &bytes,
            4,
            4,
            20,
            ShmFormat::Xrgb8888,
            wl_output::Transform::Normal,
            2,
        )
        .unwrap();
        assert_eq!((width, height), (2, 2));
        assert_eq!(rgba.len(), 2 * 2 * 4);
        assert!(rgba.as_chunks::<4>().0.iter().all(|pixel| pixel[3] == 255));
    }
}
