//! The output the pointer is on, for a compositor without the image-copy
//! cursor sessions [`super`] asks first (KWin, issue 5041): one fully
//! transparent layer-shell surface per output, and the one the pointer
//! enters.
//!
//! The surfaces never take the keyboard, and are gone before the recording
//! starts. The window under the pointer sees it leave and come back. A
//! compositor that sends no `enter` until the pointer moves, or whose pointer
//! is held by a pressed button or a menu, names nothing within [`PATIENCE`].

use std::fs::OpenOptions;
use std::io::ErrorKind;
use std::os::fd::AsFd;
use std::os::unix::fs::OpenOptionsExt;
use std::time::{Duration, Instant};

use wayland_client::backend::WaylandError;
use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::wl_buffer::WlBuffer;
use wayland_client::protocol::wl_callback::{self, WlCallback};
use wayland_client::protocol::wl_compositor::WlCompositor;
use wayland_client::protocol::wl_output::{self, WlOutput};
use wayland_client::protocol::wl_pointer::{self, WlPointer};
use wayland_client::protocol::wl_registry::{self, WlRegistry};
use wayland_client::protocol::wl_seat::{self, WlSeat};
use wayland_client::protocol::wl_shm::{self, WlShm};
use wayland_client::protocol::wl_shm_pool::WlShmPool;
use wayland_client::protocol::wl_surface::WlSurface;
use wayland_client::{Connection, Dispatch, EventQueue, Proxy, QueueHandle, WEnum, delegate_noop};
use wayland_protocols::wp::viewporter::client::wp_viewport::WpViewport;
use wayland_protocols::wp::viewporter::client::wp_viewporter::WpViewporter;
use wayland_protocols_wlr::layer_shell::v1::client::zwlr_layer_shell_v1::{
    Layer, ZwlrLayerShellV1,
};
use wayland_protocols_wlr::layer_shell::v1::client::zwlr_layer_surface_v1::{
    self, Anchor, KeyboardInteractivity, ZwlrLayerSurfaceV1,
};

use super::NAME_VERSION;

/// How long the compositor gets, once connected, to describe its outputs,
/// show the surfaces, and say where the pointer is. A recording's start
/// waits for it.
const PATIENCE: Duration = Duration::from_millis(300);

/// The name of the output the pointer entered, or `None` when it entered
/// none in time. With one output there is nothing to ask, and no surface.
pub(super) fn under_pointer() -> Result<Option<String>, String> {
    let connection =
        Connection::connect_to_env().map_err(|error| format!("no Wayland connection: {error}"))?;
    let (globals, mut queue) = registry_queue_init::<Surfaces>(&connection)
        .map_err(|error| format!("no registry: {error}"))?;
    let deadline = Instant::now() + PATIENCE;
    let qh = queue.handle();
    let missing = |error| format!("the desktop can't show a pointer surface: {error}");
    let shell: ZwlrLayerShellV1 = globals.bind(&qh, 1..=4, ()).map_err(missing)?;
    let compositor: WlCompositor = globals.bind(&qh, 1..=6, ()).map_err(missing)?;
    let viewporter: WpViewporter = globals.bind(&qh, 1..=1, ()).map_err(missing)?;
    let shm: WlShm = globals.bind(&qh, 1..=1, ()).map_err(missing)?;
    let seat: WlSeat = globals.bind(&qh, 1..=9, ()).map_err(missing)?;

    let mut state = Surfaces::default();
    let bindable: Vec<u32> = globals.contents().with_list(|list| {
        list.iter()
            .filter(|global| global.interface == "wl_output" && global.version >= NAME_VERSION)
            .map(|global| global.name)
            .collect()
    });
    for (index, global) in bindable.into_iter().enumerate() {
        let output = globals
            .registry()
            .bind::<WlOutput, _, _>(global, NAME_VERSION, &qh, index);
        state.outputs.push((output, None));
    }
    connection.display().sync(&qh, ());
    wait(&connection, &mut queue, &mut state, deadline, |state| {
        state.described
    })?;
    if let [(_, name)] = state.outputs.as_slice() {
        return Ok(name.clone());
    }
    if !state.has_pointer {
        return Ok(None);
    }

    let _pointer = seat.get_pointer(&qh, ());
    let clear = clear_pixel(&shm, &qh).map_err(|error| format!("no shared memory: {error}"))?;
    for (index, (output, _)) in state.outputs.iter().enumerate() {
        let surface = compositor.create_surface(&qh, ());
        let viewport = viewporter.get_viewport(&surface, &qh, ());
        let layer = shell.get_layer_surface(
            &surface,
            Some(output),
            Layer::Overlay,
            "hex-pointer-output".into(),
            &qh,
            index,
        );
        layer.set_anchor(Anchor::all());
        // Under panels too, not only the area they leave free.
        layer.set_exclusive_zone(-1);
        layer.set_keyboard_interactivity(KeyboardInteractivity::None);
        surface.commit();
        state.shown.push(Shown {
            surface,
            viewport,
            layer,
            clear: clear.clone(),
        });
    }
    let waited = wait(&connection, &mut queue, &mut state, deadline, |state| {
        state.entered.is_some()
    });
    for shown in &state.shown {
        shown.layer.destroy();
        shown.viewport.destroy();
        shown.surface.destroy();
    }
    let _ = connection.flush();
    waited?;
    Ok(state.entered_name())
}

