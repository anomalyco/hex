//! C ABI surface for iOS Swift (`libhex_typing.a`) and Android JNI (`libhextyping.so`).
//!
//! Zero `std` requirement, `panic = "abort"` compatible, zero process/dlopen symbols.

use crate::decoder::{
    BeamScratch, DecodeReplacement, DecoderPolicy, HxnmInterpolator, KeyLayout, LanguageModel,
    MAX_TAPS, TapPoint, WordDecodeContext, decide_word, next_word_suggestions,
};
use crate::hextm::Hextm;
use crate::hxkg::Hxkg;
use crate::hxnm::{HXNM_MAX_RETRO, HXNM_RING_SLOTS, Hxnm, PreWordQuery, StateRing};

pub const HX_TYPING_ABI_VERSION: u32 = 0x0001_0000; // 0.1.0
pub const HX_TYPING_OK: i32 = 0;
pub const HX_TYPING_ERR_NULL: i32 = -1;
pub const HX_TYPING_ERR_INVALID_MODEL: i32 = -2;
pub const HX_TYPING_ERR_INVALID_ARG: i32 = -3;
pub const HX_TYPING_ERR_OOM: i32 = -4;

pub const HX_POLICY_LEGACY: u32 = 0;
pub const HX_POLICY_H1: u32 = 1;

/// Opaque handle owning a validated zero-copy `Hxnm` view and a 16-word `StateRing` (`~50 KB`).
pub struct HxHxnmHandle {
    model: Hxnm<'static>,
    ring: StateRing,
}

/// Opaque handle owning a zero-copy `.hextm` v3/v4 view, optional `.hxkg`/`.hxnm` views,
/// `KeyLayout`, `DecoderPolicy`, and bounded `BeamScratch` (`~67 KB`).
pub struct HxDecoderHandle {
    hextm: Hextm<'static>,
    hxkg: Option<Hxkg<'static>>,
    hxnm: Option<Hxnm<'static>>,
    hxnm_lambda: f32,
    hxnm_zero_query: PreWordQuery,
    layout: KeyLayout,
    policy: DecoderPolicy,
    scratch: BeamScratch,
}

const _: () = assert!(core::mem::align_of::<HxHxnmHandle>() <= 16);
const _: () = assert!(core::mem::align_of::<HxDecoderHandle>() <= 16);

unsafe extern "C" {
    fn calloc(nmemb: usize, size: usize) -> *mut core::ffi::c_void;
    fn free(ptr: *mut core::ffi::c_void);
}

#[inline]
fn valid_slice_len<T>(count: usize) -> bool {
    const { assert!(core::mem::size_of::<T>() > 0) };
    count > 0 && count <= (isize::MAX as usize) / core::mem::size_of::<T>()
}

#[inline]
fn opt_word_id(raw_id: i64, word_count: usize) -> Result<Option<u32>, i32> {
    if raw_id < 0 {
        return Ok(None);
    }
    let Ok(wid) = u32::try_from(raw_id) else {
        return Err(HX_TYPING_ERR_INVALID_ARG);
    };
    if (wid as usize) >= word_count {
        return Err(HX_TYPING_ERR_INVALID_ARG);
    }
    Ok(Some(wid))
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
    if raw.is_null() || !raw.is_aligned() {
        if !raw.is_null() {
            unsafe { free(raw.cast::<core::ffi::c_void>()) };
        }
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
        // SAFETY: `handle` was allocated by `calloc` in `hx_hxnm_open_bytes`.
        unsafe {
            core::ptr::drop_in_place(handle);
            free(handle.cast::<core::ffi::c_void>());
        }
    }
}

