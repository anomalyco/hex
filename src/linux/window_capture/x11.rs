//! Silent, single-frame capture of the EWMH active window on X11.
//!
//! This uses only core X11 reads: no portal, picker, file, clipboard, or
//! full-screen fallback. The active window is captured at the instant this
//! function runs, then resized and encoded in memory.

use std::io::{self, IoSlice};
use std::net::{IpAddr, SocketAddr, TcpStream};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::os::unix::net::UnixStream;
use std::time::{Duration, Instant};

use x11rb::connection::Connection as _;
use x11rb::errors::ReplyError;
use x11rb::protocol::ErrorKind;
use x11rb::protocol::xproto::{
    Atom, AtomEnum, ConnectionExt as _, ImageFormat, MapState, VisualClass, Visualtype, Window,
};
use x11rb::reexports::x11rb_protocol::{parse_display, xauth};
use x11rb::rust_connection::{DefaultStream, PollMode, RustConnection, Stream};
use x11rb::utils::RawFdContainer;

use crate::dictation::attachment::{ImageAttachment, SCREENSHOT_LONG_EDGE};

const ICCCM_ICONIC_STATE: u32 = 3;
const MAX_FRAME_DEPTH: usize = 4;
const MAX_FRAME_WINDOWS: usize = 64;
/// Matches Sway's capture budget and stays below the collector's two seconds.
const IO_TIMEOUT: Duration = Duration::from_millis(1_200);
/// Sway uses 128 MiB per frame. Capping both the X11 reply and converted RGBA
/// here bounds their pair at KDE's 256 MiB raw-frame budget; 8K RGBA still fits.
const MAX_SOURCE_BYTES: usize = 128 * 1024 * 1024;
const X11_REPLY_HEADER_BYTES: usize = 32;
/// Scaling bounds converted RGBA for the shared JPEG encoder. Eight MiB leaves
/// ample room for the full-resolution input even when compression cannot help.
const MAX_OUTPUT_RGBA_BYTES: usize =
    SCREENSHOT_LONG_EDGE as usize * SCREENSHOT_LONG_EDGE as usize * 4;

type X11Connection = RustConnection<DeadlineStream>;

/// Why no focused-window image was produced.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum CaptureError {
    /// There is no active, visible client window (or it disappeared).
    Empty,
    /// This is not an X11 session, or its display cannot be opened.
    Unsupported,
    /// The X11 read, pixel format, resize, or JPEG encode failed.
    Failed,
}

/// Captures the current _NET_ACTIVE_WINDOW without interacting with the
/// window manager. long_edge can request a smaller output bound; the shared
/// 1280-pixel attachment limit always applies, and zero means one.
///
/// An active fullscreen application is still a client window and is captured.
/// The root window itself is never accepted as a substitute for a client.
pub(crate) fn capture_focused_window(long_edge: u32) -> Result<ImageAttachment, CaptureError> {
    if !scrawl_capture::linux::x11::session() {
        return Err(CaptureError::Unsupported);
    }
    let (connection, screen) = connect(Instant::now() + IO_TIMEOUT)?;
    capture_on(&connection, screen, long_edge.min(SCREENSHOT_LONG_EDGE))
}

/// Opens a dedicated connection whose socket connect, setup handshake, flushes,
/// and every subsequent reply share one real deadline. Hostnames must be numeric
/// (localhost is special-cased) so DNS cannot introduce an unbounded wait.
fn connect(deadline: Instant) -> Result<(X11Connection, usize), CaptureError> {
    let parsed = parse_display::parse_display(None).map_err(|_| CaptureError::Unsupported)?;
    let screen = usize::from(parsed.screen);
    for address in parsed.connect_instruction() {
        let Ok((stream, family, peer)) = connect_address(&address, deadline) else {
            continue;
        };
        let (auth_name, auth_data) = xauth::get_auth(family, &peer, parsed.display)
            .ok()
            .flatten()
            .unwrap_or_default();
        let stream = DeadlineStream {
            inner: stream,
            deadline,
        };
        let connection =
            RustConnection::connect_to_stream_with_auth_info(stream, screen, auth_name, auth_data)
                .map_err(|_| CaptureError::Unsupported)?;
        return Ok((connection, screen));
    }
    Err(CaptureError::Unsupported)
}

