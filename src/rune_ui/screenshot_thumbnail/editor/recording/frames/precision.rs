//! Seven-cell Precision row state: decode the center, then find three distinct
//! actual frames on each side using presentation timestamps where available.

use std::collections::{BTreeMap, BTreeSet};

use super::cache::{Cache, Key};
use super::plan;
use super::{
    ActiveBatch, CachedFrame, FrameView, Frames, PRECISION_PX, cancel_batch, make_batch,
    poll_batch, visible_shot,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PrecisionPhase {
    Center,
    InitialNeighbors,
    Refine(u8),
    Done,
}

pub(super) struct PrecisionState {
    center_us: u64,
    center_actual_us: Option<u64>,
    phase: PrecisionPhase,
    /// Settled probe requests; `Some(actual_us)` succeeded, `None` failed.
    probes: BTreeMap<u64, Option<u64>>,
    batch: Option<ActiveBatch>,
}

impl PrecisionState {
    pub(super) fn touch(&self, cache: &mut Cache<CachedFrame>) {
        cache.touch(Key::new(PRECISION_PX, self.center_us));
        for (&requested_us, actual) in &self.probes {
            if actual.is_some() {
                cache.touch(Key::new(PRECISION_PX, requested_us));
            }
        }
    }

    fn points(&self) -> Vec<(u64, u64)> {
        self.probes
            .iter()
            .filter_map(|(&requested_us, actual)| actual.map(|actual_us| (requested_us, actual_us)))
            .collect()
    }

    fn tried(&self) -> BTreeSet<u64> {
        let center_us = self.center_us;
        self.probes
            .keys()
            .copied()
            .filter(|&requested_us| requested_us != center_us)
            .collect()
    }

    fn complete(&self) -> bool {
        let Some(center) = self.center_actual_us else {
            return false;
        };
        let (left, right) = plan::nearest_distinct(center, &self.points());
        left.len() >= plan::RADIUS && right.len() >= plan::RADIUS
    }
}

impl Frames {
    /// Requests the seven-cell Precision row centered on `center_us`.
    /// A changed center cancels the previous center/neighbor batch.
    pub(crate) fn request_precision(&mut self, center_us: u64) {
        let center_us = plan::clamp_us(center_us, self.duration_us);
        if self
            .precision
            .as_ref()
            .is_some_and(|state| state.center_us == center_us)
        {
            self.touch_active();
            return;
        }
        cancel_batch(
            self.precision
                .take()
                .and_then(|mut state| state.batch.take()),
        );
        let mut state = PrecisionState {
            center_us,
            center_actual_us: None,
            phase: PrecisionPhase::Center,
            probes: BTreeMap::new(),
            batch: None,
        };
        if let Some(cached) = self.cache.lookup(Key::new(PRECISION_PX, center_us)) {
            let actual_us = cached.actual_us;
            state.probes.insert(center_us, Some(actual_us));
            state.center_actual_us = Some(actual_us);
            state.phase = PrecisionPhase::InitialNeighbors;
        } else {
            state.batch = make_batch(&self.movie, &self.waker, PRECISION_PX, vec![center_us]);
        }
        let needs_advance =
            state.phase == PrecisionPhase::InitialNeighbors && state.batch.is_none();
        self.precision = Some(state);
        if needs_advance {
            self.advance_precision();
        }
        self.touch_active();
    }

    /// Cancels the Precision row work and forgets its slots.
    pub(crate) fn cancel_precision(&mut self) {
        if let Some(mut state) = self.precision.take() {
            cancel_batch(state.batch.take());
        }
    }

    pub(super) fn poll_precision(&mut self) -> bool {
        let Some(mut state) = self.precision.take() else {
            return false;
        };
        let mut changed = false;
        let mut finished = false;
        if let Some(batch) = state.batch.as_mut() {
            let (completions, done) = poll_batch(
                batch,
                &mut self.cache,
                &mut self.pending_images,
                &self.images,
            );
            changed |= !completions.is_empty();
            for completion in completions {
                let requested_us = completion.requested_us;
                if requested_us == state.center_us
                    && state.phase == PrecisionPhase::Center
                    && let Ok(actual_us) = &completion.result
                {
                    state.center_actual_us = Some(*actual_us);
                }
                state.probes.insert(requested_us, completion.result.ok());
            }
            finished = done;
        }
        if finished {
            state.batch = None;
            match state.phase {
                PrecisionPhase::Center => {
                    state.phase = if state.center_actual_us.is_some() {
                        PrecisionPhase::InitialNeighbors
                    } else {
                        PrecisionPhase::Done
                    };
                }
                PrecisionPhase::InitialNeighbors => {
                    state.phase = if state.complete() {
                        PrecisionPhase::Done
                    } else if plan::MAX_REFINE_ROUNDS > 0
                        && state.probes.len() < plan::MAX_PRECISION_PROBES
                    {
                        PrecisionPhase::Refine(1)
                    } else {
                        PrecisionPhase::Done
                    };
                }
                PrecisionPhase::Refine(round) => {
                    state.phase = if state.complete() {
                        PrecisionPhase::Done
                    } else if round < plan::MAX_REFINE_ROUNDS
                        && state.probes.len() < plan::MAX_PRECISION_PROBES
                    {
                        PrecisionPhase::Refine(round + 1)
                    } else {
                        PrecisionPhase::Done
                    };
                }
                PrecisionPhase::Done => {}
            }
        }
        self.precision = Some(state);
        let needs_advance = self.precision.as_ref().is_some_and(|state| {
            state.batch.is_none()
                && matches!(
                    state.phase,
                    PrecisionPhase::InitialNeighbors | PrecisionPhase::Refine(_)
                )
        });
        if needs_advance {
            changed |= self.advance_precision();
        }
        changed
    }

    /// Starts the next initial-neighbor or refinement batch, consuming cached
    /// hits along the way and finishing gracefully when the probe budget is
    /// reached or no new distinct frame can be found.
    fn advance_precision(&mut self) -> bool {
        let Some(mut state) = self.precision.take() else {
            return false;
        };
        let mut changed = false;
        for _ in 0..8 {
            if state.batch.is_some()
                || matches!(state.phase, PrecisionPhase::Center | PrecisionPhase::Done)
            {
                break;
            }
            let Some(center) = state.center_actual_us else {
                state.phase = PrecisionPhase::Done;
                break;
            };
            let points = state.points();
            let (left, right) = plan::nearest_distinct(center, &points);
            if left.len() >= plan::RADIUS && right.len() >= plan::RADIUS {
                state.phase = PrecisionPhase::Done;
                break;
            }
            if state.probes.len() >= plan::MAX_PRECISION_PROBES {
                state.phase = PrecisionPhase::Done;
                break;
            }
            let candidates: Vec<u64> = match state.phase {
                PrecisionPhase::InitialNeighbors => {
                    plan::neighbor_times(center, self.frame_us, self.duration_us).to_vec()
                }
                PrecisionPhase::Refine(_) => {
                    let tried = state.tried();
                    plan::refine_times(center, self.frame_us, self.duration_us, &points, &tried)
                }
                _ => Vec::new(),
            };
            let mut new_keys = Vec::new();
            for candidate in candidates {
                let requested_us = plan::clamp_us(candidate, self.duration_us);
                if state.probes.contains_key(&requested_us) || new_keys.contains(&requested_us) {
                    continue;
                }
                if state.probes.len() + new_keys.len() >= plan::MAX_PRECISION_PROBES {
                    break;
                }
                if let Some(cached) = self.cache.lookup(Key::new(PRECISION_PX, requested_us)) {
                    state.probes.insert(requested_us, Some(cached.actual_us));
                    changed = true;
                    continue;
                }
                new_keys.push(requested_us);
            }
            if !new_keys.is_empty() {
                state.batch = make_batch(&self.movie, &self.waker, PRECISION_PX, new_keys);
                changed = true;
                break;
            }
            if state.complete() {
                state.phase = PrecisionPhase::Done;
                break;
            }
            match state.phase {
                PrecisionPhase::InitialNeighbors
                    if plan::MAX_REFINE_ROUNDS > 0
                        && state.probes.len() < plan::MAX_PRECISION_PROBES =>
                {
                    state.phase = PrecisionPhase::Refine(1);
                }
                PrecisionPhase::Refine(round)
                    if round < plan::MAX_REFINE_ROUNDS
                        && state.probes.len() < plan::MAX_PRECISION_PROBES =>
                {
                    state.phase = PrecisionPhase::Refine(round + 1);
                }
                _ => {
                    state.phase = PrecisionPhase::Done;
                    break;
                }
            }
        }
        self.precision = Some(state);
        changed
    }

    /// The seven Precision slots, planned or decoded, around the requested
    /// center. Returns `None` before [`Self::request_precision`] is called or
    /// after [`Self::cancel_precision`].
    pub(crate) fn precision_frames(&self) -> Option<[FrameView<'_>; plan::NEIGHBORS]> {
        let state = self.precision.as_ref()?;
        Some(precision_views(
            state,
            &self.cache,
            self.frame_us,
            self.duration_us,
        ))
    }
}

fn precision_views<'a>(
    state: &PrecisionState,
    cache: &'a Cache<CachedFrame>,
    frame_us: u64,
    duration_us: u64,
) -> [FrameView<'a>; plan::NEIGHBORS] {
    let center_cached = cache.lookup(Key::new(PRECISION_PX, state.center_us));
    let center_actual = state.center_actual_us;
    let center_at = center_actual
        .or_else(|| center_cached.map(|frame| frame.actual_us))
        .unwrap_or(state.center_us);
    let center_view = FrameView {
        at_us: center_at,
        shot: center_cached.and_then(visible_shot),
    };
    let points = state.points();
    let (left, right) = match center_actual {
        Some(center) => plan::nearest_distinct(center, &points),
        None => (Vec::new(), Vec::new()),
    };
    let grid = plan::neighbor_grid(center_at, frame_us, duration_us);
    let blank = |slot: usize| -> FrameView<'a> {
        let requested_us = grid[slot];
        let cached = cache.lookup(Key::new(PRECISION_PX, requested_us));
        FrameView {
            at_us: cached.map_or(requested_us, |frame| frame.actual_us),
            shot: cached.and_then(visible_shot),
        }
    };
    let mut slots = [center_view; plan::NEIGHBORS];
    slots[plan::RADIUS] = center_view;
    for (index, &(requested_us, at_us)) in left.iter().enumerate() {
        let slot = index + (plan::RADIUS - left.len());
        let cached = cache.lookup(Key::new(PRECISION_PX, requested_us));
        slots[slot] = FrameView {
            at_us,
            shot: cached.and_then(visible_shot),
        };
    }
    for (slot, cell) in slots.iter_mut().enumerate().take(plan::RADIUS - left.len()) {
        *cell = blank(slot);
    }
    for (index, &(requested_us, at_us)) in right.iter().enumerate() {
        let slot = plan::RADIUS + 1 + index;
        let cached = cache.lookup(Key::new(PRECISION_PX, requested_us));
        slots[slot] = FrameView {
            at_us,
            shot: cached.and_then(visible_shot),
        };
    }
    for (slot, cell) in slots
        .iter_mut()
        .enumerate()
        .skip(plan::RADIUS + 1 + right.len())
    {
        *cell = blank(slot);
    }
    slots
}
