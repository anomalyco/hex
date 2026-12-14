//! Offline OCR. Only the macOS picker currently requests text recognition.

#[cfg(target_os = "linux")]
mod tesseract;

#[cfg(target_os = "macos")]
pub(crate) fn recognize(png: &[u8]) -> anyhow::Result<String> {
    use std::ffi::{CStr, c_char};

    unsafe extern "C" {
        fn hex_vision_text(bytes: *const u8, count: usize) -> *mut c_char;
    }

    // SAFETY: Vision finishes before the slice expires. The bridge returns
    // either null on failure or an owned, NUL-terminated strdup allocation.
    let result = unsafe { hex_vision_text(png.as_ptr(), png.len()) };
    anyhow::ensure!(!result.is_null(), "Vision could not read the screenshot");
    // SAFETY: Copy the UTF-8 text before releasing the allocation exactly once.
    let text = unsafe {
        let text = CStr::from_ptr(result).to_string_lossy().into_owned();
        libc::free(result.cast());
        text
    };
    Ok(text)
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;

    #[test]
    fn vision_reads_the_settings_fixture() {
        let png = include_bytes!("../tests/golden/rune-mac-settings-dark.png");
        let text = recognize(png).unwrap();
        assert!(text.contains("General") && text.contains("History"));
    }

    #[test]
    fn empty_image_is_distinct_from_invalid_data() {
        let white =
            crate::screenshots::save::encode(400, 200, &vec![255; 400 * 200 * 4], 2.0).unwrap();
        assert_eq!(recognize(&white).unwrap(), "");
        assert!(recognize(b"not a PNG").is_err());
    }
}
