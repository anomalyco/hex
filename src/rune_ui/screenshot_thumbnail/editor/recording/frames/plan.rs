//! Pure timing and neighbor planning helpers for recording frames.
//!
//! Every time here is microseconds on the movie's clock, not milliseconds or
//! seconds. The helpers are deliberately free of Rune and Shot so the VFR
//! neighbor rules can be tested without media.

use std::collections::{BTreeMap, BTreeSet};

/// Seven cells in the Precision strip: three before, the current frame, three after.
pub(super) const NEIGHBORS: usize = 7;
/// Cells on each side of the selected Precision frame.
pub(super) const RADIUS: usize = 3;
/// Upper bound on refinement rounds after the first neighbor batch.
pub(super) const MAX_REFINE_ROUNDS: u8 = 2;
/// Upper bound on distinct decode requests for one Precision center.
pub(super) const MAX_PRECISION_PROBES: usize = 24;
/// Upper bound on visible filmstrip cells in one decode batch.
pub(super) const MAX_STRIP_TIMES: usize = 24;

pub(super) fn clamp_us(us: u64, duration_us: u64) -> u64 {
    us.min(duration_us)
}

pub(super) fn offset_us(at_us: u64, delta: i128, duration_us: u64) -> u64 {
    let at = i128::from(at_us) + delta;
    at.clamp(0, i128::from(duration_us)) as u64
}

/// Seven nominal slots centered on `center_us`, clamped to the movie.
pub(super) fn neighbor_grid(center_us: u64, frame_us: u64, duration_us: u64) -> [u64; NEIGHBORS] {
    let center_us = clamp_us(center_us, duration_us);
    let step = i128::from(frame_us.max(1));
    std::array::from_fn(|i| {
        let offset = (i as i128 - RADIUS as i128) * step;
        offset_us(center_us, offset, duration_us)
    })
}

/// Six neighbor request times around an actual decoded center timestamp.
pub(super) fn neighbor_times(center_actual_us: u64, frame_us: u64, duration_us: u64) -> [u64; 6] {
    let step = i128::from(frame_us.max(1));
    [
        offset_us(center_actual_us, -3 * step, duration_us),
        offset_us(center_actual_us, -2 * step, duration_us),
        offset_us(center_actual_us, -step, duration_us),
        offset_us(center_actual_us, step, duration_us),
        offset_us(center_actual_us, 2 * step, duration_us),
        offset_us(center_actual_us, 3 * step, duration_us),
    ]
}

/// Sorted, unique, clamped strip times, thinned evenly when there are more
/// than `max` so one viewport never queues an unbounded worker batch.
pub(super) fn bounded_strip_times(times_us: &[u64], duration_us: u64, max: usize) -> Vec<u64> {
    let mut unique: Vec<u64> = times_us
        .iter()
        .map(|&us| clamp_us(us, duration_us))
        .collect();
    unique.sort_unstable();
    unique.dedup();
    if max == 0 {
        return Vec::new();
    }
    if unique.len() <= max {
        return unique;
    }
    let last = unique.len() - 1;
    let mut bounded = Vec::with_capacity(max);
    for i in 0..max {
        let index = if max == 1 { 0 } else { i * last / (max - 1) };
        let value = unique[index];
        if bounded.last() != Some(&value) {
            bounded.push(value);
        }
    }
    bounded
}

/// A decoded frame point as `(requested_us, actual_us)`.
pub(super) type Neighbor = (u64, u64);
/// Nearest distinct frames before and after the center.
pub(super) type NeighborSides = (Vec<Neighbor>, Vec<Neighbor>);

/// Nearest distinct presentation timestamps on each side of `center_actual_us`.
///
/// Each point is `(requested_us, actual_us)`. Duplicate actual timestamps are
/// folded to the request closest to that actual frame, then up to three
/// distinct frames are returned on each side in ascending time order. Each
/// returned entry is `(requested_us, actual_us)`. The left side is the three
/// nearest frames before the center, oldest first; the right side is the three
/// nearest frames after it, closest first.
pub(super) fn nearest_distinct(center_actual_us: u64, points: &[Neighbor]) -> NeighborSides {
    let mut before: BTreeMap<u64, u64> = BTreeMap::new();
    let mut after: BTreeMap<u64, u64> = BTreeMap::new();
    for &(requested_us, actual_us) in points {
        let side = match actual_us.cmp(&center_actual_us) {
            std::cmp::Ordering::Less => &mut before,
            std::cmp::Ordering::Greater => &mut after,
            std::cmp::Ordering::Equal => continue,
        };
        side.entry(actual_us)
            .and_modify(|closest| {
                if requested_us.abs_diff(actual_us) < closest.abs_diff(actual_us) {
                    *closest = requested_us;
                }
            })
            .or_insert(requested_us);
    }
    let mut left: Vec<Neighbor> = before
        .into_iter()
        .rev()
        .take(RADIUS)
        .map(|(actual_us, requested_us)| (requested_us, actual_us))
        .collect();
    left.reverse();
    let right: Vec<Neighbor> = after
        .into_iter()
        .take(RADIUS)
        .map(|(actual_us, requested_us)| (requested_us, actual_us))
        .collect();
    (left, right)
}

/// New probe times to find missing distinct neighbors, anchored on actual
/// timestamps where a frame is already known and otherwise beyond the
/// outermost requested time already tried on that side. Up to three probes
/// per incomplete side are returned, excluding anything in `tried`.
pub(super) fn refine_times(
    center_actual_us: u64,
    frame_us: u64,
    duration_us: u64,
    points: &[Neighbor],
    tried: &BTreeSet<u64>,
) -> Vec<u64> {
    let (left, right) = nearest_distinct(center_actual_us, points);
    let step = frame_us.max(1);
    let scales = [1_u64, 2, 4];
    let mut candidates = Vec::new();
    if left.len() < RADIUS {
        let actual_anchor = points
            .iter()
            .filter(|point| point.1 < center_actual_us)
            .map(|point| point.1)
            .min();
        let tried_anchor = tried
            .iter()
            .copied()
            .filter(|&at_us| at_us < center_actual_us)
            .min();
        let anchor = actual_anchor.or(tried_anchor);
        if let Some(anchor) = anchor {
            for scale in scales {
                let delta = i128::from(step.saturating_mul(scale));
                let candidate = offset_us(anchor, -delta, duration_us);
                if candidate < anchor && !tried.contains(&candidate) {
                    candidates.push(candidate);
                }
            }
        }
    }
    if right.len() < RADIUS {
        let actual_anchor = points
            .iter()
            .filter(|point| point.1 > center_actual_us)
            .map(|point| point.1)
            .max();
        let tried_anchor = tried
            .iter()
            .copied()
            .filter(|&at_us| at_us > center_actual_us)
            .max();
        let anchor = actual_anchor.or(tried_anchor);
        if let Some(anchor) = anchor {
            for scale in scales {
                let delta = i128::from(step.saturating_mul(scale));
                let candidate = offset_us(anchor, delta, duration_us);
                if candidate > anchor && !tried.contains(&candidate) {
                    candidates.push(candidate);
                }
            }
        }
    }
    candidates.sort_unstable();
    candidates.dedup();
    candidates
}
