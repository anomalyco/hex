//! C ABI surface for iOS Swift (`libhex_typing.a`) and Android JNI (`libhextyping.so`).
//!
//! Zero `std` requirement, `panic = "abort"` compatible, zero process/dlopen symbols.

use crate::hxnm::{HXNM_MAX_RETRO, HXNM_RING_SLOTS, Hxnm, StateRing};

pub const HX_TYPING_ABI_VERSION: u32 = 0x0001_0000; // 0.1.0
pub const HX_TYPING_OK: i32 = 0;
pub const HX_TYPING_ERR_NULL: i32 = -1;
pub const HX_TYPING_ERR_INVALID_MODEL: i32 = -2;
pub const HX_TYPING_ERR_INVALID_ARG: i32 = -3;
pub const HX_TYPING_ERR_OOM: i32 = -4;

/// Opaque handle owning a validated zero-copy `Hxnm` view and a 16-word `StateRing` (`~50 KB`).
pub struct HxHxnmHandle {
    model: Hxnm<'static>,
    ring: StateRing,
}

const _: () = assert!(core::mem::align_of::<HxHxnmHandle>() <= 16);

unsafe extern "C" {
    fn calloc(nmemb: usize, size: usize) -> *mut core::ffi::c_void;
    fn free(ptr: *mut core::ffi::c_void);
}

#[inline]
fn valid_slice_len<T>(count: usize) -> bool {
    const { assert!(core::mem::size_of::<T>() > 0) };
    count > 0 && count <= (isize::MAX as usize) / core::mem::size_of::<T>()
}

#[unsafe(no_mangle)]
pub extern "C" fn hx_typing_version() -> u32 {
    HX_TYPING_ABI_VERSION
}

/// Open a read-only `HXNM` v1 byte buffer (`bytes[0..len]` must stay valid until `hx_hxnm_close`).
///
/// # Safety
/// `bytes` must point to at least `len` initialized immutable bytes that outlive the returned handle.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn hx_hxnm_open_bytes(bytes: *const u8, len: usize) -> *mut HxHxnmHandle {
    if bytes.is_null() || !valid_slice_len::<u8>(len) {
        return core::ptr::null_mut();
    }
    // SAFETY: `bytes` is non-null, `len <= isize::MAX`, and caller guarantees `bytes[0..len]`
    // remains valid and immutable until `hx_hxnm_close`.
    let slice: &'static [u8] = unsafe { core::slice::from_raw_parts(bytes, len) };
    let Ok(model) = Hxnm::open(slice) else {
        return core::ptr::null_mut();
    };

    // Allocate zeroed heap memory directly (`0` stack temporary for the 49 KB `StateRing`).
    // SAFETY: `calloc` returns 16-byte aligned zeroed memory or NULL.
    let raw = unsafe { calloc(1, core::mem::size_of::<HxHxnmHandle>()) }.cast::<HxHxnmHandle>();
    if raw.is_null() {
        return core::ptr::null_mut();
    }
    // SAFETY: `raw` is non-null, properly aligned, and zero-initialized (`HxnmState::zeroed()` is all-zero
    // except `scale_q16`, which `reset_with_model` initializes immediately on slot 0).
    unsafe {
        core::ptr::addr_of_mut!((*raw).model).write(model);
        (*raw).ring.reset_with_model(&(*raw).model, None);
    }
    raw
}

/// Release a handle returned by `hx_hxnm_open_bytes` (no-op if `handle` is null).
///
/// # Safety
/// `handle` must be null or a valid pointer returned by `hx_hxnm_open_bytes` not yet closed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn hx_hxnm_close(handle: *mut HxHxnmHandle) {
    if !handle.is_null() {
        // SAFETY: `handle` was allocated by `calloc` in `hx_hxnm_open_bytes` and has no custom Drop glue.
        unsafe {
            core::ptr::drop_in_place(handle);
            free(handle.cast::<core::ffi::c_void>());
        }
    }
}

/// Reset the handle's `StateRing` and step `bos_word_id` (`0` = `<s>`), writing the active slot.
///
/// # Safety
/// `handle` and `out_slot` must be valid non-null pointers.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn hx_hxnm_reset(
    handle: *mut HxHxnmHandle,
    bos_word_id: u32,
    out_slot: *mut u32,
) -> i32 {
    if handle.is_null() || out_slot.is_null() {
        return HX_TYPING_ERR_NULL;
    }
    // SAFETY: Pointers checked non-null; caller guarantees exclusive access to `handle`.
    let h = unsafe { &mut *handle };
    let slot = h.ring.reset_with_model(&h.model, Some(bos_word_id));
    // SAFETY: `out_slot` is non-null.
    unsafe {
        *out_slot = slot as u32;
    }
    HX_TYPING_OK
}

/// Score `count` (`1..=32`) candidate word IDs against `slot`'s cached pre-word query `q_{t-1}`.
///
/// # Safety
/// `handle`, `candidate_ids` (`count` elements), and `out_scores` (`count` elements) must be valid.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn hx_hxnm_score_candidates(
    handle: *const HxHxnmHandle,
    slot: u32,
    candidate_ids: *const u32,
    count: usize,
    out_scores: *mut i32,
) -> i32 {
    if handle.is_null() || candidate_ids.is_null() || out_scores.is_null() {
        return HX_TYPING_ERR_NULL;
    }
    if !valid_slice_len::<u32>(count)
        || !valid_slice_len::<i32>(count)
        || count > 32
        || (slot as usize) >= HXNM_RING_SLOTS
        || !handle.is_aligned()
        || !candidate_ids.is_aligned()
        || !out_scores.is_aligned()
    {
        return HX_TYPING_ERR_INVALID_ARG;
    }
    // SAFETY: Pointers, alignments, and `isize::MAX` byte-size bounds validated above.
    let h = unsafe { &*handle };
    let Some(st) = h.ring.slot(slot as usize) else {
        return HX_TYPING_ERR_INVALID_ARG;
    };
    // SAFETY: `candidate_ids` and `out_scores` are non-null, aligned, and bounded by `isize::MAX`.
    let cands = unsafe { core::slice::from_raw_parts(candidate_ids, count) };
    let scores = unsafe { core::slice::from_raw_parts_mut(out_scores, count) };
    h.model.score_candidates_slice(&st.query, cands, scores);
    HX_TYPING_OK
}

