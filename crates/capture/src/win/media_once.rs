//! One frame of one window, in memory, for local OCR and remote dictation context.
//!
//! Windows.Graphics.Capture composes a window's own frames, so this needs no
//! picker, no permission prompt, no file, and no display-sized frame. It is a
//! closed one-shot with its own minimal D3D11 device, frame pool, staging
//! texture, and a CPU crop and scale: no Media Foundation, no video processor,
//! no recording session, no encoder, and no second frame. That keeps it
//! independent of the recorder in this module's neighbour, and lets it run
//! where a D3D11 video device is unavailable (a WARP or basic-render adapter).
//!
//! Callers own the window choice: this takes the HWND it is given and refuses a
//! window that cannot be captured (gone, invisible, minimized, cloaked, without
//! area, or the shell itself) rather than substituting a display or PrintWindow
//! (which can be blank or stale for protected and GPU-drawn windows).

use std::time::{Duration, Instant};

use anyhow::{Context, Result, ensure};
use windows::Graphics::Capture::{
    Direct3D11CaptureFrame, Direct3D11CaptureFramePool, GraphicsCaptureItem, GraphicsCaptureSession,
};
use windows::Graphics::DirectX::Direct3D11::IDirect3DDevice;
use windows::Graphics::DirectX::DirectXPixelFormat;
use windows::Win32::Foundation::HMODULE;
use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_HARDWARE;
use windows::Win32::Graphics::Direct3D11::{
    D3D11_CPU_ACCESS_READ, D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_MAP_READ,
    D3D11_MAPPED_SUBRESOURCE, D3D11_SDK_VERSION, D3D11_TEXTURE2D_DESC, D3D11_USAGE_STAGING,
    D3D11CreateDevice, ID3D11Device, ID3D11DeviceContext, ID3D11Texture2D,
};
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC};
use windows::Win32::Graphics::Dxgi::IDXGIDevice;
use windows::Win32::System::WinRT::Direct3D11::{
    CreateDirect3D11DeviceFromDXGIDevice, IDirect3DDxgiInterfaceAccess,
};
use windows::Win32::System::WinRT::Graphics::Capture::IGraphicsCaptureItemInterop;
use windows::core::Interface;

use super::closing::{Closing, keep_process_mta};
use crate::model::RgbaFrame;

/// How long the one-shot waits for its first frame, which is all this covers:
/// the device and session are created before it, and Hex's JPEG encode happens
/// after it. Hex's attachment starts this on a thread at the dictation
/// shortcut's press; local OCR runs while the person speaks, and a remote
/// capture waits at most two seconds from submission in total (FINISH_WAIT_CAP).
const FRAME_WAIT: Duration = Duration::from_millis(1_200);
/// How often the waiting thread asks the frame pool again.
const POLL: Duration = Duration::from_millis(8);

/// Why there is no image, in the terms the attachment's statuses use.
#[derive(Debug)]
pub enum ShotError {
    /// There is no window to capture: none is in front, or it is gone,
    /// invisible, minimized, cloaked, without area, or the desktop or a
    /// taskbar.
    Empty,
    /// This Windows build or session cannot capture a window at all.
    Unsupported,
    /// No frame arrived within FRAME_WAIT.
    TimedOut,
    /// Creating the capture, waiting for a frame, or reading the pixels failed.
    Failed(String),
}

/// A window's pixels: tightly packed RGBA, at most long-edge on its long side.
pub struct WindowImage {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl std::fmt::Debug for WindowImage {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("WindowImage")
            .field("width", &self.width)
            .field("height", &self.height)
            .field("byte_len", &self.rgba.len())
            .finish()
    }
}

/// One frame of a window (an HWND), scaled so its long edge is at most
/// long-edge and never upscaled.
///
/// The caller pins the window: this captures exactly the handle it is given and
/// never asks Windows for the foreground window again, so a capture started at
/// the dictation shortcut's press cannot drift to another window.
pub fn capture_window_once(window: isize, long_edge: u32) -> Result<WindowImage, ShotError> {
    let info = super::window_info(window).ok_or(ShotError::Empty)?;
    if super::is_shell_class(&info.class)
        || info.minimized
        || info.cloaked
        || info.rect[2] < 1.0
        || info.rect[3] < 1.0
    {
        return Err(ShotError::Empty);
    }
    // The helper thread that asks for this image initializes no apartment of its
    // own: it runs in the process's, so there is nothing to undo when it exits.
    keep_process_mta()
        .map_err(|error| ShotError::Failed(format!("the WinRT apartment: {error}")))?;
    // IsSupported answers before any device or session work, so a Windows
    // session where capture is unavailable reports Unsupported, not a failure.
    match GraphicsCaptureSession::IsSupported() {
        Ok(true) => {}
        Ok(false) | Err(_) => return Err(ShotError::Unsupported),
    }
    match capture(window, long_edge) {
        Ok(Some(image)) => Ok(image),
        Ok(None) => Err(ShotError::TimedOut),
        Err(error) => Err(ShotError::Failed(format!("{error:#}"))),
    }
}

