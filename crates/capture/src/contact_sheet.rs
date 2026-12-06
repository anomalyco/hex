//! Contact-sheet encoding and the PNG boundary required by system clipboards.
use crate::model::RgbaFrame;
use anyhow::{Context, Result, ensure};
use std::path::Path;

pub fn encode(frame: &RgbaFrame) -> Result<Vec<u8>> {
    ensure!(frame.width > 0 && frame.height > 0, "Empty contact sheet");
    ensure!(
        (frame.width as usize)
            .checked_mul(frame.height as usize)
            .and_then(|n| n.checked_mul(4))
            == Some(frame.rgba.len()),
        "Invalid contact-sheet RGBA buffer"
    );
    webp::Encoder::from_rgba(&frame.rgba, frame.width, frame.height)
        .encode_simple(false, 82.0)
        .map(|bytes| bytes.to_vec())
        .map_err(|error| anyhow::anyhow!("WebP encoding failed: {error:?}"))
}

/// Old bundles still name PNG sheets. Keep their bytes and encoding intact.
pub fn save(frame: &RgbaFrame, path: &Path) -> Result<()> {
    let bytes = if path.extension().is_some_and(|ext| ext == "webp") {
        encode(frame)?
    } else {
        crate::render::encode_png(frame)?
    };
    crate::routing::undo::write_private(path, &bytes)?;
    Ok(())
}

pub fn read_png(path: &Path) -> Result<Vec<u8>> {
    as_png(&std::fs::read(path).context("Could not read contact sheet")?)
}

/// Never advertise WebP bytes as `public.png`, `image/png`, or a Windows PNG clipboard format.
pub fn as_png(bytes: &[u8]) -> Result<Vec<u8>> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Ok(bytes.to_vec());
    }
    let features = webp::BitstreamFeatures::new(bytes).context("Invalid contact sheet")?;
    ensure!(
        u64::from(features.width()) * u64::from(features.height()) <= 32_000_000,
        "Contact sheet is too large"
    );
    let image = webp::Decoder::new(bytes)
        .decode()
        .context("Invalid WebP contact sheet")?;
    let rgba = if image.is_alpha() {
        image.to_vec()
    } else {
        image
            .chunks_exact(3)
            .flat_map(|p| [p[0], p[1], p[2], 255])
            .collect()
    };
    crate::render::encode_png(&RgbaFrame::new(0, image.width(), image.height(), rgba))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_sheet_formats_paste_as_png() {
        let frame = RgbaFrame::new(0, 32, 24, [240, 240, 240, 255].repeat(32 * 24));
        let png = crate::render::encode_png(&frame).unwrap();
        assert_eq!(as_png(&png).unwrap(), png);
        let webp = encode(&frame).unwrap();
        assert_eq!(&webp[8..12], b"WEBP");
        let pasted = as_png(&webp).unwrap();
        let decoded = crate::render::decode_png(std::io::Cursor::new(pasted)).unwrap();
        assert_eq!((decoded.width, decoded.height), (32, 24));
        assert!(as_png(b"not an image").is_err());
    }
}
