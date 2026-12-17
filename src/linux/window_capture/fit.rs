//! The one long-edge bound shared by the silent window capture backends.

/// Fits `width` x `height` inside `long_edge` without upscaling: the longest
/// side becomes exactly `long_edge` when it is larger, the shorter side keeps
/// the aspect ratio rounded half up, and neither side becomes zero. Returns
/// `None` for a zero size or a zero long edge.
pub(super) fn long_edge(width: u32, height: u32, long_edge: u32) -> Option<(u32, u32)> {
    if width == 0 || height == 0 || long_edge == 0 {
        return None;
    }
    let cap = u64::from(long_edge);
    let (width_64, height_64) = (u64::from(width), u64::from(height));
    if width_64.max(height_64) <= cap {
        return Some((width, height));
    }
    let scaled = if width_64 >= height_64 {
        (cap, ((height_64 * cap + width_64 / 2) / width_64).max(1))
    } else {
        (((width_64 * cap + height_64 / 2) / height_64).max(1), cap)
    };
    Some((scaled.0 as u32, scaled.1 as u32))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bounds_either_orientation_without_upscaling_or_zeroing() {
        assert_eq!(long_edge(2560, 1440, 1280), Some((1280, 720)));
        assert_eq!(long_edge(1440, 2560, 1280), Some((720, 1280)));
        assert_eq!(long_edge(640, 480, 1280), Some((640, 480)));
        assert_eq!(long_edge(10_000, 1, 1280), Some((1280, 1)));
        assert_eq!(long_edge(1, 10_000, 1280), Some((1, 1280)));
        assert_eq!(long_edge(0, 10, 1280), None);
        assert_eq!(long_edge(10, 0, 1280), None);
        assert_eq!(long_edge(10, 10, 0), None);
    }

    /// The X11, Sway, and KDE callers must produce identical dimensions for
    /// the same source and bound instead of each rounding differently.
    #[test]
    fn odd_ratios_round_half_up_on_the_short_edge() {
        assert_eq!(long_edge(1366, 768, 1280), Some((1280, 720)));
        assert_eq!(long_edge(1441, 2560, 1280), Some((721, 1280)));
    }
}
