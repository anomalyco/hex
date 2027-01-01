//! Offline OCR. Only the macOS picker currently requests text recognition.

#[cfg(target_os = "linux")]
mod tesseract;

#[cfg(target_os = "macos")]
mod vision;

#[cfg(target_os = "macos")]
pub(crate) use vision::{
    Error, is_cold, prewarm, recognize_qr_codes_or_text_until, recognize_until,
};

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

    /// Two version 2 QR codes, one row of modules per number, leftmost module
    /// in bit 24: `https://example.com/a` and `https://example.com/b`.
    #[rustfmt::skip]
    const QR_A: [u32; 25] = [
        0x1fdd77f, 0x105c141, 0x175655d, 0x175af5d, 0x174075d, 0x1053841, 0x1fd557f,
        0x0009400, 0x19c262f, 0x168d69a, 0x0453eec, 0x1b266a6, 0x00f50ef, 0x1e28f12,
        0x07c03bc, 0x00ad636, 0x18deffc, 0x0015510, 0x1fc3d50, 0x105a91c, 0x175d9ff,
        0x1748ce7, 0x17443ca, 0x105947e, 0x1fdeec7,
    ];
    #[rustfmt::skip]
    const QR_B: [u32; 25] = [
        0x1fd597f, 0x104f941, 0x175cf5d, 0x175de5d, 0x1753f5d, 0x1046d41, 0x1fd557f,
        0x0005300, 0x1e5739d, 0x13958a2, 0x10ef9f0, 0x04bcc0c, 0x064ded7, 0x04ab7f1,
        0x0a56116, 0x12863f1, 0x035d7ff, 0x0010115, 0x1fc8d57, 0x1042f10, 0x1748dfa,
        0x17502df, 0x17544d6, 0x105fed4, 0x1fde0ff,
    ];

    /// A white 600 x 300 PNG with each code's top left module at its point.
    fn qr_png(codes: &[(&[u32; 25], usize, usize)]) -> Vec<u8> {
        const MODULE: usize = 8;
        const WIDTH: usize = 600;
        const HEIGHT: usize = 300;
        let mut rgba = vec![255; WIDTH * HEIGHT * 4];
        for &(rows, left, top) in codes {
            for y in 0..25 * MODULE {
                for x in 0..25 * MODULE {
                    if rows[y / MODULE] >> (24 - x / MODULE) & 1 == 1 {
                        let pixel = ((top + y) * WIDTH + left + x) * 4;
                        rgba[pixel..pixel + 3].fill(0);
                    }
                }
            }
        }
        crate::screenshots::save::encode(WIDTH as u32, HEIGHT as u32, &rgba, 2.0).unwrap()
    }

    fn recognize_qr_codes_or_text(png: &[u8]) -> Result<String, Error> {
        recognize_qr_codes_or_text_until(png, Instant::now() + TEST_DEADLINE)
    }

    #[test]
    fn a_qr_code_reads_as_its_payload() {
        let png = qr_png(&[(&QR_A, 200, 50)]);
        assert_eq!(
            recognize_qr_codes_or_text(&png).unwrap(),
            "https://example.com/a"
        );
    }

    #[test]
    fn neighbouring_qr_codes_read_left_to_right_one_per_line() {
        // The right code sits slightly higher, as hand-placed ones do.
        let png = qr_png(&[(&QR_A, 40, 50), (&QR_B, 340, 42)]);
        assert_eq!(
            recognize_qr_codes_or_text(&png).unwrap(),
            "https://example.com/a\nhttps://example.com/b"
        );
    }

    #[test]
    fn without_a_qr_code_the_text_is_read() {
        let text = recognize_qr_codes_or_text(FIXTURE).unwrap();
        assert!(text.contains("General") && text.contains("History"));
    }

    #[test]
    fn empty_image_is_distinct_from_invalid_data() {
        let white =
            crate::screenshots::save::encode(400, 200, &vec![255; 400 * 200 * 4], 2.0).unwrap();
        assert_eq!(recognize(&white).unwrap(), "");
        assert_eq!(recognize(b"not a PNG"), Err(Error::Vision));
    }
}
