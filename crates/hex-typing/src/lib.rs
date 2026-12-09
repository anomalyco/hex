#![cfg_attr(not(feature = "std"), no_std)]
#![deny(unsafe_op_in_unsafe_fn)]

#[cfg(feature = "std")]
extern crate alloc;

pub mod decoder;
pub mod ffi;
pub mod hextm;
pub mod hxkg;
pub mod hxnm;

#[cfg(feature = "std")]
pub mod mmap {
    //! Read-only file mapping (`PROT_READ, MAP_PRIVATE`) with zero external crates.
    //! Clean file-backed pages cost 0 B against XNU Jetsam `phys_footprint`.

    use std::fs::File;
    use std::io;
    use std::path::Path;

    #[cfg(unix)]
    use std::os::fd::AsRawFd;

    pub struct ReadOnlyMmap {
        #[cfg(unix)]
        ptr: *mut core::ffi::c_void,
        #[cfg(unix)]
        len: usize,
        #[cfg(not(unix))]
        buf: std::vec::Vec<u8>,
    }

    // SAFETY: Backing mapping is strictly `PROT_READ` immutable memory for `self`'s lifetime.
    unsafe impl Send for ReadOnlyMmap {}
    unsafe impl Sync for ReadOnlyMmap {}

    #[cfg(all(unix, target_pointer_width = "32"))]
    type OffT = isize;
    #[cfg(all(unix, target_pointer_width = "64"))]
    type OffT = i64;

    #[cfg(unix)]
    unsafe extern "C" {
        fn mmap(
            addr: *mut core::ffi::c_void,
            len: usize,
            prot: i32,
            flags: i32,
            fd: i32,
            offset: OffT,
        ) -> *mut core::ffi::c_void;
        fn munmap(addr: *mut core::ffi::c_void, len: usize) -> i32;
    }

    impl ReadOnlyMmap {
        pub fn open(path: impl AsRef<Path>) -> io::Result<Self> {
            let file = File::open(path.as_ref())?;
            let meta = file.metadata()?;
            let len = usize::try_from(meta.len())
                .ok()
                .filter(|&n| n <= isize::MAX as usize)
                .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "file too large"))?;
            if len == 0 {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "cannot mmap empty file",
                ));
            }
            #[cfg(unix)]
            {
                const PROT_READ: i32 = 0x01;
                const MAP_PRIVATE: i32 = 0x02;
                let map_failed = usize::MAX as *mut core::ffi::c_void;
                // SAFETY: `file` is an open read-only descriptor with verified non-zero length `len`.
                let ptr = unsafe {
                    mmap(
                        core::ptr::null_mut(),
                        len,
                        PROT_READ,
                        MAP_PRIVATE,
                        file.as_raw_fd(),
                        0,
                    )
                };
                if ptr == map_failed || ptr.is_null() {
                    return Err(io::Error::last_os_error());
                }
                Ok(Self { ptr, len })
            }
            #[cfg(not(unix))]
            {
                drop(file);
                let buf = std::fs::read(path.as_ref())?;
                Ok(Self { buf })
            }
        }

        #[inline]
        pub fn as_slice(&self) -> &[u8] {
            #[cfg(unix)]
            {
                // SAFETY: `self.ptr` points to `self.len` valid `PROT_READ` bytes until `Drop`.
                unsafe { core::slice::from_raw_parts(self.ptr.cast::<u8>(), self.len) }
            }
            #[cfg(not(unix))]
            {
                &self.buf
            }
        }

        #[inline]
        pub fn len(&self) -> usize {
            self.as_slice().len()
        }

        #[inline]
        pub fn is_empty(&self) -> bool {
            self.len() == 0
        }
    }

    impl core::ops::Deref for ReadOnlyMmap {
        type Target = [u8];

        #[inline]
        fn deref(&self) -> &[u8] {
            self.as_slice()
        }
    }

    #[cfg(unix)]
    impl Drop for ReadOnlyMmap {
        fn drop(&mut self) {
            if !self.ptr.is_null() && self.len > 0 {
                // SAFETY: `ptr` and `len` came from a successful `mmap` in `ReadOnlyMmap::open`.
                unsafe {
                    let _ = munmap(self.ptr, self.len);
                }
            }
        }
    }
}

#[cfg(all(not(feature = "std"), not(test)))]
#[panic_handler]
fn panic_abort(_info: &core::panic::PanicInfo<'_>) -> ! {
    unsafe extern "C" {
        fn abort() -> !;
    }
    // SAFETY: `abort()` is part of the C runtime on iOS/Android/POSIX and terminates immediately.
    unsafe { abort() }
}

// Prebuilt `libcore.rlib` in standard toolchains references `rust_eh_personality` even under
// `panic = "abort"`; providing this empty stub lets `no_std` staticlibs dead-strip cleanly.
#[cfg(all(not(feature = "std"), not(test)))]
#[unsafe(no_mangle)]
extern "C" fn rust_eh_personality() {}
