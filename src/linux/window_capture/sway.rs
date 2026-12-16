//! One silent Sway 1.12+/compatible-wlroots window frame, entirely in memory.
//!
//! Sway 1.12 introduced the foreign-toplevel image-capture source manager;
//! runtime global detection keeps Sway 1.11 and other unsupported compositors
//! on the Unsupported path.
//!
//! ext-foreign-toplevel-list-v1 supplies the capture handles but has no
//! focused/activated property. Sway's existing
//! zwlr-foreign-toplevel-management-v1 supplies that property. The two lists
//! are correlated only by a unique, complete (app_id, title) pair: an absent
//! or ambiguous match fails closed rather than photographing another window.
//! ext-image-copy-capture-v1 then captures exactly that toplevel, never an
//! output, and never opens a portal picker.

mod dispatch;
mod frame;

use std::collections::HashMap;
use std::env;
use std::fmt;
use std::io::ErrorKind;
use std::os::fd::{AsFd, AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::ptr::NonNull;
use std::time::{Duration, Instant};

use wayland_backend::client::WaylandError;
use wayland_client::backend::ObjectId;
use wayland_client::protocol::wl_buffer::WlBuffer;
use wayland_client::protocol::wl_output;
use wayland_client::protocol::wl_registry::WlRegistry;
use wayland_client::protocol::wl_shm::{self, WlShm};
use wayland_client::protocol::wl_shm_pool::WlShmPool;
use wayland_client::{
    Connection, Dispatch, DispatchError, EventQueue, Proxy, QueueHandle, WEnum,
};
use wayland_protocols::ext::foreign_toplevel_list::v1::client::ext_foreign_toplevel_handle_v1::ExtForeignToplevelHandleV1;
use wayland_protocols::ext::foreign_toplevel_list::v1::client::ext_foreign_toplevel_list_v1::ExtForeignToplevelListV1;
use wayland_protocols::ext::image_capture_source::v1::client::ext_foreign_toplevel_image_capture_source_manager_v1::ExtForeignToplevelImageCaptureSourceManagerV1;
use wayland_protocols::ext::image_copy_capture::v1::client::ext_image_copy_capture_manager_v1::{
    ExtImageCopyCaptureManagerV1, Options,
};
use wayland_protocols_wlr::foreign_toplevel::v1::client::zwlr_foreign_toplevel_manager_v1::ZwlrForeignToplevelManagerV1;

use crate::dictation::attachment::ImageAttachment;

/// The compositor part of a capture shares the attachment collector's bounded
/// budget. Pixel conversion is synchronous, finite, and size-capped below.
const TIMEOUT: Duration = Duration::from_millis(1_200);
const MAX_LONG_EDGE: u32 = 1_280;
const MAX_FRAME_BYTES: usize = 128 * 1024 * 1024;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum CaptureError {
    Empty,
    Unsupported,
    PermissionDenied,
    TimedOut,
    Failed,
}

/// Captures the activated Sway/wlroots toplevel as a memory-only JPEG. The
/// returned dimensions never exceed the smaller of long_edge and 1280; this
/// function never writes a file, clipboard, thumbnail, log, or History entry.
pub(crate) fn capture(long_edge: u32) -> Result<ImageAttachment, CaptureError> {
    if long_edge == 0 {
        return Err(failed("start", "long_edge", "zero"));
    }
    let deadline = Instant::now() + TIMEOUT;
    run(long_edge.min(MAX_LONG_EDGE), deadline)
}

fn run(long_edge: u32, deadline: Instant) -> Result<ImageAttachment, CaptureError> {
    let connection = connect(deadline)?;
    let mut queue = connection.new_event_queue::<State>();
    let mut state = State::default();
    state.progress.stage = "registry";
    let registry = connection.display().get_registry(&queue.handle(), ());
    sync(&connection, &mut queue, &mut state, deadline)?;

    // Binding every required interface before creating a source is the only
    // attempt gate. Sway 1.11 lacks the toplevel source manager; 1.12+ and
    // compatible wlroots compositors proceed only when every global is present.
    // Anything else returns Unsupported without an output capture or a portal.
    let _ext_list: ExtForeignToplevelListV1 = bind(&state, &registry, &queue.handle())?;
    let _wlr_manager: ZwlrForeignToplevelManagerV1 = bind(&state, &registry, &queue.handle())?;
    let source_manager: ExtForeignToplevelImageCaptureSourceManagerV1 =
        bind(&state, &registry, &queue.handle())?;
    let capture_manager: ExtImageCopyCaptureManagerV1 = bind(&state, &registry, &queue.handle())?;
    let shm: WlShm = bind(&state, &registry, &queue.handle())?;

    // This bounded sync delivers every initial handle and its done state.
    state.progress.stage = "toplevels";
    sync(&connection, &mut queue, &mut state, deadline)?;
    if state.ext_list_finished && state.ext_toplevels.is_empty() {
        return Err(CaptureError::PermissionDenied);
    }
    let handle = focused_handle(&state)?.clone();

    let source = source_manager.create_source(&handle, &queue.handle(), ());
    let session = capture_manager.create_session(&source, Options::empty(), &queue.handle(), ());
    state.progress.stage = "constraints";
    while !state.progress.constraints.done {
        pump(&connection, &mut queue, &mut state, deadline)?;
    }
    let (width, height) = state
        .progress
        .constraints
        .size
        .ok_or_else(|| failed(state.progress.stage, "buffer_size", "missing"))?;
    if width == 0 || height == 0 {
        return Err(CaptureError::Empty);
    }
    // wlroots 0.20 offers a session exactly one format. When this build can
    // read none of them, Unsupported and the log name what the compositor sent.
    let format = state
        .progress
        .constraints
        .formats
        .iter()
        .copied()
        .min_by_key(|format| format.preference())
        .ok_or_else(|| {
            failure(
                state.progress.stage,
                "shm_format",
                format_args!(
                    "none readable; offered={:?}",
                    state.progress.constraints.offered
                ),
            );
            CaptureError::Unsupported
        })?;

    let shared = SharedBuffer::new(&shm, &queue.handle(), width, height, format)?;
    // Sizes and the format only, so the next line in the log is attributable.
    tracing::info!(
        width,
        height,
        stride = shared.stride,
        bytes = shared.mapping.length,
        format = ?format,
        "Sway window capture frame requested"
    );
    let capture_frame = session.create_frame(&queue.handle(), ());
    capture_frame.attach_buffer(&shared.buffer);
    let oversized = |reason: &'static str| failed(state.progress.stage, "damage_buffer", reason);
    capture_frame.damage_buffer(
        0,
        0,
        i32::try_from(width).map_err(|_| oversized("width out of range"))?,
        i32::try_from(height).map_err(|_| oversized("height out of range"))?,
    );
    capture_frame.capture();
    state.progress.stage = "frame_ready";
    while !state.progress.ready {
        pump(&connection, &mut queue, &mut state, deadline)?;
    }
    if state.progress.transform.is_none() {
        return Err(failed(
            state.progress.stage,
            "transform",
            "ready without a transform",
        ));
    }
    if Instant::now() >= deadline {
        return Err(timed_out("frame_ready"));
    }
    state.progress.stage = "encode";

    // ext-image-copy-capture-v1 has no Y_INVERT flag (unlike
    // zwlr-screencopy-v1). Its SHM rows and the transform event fully describe
    // the copied pixels; there is deliberately no hidden vertical-flip guess.
    let (width, height, rgba) = frame::rgba(
        shared.mapping.bytes(),
        width,
        height,
        shared.stride,
        format,
        state.progress.transform.expect("checked above"),
        long_edge,
    )
    .map_err(|reason| failed(state.progress.stage, "rgba", reason))?;
    let image = crate::dictation::attachment::encode_jpeg(width, height, &rgba).map_err(|_| {
        failed(
            state.progress.stage,
            "encode_jpeg",
            format_args!("width={width} height={height} rgba_bytes={}", rgba.len()),
        )
    })?;
    if Instant::now() >= deadline {
        return Err(timed_out("encode"));
    }
    Ok(image)
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
struct Metadata {
    app_id: String,
    title: String,
}

impl Metadata {
    fn identifiable(&self) -> bool {
        !self.app_id.is_empty() || !self.title.is_empty()
    }
}

#[derive(Clone, Default)]
struct ExtInfo {
    pending: Metadata,
    current: Option<Metadata>,
}

struct ExtToplevel {
    handle: ExtForeignToplevelHandleV1,
    info: ExtInfo,
}

#[derive(Clone, Default)]
struct WlrInfo {
    metadata: Metadata,
    activated: bool,
}

#[derive(Default)]
struct WlrToplevel {
    pending: WlrInfo,
    current: Option<WlrInfo>,
}

#[derive(Default)]
struct Constraints {
    size: Option<(u32, u32)>,
    formats: Vec<frame::ShmFormat>,
    /// Every format the session offered, including the ones this build cannot
    /// read, so an Unsupported capture names what the compositor sent.
    offered: Vec<WEnum<wl_shm::Format>>,
    done: bool,
}

#[derive(Default)]
struct Progress {
    stage: &'static str,
    constraints: Constraints,
    transform: Option<wl_output::Transform>,
    ready: bool,
    error: Option<CaptureError>,
}

#[derive(Default)]
struct State {
    globals: HashMap<String, (u32, u32)>,
    next_sync: u64,
    sync_done: Option<u64>,
    ext_toplevels: HashMap<ObjectId, ExtToplevel>,
    wlr_toplevels: HashMap<ObjectId, WlrToplevel>,
    ext_list_finished: bool,
    progress: Progress,
}

fn focused_handle(state: &State) -> Result<&ExtForeignToplevelHandleV1, CaptureError> {
    let active: Vec<Metadata> = state
        .wlr_toplevels
        .values()
        .filter_map(|toplevel| {
            toplevel
                .current
                .as_ref()
                .filter(|info| info.activated)
                .map(|info| info.metadata.clone())
        })
        .collect();
    if active.is_empty() {
        return Err(CaptureError::Empty);
    }
    let wlr_handles = state
        .wlr_toplevels
        .values()
        .filter(|toplevel| toplevel.current.is_some())
        .count();
    let candidates: Vec<(&ExtForeignToplevelHandleV1, Metadata)> = state
        .ext_toplevels
        .values()
        .filter_map(|toplevel| {
            toplevel
                .info
                .current
                .clone()
                .map(|metadata| (&toplevel.handle, metadata))
        })
        .collect();
    let metadata: Vec<Metadata> = candidates
        .iter()
        .map(|(_, metadata)| metadata.clone())
        .collect();
    let index = focused_match(&metadata, &active, wlr_handles)?;
    Ok(candidates[index].0)
}

/// A match is safe only with exactly one identifiable activated wlr handle
/// and exactly one ext handle carrying its complete identity. Multiple active
/// handles fail closed even when only one of them has an ext counterpart.
/// Counts only reach the log: never which window, its title, or its app id.
fn focus_failed(reason: impl fmt::Display) -> CaptureError {
    failed("toplevels", "focus", reason)
}

/// Sway 1.12 keeps one handle per view in both foreign-toplevel protocols, but
/// their identity fields differ for XWayland views: the ext list reports an
/// empty app_id (`view_get_app_id` is NULL) while zwlr reports the X11 class
/// (`view_get_class`), and both report the same `view_get_title`. The complete
/// pair is therefore unmatchable for exactly those views.
///
/// The fallback below may still select one, and only when nothing else could be
/// the focused window: one activated wlr handle with a non-empty app_id and
/// title, no ext handle carrying that app_id, the same number of handles in
/// both lists (Sway creates and destroys them together), and exactly one ext
/// handle with an empty app_id and that exact, non-empty title. A title is
/// never matched by prefix or substring, and any second candidate fails closed.
fn focused_match(
    ext: &[Metadata],
    active: &[Metadata],
    wlr_handles: usize,
) -> Result<usize, CaptureError> {
    if active.len() != 1 || !active[0].identifiable() {
        return Err(focus_failed(format_args!(
            "activated={} identifiable={}",
            active.len(),
            active.first().is_some_and(Metadata::identifiable)
        )));
    }
    let focused = &active[0];
    let mut exact = ext
        .iter()
        .enumerate()
        .filter(|(_, candidate)| candidate.identifiable() && candidate == &focused);
    if let Some((index, _)) = exact.next() {
        if exact.next().is_some() {
            return Err(focus_failed("more than one complete (app_id, title) match"));
        }
        return Ok(index);
    }

    let empty_app_title_matches = ext
        .iter()
        .filter(|candidate| {
            candidate.app_id.is_empty()
                && !candidate.title.is_empty()
                && candidate.title == focused.title
        })
        .count();
    let app_id_candidates = ext
        .iter()
        .filter(|candidate| !candidate.app_id.is_empty() && candidate.app_id == focused.app_id)
        .count();
    let no_match = || {
        focus_failed(format_args!(
            "no complete (app_id, title) match among {} handles; wlr_handles={wlr_handles} empty_app_title_matches={empty_app_title_matches} app_id_candidates={app_id_candidates}",
            ext.len()
        ))
    };
    if focused.app_id.is_empty() || focused.title.is_empty() {
        return Err(no_match());
    }
    if ext.len() != wlr_handles {
        return Err(no_match());
    }
    if app_id_candidates != 0 {
        return Err(no_match());
    }
    match empty_app_title_matches {
        1 => {}
        _ => return Err(no_match()),
    }
    let index = ext
        .iter()
        .position(|candidate| {
            candidate.app_id.is_empty()
                && candidate.title == focused.title
                && !candidate.title.is_empty()
        })
        .ok_or_else(no_match)?;
    tracing::info!(
        stage = "toplevels",
        operation = "focus",
        matched = "xwayland_title",
        handles = ext.len(),
        "Sway window capture matched an XWayland toplevel by its title"
    );
    Ok(index)
}

fn bind<I>(
    state: &State,
    registry: &WlRegistry,
    handle: &QueueHandle<State>,
) -> Result<I, CaptureError>
where
    I: Proxy + 'static,
    State: Dispatch<I, ()> + 'static,
{
    let (name, version) = state
        .globals
        .get(I::interface().name)
        .copied()
        .ok_or(CaptureError::Unsupported)?;
    Ok(registry.bind(name, version.min(1), handle, ()))
}

fn sync(
    connection: &Connection,
    queue: &mut EventQueue<State>,
    state: &mut State,
    deadline: Instant,
) -> Result<(), CaptureError> {
    state.next_sync = state.next_sync.wrapping_add(1);
    let serial = state.next_sync;
    connection.display().sync(&queue.handle(), serial);
    while state.sync_done != Some(serial) {
        pump(connection, queue, state, deadline)?;
    }
    Ok(())
}

/// One bounded event-loop turn. No roundtrip or blocking_dispatch is used:
/// every socket wait, including registry setup, shares the capture deadline.
fn pump(
    connection: &Connection,
    queue: &mut EventQueue<State>,
    state: &mut State,
    deadline: Instant,
) -> Result<(), CaptureError> {
    if let Some(error) = state.progress.error.take() {
        return Err(error);
    }
    let dispatched = queue.dispatch_pending(state).map_err(|error| {
        failed(
            state.progress.stage,
            "dispatch_pending",
            dispatch_failure(&error),
        )
    })?;
    if let Some(error) = state.progress.error.take() {
        return Err(error);
    }
    // Like EventQueue::blocking_dispatch, return after dispatching events so
    // the caller can observe a completed sync/frame before waiting for more.
    if dispatched > 0 {
        return Ok(());
    }
    flush(connection, deadline, state.progress.stage)?;

    let Some(guard) = connection.prepare_read() else {
        return Ok(());
    };
    wait_fd(
        guard.connection_fd().as_raw_fd(),
        libc::POLLIN,
        deadline,
        state.progress.stage,
    )?;
    match guard.read() {
        Ok(_) => Ok(()),
        Err(WaylandError::Io(error)) if error.kind() == ErrorKind::WouldBlock => Ok(()),
        Err(error) => Err(failed(
            state.progress.stage,
            "read",
            wayland_failure(&error),
        )),
    }
}

fn flush(
    connection: &Connection,
    deadline: Instant,
    stage: &'static str,
) -> Result<(), CaptureError> {
    loop {
        match connection.flush() {
            Ok(()) => return Ok(()),
            Err(WaylandError::Io(error)) if error.kind() == ErrorKind::WouldBlock => {
                wait_fd(
                    connection.backend().poll_fd().as_raw_fd(),
                    libc::POLLOUT,
                    deadline,
                    stage,
                )?;
            }
            Err(error) => return Err(failed(stage, "flush", wayland_failure(&error))),
        }
    }
}

fn wait_fd(
    fd: RawFd,
    events: libc::c_short,
    deadline: Instant,
    stage: &'static str,
) -> Result<(), CaptureError> {
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Err(timed_out(stage));
        }
        let mut poll = libc::pollfd {
            fd,
            events,
            revents: 0,
        };
        let timeout = remaining.as_millis().clamp(1, i32::MAX as u128) as libc::c_int;
        // SAFETY: poll points to one valid pollfd for the duration of the call.
        let result = unsafe { libc::poll(&mut poll, 1, timeout) };
        if result > 0 {
            if poll.revents & (libc::POLLERR | libc::POLLHUP | libc::POLLNVAL) != 0 {
                return Err(failed(
                    stage,
                    "poll",
                    format_args!("revents={:#x}", poll.revents),
                ));
            }
            if poll.revents & events != 0 {
                return Ok(());
            }
        } else if result < 0 {
            let error = std::io::Error::last_os_error();
            if error.kind() != ErrorKind::Interrupted {
                return Err(failed(stage, "poll", error));
            }
        }
    }
}