/// Reset the handle's `StateRing` and step `bos_word_id` (`0` = `<s>`), writing the active slot.
///
/// # Safety
/// `handle` and `out_slot` must be valid non-null aligned pointers.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn hx_hxnm_reset(
    handle: *mut HxHxnmHandle,
    bos_word_id: u32,
    out_slot: *mut u32,
) -> i32 {
    if handle.is_null() || out_slot.is_null() {
        return HX_TYPING_ERR_NULL;
    }
    if !handle.is_aligned() || !out_slot.is_aligned() {
        return HX_TYPING_ERR_INVALID_ARG;
    }
    // SAFETY: Pointers checked non-null and aligned; caller guarantees exclusive access to `handle`.
    let h = unsafe { &mut *handle };
    let slot = h.ring.reset_with_model(&h.model, Some(bos_word_id));
    // SAFETY: `out_slot` is non-null and aligned.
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
/// `handle` and `out_next_slot` must be valid non-null aligned pointers.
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
    if !handle.is_aligned() || !out_next_slot.is_aligned() {
        return HX_TYPING_ERR_INVALID_ARG;
    }
    // SAFETY: `handle` checked non-null and aligned.
    let h = unsafe { &mut *handle };
    let Some(next) = h.ring.push_step(&h.model, prev_slot as usize, word_id) else {
        return HX_TYPING_ERR_INVALID_ARG;
    };
    // SAFETY: `out_next_slot` checked non-null and aligned.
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

// ============================================================================
// `.hextm` v3/v4 Shared Spatial + Language-Model Decoder FFI
// ============================================================================

/// Open a read-only `.hextm` v3 or v4 byte buffer (`bytes[0..len]` must outlive the handle).
///
/// # Safety
/// `bytes` must point to `len` initialized immutable bytes valid until `hx_hextm_close`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn hx_hextm_open_bytes(bytes: *const u8, len: usize) -> *mut HxDecoderHandle {
    if bytes.is_null() || !valid_slice_len::<u8>(len) {
        return core::ptr::null_mut();
    }
    // SAFETY: `bytes` is non-null, `len <= isize::MAX`, and caller guarantees immutability until close.
    let slice: &'static [u8] = unsafe { core::slice::from_raw_parts(bytes, len) };
    let Ok(hextm) = Hextm::open(slice) else {
        return core::ptr::null_mut();
    };
    let lang = hextm.language();
    let layout = KeyLayout::for_language(lang);
    let policy = DecoderPolicy::h1().tuned_for_language(lang);

    // Allocate zeroed heap memory directly (`0` stack temporary for the 66 KB `BeamScratch`).
    // SAFETY: `calloc` returns zeroed aligned heap memory or NULL.
    let raw =
        unsafe { calloc(1, core::mem::size_of::<HxDecoderHandle>()) }.cast::<HxDecoderHandle>();
    if raw.is_null() || !raw.is_aligned() {
        if !raw.is_null() {
            unsafe { free(raw.cast::<core::ffi::c_void>()) };
        }
        return core::ptr::null_mut();
    }
    // SAFETY: `raw` is non-null, aligned, and `calloc` zero-initializes `scratch` (`0`/`0.0`/`false`
    // are valid representations for every field of `BeamScratch`).
    unsafe {
        core::ptr::addr_of_mut!((*raw).hextm).write(hextm);
        core::ptr::addr_of_mut!((*raw).hxkg).write(None);
        core::ptr::addr_of_mut!((*raw).hxnm).write(None);
        core::ptr::addr_of_mut!((*raw).hxnm_lambda).write(0.0);
        core::ptr::addr_of_mut!((*raw).hxnm_zero_query).write(PreWordQuery::default());
        core::ptr::addr_of_mut!((*raw).layout).write(layout);
        core::ptr::addr_of_mut!((*raw).policy).write(policy);
    }
    raw
}

/// Release a handle returned by `hx_hextm_open_bytes` (safe on NULL).
///
/// # Safety
/// `handle` must be null or a valid pointer returned by `hx_hextm_open_bytes` not yet closed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn hx_hextm_close(handle: *mut HxDecoderHandle) {
    if !handle.is_null() {
        // SAFETY: `handle` came from `calloc` in `hx_hextm_open_bytes`.
        unsafe {
            core::ptr::drop_in_place(handle);
            free(handle.cast::<core::ffi::c_void>());
        }
    }
}

