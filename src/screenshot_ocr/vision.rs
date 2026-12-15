//! macOS Vision backend. Vision's first accurate request pays for loading its
//! models, so [`prewarm`] does a real recognition on a code-generated fixture
//! in the background and first requests wait for it instead of racing it.

use std::ffi::{CStr, c_char};
use std::sync::{Mutex, Once};
use std::thread;

unsafe extern "C" {
    fn hex_vision_text(bytes: *const u8, count: usize) -> *mut c_char;
    fn hex_vision_warm() -> i32;
}

// Only worker threads acquire this lock. Whichever request reaches Vision
// first warms the engine, and a real request may beat the synthetic one.
static WARM: Mutex<bool> = Mutex::new(false);
static START: Once = Once::new();

/// Starts one background warmup if no recognition has warmed Vision yet.
/// Returns immediately; callers that arrive while it runs wait for it.
pub(crate) fn prewarm() {
    START.call_once(|| {
        let _ = thread::Builder::new()
            .name("hex-vision-prewarm".into())
            .spawn(|| {
                let mut warm = WARM.lock().unwrap_or_else(|error| error.into_inner());
                if !*warm {
                    // SAFETY: the bridge owns the synthetic image and returns no pointers.
                    *warm = unsafe { hex_vision_warm() } != 0;
                }
            });
    });
}

pub(crate) fn recognize(png: &[u8]) -> anyhow::Result<String> {
    let mut warm = WARM.lock().unwrap_or_else(|error| error.into_inner());
    // SAFETY: Vision finishes before the slice expires. The bridge returns
    // either null on failure or an owned, NUL-terminated strdup allocation.
    let result = unsafe { hex_vision_text(png.as_ptr(), png.len()) };
    anyhow::ensure!(!result.is_null(), "Vision could not read the screenshot");
    *warm = true;
    drop(warm);
    // SAFETY: Copy the UTF-8 text before releasing the allocation exactly once.
    let text = unsafe {
        let text = CStr::from_ptr(result).to_string_lossy().into_owned();
        libc::free(result.cast());
        text
    };
    Ok(text)
}
