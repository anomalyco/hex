//! Offline OCR. Only the macOS picker currently requests text recognition.

#[cfg(target_os = "linux")]
mod tesseract;

#[cfg(target_os = "macos")]
mod vision;

#[cfg(target_os = "macos")]
pub(crate) use vision::{prewarm, recognize};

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
    fn prewarm_then_recognize_reads_the_settings_fixture() {
        prewarm();
        prewarm();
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