fn connect(deadline: Instant) -> Result<Connection, CaptureError> {
    // WAYLAND_SOCKET is already connected, so the standard constructor has no
    // socket-connect wait and preserves the inherited-fd contract.
    if env::var_os("WAYLAND_SOCKET").is_some() {
        return Connection::connect_to_env().map_err(|_| CaptureError::Unsupported);
    }
    let name = env::var_os("WAYLAND_DISPLAY").ok_or(CaptureError::Unsupported)?;
    let path = if PathBuf::from(&name).is_absolute() {
        PathBuf::from(name)
    } else {
        let runtime = env::var_os("XDG_RUNTIME_DIR").ok_or(CaptureError::Unsupported)?;
        let runtime = PathBuf::from(runtime);
        if !runtime.is_absolute() {
            return Err(CaptureError::Unsupported);
        }
        runtime.join(name)
    };
    let stream = connect_stream(&path, deadline)?;
    Connection::from_socket(stream)
        .map_err(|_| failed("connect", "from_socket", "wayland display initialization"))
}

/// UnixStream::connect has no timeout. A nonblocking socket plus SO_ERROR
/// keeps even a saturated compositor socket inside the same deadline.
fn connect_stream(path: &Path, deadline: Instant) -> Result<UnixStream, CaptureError> {
    let bytes = path.as_os_str().as_bytes();
    // SAFETY: socket has no pointer arguments and returns a new owned fd.
    let raw = unsafe {
        libc::socket(
            libc::AF_UNIX,
            libc::SOCK_STREAM | libc::SOCK_CLOEXEC | libc::SOCK_NONBLOCK,
            0,
        )
    };
    if raw < 0 {
        return Err(os_failed("connect", "socket"));
    }
    // SAFETY: raw is a newly created, uniquely owned socket fd.
    let fd = unsafe { OwnedFd::from_raw_fd(raw) };
    // SAFETY: zero is a valid initial sockaddr_un; path and length are set below.
    let mut address: libc::sockaddr_un = unsafe { std::mem::zeroed() };
    address.sun_family = libc::AF_UNIX as libc::sa_family_t;
    if bytes.len() >= address.sun_path.len() {
        return Err(CaptureError::Unsupported);
    }
    for (target, source) in address.sun_path.iter_mut().zip(bytes) {
        *target = *source as libc::c_char;
    }
    let length =
        (std::mem::offset_of!(libc::sockaddr_un, sun_path) + bytes.len() + 1) as libc::socklen_t;
    // SAFETY: address is a fully initialized filesystem sockaddr_un and fd is live.
    let result = unsafe {
        libc::connect(
            fd.as_raw_fd(),
            (&address as *const libc::sockaddr_un).cast(),
            length,
        )
    };
    if result < 0 {
        let error = std::io::Error::last_os_error();
        if !matches!(
            error.raw_os_error(),
            Some(libc::EINPROGRESS | libc::EAGAIN | libc::EINTR)
        ) {
            return Err(socket_error(error));
        }
        wait_fd(fd.as_raw_fd(), libc::POLLOUT, deadline, "connect")?;
        let mut code: libc::c_int = 0;
        let mut size = std::mem::size_of::<libc::c_int>() as libc::socklen_t;
        // SAFETY: getsockopt writes one c_int to valid pointers for this live fd.
        if unsafe {
            libc::getsockopt(
                fd.as_raw_fd(),
                libc::SOL_SOCKET,
                libc::SO_ERROR,
                (&mut code as *mut libc::c_int).cast(),
                &mut size,
            )
        } < 0
        {
            return Err(os_failed("connect", "getsockopt"));
        }
        if code != 0 {
            return Err(socket_error(std::io::Error::from_raw_os_error(code)));
        }
    }
    Ok(UnixStream::from(fd))
}