/// Return `.hextm` format version (`3` or `4`), or `0` if `handle` is null/misaligned.
///
/// # Safety
/// `handle` must be null or a valid `HxDecoderHandle` pointer.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn hx_hextm_version(handle: *const HxDecoderHandle) -> u32 {
    if handle.is_null() || !handle.is_aligned() {
        return 0;
    }
    // SAFETY: `handle` is non-null and aligned.
    let h = unsafe { &*handle };
    match h.hextm {
        Hextm::V3(_) => 3,
        Hextm::V4(_) => 4,
    }
}

/// Return the model's total `word_count`, or `0` if `handle` is null/misaligned.
///
/// # Safety
/// `handle` must be null or a valid `HxDecoderHandle` pointer.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn hx_hextm_word_count(handle: *const HxDecoderHandle) -> usize {
    if handle.is_null() || !handle.is_aligned() {
        return 0;
    }
    // SAFETY: `handle` is non-null and aligned.
    let h = unsafe { &*handle };
    h.hextm.word_count()
}

/// Switch decoder policy (`0 = HX_POLICY_LEGACY`, `1 = HX_POLICY_H1`).
///
/// # Safety
/// `handle` must be null or a valid exclusive `HxDecoderHandle` pointer.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn hx_hextm_set_policy(
    handle: *mut HxDecoderHandle,
    policy_mode: u32,
) -> i32 {
    if handle.is_null() {
        return HX_TYPING_ERR_NULL;
    }
    if !handle.is_aligned() {
        return HX_TYPING_ERR_INVALID_ARG;
    }
    // SAFETY: `handle` is non-null and aligned.
    let h = unsafe { &mut *handle };
    let lang = h.hextm.language();
    h.policy = match policy_mode {
        HX_POLICY_LEGACY => DecoderPolicy::legacy().tuned_for_language(lang),
        HX_POLICY_H1 => DecoderPolicy::h1().tuned_for_language(lang),
        _ => return HX_TYPING_ERR_INVALID_ARG,
    };
    HX_TYPING_OK
}

/// Attach or detach (`bytes == NULL && len == 0`) a read-only `.hxkg` v1 key-Gaussian buffer.
///
/// # Safety
/// When non-null, `bytes[0..len]` must remain valid and immutable until `hx_hextm_close` or detach.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn hx_hextm_attach_hxkg_bytes(
    handle: *mut HxDecoderHandle,
    bytes: *const u8,
    len: usize,
) -> i32 {
    if handle.is_null() {
        return HX_TYPING_ERR_NULL;
    }
    if !handle.is_aligned() {
        return HX_TYPING_ERR_INVALID_ARG;
    }
    // SAFETY: `handle` is non-null and aligned.
    let h = unsafe { &mut *handle };
    if bytes.is_null() && len == 0 {
        h.hxkg = None;
        return HX_TYPING_OK;
    }
    if bytes.is_null() {
        return HX_TYPING_ERR_NULL;
    }
    if !valid_slice_len::<u8>(len) {
        return HX_TYPING_ERR_INVALID_ARG;
    }
    // SAFETY: `bytes` is non-null and `len <= isize::MAX`.
    let slice: &'static [u8] = unsafe { core::slice::from_raw_parts(bytes, len) };
    let Ok(kg) = Hxkg::open(slice) else {
        return HX_TYPING_ERR_INVALID_MODEL;
    };
    h.hxkg = Some(kg);
    HX_TYPING_OK
}