/// A D3D11 device and its WinRT projection: BGRA only, no video support, and
/// no Media Foundation, because the pixels are scaled on the CPU.
struct Device {
    /// First, so the projection closes before the device it wraps is released.
    winrt: Closing<IDirect3DDevice>,
    device: ID3D11Device,
    context: ID3D11DeviceContext,
}

impl Device {
    fn new() -> Result<Self> {
        let mut device = None;
        let mut context = None;
        unsafe {
            D3D11CreateDevice(
                None,
                D3D_DRIVER_TYPE_HARDWARE,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                None,
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut context),
            )
        }
        .context("D3D11CreateDevice")?;
        let device: ID3D11Device = device.context("no D3D11 device")?;
        let context: ID3D11DeviceContext = context.context("no D3D11 context")?;
        let dxgi: IDXGIDevice = device.cast()?;
        let winrt: IDirect3DDevice =
            unsafe { CreateDirect3D11DeviceFromDXGIDevice(&dxgi) }?.cast()?;
        Ok(Self {
            winrt: Closing(winrt),
            device,
            context,
        })
    }
}

/// None when no frame arrived within FRAME_WAIT.
///
/// Each capture object is wrapped as soon as it exists and declared after what
/// it depends on, so an early return closes them in the right order too.
fn capture(window: isize, long_edge: u32) -> Result<Option<WindowImage>> {
    let device = Device::new().context("the capture device")?;
    let interop = windows::core::factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>()
        .context("the capture interop")?;
    let item: GraphicsCaptureItem = unsafe { interop.CreateForWindow(super::hwnd(window)) }
        .context("the window's capture item")?;
    let size = item.Size().context("the window's size")?;
    ensure!(size.Width > 0 && size.Height > 0, "the window has no area");

    let pool = Closing(
        Direct3D11CaptureFramePool::CreateFreeThreaded(
            &*device.winrt,
            DirectXPixelFormat::B8G8R8A8UIntNormalized,
            2,
            size,
        )
        .context("the frame pool")?,
    );
    let session = Closing(
        pool.CreateCaptureSession(&item)
            .context("the capture session")?,
    );
    // The image is context for a dictation, so it carries no pointer; Windows 11
    // can also drop the capture border, which Windows 10 shows for the session.
    let _ = session.SetIsCursorCaptureEnabled(false);
    let _ = session.SetIsBorderRequired(false);
    session.StartCapture().context("starting the capture")?;

    let Some(frame) = wait_for_frame(&pool) else {
        return Ok(None);
    };
    let content = frame.ContentSize().context("the frame's size")?;
    let surface = frame.Surface().context("the frame's surface")?;
    let access: IDirect3DDxgiInterfaceAccess = surface.cast()?;
    let texture: ID3D11Texture2D =
        unsafe { access.GetInterface() }.context("the frame's texture")?;
    let mut desc = D3D11_TEXTURE2D_DESC::default();
    unsafe { texture.GetDesc(&mut desc) };
    // The content area is the window inside a pool texture that a resize can
    // leave padded; the helper refuses a frame with no content and one that is
    // larger than the texture it arrived in.
    let (content_width, content_height) =
        content_area((content.Width, content.Height), (desc.Width, desc.Height))?;

    // The pool recycles the frame's texture, so copy it into our own staging
    // texture, then let go of the frame's texture and close the frame, the
    // session, and the pool before the CPU reads a byte: nothing can write
    // under the readback.
    let staging = staging_texture(&device.device, desc.Width, desc.Height)?;
    unsafe { device.context.CopyResource(&staging, &texture) };
    drop(texture);
    drop(access);
    drop(surface);
    drop(frame);
    drop(session);
    drop(pool);

    let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
    unsafe {
        device
            .context
            .Map(&staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped))
    }
    .context("Map")?;
    let pitch = mapped.RowPitch as usize;
    let row_bytes = content_width as usize * 4;
    let readback = if mapped.pData.is_null() || pitch < row_bytes {
        None
    } else {
        // Only the content area is the window; a wider row's tail is padding.
        let rows = unsafe {
            std::slice::from_raw_parts(mapped.pData.cast::<u8>(), pitch * content_height as usize)
        };
        Some(rgba_from_bgra_rows(
            rows,
            pitch,
            content_width,
            content_height,
        ))
    };
    unsafe { device.context.Unmap(&staging, 0) };
    let frame = readback.context("the frame's pixels")?;

    let (width, height) = one_frame_size(content_width, content_height, long_edge)
        .context("the window is too small to capture")?;
    let image = if (width, height) == (frame.width, frame.height) {
        frame
    } else {
        crate::scale::resize(&frame, width, height)
    };
    Ok(Some(WindowImage {
        width: image.width,
        height: image.height,
        rgba: image.rgba.to_vec(),
    }))
}

