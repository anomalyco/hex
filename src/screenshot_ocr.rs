//! Offline OCR. Only the macOS picker currently requests text recognition.

#[cfg(target_os = "linux")]
mod tesseract;

#[cfg(target_os = "macos")]
mod vision;

#[cfg(target_os = "macos")]
pub(crate) use vision::{Error, is_cold, prewarm, recognize_until};

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    const FIXTURE: &[u8] = include_bytes!("../tests/golden/rune-mac-settings-dark.png");
    /// Real Vision can initialize models under heavy suite load; nextest allows
    /// Vision tests 90s before termination. Keep the production request
    /// deadlines (10s warm, 45s cold).
    const TEST_DEADLINE: Duration = Duration::from_secs(60);

    fn recognize(png: &[u8]) -> Result<String, Error> {
        recognize_until(png, Instant::now() + TEST_DEADLINE)
    }

    #[test]
    fn vision_reads_the_settings_fixture() {
        let text = recognize(FIXTURE).unwrap();
        assert!(text.contains("General") && text.contains("History"));
    }

    #[test]
    fn prewarm_then_recognize_reads_the_settings_fixture() {
        prewarm();
        prewarm();
        let text = recognize(FIXTURE).unwrap();
        assert!(text.contains("General") && text.contains("History"));
    }

    #[test]
    fn repeated_concurrent_requests_each_read_the_settings_fixture() {
        prewarm();
        let first = std::thread::spawn(|| recognize(FIXTURE));
        let second = std::thread::spawn(|| recognize(FIXTURE));
        let third = std::thread::spawn(|| recognize(FIXTURE));
        for request in [first, second, third] {
            let text = request.join().unwrap().unwrap();
            assert!(text.contains("General") && text.contains("History"));
        }
    }

    #[test]
    fn empty_image_is_distinct_from_invalid_data() {
        let white =
            crate::screenshots::save::encode(400, 200, &vec![255; 400 * 200 * 4], 2.0).unwrap();
        assert_eq!(recognize(&white).unwrap(), "");
        assert_eq!(recognize(b"not a PNG"), Err(Error::Vision));
    }
}
