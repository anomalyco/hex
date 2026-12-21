//! The signed-in Windows user's proxy sign-in through SSPI: the current
//! logon's credentials (no user name or password is read or asked for), a
//! security context for `HTTP/<proxy host>`, and a token per step.

use std::io;
use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation::{SEC_E_OK, SEC_I_CONTINUE_NEEDED};
use windows_sys::Win32::Security::Authentication::Identity::{
    AcquireCredentialsHandleW, DeleteSecurityContext, FreeContextBuffer, FreeCredentialsHandle,
    ISC_REQ_ALLOCATE_MEMORY, ISC_REQ_CONNECTION, InitializeSecurityContextW, SECBUFFER_TOKEN,
    SECBUFFER_VERSION, SECPKG_CRED_OUTBOUND, SECURITY_NATIVE_DREP, SecBuffer, SecBufferDesc,
};
use windows_sys::Win32::Security::Credentials::SecHandle;

use super::{Handshake, Scheme};

/// Starts signing in to the proxy at `host` with `scheme`.
pub(super) fn start(scheme: Scheme, host: &str) -> io::Result<Box<dyn Handshake>> {
    let package = wide(scheme.name());
    let mut credentials = SecHandle::default();
    let mut expiry = 0i64;
    // SAFETY: `package` is NUL-terminated and outlives the call; a null
    // principal and auth data select the current logon's credentials, and
    // `credentials`/`expiry` are valid out-parameters.
    let status = unsafe {
        AcquireCredentialsHandleW(
            null(),
            package.as_ptr(),
            SECPKG_CRED_OUTBOUND,
            null(),
            null(),
            None,
            null(),
            &mut credentials,
            &mut expiry,
        )
    };
    if status != SEC_E_OK {
        return Err(failure("AcquireCredentialsHandle", status));
    }
    Ok(Box::new(Sspi {
        credentials,
        context: None,
        target: wide(&format!("HTTP/{host}")),
    }))
}

struct Sspi {
    credentials: SecHandle,
    context: Option<SecHandle>,
    /// The proxy's service name, NUL-terminated UTF-16.
    target: Vec<u16>,
}

impl Handshake for Sspi {
    fn step(&mut self, challenge: Option<&[u8]>) -> io::Result<Vec<u8>> {
        let mut input = challenge.map(|token| SecBuffer {
            cbBuffer: u32::try_from(token.len()).unwrap_or(u32::MAX),
            BufferType: SECBUFFER_TOKEN,
            pvBuffer: token.as_ptr().cast_mut().cast(),
        });
        let input_desc = input.as_mut().map(|buffer| SecBufferDesc {
            ulVersion: SECBUFFER_VERSION,
            cBuffers: 1,
            pBuffers: buffer,
        });
        let mut output = SecBuffer {
            cbBuffer: 0,
            BufferType: SECBUFFER_TOKEN,
            pvBuffer: null_mut(),
        };
        let mut output_desc = SecBufferDesc {
            ulVersion: SECBUFFER_VERSION,
            cBuffers: 1,
            pBuffers: &mut output,
        };
        let mut context = self.context.unwrap_or_default();
        let mut attributes = 0u32;
        let mut expiry = 0i64;
        // SAFETY: every pointer is to a live local or field for the call's
        // length; SSPI only reads the input token, allocates the output
        // token (freed below), and writes the new context into `context`.
        let status = unsafe {
            InitializeSecurityContextW(
                &self.credentials,
                self.context
                    .as_ref()
                    .map_or(null(), |context| context as *const _),
                self.target.as_ptr(),
                ISC_REQ_ALLOCATE_MEMORY | ISC_REQ_CONNECTION,
                0,
                SECURITY_NATIVE_DREP,
                input_desc.as_ref().map_or(null(), |desc| desc as *const _),
                0,
                &mut context,
                &mut output_desc,
                &mut attributes,
                &mut expiry,
            )
        };
        let token = if output.pvBuffer.is_null() {
            Vec::new()
        } else {
            // SAFETY: SSPI allocated `cbBuffer` bytes at `pvBuffer`; they are
            // copied out before FreeContextBuffer releases them.
            let token = unsafe {
                std::slice::from_raw_parts(output.pvBuffer.cast::<u8>(), output.cbBuffer as usize)
            }
            .to_vec();
            // SAFETY: allocated by SSPI for ISC_REQ_ALLOCATE_MEMORY.
            unsafe { FreeContextBuffer(output.pvBuffer) };
            token
        };
        if status != SEC_E_OK && status != SEC_I_CONTINUE_NEEDED {
            return Err(failure("InitializeSecurityContext", status));
        }
        self.context = Some(context);
        if token.is_empty() {
            return Err(io::Error::other("Windows gave no sign-in token"));
        }
        Ok(token)
    }
}

impl Drop for Sspi {
    fn drop(&mut self) {
        // SAFETY: each handle came from SSPI above and is released once.
        unsafe {
            if let Some(context) = self.context.take() {
                DeleteSecurityContext(&context);
            }
            FreeCredentialsHandle(&self.credentials);
        }
    }
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(Some(0)).collect()
}

fn failure(call: &str, status: i32) -> io::Error {
    io::Error::other(format!("{call} failed with 0x{:08X}", status as u32))
}
