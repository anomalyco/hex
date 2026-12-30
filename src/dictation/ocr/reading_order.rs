//! Reading order for detected text boxes: lines top to bottom, each line left
//! to right.

use super::geometry::Pt;
use super::postprocess::DetectedBox;

/// How far below a line's topmost box another box may start and still belong
/// to that line, in screenshot pixels.
const LINE_TOLERANCE: f32 = 10.0;

fn top_left(b: &DetectedBox) -> Pt {
    b.points
        .iter()
        .fold((f32::MAX, f32::MAX), |(x, y), p| (x.min(p.0), y.min(p.1)))
}

/// Splits boxes into lines before ordering them by x. Applying the tolerance
/// inside a comparator instead is not a total order (staggered boxes can form
/// a cycle), and `sort_by` may panic on one.
pub(super) fn sort_reading_order(boxes: &mut [DetectedBox]) {
    boxes.sort_by(|a, b| {
        let ((ax, ay), (bx, by)) = (top_left(a), top_left(b));
        ay.total_cmp(&by).then(ax.total_cmp(&bx))
    });
    let mut rest = boxes;
    while let Some(first) = rest.first() {
        let line_top = top_left(first).1;
        let len = rest
            .partition_point(|b| top_left(b).1 - line_top <= LINE_TOLERANCE)
            .max(1);
        let (line, below) = rest.split_at_mut(len);
        // Stable, so boxes sharing a left edge stay top to bottom.
        line.sort_by(|a, b| top_left(a).0.total_cmp(&top_left(b).0));
        rest = below;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sorted(corners: &[Pt]) -> Vec<Pt> {
        let mut boxes: Vec<_> = corners
            .iter()
            .map(|&(x, y)| DetectedBox {
                points: [(x, y), (x + 40.0, y), (x + 40.0, y + 12.0), (x, y + 12.0)],
                score: 1.0,
            })
            .collect();
        sort_reading_order(&mut boxes);
        boxes.iter().map(top_left).collect()
    }

    #[test]
    fn staggered_boxes_sort_without_panicking() {
        // More than 20 boxes: shorter slices never reach the sort's order check.
        let last_line: Vec<Pt> = (0..19).map(|i| (i as f32 * 10.0, 16.0)).collect();
        let mut input = vec![(500.0, 0.0), (250.0, 8.0)];
        input.extend(&last_line);
        let mut expected = vec![(250.0, 8.0), (500.0, 0.0)];
        expected.extend(&last_line);
        assert_eq!(sorted(&input), expected);
        input.reverse();
        assert_eq!(sorted(&input), expected);
    }

    #[test]
    fn a_line_holds_boxes_within_the_tolerance_of_its_top() {
        assert_eq!(
            sorted(&[(90.0, 0.0), (50.0, 10.0), (10.0, 11.0)]),
            [(50.0, 10.0), (90.0, 0.0), (10.0, 11.0)]
        );
    }
}