fn connect_address(
    address: &parse_display::ConnectAddress<'_>,
    deadline: Instant,
) -> io::Result<(DefaultStream, xauth::Family, Vec<u8>)> {
    match address {
        parse_display::ConnectAddress::Socket(path) => {
            let stream = connect_unix(path, deadline)?;
            DefaultStream::from_unix_stream(stream)
                .map(|(stream, (family, peer))| (stream, family, peer))
        }
        parse_display::ConnectAddress::Hostname(host, port) => {
            let ip = if *host == "localhost" {
                IpAddr::from([127, 0, 0, 1])
            } else {
                host.parse().map_err(|_| {
                    io::Error::new(io::ErrorKind::InvalidInput, "X11 hostname is not numeric")
                })?
            };
            let stream =
                TcpStream::connect_timeout(&SocketAddr::new(ip, *port), remaining(deadline)?)?;
            DefaultStream::from_tcp_stream(stream)
                .map(|(stream, (family, peer))| (stream, family, peer))
        }
        _ => Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "unsupported X11 address",
        )),
    }
}

/// UnixStream::connect has no timeout. A nonblocking socket plus SO_ERROR
/// gives the same bounded connection behavior as the Sway capture backend.
fn connect_unix(path: &str, deadline: Instant) -> io::Result<UnixStream> {
    let bytes = path.as_bytes();
    // SAFETY: socket has no pointer arguments and returns a new owned fd.
    let raw = unsafe {
        libc::socket(
            libc::AF_UNIX,
            libc::SOCK_STREAM | libc::SOCK_CLOEXEC | libc::SOCK_NONBLOCK,
            0,
        )
    };
    if raw < 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: raw is a newly created, uniquely owned socket fd. Ownership is
    // transferred exactly once to UnixStream below; every earlier return closes it.
    let fd = unsafe { OwnedFd::from_raw_fd(raw) };
    // SAFETY: zero is a valid initial sockaddr_un; path and length are set below.
    let mut address: libc::sockaddr_un = unsafe { std::mem::zeroed() };
    address.sun_family = libc::AF_UNIX as libc::sa_family_t;
    if bytes.len() >= address.sun_path.len() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "X11 socket path is too long",
        ));
    }
    for (target, source) in address.sun_path.iter_mut().zip(bytes) {
        *target = *source as libc::c_char;
    }
    let length =
        (std::mem::offset_of!(libc::sockaddr_un, sun_path) + bytes.len() + 1) as libc::socklen_t;
    // SAFETY: address is initialized and fd remains live for this call.
    let result = unsafe {
        libc::connect(
            fd.as_raw_fd(),
            (&address as *const libc::sockaddr_un).cast(),
            length,
        )
    };
    if result < 0 {
        let error = io::Error::last_os_error();
        if !matches!(
            error.raw_os_error(),
            Some(libc::EINPROGRESS | libc::EAGAIN | libc::EINTR)
        ) {
            return Err(error);
        }
        wait_fd(fd.as_raw_fd(), libc::POLLOUT, deadline)?;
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
            return Err(io::Error::last_os_error());
        }
        if code != 0 {
            return Err(io::Error::from_raw_os_error(code));
        }
    }
    Ok(UnixStream::from(fd))
}

/// x11rb's Stream::read/write contract is nonblocking. Supplying the missing
/// bounded poll makes reply() itself return an error at the deadline; this is
/// not an external cancellation claim. Dropping the connection then closes the
/// uniquely owned stream once, with no detached reader left behind.
struct DeadlineStream {
    inner: DefaultStream,
    deadline: Instant,
}

impl Stream for DeadlineStream {
    fn poll(&self, mode: PollMode) -> io::Result<()> {
        let mut events = 0;
        if mode.readable() {
            events |= libc::POLLIN;
        }
        if mode.writable() {
            events |= libc::POLLOUT;
        }
        wait_fd(self.inner.as_raw_fd(), events, self.deadline)
    }

    fn read(&self, buf: &mut [u8], fds: &mut Vec<RawFdContainer>) -> io::Result<usize> {
        self.inner.read(buf, fds)
    }

    fn write(&self, buf: &[u8], fds: &mut Vec<RawFdContainer>) -> io::Result<usize> {
        self.inner.write(buf, fds)
    }

