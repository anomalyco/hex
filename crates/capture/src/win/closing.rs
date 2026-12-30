//! Ending Windows.Graphics.Capture objects when they go out of scope.
//!
//! Releasing the last reference to a capture session, frame pool, frame, or
//! WinRT D3D11 device does not end it: Windows keeps its threads, handles, and
//! memory until `Close` is called. These wrappers call it on every way out, so
//! an error or a timeout ends a capture as completely as success does.

use std::ops::Deref;
use std::sync::{Mutex, PoisonError};

use windows::Foundation::{IClosable, TypedEventHandler};
use windows::Graphics::Capture::Direct3D11CaptureFramePool;
use windows::Win32::System::Com::CoIncrementMTAUsage;
use windows::core::{IInspectable, Interface};

/// A WinRT object that is closed, not only released, when dropped.
pub(super) struct Closing<T: Interface>(pub(super) T);

impl<T: Interface> Deref for Closing<T> {
    type Target = T;

    fn deref(&self) -> &T {
        &self.0
    }
}

impl<T: Interface> Drop for Closing<T> {
    fn drop(&mut self) {
        if let Ok(closable) = self.0.cast::<IClosable>() {
            let _ = closable.Close();
        }
    }
}

/// A frame pool's `FrameArrived` handler, removed when dropped. Drop it before
/// the pool closes.
pub(super) struct FrameArrived {
    pool: Direct3D11CaptureFramePool,
    token: i64,
}

impl FrameArrived {
    pub(super) fn new(
        pool: &Direct3D11CaptureFramePool,
        handler: &TypedEventHandler<Direct3D11CaptureFramePool, IInspectable>,
    ) -> windows::core::Result<Self> {
        let token = pool.FrameArrived(handler)?;
        Ok(Self {
            pool: pool.clone(),
            token,
        })
    }
}

impl Drop for FrameArrived {
    fn drop(&mut self) {
        let _ = self.pool.RemoveFrameArrived(self.token);
    }
}

/// Keeps the process's multithreaded apartment alive until Hex exits. Threads
/// that never initialize COM themselves run in it.
///
/// The `windows` crate caches WinRT factories for the whole process. If the
/// last thread in the apartment leaves it, Windows unloads the DLLs behind
/// those factories and the next capture calls freed code. One reference is
/// taken for the whole process and deliberately never given back.
pub(super) fn keep_process_mta() -> windows::core::Result<()> {
    static KEPT: Mutex<bool> = Mutex::new(false);
    let mut kept = KEPT.lock().unwrap_or_else(PoisonError::into_inner);
    if !*kept {
        unsafe { CoIncrementMTAUsage() }?;
        *kept = true;
    }
    Ok(())
}
