//! Synthetic Retina UI, never pixels from a user's screen.
use std::time::Instant;

fn main() {
    let (width, height) = (2560, 1440);
    let mut rgba = Vec::with_capacity(width * height * 4);
    for y in 0..height {
        for x in 0..width {
            let panel = x / 640;
            let background = 24 + panel as u8 * 9 + (y / 160) as u8;
            let text = y % 32 >= 12
                && y % 32 < 24
                && x % 640 > 28
                && x % 640 < 500
                && (x / 7 + y / 32) % 7 < 4;
            let color = if text {
                [180, 190, 205, 255]
            } else {
                [background, background + 3, background + 7, 255]
            };
            rgba.extend(color);
        }
    }
    let cases = [
        ("default", None, None),
        ("fast-default", Some(png::Compression::Fast), None),
        (
            "fast-paeth",
            Some(png::Compression::Fast),
            Some(png::Filter::Paeth),
        ),
        (
            "fast-adaptive",
            Some(png::Compression::Fast),
            Some(png::Filter::Adaptive),
        ),
        (
            "fast-sub",
            Some(png::Compression::Fast),
            Some(png::Filter::Sub),
        ),
    ];
    let mut timings = vec![Vec::new(); cases.len()];
    let mut sizes = vec![0; cases.len()];
    // Warm once, then interleave nine runs of every setting.
    for run in 0..10 {
        for (i, (_, compression, filter)) in cases.iter().enumerate() {
            let start = Instant::now();
            let mut bytes = Vec::new();
            let mut encoder = png::Encoder::new(&mut bytes, width as u32, height as u32);
            encoder.set_color(png::ColorType::Rgba);
            encoder.set_depth(png::BitDepth::Eight);
            encoder.set_pixel_dims(Some(png::PixelDimensions {
                xppu: 5669,
                yppu: 5669,
                unit: png::Unit::Meter,
            }));
            if let Some(compression) = compression {
                encoder.set_compression(*compression);
            }
            if let Some(filter) = filter {
                encoder.set_filter(*filter);
            }
            let mut writer = encoder.write_header().unwrap();
            writer.write_image_data(&rgba).unwrap();
            writer.finish().unwrap();
            let ms = start.elapsed().as_secs_f64() * 1000.0;
            if run > 0 {
                timings[i].push(ms);
            }
            sizes[i] = bytes.len();
            std::hint::black_box(bytes);
        }
    }
    for (i, (name, ..)) in cases.iter().enumerate() {
        println!("{name} samples_ms={:?}", timings[i]);
        timings[i].sort_by(f64::total_cmp);
        println!(
            "{name} median_ms={:.3} min_ms={:.3} max_ms={:.3} bytes={}",
            timings[i][4], timings[i][0], timings[i][8], sizes[i]
        );
    }
}