/// One transparent pixel, which each surface's viewport stretches over its
/// output: an unnamed file's zeros in the session's runtime directory.
fn clear_pixel(shm: &WlShm, qh: &QueueHandle<Surfaces>) -> std::io::Result<WlBuffer> {
    const BYTES: i32 = 4;
    let directory = std::env::var_os("XDG_RUNTIME_DIR").ok_or(ErrorKind::NotFound)?;
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .mode(0o600)
        .custom_flags(libc::O_TMPFILE)
        .open(directory)?;
    file.set_len(BYTES as u64)?;
    let pool = shm.create_pool(file.as_fd(), BYTES, qh, ());
    let pixel = pool.create_buffer(0, 1, 1, BYTES, wl_shm::Format::Argb8888, qh, ());
    pool.destroy();
    Ok(pixel)
}

/// Dispatches events until `done` or `deadline`, never blocking past it.
fn wait(
    connection: &Connection,
    queue: &mut EventQueue<Surfaces>,
    state: &mut Surfaces,
    deadline: Instant,
    done: impl Fn(&Surfaces) -> bool,
) -> Result<(), String> {
    let lost = |error: WaylandError| format!("the compositor stopped answering: {error}");
    loop {
        queue
            .dispatch_pending(state)
            .map_err(|error| format!("the compositor stopped answering: {error}"))?;
        if done(state) || Instant::now() >= deadline {
            return Ok(());
        }
        match connection.flush() {
            Err(WaylandError::Io(error)) if error.kind() == ErrorKind::WouldBlock => {}
            result => result.map_err(lost)?,
        }
        let Some(guard) = queue.prepare_read() else {
            continue;
        };
        if crate::linux::remote_desktop::wayland_readable(guard.connection_fd(), deadline) {
            match guard.read() {
                Err(WaylandError::Io(error)) if error.kind() == ErrorKind::WouldBlock => {}
                result => {
                    result.map_err(lost)?;
                }
            }
        }
    }
}

#[derive(Default)]
struct Surfaces {
    /// Each output and its connector name.
    outputs: Vec<(WlOutput, Option<String>)>,
    /// Whether the outputs and the seat have described themselves.
    described: bool,
    has_pointer: bool,
    /// One per output, in the same order.
    shown: Vec<Shown>,
    /// Which of `shown` the pointer entered.
    entered: Option<usize>,
}

struct Shown {
    surface: WlSurface,
    viewport: WpViewport,
    layer: ZwlrLayerSurfaceV1,
    clear: WlBuffer,
}

impl Surfaces {
    fn entered_name(&self) -> Option<String> {
        self.outputs.get(self.entered?)?.1.clone()
    }
}

impl Dispatch<WlRegistry, GlobalListContents> for Surfaces {
    fn event(
        _: &mut Self,
        _: &WlRegistry,
        _: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<WlCallback, ()> for Surfaces {
    fn event(
        state: &mut Self,
        _: &WlCallback,
        event: wl_callback::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_callback::Event::Done { .. } = event {
            state.described = true;
        }
    }
}

impl Dispatch<WlOutput, usize> for Surfaces {
    fn event(
        state: &mut Self,
        _: &WlOutput,
        event: wl_output::Event,
        index: &usize,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_output::Event::Name { name } = event
            && let Some(output) = state.outputs.get_mut(*index)
        {
            output.1 = Some(name);
        }
    }
}

impl Dispatch<WlSeat, ()> for Surfaces {
    fn event(
        state: &mut Self,
        _: &WlSeat,
        event: wl_seat::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_seat::Event::Capabilities {
            capabilities: WEnum::Value(capabilities),
        } = event
        {
            state.has_pointer = capabilities.contains(wl_seat::Capability::Pointer);
        }
    }
}

impl Dispatch<WlPointer, ()> for Surfaces {
    fn event(
        state: &mut Self,
        _: &WlPointer,
        event: wl_pointer::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_pointer::Event::Enter { surface, .. } = event {
            state.entered = state
                .shown
                .iter()
                .position(|shown| shown.surface.id() == surface.id());
        }
    }
}

impl Dispatch<ZwlrLayerSurfaceV1, usize> for Surfaces {
    fn event(
        state: &mut Self,
        layer: &ZwlrLayerSurfaceV1,
        event: zwlr_layer_surface_v1::Event,
        index: &usize,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let zwlr_layer_surface_v1::Event::Configure {
            serial,
            width,
            height,
        } = event
        else {
            return;
        };
        layer.ack_configure(serial);
        let (Some(shown), Ok(width @ 1..), Ok(height @ 1..)) = (
            state.shown.get(*index),
            i32::try_from(width),
            i32::try_from(height),
        ) else {
            return;
        };
        shown.viewport.set_destination(width, height);
        shown.surface.attach(Some(&shown.clear), 0, 0);
        shown.surface.damage(0, 0, width, height);
        shown.surface.commit();
    }
}

delegate_noop!(Surfaces: WlCompositor);
delegate_noop!(Surfaces: WpViewporter);
delegate_noop!(Surfaces: WpViewport);
delegate_noop!(Surfaces: WlShmPool);
delegate_noop!(Surfaces: ZwlrLayerShellV1);
delegate_noop!(Surfaces: ignore WlShm);
delegate_noop!(Surfaces: ignore WlSurface);
delegate_noop!(Surfaces: ignore WlBuffer);
