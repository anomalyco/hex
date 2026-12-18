//! Bounded separable box blurs used by soft and secure redactions.

pub(super) const BLUR_PASSES: usize = 3;

pub(super) fn box_radius(sigma: f32) -> usize {
    let radius = ((sigma * sigma + 0.25).sqrt() - 0.5).round();
    radius.max(1.0) as usize
}

fn rounded_mean(sum: &[u32; 3], count: u32) -> [u8; 3] {
    let half = count / 2;
    [
        ((sum[0] + half) / count) as u8,
        ((sum[1] + half) / count) as u8,
        ((sum[2] + half) / count) as u8,
    ]
}

pub(super) fn horizontal_rgb(
    src: &[[u8; 3]],
    dst: &mut [[u8; 3]],
    width: usize,
    radius: usize,
    clamp_left: bool,
    clamp_right: bool,
) {
    let count = (radius * 2 + 1) as u32;
    let span = radius as isize;
    let white = [255; 3];
    for (row, out) in src.chunks_exact(width).zip(dst.chunks_exact_mut(width)) {
        let left = if clamp_left { row[0] } else { white };
        let right = if clamp_right { row[width - 1] } else { white };
        let mut sum = [0u32; 3];
        for offset in -span..=span {
            let pixel = if offset < 0 {
                left
            } else if offset as usize >= width {
                right
            } else {
                row[offset as usize]
            };
            for (slot, value) in sum.iter_mut().zip(pixel) {
                *slot += u32::from(value);
            }
        }
        for (x, out_pixel) in out.iter_mut().enumerate() {
            *out_pixel = rounded_mean(&sum, count);
            let leaving = x as isize - span;
            let entering = x as isize + span + 1;
            let leaving_pixel = if leaving < 0 {
                left
            } else if leaving as usize >= width {
                right
            } else {
                row[leaving as usize]
            };
            let entering_pixel = if entering < 0 {
                left
            } else if entering as usize >= width {
                right
            } else {
                row[entering as usize]
            };
            for ((slot, add), sub) in sum.iter_mut().zip(entering_pixel).zip(leaving_pixel) {
                *slot = *slot + u32::from(add) - u32::from(sub);
            }
        }
    }
}

pub(super) fn vertical_rgb(
    src: &[[u8; 3]],
    dst: &mut [[u8; 3]],
    width: usize,
    height: usize,
    radius: usize,
    clamp_top: bool,
    clamp_bottom: bool,
) {
    let count = (radius * 2 + 1) as u32;
    let span = radius as isize;
    for x in 0..width {
        let top = if clamp_top { src[x] } else { [255; 3] };
        let bottom = if clamp_bottom {
            src[(height - 1) * width + x]
        } else {
            [255; 3]
        };
        let sample = |row: isize| -> [u8; 3] {
            if row < 0 {
                top
            } else if row as usize >= height {
                bottom
            } else {
                src[row as usize * width + x]
            }
        };
        let mut sum = [0u32; 3];
        for offset in -span..=span {
            let pixel = sample(offset);
            for (slot, value) in sum.iter_mut().zip(pixel) {
                *slot += u32::from(value);
            }
        }
        for y in 0..height {
            dst[y * width + x] = rounded_mean(&sum, count);
            let leaving = sample(y as isize - span);
            let entering = sample(y as isize + span + 1);
            for ((slot, add), sub) in sum.iter_mut().zip(entering).zip(leaving) {
                *slot = *slot + u32::from(add) - u32::from(sub);
            }
        }
    }
}

pub(super) fn horizontal_mask(src: &[u8], dst: &mut [u8], width: usize, radius: usize) {
    let count = (radius * 2 + 1) as i64;
    let half = count / 2;
    let span = radius as isize;
    for (row, out) in src.chunks_exact(width).zip(dst.chunks_exact_mut(width)) {
        let mut sum = 0i64;
        for offset in -span..=span {
            if offset >= 0 && (offset as usize) < width {
                sum += i64::from(row[offset as usize]);
            }
        }
        for (x, out_pixel) in out.iter_mut().enumerate() {
            *out_pixel = ((sum + half) / count) as u8;
            let leaving = x as isize - span;
            if leaving >= 0 && (leaving as usize) < width {
                sum -= i64::from(row[leaving as usize]);
            }
            let entering = x as isize + span + 1;
            if entering >= 0 && (entering as usize) < width {
                sum += i64::from(row[entering as usize]);
            }
        }
    }
}

pub(super) fn vertical_mask(
    src: &[u8],
    dst: &mut [u8],
    width: usize,
    height: usize,
    radius: usize,
) {
    let count = (radius * 2 + 1) as i64;
    let half = count / 2;
    let span = radius as isize;
    for x in 0..width {
        let mut sum = 0i64;
        for offset in -span..=span {
            if offset >= 0 && (offset as usize) < height {
                sum += i64::from(src[offset as usize * width + x]);
            }
        }
        for y in 0..height {
            dst[y * width + x] = ((sum + half) / count) as u8;
            let leaving = y as isize - span;
            if leaving >= 0 && (leaving as usize) < height {
                sum -= i64::from(src[leaving as usize * width + x]);
            }
            let entering = y as isize + span + 1;
            if entering >= 0 && (entering as usize) < height {
                sum += i64::from(src[entering as usize * width + x]);
            }
        }
    }
}
