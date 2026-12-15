//! One still image of a source, through the same filter a recording would use.

use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_core_graphics::{
    CGBitmapContextCreate, CGBlendMode, CGColorSpace, CGContext, CGImage, CGImageAlphaInfo,
    kCGColorSpaceSRGB,
};
use screencapturekit::screenshot_manager::SCScreenshotManager;
use screencapturekit::shareable_content::SCShareableContent;
use screencapturekit::stream::configuration::SCStreamConfiguration;

use crate::error::Error;
use crate::native::Target;
use crate::plan::{Encoder, Exclusions, Source, SourcePlan};

/// A screenshot, tightly packed premultiplied sRGB RGBA.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Image {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// Takes one screenshot of `source` with `ScreenCaptureKit`, leaving out `exclude` as a recording
/// would, with its long edge at most `long_edge` pixels (`None`: the source's own pixels). The
/// cursor is drawn.
///
/// # Errors
///
/// Returns an error for a missing source or permission, an empty region, or a failed capture.
pub fn screenshot(
    source: &Source,
    exclude: &Exclusions,
    long_edge: Option<u32>,
) -> Result<Image, Error> {
    screenshot_with(source, exclude, long_edge, true)
}

/// [`screenshot`], drawing the cursor only with `cursor`.
///
/// # Errors
///
/// As [`screenshot`].
pub fn screenshot_with(
    source: &Source,
    exclude: &Exclusions,
    long_edge: Option<u32>,
    cursor: bool,
) -> Result<Image, Error> {
    let content =
        SCShareableContent::get().map_err(|error| Error::ShareableContent(error.to_string()))?;
    let target = Target::find(
        &content,
        SourcePlan {
            source: *source,
            long_edge,
            encoder: Encoder::default(),
            quality: crate::HEVC_QUALITY,
        },
        exclude,
    )?;
    let mut config = target.configure(SCStreamConfiguration::new().with_shows_cursor(cursor));
    if matches!(source, Source::Window(_)) {
        // Keep single-window screenshots pixel-exact 1:1 with `window.frame`
        // rather than shrinking window + drop shadow into `window.frame`.
        config = config
            .with_ignores_shadows_single_window(true)
            .map_err(|error| Error::ConfigureStream(error.to_string()))?;
    }
    let image = SCScreenshotManager::capture_image(&target.filter, &config)
        .map_err(|error| Error::Screenshot(error.to_string()))?;
    let width = u32::try_from(image.width()).map_err(|_| Error::InvalidDimensions)?;
    let height = u32::try_from(image.height()).map_err(|_| Error::InvalidDimensions)?;
    if width == 0 || height == 0 {
        return Err(Error::Screenshot("empty image".into()));
    }
    // SAFETY: ScreenCaptureKit owns a retained CGImage for this entire draw.
    let source = unsafe { &*image.as_ptr().cast::<CGImage>() };
    let rgba = srgb_pixels(source, width, height)?;
    Ok(Image {
        width,
        height,
        rgba,
    })
}

/// The bridge's rgba_data renders into uncalibrated DeviceRGB. Convert while
/// the source still carries its color space, before cropping or compositing.
fn srgb_pixels(image: &CGImage, width: u32, height: u32) -> Result<Vec<u8>, Error> {
    let stride = width as usize * 4;
    let len = stride
        .checked_mul(height as usize)
        .ok_or(Error::InvalidDimensions)?;
    let mut pixels = vec![0; len];
    // SAFETY: Core Graphics exports this immutable color space name on macOS.
    let space = CGColorSpace::with_name(Some(unsafe { kCGColorSpaceSRGB }))
        .ok_or_else(|| Error::Screenshot("sRGB unavailable".into()))?;
    // SAFETY: each row holds width RGBA8 pixels. The context is dropped
    // before the buffer is read, moved or released.
    let context = unsafe {
        CGBitmapContextCreate(
            pixels.as_mut_ptr().cast(),
            width as usize,
            height as usize,
            8,
            stride,
            Some(&space),
            CGImageAlphaInfo::PremultipliedLast.0,
        )
    }
    .ok_or_else(|| Error::Screenshot("could not create sRGB bitmap".into()))?;
    let bounds = CGRect::new(CGPoint::ZERO, CGSize::new(width.into(), height.into()));
    CGContext::set_blend_mode(Some(&context), CGBlendMode::Copy);
    CGContext::draw_image(Some(&context), bounds, Some(image));
    drop(context);
    Ok(pixels)
}

#[test]
fn screenshot_converts_display_p3_to_srgb() {
    use objc2_core_graphics::{CGBitmapContextCreateImage, kCGColorSpaceDisplayP3};
    // Set raw P3 components: set_rgb_fill_color takes DeviceRGB and would
    // convert the test color before it even reaches the screenshot path.
    let mut pixel = [204u8, 102, 51, 255];
    // SAFETY: the four-byte buffer outlives the 1x1 RGBA8 bitmap context.
    let context = unsafe {
        let space = CGColorSpace::with_name(Some(kCGColorSpaceDisplayP3)).unwrap();
        CGBitmapContextCreate(
            pixel.as_mut_ptr().cast(),
            1,
            1,
            8,
            4,
            Some(&space),
            CGImageAlphaInfo::PremultipliedLast.0,
        )
        .unwrap()
    };
    let image = CGBitmapContextCreateImage(Some(&context)).unwrap();
    let result = srgb_pixels(&image, 1, 1).unwrap();
    // Merely relabeling the original would leave [204, 102, 51].
    for (actual, expected) in result.iter().zip([219, 94, 31, 255]) {
        assert!(actual.abs_diff(expected) <= 3, "{result:?}");
    }
}