/// Logs only protocol metadata: never a title, app id, image, or window id.
fn timed_out(stage: &'static str) -> CaptureError {
    tracing::warn!(stage, "Sway window capture timed out");
    CaptureError::TimedOut
}

fn socket_error(error: std::io::Error) -> CaptureError {
    match error.kind() {
        ErrorKind::PermissionDenied => CaptureError::PermissionDenied,
        ErrorKind::NotFound | ErrorKind::ConnectionRefused => CaptureError::Unsupported,
        _ => failed("connect", "connect", error),
    }
}

/// Logs one failed step. Protocol metadata, sizes, and OS error kinds only:
/// never a title, app id, image byte, or Wayland object number.
fn failure(stage: &'static str, operation: &'static str, error: impl fmt::Display) {
    tracing::warn!(stage, operation, error = %error, "Sway window capture failed");
}

fn failed(stage: &'static str, operation: &'static str, error: impl fmt::Display) -> CaptureError {
    failure(stage, operation, error);
    CaptureError::Failed
}

/// The OS error of the libc call that has just failed.
fn os_failed(stage: &'static str, operation: &'static str) -> CaptureError {
    failed(stage, operation, std::io::Error::last_os_error())
}

fn wayland_failure(error: &WaylandError) -> String {
    match error {
        WaylandError::Protocol(error) => {
            format!(
                "protocol code={} interface={}",
                error.code, error.object_interface
            )
        }
        WaylandError::Io(error) => format!("io {error}"),
    }
}