/// A CPU-readable texture the size and format of a capture frame.
fn staging_texture(device: &ID3D11Device, width: u32, height: u32) -> Result<ID3D11Texture2D> {
    let desc = D3D11_TEXTURE2D_DESC {
        Width: width,
        Height: height,
        MipLevels: 1,
        ArraySize: 1,
        Format: DXGI_FORMAT_B8G8R8A8_UNORM,
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        Usage: D3D11_USAGE_STAGING,
        BindFlags: 0,
        CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
        MiscFlags: 0,
    };
    let mut texture = None;
    unsafe { device.CreateTexture2D(&desc, None, Some(&mut texture)) }
        .context("CreateTexture2D")?;
    texture.context("no staging texture")
}

/// The first frame the pool offers, or None after FRAME_WAIT without one.
fn wait_for_frame(pool: &Direct3D11CaptureFramePool) -> Option<Closing<Direct3D11CaptureFrame>> {
    let deadline = Instant::now() + FRAME_WAIT;
    loop {
        // No frame yet is the ordinary case while the session starts.
        if let Ok(frame) = pool.TryGetNextFrame() {
            return Some(Closing(frame));
        }
        if Instant::now() >= deadline {
            return None;
        }
        std::thread::sleep(POLL);
    }
}

/// The window inside a frame texture: the frame's content area, in pixels.
///
/// A frame keeps the pool's size when the window was resized after the capture
/// item was made, so the texture can hold padding around the window's pixels;
/// the content area is what to read. Content with no area, or larger than the
/// texture it arrived in, is not a picture of this window and is refused
/// rather than stretched or clipped into one.
fn content_area(content: (i32, i32), texture: (u32, u32)) -> Result<(u32, u32)> {
    let (width, height) = content;
    ensure!(width > 0 && height > 0, "the frame has no content");
    ensure!(
        width as u32 <= texture.0 && height as u32 <= texture.1,
        "the window resized during the capture ({width}x{height} in {}x{})",
        texture.0,
        texture.1
    );
    Ok((width as u32, height as u32))
}

/// One mapped staging row per output row: the first width pixels, in RGBA.
///
/// The map's rows are pitch apart, which is at least width * 4; anything past
/// that is padding the frame does not own.
fn rgba_from_bgra_rows(rows: &[u8], pitch: usize, width: u32, height: u32) -> RgbaFrame {
    let row_bytes = width as usize * 4;
    let mut rgba = Vec::with_capacity(row_bytes * height as usize);
    for row in 0..height as usize {
        let start = row * pitch;
        for pixel in rows[start..start + row_bytes].as_chunks::<4>().0 {
            rgba.extend_from_slice(&[pixel[2], pixel[1], pixel[0], 255]);
        }
    }
    RgbaFrame::new(0, width, height, rgba)
}