/// Attach or detach (`bytes == NULL && len == 0`) a read-only `.hxnm` v1 neural buffer with `lambda` in `[0, 1]`.
///
/// # Safety
/// When non-null, `bytes[0..len]` must remain valid and immutable until `hx_hextm_close` or detach.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn hx_hextm_attach_hxnm_bytes(
    handle: *mut HxDecoderHandle,
    bytes: *const u8,
    len: usize,
    lambda: f32,
) -> i32 {
    if handle.is_null() {
        return HX_TYPING_ERR_NULL;
    }
    if !handle.is_aligned() || !lambda.is_finite() || !(0.0..=1.0).contains(&lambda) {
        return HX_TYPING_ERR_INVALID_ARG;
    }
    // SAFETY: `handle` is non-null and aligned.
    let h = unsafe { &mut *handle };
    if bytes.is_null() && len == 0 {
        h.hxnm = None;
        h.hxnm_lambda = 0.0;
        return HX_TYPING_OK;
    }
    if bytes.is_null() {
        return HX_TYPING_ERR_NULL;
    }
    if !valid_slice_len::<u8>(len) {
        return HX_TYPING_ERR_INVALID_ARG;
    }
    // SAFETY: `bytes` is non-null and `len <= isize::MAX`.
    let slice: &'static [u8] = unsafe { core::slice::from_raw_parts(bytes, len) };
    let Ok(nm) = Hxnm::open(slice) else {
        return HX_TYPING_ERR_INVALID_MODEL;
    };
    let mut zero_st = crate::hxnm::HxnmState::zeroed();
    nm.init_state(&mut zero_st);
    h.hxnm_zero_query = zero_st.query;
    h.hxnm = Some(nm);
    h.hxnm_lambda = lambda;
    HX_TYPING_OK
}

/// Write UTF-8 bytes of `word_id` into `out_utf8[0..out_cap]` and store byte length in `*out_len`.
///
/// # Safety
/// `handle`, `out_utf8` (`out_cap` bytes), and `out_len` must be valid aligned pointers.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn hx_hextm_word_bytes(
    handle: *const HxDecoderHandle,
    word_id: u32,
    out_utf8: *mut u8,
    out_cap: usize,
    out_len: *mut usize,
) -> i32 {
    if handle.is_null() || out_utf8.is_null() || out_len.is_null() {
        return HX_TYPING_ERR_NULL;
    }
    if !handle.is_aligned() || !out_len.is_aligned() || !valid_slice_len::<u8>(out_cap) {
        return HX_TYPING_ERR_INVALID_ARG;
    }
    // SAFETY: Pointers, alignment, and `out_cap` validated above.
    let h = unsafe { &*handle };
    // SAFETY: `out_utf8` is non-null and `out_cap <= isize::MAX`.
    let buf = unsafe { core::slice::from_raw_parts_mut(out_utf8, out_cap) };
    let Some(n) = h.hextm.word_bytes(word_id, buf) else {
        return HX_TYPING_ERR_INVALID_ARG;
    };
    // SAFETY: `out_len` is non-null and aligned.
    unsafe {
        *out_len = n;
    }
    HX_TYPING_OK
}

/// Predict up to `k` (`1..=16`) next-word IDs given `prev2_id` (`<0` = none) and `prev1_id` (`<0` = none).
///
/// # Safety
/// `handle`, `out_word_ids` (`k` elements), and `out_count` must be valid aligned pointers.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn hx_hextm_next_words(
    handle: *const HxDecoderHandle,
    prev2_id: i64,
    prev1_id: i64,
    k: usize,
    out_word_ids: *mut u32,
    out_count: *mut usize,
) -> i32 {
    if handle.is_null() || out_word_ids.is_null() || out_count.is_null() {
        return HX_TYPING_ERR_NULL;
    }
    if !handle.is_aligned()
        || !out_word_ids.is_aligned()
        || !out_count.is_aligned()
        || !valid_slice_len::<u32>(k)
        || k > 16
    {
        return HX_TYPING_ERR_INVALID_ARG;
    }
    // SAFETY: Pointers, alignments, and `k` validated above.
    let h = unsafe { &*handle };
    let wc = h.hextm.word_count();
    let p2 = match opt_word_id(prev2_id, wc) {
        Ok(v) => v,
        Err(e) => return e,
    };
    let p1 = match opt_word_id(prev1_id, wc) {
        Ok(v) => v,
        Err(e) => return e,
    };
    let interp_opt = h
        .hxnm
        .as_ref()
        .filter(|_| h.hxnm_lambda > 0.0)
        .map(|m| HxnmInterpolator::new(m, h.hxnm_lambda));
    let hx_ctx = interp_opt.as_ref().map(|i| (i, &h.hxnm_zero_query));

    // SAFETY: `out_word_ids` is non-null, aligned, and holds `k` elements.
    let out_slice = unsafe { core::slice::from_raw_parts_mut(out_word_ids, k) };
    let n = next_word_suggestions(&h.hextm, p2, p1, hx_ctx, k, out_slice);
    // SAFETY: `out_count` is non-null and aligned.
    unsafe {
        *out_count = n;
    }
    HX_TYPING_OK
}