fn dispatch_failure(error: &DispatchError) -> String {
    match error {
        DispatchError::Backend(error) => wayland_failure(error),
        DispatchError::BadMessage {
            interface, opcode, ..
        } => {
            format!("malformed event interface={interface} opcode={opcode}")
        }
    }
}

struct Mapping {
    address: NonNull<u8>,
    length: usize,
}

impl Mapping {
    fn bytes(&self) -> &[u8] {
        // SAFETY: this mapping remains live for self, and the compositor has
        // sent ready before the caller requests these bytes.
        unsafe { std::slice::from_raw_parts(self.address.as_ptr(), self.length) }
    }
}

impl Drop for Mapping {
    fn drop(&mut self) {
        // SAFETY: this is the exact live mapping and length returned by mmap.
        unsafe {
            libc::munmap(self.address.as_ptr().cast(), self.length);
        }
    }
}

struct SharedBuffer {
    _fd: OwnedFd,
    mapping: Mapping,
    _pool: WlShmPool,
    buffer: WlBuffer,
    stride: usize,
}

impl SharedBuffer {
    fn new(
        shm: &WlShm,
        handle: &QueueHandle<State>,
        width: u32,
        height: u32,
        format: frame::ShmFormat,
    ) -> Result<Self, CaptureError> {
        let oversized = |reason: &'static str| failed("buffer", "size", reason);
        let stride = usize::try_from(width)
            .ok()
            .and_then(|width| width.checked_mul(format.bytes_per_pixel()))
            .ok_or_else(|| oversized("stride overflows"))?;
        let length = stride
            .checked_mul(usize::try_from(height).map_err(|_| oversized("height out of range"))?)
            .filter(|length| *length <= MAX_FRAME_BYTES)
            .ok_or_else(|| oversized("bytes over the frame cap"))?;
        let width_i32 = i32::try_from(width).map_err(|_| oversized("width out of range"))?;
        let height_i32 = i32::try_from(height).map_err(|_| oversized("height out of range"))?;
        let stride_i32 = i32::try_from(stride).map_err(|_| oversized("stride out of range"))?;
        let length_i32 = i32::try_from(length).map_err(|_| oversized("length out of range"))?;

        // SAFETY: memfd_create takes a static NUL-terminated name and flags.
        let raw = unsafe { libc::memfd_create(c"hex-window-capture".as_ptr(), libc::MFD_CLOEXEC) };
        if raw < 0 {
            return Err(os_failed("buffer", "memfd_create"));
        }
        // SAFETY: raw is a newly created, uniquely owned memfd.
        let fd = unsafe { OwnedFd::from_raw_fd(raw) };
        // SAFETY: ftruncate sets this memfd to the checked positive length.
        if unsafe { libc::ftruncate(fd.as_raw_fd(), length as libc::off_t) } < 0 {
            return Err(os_failed("buffer", "ftruncate"));
        }
        // SAFETY: mmap maps the checked memfd length read/write, shared with
        // the compositor. It is unmapped exactly once in Mapping::drop.
        let address = unsafe {
            libc::mmap(
                std::ptr::null_mut(),
                length,
                libc::PROT_READ | libc::PROT_WRITE,
                libc::MAP_SHARED,
                fd.as_raw_fd(),
                0,
            )
        };
        if address == libc::MAP_FAILED {
            return Err(os_failed("buffer", "mmap"));
        }
        let mapping = Mapping {
            address: NonNull::new(address.cast::<u8>())
                .ok_or_else(|| failed("buffer", "mmap", "null address"))?,
            length,
        };
        let pool = shm.create_pool(fd.as_fd(), length_i32, handle, ());
        let buffer = pool.create_buffer(
            0,
            width_i32,
            height_i32,
            stride_i32,
            format.wayland(),
            handle,
            (),
        );
        Ok(Self {
            _fd: fd,
            mapping,
            _pool: pool,
            buffer,
            stride,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn metadata(app_id: &str, title: &str) -> Metadata {
        Metadata {
            app_id: app_id.into(),
            title: title.into(),
        }
    }

    fn matched(
        ext: &[Metadata],
        active: &[Metadata],
        wlr_handles: usize,
    ) -> Result<usize, CaptureError> {
        focused_match(ext, active, wlr_handles)
    }

    #[test]
    fn focus_requires_one_complete_unambiguous_match() {
        let focused = metadata("editor", "Draft");
        let ext = [metadata("terminal", "Shell"), focused.clone()];
        let handles = ext.len();
        assert_eq!(
            matched(&ext, std::slice::from_ref(&focused), handles),
            Ok(1)
        );
        assert_eq!(
            matched(
                &[focused.clone(), focused.clone()],
                std::slice::from_ref(&focused),
                2
            ),
            Err(CaptureError::Failed)
        );
        assert_eq!(
            matched(
                &[metadata("editor", "Other")],
                std::slice::from_ref(&focused),
                1
            ),
            Err(CaptureError::Failed)
        );
        assert_eq!(matched(&ext, &[], handles), Err(CaptureError::Failed));
        assert_eq!(
            matched(
                std::slice::from_ref(&focused),
                &[focused.clone(), metadata("terminal", "Shell")],
                1,
            ),
            Err(CaptureError::Failed)
        );
        assert_eq!(
            matched(
                std::slice::from_ref(&focused),
                &[focused.clone(), focused.clone()],
                1
            ),
            Err(CaptureError::Failed)
        );
        assert_eq!(
            matched(std::slice::from_ref(&focused), &[Metadata::default()], 1),
            Err(CaptureError::Failed)
        );
    }

    #[test]
    fn xwayland_titles_match_only_when_unique_and_both_lists_agree() {
        // Sway 1.12: an XWayland view has an empty ext app_id but its X11 class
        // as the zwlr app_id, and the same title on both sides.
        let focused = metadata("class", "Chat");
        let ext = [
            metadata("", "Chat"),
            metadata("editor", "Draft"),
            metadata("", "Other"),
        ];
        assert_eq!(matched(&ext, std::slice::from_ref(&focused), 3), Ok(0));

        // A complete pair still wins over the fallback.
        let exact = [metadata("", "Chat"), metadata("class", "Chat")];
        assert_eq!(matched(&exact, std::slice::from_ref(&focused), 2), Ok(1));

        // Two empty-app_id handles with that title are ambiguous.
        let twins = [metadata("", "Chat"), metadata("", "Chat")];
        assert_eq!(
            matched(&twins, std::slice::from_ref(&focused), 2),
            Err(CaptureError::Failed)
        );

        // A different title on the only empty-app_id handle fails closed.
        assert_eq!(
            matched(&[metadata("", "Other")], std::slice::from_ref(&focused), 1),
            Err(CaptureError::Failed)
        );

        // An empty title never falls back.
        let untitled = metadata("class", "");
        assert_eq!(
            matched(&ext, std::slice::from_ref(&untitled), 3),
            Err(CaptureError::Failed)
        );

        // An empty focused app_id never falls back either.
        let anonymous = metadata("", "Unmatched");
        assert_eq!(
            matched(&ext, std::slice::from_ref(&anonymous), 3),
            Err(CaptureError::Failed)
        );

        // Disagreeing handle counts mean the snapshots disagree.
        assert_eq!(
            matched(&ext, std::slice::from_ref(&focused), 4),
            Err(CaptureError::Failed)
        );

        // An ext handle carrying the focused app_id rules the fallback out.
        let collision = [metadata("", "Chat"), metadata("class", "Other")];
        assert_eq!(
            matched(&collision, std::slice::from_ref(&focused), 2),
            Err(CaptureError::Failed)
        );
    }
}