    fn write_vectored(
        &self,
        bufs: &[IoSlice<'_>],
        fds: &mut Vec<RawFdContainer>,
    ) -> io::Result<usize> {
        self.inner.write_vectored(bufs, fds)
    }
}

fn remaining(deadline: Instant) -> io::Result<Duration> {
    let remaining = deadline.saturating_duration_since(Instant::now());
    if remaining.is_zero() {
        Err(io::Error::new(
            io::ErrorKind::TimedOut,
            "X11 capture deadline elapsed",
        ))
    } else {
        Ok(remaining)
    }
}

fn wait_fd(fd: RawFd, events: libc::c_short, deadline: Instant) -> io::Result<()> {
    loop {
        let timeout = remaining(deadline)?.as_millis().clamp(1, i32::MAX as u128) as libc::c_int;
        let mut poll = libc::pollfd {
            fd,
            events,
            revents: 0,
        };
        // SAFETY: poll points to one valid pollfd and fd stays owned by the caller.
        let result = unsafe { libc::poll(&mut poll, 1, timeout) };
        if result > 0 {
            if poll.revents & (libc::POLLERR | libc::POLLHUP | libc::POLLNVAL) != 0 {
                return Err(io::Error::new(
                    io::ErrorKind::ConnectionReset,
                    "X11 socket closed",
                ));
            }
            if poll.revents & events != 0 {
                return Ok(());
            }
        } else if result < 0 {
            let error = io::Error::last_os_error();
            if error.kind() != io::ErrorKind::Interrupted {
                return Err(error);
            }
        }
    }
}

fn capture_on(
    connection: &X11Connection,
    screen_index: usize,
    long_edge: u32,
) -> Result<ImageAttachment, CaptureError> {
    let screen = connection
        .setup()
        .roots
        .get(screen_index)
        .ok_or(CaptureError::Failed)?;
    let root = screen.root;
    let active_atom = intern(connection, b"_NET_ACTIVE_WINDOW", true)?;
    if active_atom == 0 {
        return Err(CaptureError::Empty);
    }
    // WM_STATE distinguishes an application client from a reparenting frame
    // and also carries ICCCM's minimized (IconicState) flag.
    let wm_state_atom = intern(connection, b"WM_STATE", false)?;
    let hidden_state_atom = intern(connection, b"_NET_WM_STATE", true)?;
    let hidden_atom = intern(connection, b"_NET_WM_STATE_HIDDEN", true)?;

    let active = active_window(connection, root, active_atom)?;
    let active_state = wm_state(connection, active, wm_state_atom)?;
    let mut clients = Vec::new();
    if active_state.is_none() {
        let mut visited = 0;
        find_frame_clients(
            connection,
            active,
            wm_state_atom,
            0,
            &mut visited,
            &mut clients,
        )?;
    }
    let (window, state) = select_client(active, root, active_state, &clients)?;
    if state == Some(ICCCM_ICONIC_STATE) {
        return Err(CaptureError::Empty);
    }
    // None means the window vanished during the property read. Hidden windows
    // can have stale or undefined pixels even while still technically mapped.
    if ewmh_hidden(connection, window, hidden_state_atom, hidden_atom)?.unwrap_or(true) {
        return Err(CaptureError::Empty);
    }

    let Some(attributes) = window_reply(
        connection
            .get_window_attributes(window)
            .map_err(|_| CaptureError::Failed)?
            .reply(),
    )?
    else {
        return Err(CaptureError::Empty);
    };
    if attributes.map_state != MapState::VIEWABLE {
        return Err(CaptureError::Empty);
    }
    let Some(geometry) = window_reply(
        connection
            .get_geometry(window)
            .map_err(|_| CaptureError::Failed)?
            .reply(),
    )?
    else {
        return Err(CaptureError::Empty);
    };
    if geometry.width == 0 || geometry.height == 0 {
        return Err(CaptureError::Empty);
    }
    if !matches!(geometry.depth, 24 | 32) {
        return Err(CaptureError::Failed);
    }
    let visual = find_visual(screen, attributes.visual).ok_or(CaptureError::Failed)?;
    if visual.class != VisualClass::TRUE_COLOR {
        return Err(CaptureError::Failed);
    }
    // Validate every allocation before GetImage. In particular, a malicious or
    // corrupt u16-by-u16 geometry must not make the server send a 16 GiB reply.
    let plan = CapturePlan::new(
        pixel_layout(
            connection,
            geometry.width,
            geometry.height,
            geometry.depth,
            visual,
        )?,
        long_edge,
    )?;

    // Capturing the client drawable, rather than its root rectangle, avoids
    // including a reparenting manager's frame or unrelated screen contents.
    let Some(image) = window_reply(
        connection
            .get_image(
                ImageFormat::Z_PIXMAP,
                window,
                0,
                0,
                geometry.width,
                geometry.height,
                !0,
            )
            .map_err(|_| CaptureError::Failed)?
            .reply(),
    )?
    else {
        return Err(CaptureError::Empty);
    };
    if image.depth != geometry.depth || image.data.len() != plan.raw_bytes {
        return Err(CaptureError::Failed);
    }
    let rgba = decode_pixels(&image.data, plan.layout)?;
    drop(image);
    let mut frame = scrawl_capture::model::RgbaFrame::new(
        0,
        u32::from(geometry.width),
        u32::from(geometry.height),
        rgba,
    );
    let (width, height) = plan.output_dimensions;
    if (width, height) != (frame.width, frame.height) {
        frame = scrawl_capture::scale::resize(&frame, width, height);
    }
    crate::dictation::attachment::encode_jpeg(frame.width, frame.height, &frame.rgba)
        .map_err(|_| CaptureError::Failed)
}

fn intern(
    connection: &X11Connection,
    name: &[u8],
    only_if_exists: bool,
) -> Result<Atom, CaptureError> {
    connection
        .intern_atom(only_if_exists, name)
        .map_err(|_| CaptureError::Failed)?
        .reply()
        .map(|reply| reply.atom)
        .map_err(|_| CaptureError::Failed)
}

fn active_window(
    connection: &X11Connection,
    root: Window,
    active_atom: Atom,
) -> Result<Window, CaptureError> {
    let reply = connection
        .get_property(false, root, active_atom, AtomEnum::WINDOW, 0, 1)
        .map_err(|_| CaptureError::Failed)?
        .reply()
        .map_err(|_| CaptureError::Failed)?;
    let active = reply
        .value32()
        .and_then(|mut values| values.next())
        .unwrap_or(0);
    if active == 0 || active == root {
        return Err(CaptureError::Empty);
    }
    Ok(active)
}

/// Reads ICCCM WM_STATE. A missing property and a vanished window both produce
/// None; subsequent geometry/attribute reads distinguish the latter safely.
fn wm_state(
    connection: &X11Connection,
    window: Window,
    atom: Atom,
) -> Result<Option<u32>, CaptureError> {
    let Some(reply) = window_reply(
        connection
            .get_property(false, window, atom, atom, 0, 2)
            .map_err(|_| CaptureError::Failed)?
            .reply(),
    )?
    else {
        return Ok(None);
    };
    Ok(reply.value32().and_then(|mut values| values.next()))
}

/// Some window managers put a client one or more decoration children below
/// the window named by _NET_ACTIVE_WINDOW. Accept one unambiguous ICCCM client
/// below such a frame, with hard depth and request bounds.
fn find_frame_clients(
    connection: &X11Connection,
    frame: Window,
    wm_state_atom: Atom,
    depth: usize,
    visited: &mut usize,
    clients: &mut Vec<(Window, u32)>,
) -> Result<(), CaptureError> {
    if depth >= MAX_FRAME_DEPTH || *visited >= MAX_FRAME_WINDOWS || clients.len() > 1 {
        return Ok(());
    }
    *visited += 1;
    let Some(tree) = window_reply(
        connection
            .query_tree(frame)
            .map_err(|_| CaptureError::Failed)?
            .reply(),
    )?
    else {
        return Ok(());
    };
    for child in tree.children {
        if *visited >= MAX_FRAME_WINDOWS || clients.len() > 1 {
            break;
        }
        if let Some(state) = wm_state(connection, child, wm_state_atom)? {
            clients.push((child, state));
        } else {
            find_frame_clients(
                connection,
                child,
                wm_state_atom,
                depth + 1,
                visited,
                clients,
            )?;
        }
    }
    Ok(())
}

/// Pure selection policy, kept separate from X11 for headless tests.
fn select_client(
    active: Window,
    root: Window,
    active_state: Option<u32>,
    frame_clients: &[(Window, u32)],
) -> Result<(Window, Option<u32>), CaptureError> {
    if active == 0 || active == root {
        return Err(CaptureError::Empty);
    }
    if active_state.is_some() {
        return Ok((active, active_state));
    }
    match frame_clients {
        // EWMH defines _NET_ACTIVE_WINDOW as a client window. A client without
        // WM_STATE is unusual, but is still safer than substituting the root.
        [] => Ok((active, None)),
        [(window, state)] => Ok((*window, Some(*state))),
        // Never guess when a purported frame contains multiple clients.
        _ => Err(CaptureError::Empty),
    }
}

/// Ok(None) means the window disappeared; Ok(Some(true)) means minimized.
fn ewmh_hidden(
    connection: &X11Connection,
    window: Window,
    state_atom: Atom,
    hidden_atom: Atom,
) -> Result<Option<bool>, CaptureError> {
    if state_atom == 0 || hidden_atom == 0 {
        return Ok(Some(false));
    }
    let Some(reply) = window_reply(
        connection
            .get_property(false, window, state_atom, AtomEnum::ATOM, 0, 1024)
            .map_err(|_| CaptureError::Failed)?
            .reply(),
    )?
    else {
        return Ok(None);
    };
    Ok(Some(reply.value32().is_some_and(|mut values| {
        values.any(|atom| atom == hidden_atom)
    })))
}

fn window_reply<T>(reply: Result<T, ReplyError>) -> Result<Option<T>, CaptureError> {
    match reply {
        Ok(reply) => Ok(Some(reply)),
        Err(ReplyError::X11Error(error))
            if matches!(
                error.error_kind,
                ErrorKind::Window | ErrorKind::Drawable | ErrorKind::Match
            ) =>
        {
            Ok(None)
        }
        Err(_) => Err(CaptureError::Failed),
    }
}

fn find_visual(screen: &x11rb::protocol::xproto::Screen, visual: u32) -> Option<&Visualtype> {
    screen
        .allowed_depths
        .iter()
        .flat_map(|depth| depth.visuals.iter())
        .find(|candidate| candidate.visual_id == visual)
}

fn pixel_layout(
    connection: &X11Connection,
    width: u16,
    height: u16,
    depth: u8,
    visual: &Visualtype,
) -> Result<PixelLayout, CaptureError> {
    let format = connection
        .setup()
        .pixmap_formats
        .iter()
        .find(|format| format.depth == depth)
        .ok_or(CaptureError::Failed)?;
    let byte_order = match u8::from(connection.setup().image_byte_order) {
        0 => ByteOrder::LeastSignificantFirst,
        1 => ByteOrder::MostSignificantFirst,
        _ => return Err(CaptureError::Failed),
    };
    Ok(PixelLayout {
        width,
        height,
        depth,
        bits_per_pixel: format.bits_per_pixel,
        scanline_pad: format.scanline_pad,
        byte_order,
        red_mask: visual.red_mask,
        green_mask: visual.green_mask,
        blue_mask: visual.blue_mask,
    })
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum ByteOrder {
    LeastSignificantFirst,
    MostSignificantFirst,
}

#[derive(Clone, Copy, Debug)]
struct PixelLayout {
    width: u16,
    height: u16,
    depth: u8,
    bits_per_pixel: u8,
    scanline_pad: u8,
    byte_order: ByteOrder,
    red_mask: u32,
    green_mask: u32,
    blue_mask: u32,
}

impl PixelLayout {
    fn stride(self) -> Option<usize> {
        let pad = usize::from(self.scanline_pad);
        if pad == 0 || pad % 8 != 0 {
            return None;
        }
        let row_bits = usize::from(self.width).checked_mul(usize::from(self.bits_per_pixel))?;
        row_bits
            .checked_add(pad - 1)?
            .checked_div(pad)?
            .checked_mul(pad / 8)
    }
}

struct CapturePlan {
    layout: PixelLayout,
    raw_bytes: usize,
    output_dimensions: (u32, u32),
}

impl CapturePlan {
    fn new(layout: PixelLayout, long_edge: u32) -> Result<Self, CaptureError> {
        let (raw_bytes, _) = source_lengths(layout)?;
        // Zero keeps this backend's documented "means one" behavior.
        let output_dimensions = super::fit::long_edge(
            u32::from(layout.width),
            u32::from(layout.height),
            long_edge.max(1),
        )
        .ok_or(CaptureError::Empty)?;
        let (width, height) = output_dimensions;
        usize::try_from(width)
            .ok()
            .and_then(|width| {
                usize::try_from(height)
                    .ok()
                    .and_then(|height| width.checked_mul(height))
            })
            .and_then(|pixels| pixels.checked_mul(4))
            .filter(|bytes| *bytes <= MAX_OUTPUT_RGBA_BYTES)
            .ok_or(CaptureError::Failed)?;
        Ok(Self {
            layout,
            raw_bytes,
            output_dimensions,
        })
    }
}

/// Checked wire and conversion sizes, shared by preflight and final decode.
fn source_lengths(layout: PixelLayout) -> Result<(usize, usize), CaptureError> {
    if layout.width == 0 || layout.height == 0 {
        return Err(CaptureError::Empty);
    }
    if !matches!(
        (layout.depth, layout.bits_per_pixel),
        (24, 24) | (24, 32) | (32, 32)
    ) {
        return Err(CaptureError::Failed);
    }
    let raw = layout
        .stride()
        .and_then(|stride| stride.checked_mul(usize::from(layout.height)))
        .ok_or(CaptureError::Failed)?;
    raw.checked_add(X11_REPLY_HEADER_BYTES)
        .filter(|bytes| *bytes <= MAX_SOURCE_BYTES)
        .ok_or(CaptureError::Failed)?;
    let rgba = usize::from(layout.width)
        .checked_mul(usize::from(layout.height))
        .and_then(|pixels| pixels.checked_mul(4))
        .filter(|bytes| *bytes <= MAX_SOURCE_BYTES)
        .ok_or(CaptureError::Failed)?;
    Ok((raw, rgba))
}

#[derive(Clone, Copy)]
struct Channel {
    mask: u32,
    shift: u32,
    maximum: u32,
}

impl Channel {
    fn new(mask: u32) -> Option<Self> {
        if mask == 0 {
            return None;
        }
        let shift = mask.trailing_zeros();
        let maximum = mask >> shift;
        // TrueColor masks are contiguous. Reject weird overlapping/direct
        // colormap layouts rather than producing plausible-looking bad colors.
        if maximum & maximum.wrapping_add(1) != 0 {
            return None;
        }
        Some(Self {
            mask,
            shift,
            maximum,
        })
    }

    fn get(self, pixel: u32) -> u8 {
        let value = u64::from((pixel & self.mask) >> self.shift);
        ((value * 255 + u64::from(self.maximum) / 2) / u64::from(self.maximum)) as u8
    }
}

fn decode_pixels(data: &[u8], layout: PixelLayout) -> Result<Vec<u8>, CaptureError> {
    let (expected, output_len) = source_lengths(layout)?;
    if data.len() != expected {
        return Err(CaptureError::Failed);
    }
    let valid_bits = if layout.depth == 32 {
        u32::MAX
    } else {
        (1_u32 << layout.depth) - 1
    };
    let rgb_mask = layout.red_mask | layout.green_mask | layout.blue_mask;
    if rgb_mask & !valid_bits != 0
        || layout.red_mask & layout.green_mask != 0
        || layout.red_mask & layout.blue_mask != 0
        || layout.green_mask & layout.blue_mask != 0
    {
        return Err(CaptureError::Failed);
    }
    let red = Channel::new(layout.red_mask).ok_or(CaptureError::Failed)?;
    let green = Channel::new(layout.green_mask).ok_or(CaptureError::Failed)?;
    let blue = Channel::new(layout.blue_mask).ok_or(CaptureError::Failed)?;
    let unused = valid_bits & !rgb_mask;
    // A conventional depth-32 ARGB visual has eight unused high bits. Other
    // layouts (for example 10-bit RGB) treat unused bits as padding, not alpha.
    let alpha = (layout.depth == 32 && unused.count_ones() == 8)
        .then(|| Channel::new(unused))
        .flatten();

    let stride = layout.stride().ok_or(CaptureError::Failed)?;
    let bytes_per_pixel = usize::from(layout.bits_per_pixel / 8);
    let mut rgba = Vec::with_capacity(output_len);
    for y in 0..usize::from(layout.height) {
        let row = &data[y * stride..][..stride];
        for x in 0..usize::from(layout.width) {
            let offset = x * bytes_per_pixel;
            let bytes = &row[offset..offset + bytes_per_pixel];
            let pixel = match (layout.byte_order, bytes_per_pixel) {
                (ByteOrder::LeastSignificantFirst, 4) => {
                    u32::from_le_bytes(bytes.try_into().map_err(|_| CaptureError::Failed)?)
                }
                (ByteOrder::MostSignificantFirst, 4) => {
                    u32::from_be_bytes(bytes.try_into().map_err(|_| CaptureError::Failed)?)
                }
                (ByteOrder::LeastSignificantFirst, 3) => {
                    u32::from(bytes[0]) | u32::from(bytes[1]) << 8 | u32::from(bytes[2]) << 16
                }
                (ByteOrder::MostSignificantFirst, 3) => {
                    u32::from(bytes[0]) << 16 | u32::from(bytes[1]) << 8 | u32::from(bytes[2])
                }
                _ => return Err(CaptureError::Failed),
            };
            rgba.extend_from_slice(&[
                red.get(pixel),
                green.get(pixel),
                blue.get(pixel),
                alpha.map_or(255, |alpha| alpha.get(pixel)),
            ]);
        }
    }
    Ok(rgba)
}

#[cfg(test)]
mod tests {
    use super::*;

    const BGR: PixelLayout = PixelLayout {
        width: 1,
        height: 1,
        depth: 24,
        bits_per_pixel: 32,
        scanline_pad: 32,
        byte_order: ByteOrder::LeastSignificantFirst,
        red_mask: 0x00ff_0000,
        green_mask: 0x0000_ff00,
        blue_mask: 0x0000_00ff,
    };

    #[test]
    fn active_window_selection_handles_frames_without_using_the_root() {
        assert_eq!(select_client(0, 10, None, &[]), Err(CaptureError::Empty));
        assert_eq!(select_client(10, 10, None, &[]), Err(CaptureError::Empty));
        assert_eq!(select_client(20, 10, Some(1), &[]), Ok((20, Some(1))));
        assert_eq!(select_client(30, 10, None, &[(31, 1)]), Ok((31, Some(1))));
        assert_eq!(select_client(40, 10, None, &[]), Ok((40, None)));
        assert_eq!(
            select_client(50, 10, None, &[(51, 1), (52, 1)]),
            Err(CaptureError::Empty)
        );
    }

    #[test]
    fn capture_plan_accepts_8k_but_rejects_u16_sized_allocations() {
        let eight_k = PixelLayout {
            width: 7_680,
            height: 4_320,
            ..BGR
        };
        let plan = CapturePlan::new(eight_k, 1280).unwrap();
        assert_eq!(plan.raw_bytes, 7_680 * 4_320 * 4);
        assert_eq!(plan.output_dimensions, (1280, 720));

        let enormous = PixelLayout {
            width: u16::MAX,
            height: u16::MAX,
            ..BGR
        };
        assert!(matches!(
            CapturePlan::new(enormous, 1280),
            Err(CaptureError::Failed)
        ));
    }

    #[test]
    fn stream_poll_has_a_real_deadline_without_an_x_server() {
        let (socket, _peer) = UnixStream::pair().unwrap();
        let (inner, _) = DefaultStream::from_unix_stream(socket).unwrap();
        let stream = DeadlineStream {
            inner,
            deadline: Instant::now() + Duration::from_millis(10),
        };
        let error = stream.poll(PollMode::Readable).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::TimedOut);
    }

    #[test]
    fn little_endian_bgrx_and_bgra_become_rgba() {
        let bgrx = [0x33, 0x22, 0x11, 0xaa];
        assert_eq!(decode_pixels(&bgrx, BGR).unwrap(), [0x11, 0x22, 0x33, 0xff]);
        let bgra = PixelLayout { depth: 32, ..BGR };
        assert_eq!(
            decode_pixels(&bgrx, bgra).unwrap(),
            [0x11, 0x22, 0x33, 0xaa]
        );
    }

    #[test]
    fn big_endian_and_packed_rows_respect_byte_order_and_stride() {
        let big = PixelLayout {
            byte_order: ByteOrder::MostSignificantFirst,
            ..BGR
        };
        assert_eq!(
            decode_pixels(&[0x00, 0x11, 0x22, 0x33], big).unwrap(),
            [0x11, 0x22, 0x33, 0xff]
        );

        let packed = PixelLayout {
            width: 1,
            height: 2,
            bits_per_pixel: 24,
            ..BGR
        };
        assert_eq!(packed.stride(), Some(4));
        let rows = [0x03, 0x02, 0x01, 0xff, 0x06, 0x05, 0x04, 0xff];
        assert_eq!(
            decode_pixels(&rows, packed).unwrap(),
            [1, 2, 3, 255, 4, 5, 6, 255]
        );
        assert_eq!(decode_pixels(&rows[..7], packed), Err(CaptureError::Failed));
    }
}
