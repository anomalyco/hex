//! A Media Foundation source reader that decodes video on the GPU.
//!
//! The reader gets a D3D11 device through a DXGI device manager, so the decoder MFT can use
//! D3D11 video decoding and the advanced video processor converts to RGB32 on the GPU too.
//! Samples come back as DXGI surface buffers; `IMF2DBuffer::Lock2D` copies one to the CPU only
//! when a frame is kept. The processor's frame-rate conversion is turned off so decoded frames
//! keep the variable-rate recording's own times. Callers fall back to `media::reader`'s
//! software path on any error.

use std::path::Path;

use anyhow::{Context, Result};
use windows::Win32::Foundation::HMODULE;
use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_HARDWARE;
use windows::Win32::Graphics::Direct3D11::{
    D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_CREATE_DEVICE_VIDEO_SUPPORT, D3D11_SDK_VERSION,
    D3D11CreateDevice, ID3D11Device, ID3D11Multithread,
};
use windows::Win32::Media::MediaFoundation::{
    IMFAttributes, IMFDXGIDeviceManager, IMFSourceReader, IMFSourceReaderEx, IMFTransform,
    MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, MF_SOURCE_READER_D3D_MANAGER,
    MF_SOURCE_READER_ENABLE_ADVANCED_VIDEO_PROCESSING, MF_XVP_DISABLE_FRC, MFCreateAttributes,
    MFCreateDXGIDeviceManager, MFCreateSourceReaderFromURL, MFT_CATEGORY_VIDEO_PROCESSOR,
};
use windows::core::{GUID, HSTRING, Interface};

/// Opens `movie` with hardware decoding. Errors when there is no D3D11 video device or the
/// reader refuses it.
pub(crate) fn hardware_reader(movie: &Path) -> Result<IMFSourceReader> {
    let mut device = None;
    unsafe {
        D3D11CreateDevice(
            None,
            D3D_DRIVER_TYPE_HARDWARE,
            HMODULE::default(),
            D3D11_CREATE_DEVICE_BGRA_SUPPORT | D3D11_CREATE_DEVICE_VIDEO_SUPPORT,
            None,
            D3D11_SDK_VERSION,
            Some(&mut device),
            None,
            None,
        )
    }
    .context("D3D11CreateDevice")?;
    let device: ID3D11Device = device.context("no D3D11 device")?;
    // Media Foundation's decoder and processor share the device across their threads.
    let multithread: ID3D11Multithread = device.cast().context("D3D11 multithread")?;
    // Returns the previous setting, not a status.
    let _ = unsafe { multithread.SetMultithreadProtected(true) };
    let mut token = 0_u32;
    let mut manager: Option<IMFDXGIDeviceManager> = None;
    unsafe { MFCreateDXGIDeviceManager(&mut token, &mut manager) }?;
    let manager = manager.context("no DXGI device manager")?;
    unsafe { manager.ResetDevice(&device, token) }?;

    let mut attributes: Option<IMFAttributes> = None;
    unsafe { MFCreateAttributes(&mut attributes, 3) }?;
    let attributes = attributes.context("attributes")?;
    unsafe {
        attributes.SetUnknown(&MF_SOURCE_READER_D3D_MANAGER, &manager)?;
        attributes.SetUINT32(&MF_SOURCE_READER_ENABLE_ADVANCED_VIDEO_PROCESSING, 1)?;
        attributes.SetUINT32(&MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, 1)?;
    }
    unsafe { MFCreateSourceReaderFromURL(&HSTRING::from(movie.as_os_str()), &attributes) }
        .context("Could not open the movie for hardware decoding")
}

/// Turns off the video processor's frame-rate conversion on `stream`, so each decoded frame
/// keeps its own time. Call after the stream's output type is set (the reader inserts the
/// processor then). Errors when the reader has no video processor on the stream.
pub(crate) fn keep_source_frame_times(reader: &IMFSourceReader, stream: u32) -> Result<()> {
    let reader: IMFSourceReaderEx = reader.cast().context("IMFSourceReaderEx")?;
    for index in 0.. {
        let mut category = GUID::zeroed();
        let mut transform: Option<IMFTransform> = None;
        // Past the last transform this fails (MF_E_INVALIDINDEX).
        if unsafe {
            reader.GetTransformForStream(stream, index, Some(&mut category), &mut transform)
        }
        .is_err()
        {
            break;
        }
        if category != MFT_CATEGORY_VIDEO_PROCESSOR {
            continue;
        }
        let transform = transform.context("no video processor transform")?;
        let attributes =
            unsafe { transform.GetAttributes() }.context("video processor attributes")?;
        unsafe { attributes.SetUINT32(&MF_XVP_DISABLE_FRC, 1) }
            .context("disable frame-rate conversion")?;
        return Ok(());
    }
    anyhow::bail!("no video processor on the stream")
}