/// Advance the CIFG-LSTM by one word (`word_id`) from `prev_slot` into the next ring slot.
///
/// # Safety
/// `handle` and `out_next_slot` must be valid non-null pointers.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn hx_hxnm_step(
    handle: *mut HxHxnmHandle,
    prev_slot: u32,
    word_id: u32,
    out_next_slot: *mut u32,
) -> i32 {
    if handle.is_null() || out_next_slot.is_null() {
        return HX_TYPING_ERR_NULL;
    }
    // SAFETY: `handle` checked non-null.
    let h = unsafe { &mut *handle };
    let Some(next) = h.ring.push_step(&h.model, prev_slot as usize, word_id) else {
        return HX_TYPING_ERR_INVALID_ARG;
    };
    // SAFETY: `out_next_slot` checked non-null.
    unsafe {
        *out_next_slot = next as u32;
    }
    HX_TYPING_OK
}

/// Scan all `V = 20,000` words against `slot`'s `q_{t-1}` and write top-`k` (`1..=16`) predictions.
///
/// # Safety
/// `handle`, `out_word_ids` (`k` elements), `out_scores` (`k` elements), and `out_count` must be valid.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn hx_hxnm_next_words(
    handle: *const HxHxnmHandle,
    slot: u32,
    k: usize,
    out_word_ids: *mut u32,
    out_scores: *mut i32,
    out_count: *mut usize,
) -> i32 {
    if handle.is_null() || out_word_ids.is_null() || out_scores.is_null() || out_count.is_null() {
        return HX_TYPING_ERR_NULL;
    }
    if !valid_slice_len::<u32>(k)
        || !valid_slice_len::<i32>(k)
        || k > 16
        || (slot as usize) >= HXNM_RING_SLOTS
        || !handle.is_aligned()
        || !out_word_ids.is_aligned()
        || !out_scores.is_aligned()
        || !out_count.is_aligned()
    {
        return HX_TYPING_ERR_INVALID_ARG;
    }
    // SAFETY: Pointers, alignments, and `isize::MAX` byte-size bounds validated above.
    let h = unsafe { &*handle };
    let Some(st) = h.ring.slot(slot as usize) else {
        return HX_TYPING_ERR_INVALID_ARG;
    };
    let mut pairs = [(0u32, 0i32); 16];
    let n = h.model.next_word_top_k(&st.query, k, &mut pairs[..k]);
    // SAFETY: `out_word_ids` and `out_scores` are non-null, aligned, and have `k <= 16` valid slots.
    let word_ids_out = unsafe { core::slice::from_raw_parts_mut(out_word_ids, k) };
    let scores_out = unsafe { core::slice::from_raw_parts_mut(out_scores, k) };
    for (i, &(wid, sc)) in pairs[..n].iter().enumerate() {
        word_ids_out[i] = wid;
        scores_out[i] = sc;
    }
    // SAFETY: `out_count` is non-null and aligned.
    unsafe {
        *out_count = n;
    }
    HX_TYPING_OK
}

/// Exact causal 2-word retroactive score from `slot_t_minus_2` for `count` (`1..=6`) `t-1` candidates.
///
/// # Safety
/// `handle`, `prev_candidates` (`count` elements), and `out_joint_scores` (`count` elements) must be valid.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn hx_hxnm_retro_score(
    handle: *const HxHxnmHandle,
    slot_t_minus_2: u32,
    prev_candidates: *const u32,
    count: usize,
    curr_word_id: u32,
    out_joint_scores: *mut i32,
) -> i32 {
    if handle.is_null() || prev_candidates.is_null() || out_joint_scores.is_null() {
        return HX_TYPING_ERR_NULL;
    }
    if !valid_slice_len::<u32>(count)
        || !valid_slice_len::<i32>(count)
        || count > HXNM_MAX_RETRO
        || (slot_t_minus_2 as usize) >= HXNM_RING_SLOTS
        || !handle.is_aligned()
        || !prev_candidates.is_aligned()
        || !out_joint_scores.is_aligned()
    {
        return HX_TYPING_ERR_INVALID_ARG;
    }
    // SAFETY: Pointers, alignments, and `isize::MAX` byte-size bounds validated above.
    let h = unsafe { &*handle };
    let Some(st) = h.ring.slot(slot_t_minus_2 as usize) else {
        return HX_TYPING_ERR_INVALID_ARG;
    };
    // SAFETY: `prev_candidates` and `out_joint_scores` are non-null, aligned, and bounded by `isize::MAX`.
    let cands = unsafe { core::slice::from_raw_parts(prev_candidates, count) };
    let out = unsafe { core::slice::from_raw_parts_mut(out_joint_scores, count) };
    let (scores, n) = h.model.score_retroactive_2word(st, cands, curr_word_id);
    out[..n].copy_from_slice(&scores[..n]);
    HX_TYPING_OK
}