/// Decode a single UTF-8 token (`typed_utf8[0..typed_len]`), optionally with `tap_count` `(x, y)` pairs
/// (`tap_xy` = `[x0, y0, x1, y1, ...]`, or `NULL` with `tap_count == 0` for center taps), writing the
/// resulting UTF-8 word/split (or original token if unchanged) into `out_utf8[0..*out_len]`.
///
/// # Safety
/// Non-null pointers must be valid, aligned, and properly sized for their element counts.
#[allow(clippy::too_many_arguments)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn hx_hextm_decode_word(
    handle: *mut HxDecoderHandle,
    typed_utf8: *const u8,
    typed_len: usize,
    tap_xy: *const f32,
    tap_count: usize,
    prev2_id: i64,
    prev1_id: i64,
    literal_is_valid: i32,
    out_utf8: *mut u8,
    out_cap: usize,
    out_len: *mut usize,
    out_replaced: *mut i32,
) -> i32 {
    if handle.is_null()
        || typed_utf8.is_null()
        || out_utf8.is_null()
        || out_len.is_null()
        || out_replaced.is_null()
    {
        return HX_TYPING_ERR_NULL;
    }
    if !handle.is_aligned()
        || !out_len.is_aligned()
        || !out_replaced.is_aligned()
        || !valid_slice_len::<u8>(out_cap)
        || typed_len > (isize::MAX as usize)
    {
        return HX_TYPING_ERR_INVALID_ARG;
    }
    if tap_count > 0 {
        if tap_xy.is_null() {
            return HX_TYPING_ERR_NULL;
        }
        let Some(xy_elems) = tap_count.checked_mul(2) else {
            return HX_TYPING_ERR_INVALID_ARG;
        };
        if !tap_xy.is_aligned() || tap_count > MAX_TAPS || !valid_slice_len::<f32>(xy_elems) {
            return HX_TYPING_ERR_INVALID_ARG;
        }
    } else if !tap_xy.is_null() && !tap_xy.is_aligned() {
        return HX_TYPING_ERR_INVALID_ARG;
    }

    // SAFETY: `typed_utf8` is non-null and `typed_len <= isize::MAX`.
    let typed_bytes = unsafe { core::slice::from_raw_parts(typed_utf8, typed_len) };
    let Ok(raw_token) = core::str::from_utf8(typed_bytes) else {
        return HX_TYPING_ERR_INVALID_ARG;
    };

    // SAFETY: `handle` is non-null and aligned.
    let h = unsafe { &mut *handle };
    let wc = h.hextm.word_count();
    let p2 = match opt_word_id(prev2_id, wc) {
        Ok(v) => v,
        Err(e) => return e,
    };
    let p1 = match opt_word_id(prev1_id, wc) {
        Ok(v) => v,
        Err(e) => return e,
    };

    let mut taps_buf = [TapPoint::new(0.0, 0.0); MAX_TAPS];
    let taps_opt: Option<&[TapPoint]> = if tap_count > 0 {
        // SAFETY: `tap_xy` is non-null, aligned, and `tap_count * 2` fits within `isize::MAX`.
        let xy = unsafe { core::slice::from_raw_parts(tap_xy, tap_count * 2) };
        for i in 0..tap_count {
            let x = xy[2 * i];
            let y = xy[2 * i + 1];
            if !x.is_finite() || !y.is_finite() {
                return HX_TYPING_ERR_INVALID_ARG;
            }
            taps_buf[i] = TapPoint::new(x, y);
        }
        Some(&taps_buf[..tap_count])
    } else {
        None
    };

    let mut p2_buf = [0u8; 128];
    let p2_str = p2
        .and_then(|id| h.hextm.word_bytes(id, &mut p2_buf).map(|n| &p2_buf[..n]))
        .and_then(|b| core::str::from_utf8(b).ok());
    let mut p1_buf = [0u8; 128];
    let p1_str = p1
        .and_then(|id| h.hextm.word_bytes(id, &mut p1_buf).map(|n| &p1_buf[..n]))
        .and_then(|b| core::str::from_utf8(b).ok());

    let interp_opt = h
        .hxnm
        .as_ref()
        .filter(|_| h.hxnm_lambda > 0.0)
        .map(|m| HxnmInterpolator::new(m, h.hxnm_lambda));
    let hx_ctx = interp_opt.as_ref().map(|i| (i, &h.hxnm_zero_query));

    let ctx = WordDecodeContext {
        prev2_id: p2,
        prev1_id: p1,
        prev2_str: p2_str,
        prev1_str: p1_str,
        starts_sentence: p1.is_none(),
        literal_is_valid: literal_is_valid != 0,
        right_shift_is_proper_noun: false,
        hxnm: hx_ctx,
    };

    let dec = decide_word(
        &h.hextm,
        &h.layout,
        h.hxkg.as_ref(),
        &h.policy,
        &mut h.scratch,
        raw_token,
        taps_opt,
        &ctx,
        &|_| true,
    );

    // SAFETY: `out_utf8` is non-null and `out_cap <= isize::MAX`.
    let out_buf = unsafe { core::slice::from_raw_parts_mut(out_utf8, out_cap) };
    let (written, replaced_flag) = match dec.replacement {
        DecodeReplacement::None => {
            if typed_bytes.len() > out_buf.len() {
                return HX_TYPING_ERR_INVALID_ARG;
            }
            out_buf[..typed_bytes.len()].copy_from_slice(typed_bytes);
            (typed_bytes.len(), 0)
        }
        DecodeReplacement::Static(s) => {
            let b = s.as_bytes();
            if b.len() > out_buf.len() {
                return HX_TYPING_ERR_INVALID_ARG;
            }
            out_buf[..b.len()].copy_from_slice(b);
            (b.len(), 1)
        }
        DecodeReplacement::Word(wid) => {
            let Some(n) = h.hextm.word_bytes(wid, out_buf) else {
                return HX_TYPING_ERR_INVALID_ARG;
            };
            (n, 1)
        }
        DecodeReplacement::Split {
            left_id,
            right_id,
            preserve_right_capital,
        } => {
            let Some(n1) = h.hextm.word_bytes(left_id, out_buf) else {
                return HX_TYPING_ERR_INVALID_ARG;
            };
            if n1 + 1 >= out_buf.len() {
                return HX_TYPING_ERR_INVALID_ARG;
            }
            out_buf[n1] = b' ';
            let Some(n2) = h.hextm.word_bytes(right_id, &mut out_buf[n1 + 1..]) else {
                return HX_TYPING_ERR_INVALID_ARG;
            };
            if preserve_right_capital && n2 > 0 {
                out_buf[n1 + 1] = out_buf[n1 + 1].to_ascii_uppercase();
            }
            (n1 + 1 + n2, 1)
        }
    };

    // SAFETY: `out_len` and `out_replaced` are non-null and aligned.
    unsafe {
        *out_len = written;
        *out_replaced = replaced_flag;
    }
    HX_TYPING_OK
}