/// The output size for a width by height window with its long edge at most
/// long-edge px: never upscaled, never larger than long-edge, and at least one
/// pixel each side. JPEG carries any side, so the frame keeps its own aspect
/// rather than a video encoder's even sides. None for a window or a cap with
/// no size.
fn one_frame_size(width: u32, height: u32, long_edge: u32) -> Option<(u32, u32)> {
    if width == 0 || height == 0 || long_edge == 0 {
        return None;
    }
    let scale = (f64::from(long_edge) / f64::from(width.max(height))).min(1.0);
    let side = |value: u32| ((f64::from(value) * scale).round() as u32).max(1);
    Some((side(width), side(height)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_frame_never_upscales_or_exceeds_its_long_edge() {
        for (width, height, long_edge) in [
            (1920, 1080, 1280),
            (3840, 2160, 1280),
            (3840, 2160, 640),
            (1281, 1281, 1280),
            (800, 600, 1280),
            (61, 41, 1280),
            (60, 40, 1280),
            (3, 3, 3),
            (2, 2, 1280),
            (3839, 2161, 1280),
            (100, 10, 3),
            (10, 100, 5),
        ] {
            let (output_width, output_height) =
                one_frame_size(width, height, long_edge).expect("a size");
            assert!(
                output_width <= width && output_height <= height,
                "{width}x{height} upscaled to {output_width}x{output_height}"
            );
            assert!(
                output_width.max(output_height) <= long_edge,
                "{width}x{height} at {long_edge} gave {output_width}x{output_height}"
            );
            assert!(output_width >= 1 && output_height >= 1);
        }
        // Small windows keep their own size instead of being blown up, and a
        // narrow one keeps a side instead of losing it to a rounding rule.
        assert_eq!(one_frame_size(60, 40, 1280), Some((60, 40)));
        assert_eq!(one_frame_size(3840, 2160, 1280), Some((1280, 720)));
        assert_eq!(one_frame_size(1921, 1081, 1280), Some((1280, 720)));
        assert_eq!(one_frame_size(100, 10, 3), Some((3, 1)));
    }

    #[test]
    fn a_window_or_a_cap_with_no_size_has_no_frame_size() {
        assert_eq!(one_frame_size(0, 0, 1280), None);
        assert_eq!(one_frame_size(0, 500, 1280), None);
        assert_eq!(one_frame_size(500, 0, 1280), None);
        assert_eq!(one_frame_size(500, 500, 0), None);
        // A one-pixel side is a real image for JPEG, not a video frame.
        assert_eq!(one_frame_size(1, 1, 1280), Some((1, 1)));
        assert_eq!(one_frame_size(500, 1, 1280), Some((500, 1)));
    }

    #[test]
    fn a_frame_larger_than_its_texture_or_with_no_content_is_refused() {
        assert_eq!(content_area((100, 80), (100, 80)).ok(), Some((100, 80)));
        // Padding around a window that shrank after its capture item was made.
        assert_eq!(content_area((100, 80), (200, 200)).ok(), Some((100, 80)));
        assert_eq!(content_area((1, 50), (100, 100)).ok(), Some((1, 50)));
        assert_eq!(content_area((50, 1), (100, 100)).ok(), Some((50, 1)));
        assert!(content_area((0, 0), (100, 100)).is_err());
        assert!(content_area((0, 50), (100, 100)).is_err());
        assert!(content_area((50, 0), (100, 100)).is_err());
        assert!(content_area((101, 100), (100, 100)).is_err());
        assert!(content_area((100, 101), (100, 100)).is_err());
        assert!(content_area((100, 100), (0, 0)).is_err());
    }

    #[test]
    fn a_staged_row_is_unpadded_and_turned_from_bgra_to_rgba() {
        // Two 3-pixel rows with four bytes of padding after each.
        let rows = [
            1, 2, 3, 255, 4, 5, 6, 255, 7, 8, 9, 255, 0xEE, 0xEE, 0xEE, 0xEE, //
            10, 11, 12, 255, 13, 14, 15, 255, 16, 17, 18, 255, 0xEE, 0xEE, 0xEE, 0xEE,
        ];
        let frame = rgba_from_bgra_rows(&rows, 16, 3, 2);
        assert_eq!(frame.width, 3);
        assert_eq!(frame.height, 2);
        assert_eq!(
            frame.rgba.as_slice(),
            [
                3, 2, 1, 255, 6, 5, 4, 255, 9, 8, 7, 255, //
                12, 11, 10, 255, 15, 14, 13, 255, 18, 17, 16, 255,
            ]
        );
    }

    #[test]
    fn a_four_quadrant_frame_keeps_its_quadrants_when_scaled_down() {
        let (width, height) = (160_u32, 100_u32);
        let colors = [
            (255_u8, 0_u8, 0_u8),
            (0, 255, 0),
            (0, 0, 255),
            (255, 255, 255),
        ];
        let mut rgba = vec![0_u8; (width * height * 4) as usize];
        for y in 0..height as usize {
            for x in 0..width as usize {
                let slot = (if x < width as usize / 2 { 0 } else { 1 })
                    + (if y < height as usize / 2 { 0 } else { 2 });
                let (r, g, b) = colors[slot];
                let index = (y * width as usize + x) * 4;
                rgba[index..index + 4].copy_from_slice(&[r, g, b, 255]);
            }
        }
        let source = RgbaFrame::new(0, width, height, rgba);
        let scaled = crate::scale::resize(&source, 128, 80);
        assert_eq!((scaled.width, scaled.height), (128, 80));
        let at = |x: u32, y: u32| {
            let index = ((y * scaled.width + x) * 4) as usize;
            (
                scaled.rgba[index],
                scaled.rgba[index + 1],
                scaled.rgba[index + 2],
                scaled.rgba[index + 3],
            )
        };
        for (x, y) in [(32, 20), (96, 20), (32, 60), (96, 60)] {
            let slot = (if x < 64 { 0 } else { 1 }) + (if y < 40 { 0 } else { 2 });
            let (r, g, b) = colors[slot];
            assert_eq!(at(x, y), (r, g, b, 255), "{x},{y}");
        }
    }

    #[test]
    fn a_window_with_no_handle_is_empty_before_any_capture_setup() {
        assert!(matches!(
            capture_window_once(0, 1280),
            Err(ShotError::Empty)
        ));
    }
}
