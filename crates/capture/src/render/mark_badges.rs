use super::*;

/// Use the same sorted `marks_on` list as `agent_context` and the plain summary.
pub(super) fn positions(shown: &[&Mark]) -> Vec<[f32; 2]> {
    if shown.len() < 2 {
        return Vec::new();
    }
    shown
        .iter()
        .map(|mark| [mark.box_norm[0], mark.box_norm[1]])
        .collect()
}

/// Stamp after resizing so contact-sheet badges retain their text size. Decimal digits inside
/// a drawn circle work with every platform's rasterizer, including the bitmap fallback.
pub(super) fn stamp(frame: &mut RgbaFrame, rect: [f32; 4]) {
    let [x, y, w, h] = rect;
    let radius = 11.0_f32.min(w.min(h) * 0.2);
    let mut centers: Vec<[f32; 2]> = Vec::new();
    for i in 0..frame.mark_badges.len() {
        let [nx, ny] = frame.mark_badges[i];
        let mut point = [
            x + (nx * w - radius).clamp(radius + 2.0, (w - radius - 2.0).max(radius + 2.0)),
            y + (ny * h - radius).clamp(radius + 2.0, (h - radius - 2.0).max(radius + 2.0)),
        ];
        // Nearby or overlapping marks must not overwrite one another's numbers.
        let step = radius * 2.0 + 4.0;
        for _ in 0..frame.mark_badges.len() {
            if centers
                .iter()
                .all(|p| (p[0] - point[0]).hypot(p[1] - point[1]) >= step)
            {
                break;
            }
            point[0] += step;
            if point[0] > x + w - radius - 2.0 {
                point[0] = x + radius + 2.0;
                point[1] = (point[1] + step).min(y + h - radius - 2.0);
            }
        }
        centers.push(point);
        circle(frame, point, radius + 1.5, CHIP_INK);
        circle(frame, point, radius, CHIP_FILL);
        let label = (i + 1).to_string();
        let mut size = radius * 1.4;
        size *= (radius * 1.6 / text_width(&label, size, true).max(1.0)).min(1.0);
        let width = text_width(&label, size, true);
        draw_text(
            frame,
            &label,
            point[0] - width * 0.5,
            point[1] - size * DIGIT_MIDDLE,
            size,
            CHIP_INK,
            true,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn badges_survive_webp_with_high_contrast() {
        let mut frame = solid(160, 80, [80, 80, 80, 255]);
        frame.mark_badges = vec![[0.25, 0.5], [0.75, 0.5]];
        stamp(&mut frame, [0.0, 0.0, 160.0, 80.0]);
        let png =
            crate::contact_sheet::as_png(&crate::contact_sheet::encode(&frame).unwrap()).unwrap();
        let decoded = decode_png(std::io::Cursor::new(png)).unwrap();
        // Bright circle and dark glyph/ring pixels remain distinguishable after Q82.
        for cx in [29usize, 109] {
            let mut bright = 0;
            let mut dark = 0;
            for y in 18..40 {
                for x in cx - 10..cx + 10 {
                    let value = decoded.rgba[(y * 160 + x) * 4];
                    bright += usize::from(value > 220);
                    dark += usize::from(value < 50);
                }
            }
            assert!(bright > 100 && dark > 30, "{bright} bright, {dark} dark");
        }
    }
}
