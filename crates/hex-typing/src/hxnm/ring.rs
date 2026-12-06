//! Pre-word query struct and 16-word rollback `StateRing` (`49,796` B fixed struct, `0` per-step allocs).

use super::{HXNM_D_EMB, HXNM_H, HXNM_RING_SLOTS, Hxnm};

/// Cached pre-word projection `q_{t-1} ∈ i8[32]` computed once on Space commit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PreWordQuery {
    pub q: [i8; HXNM_D_EMB],
    pub scale_q16: u32,
}

impl Default for PreWordQuery {
    #[inline]
    fn default() -> Self {
        Self {
            q: [0; HXNM_D_EMB],
            scale_q16: 256,
        }
    }
}

/// Single step of 2-layer CIFG-LSTM recurrent state (`3,112` bytes).
#[derive(Clone, Copy)]
pub struct HxnmState {
    pub h1: [i16; HXNM_H], // Q14 in [-16384, +16384]
    pub c1: [i16; HXNM_H], // Q11 in [-32767, +32767]
    pub h2: [i16; HXNM_H], // Q14 in [-16384, +16384]
    pub c2: [i16; HXNM_H], // Q11 in [-32767, +32767]
    pub query: PreWordQuery,
    pub word_id: u32,
}

impl Default for HxnmState {
    #[inline]
    fn default() -> Self {
        Self::zeroed()
    }
}

impl HxnmState {
    #[inline]
    pub const fn zeroed() -> Self {
        Self {
            h1: [0; HXNM_H],
            c1: [0; HXNM_H],
            h2: [0; HXNM_H],
            c2: [0; HXNM_H],
            query: PreWordQuery {
                q: [0; HXNM_D_EMB],
                scale_q16: 256,
            },
            word_id: 0,
        }
    }
}

/// Fixed 16-word rollback state ring (`49,796` B ≈ `49 KB` dirty RAM, zero per-step heap allocs).
pub struct StateRing {
    slots: [HxnmState; HXNM_RING_SLOTS],
    head: u8,
    len: u8,
}

impl Default for StateRing {
    fn default() -> Self {
        Self::new()
    }
}

impl StateRing {
    #[inline]
    pub const fn new() -> Self {
        Self {
            slots: [HxnmState::zeroed(); HXNM_RING_SLOTS],
            head: 0,
            len: 1,
        }
    }

    /// Initialize an already-allocated `StateRing` in place and prime slot 0 with `model`'s zero state.
    pub fn reset_with_model(&mut self, model: &Hxnm<'_>, bos_word_id: Option<u32>) -> usize {
        self.head = 0;
        self.len = 1;
        model.init_state(&mut self.slots[0]);
        if let Some(bos) = bos_word_id {
            return self.push_step(model, 0, bos).unwrap_or(0);
        }
        0
    }

    #[inline]
    pub fn head_slot(&self) -> usize {
        usize::from(self.head)
    }

    #[inline]
    pub fn len(&self) -> usize {
        usize::from(self.len)
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    #[inline]
    pub fn slot(&self, slot_idx: usize) -> Option<&HxnmState> {
        (slot_idx < HXNM_RING_SLOTS).then(|| &self.slots[slot_idx])
    }

    /// Retrieve a historical ring slot `words_back` commits behind `head` (`0` = `t-1`, `1` = `t-2`).
    #[inline]
    pub fn rollback_slot(&self, words_back: usize) -> Option<(usize, &HxnmState)> {
        if words_back >= usize::from(self.len) {
            return None;
        }
        let idx = (usize::from(self.head) + HXNM_RING_SLOTS - words_back) % HXNM_RING_SLOTS;
        Some((idx, &self.slots[idx]))
    }

    /// Advance one word from `prev_slot` and store into `(prev_slot + 1) % 16` (`0` heap allocs).
    pub fn push_step(&mut self, model: &Hxnm<'_>, prev_slot: usize, word_id: u32) -> Option<usize> {
        if prev_slot >= HXNM_RING_SLOTS {
            return None;
        }
        let next_slot = (prev_slot + 1) % HXNM_RING_SLOTS;
        if next_slot == prev_slot {
            return None;
        }
        let (prev_ref, next_mut) = if prev_slot < next_slot {
            let (left, right) = self.slots.split_at_mut(next_slot);
            (&left[prev_slot], &mut right[0])
        } else {
            let (left, right) = self.slots.split_at_mut(prev_slot);
            (&right[0], &mut left[next_slot])
        };
        model.step(prev_ref, word_id, next_mut);
        self.head = next_slot as u8;
        if usize::from(self.len) < HXNM_RING_SLOTS {
            self.len += 1;
        }
        Some(next_slot)
    }
}
