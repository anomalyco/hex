//! Wayland event dispatch for the one-shot Sway capture state.

use wayland_client::protocol::wl_buffer::WlBuffer;
use wayland_client::protocol::wl_callback::{self, WlCallback};
use wayland_client::protocol::wl_registry::{self, WlRegistry};
use wayland_client::protocol::wl_shm::WlShm;
use wayland_client::protocol::wl_shm_pool::WlShmPool;
use wayland_client::{
    Connection, Dispatch, Proxy, QueueHandle, WEnum, delegate_noop, event_created_child,
};
use wayland_protocols::ext::foreign_toplevel_list::v1::client::ext_foreign_toplevel_handle_v1::{
    self, ExtForeignToplevelHandleV1,
};
use wayland_protocols::ext::foreign_toplevel_list::v1::client::ext_foreign_toplevel_list_v1::{
    self, EVT_TOPLEVEL_OPCODE, ExtForeignToplevelListV1,
};
use wayland_protocols::ext::image_capture_source::v1::client::ext_foreign_toplevel_image_capture_source_manager_v1::ExtForeignToplevelImageCaptureSourceManagerV1;
use wayland_protocols::ext::image_capture_source::v1::client::ext_image_capture_source_v1::ExtImageCaptureSourceV1;
use wayland_protocols::ext::image_copy_capture::v1::client::ext_image_copy_capture_frame_v1::{
    self, ExtImageCopyCaptureFrameV1, FailureReason,
};
use wayland_protocols::ext::image_copy_capture::v1::client::ext_image_copy_capture_manager_v1::ExtImageCopyCaptureManagerV1;
use wayland_protocols::ext::image_copy_capture::v1::client::ext_image_copy_capture_session_v1::{
    self, ExtImageCopyCaptureSessionV1,
};
use wayland_protocols_wlr::foreign_toplevel::v1::client::zwlr_foreign_toplevel_handle_v1::{
    self, ZwlrForeignToplevelHandleV1,
};
use wayland_protocols_wlr::foreign_toplevel::v1::client::zwlr_foreign_toplevel_manager_v1::{
    self, EVT_TOPLEVEL_OPCODE as WLR_EVT_TOPLEVEL_OPCODE, ZwlrForeignToplevelManagerV1,
};

use super::{CaptureError, Constraints, ExtInfo, ExtToplevel, State, frame};

impl Dispatch<WlRegistry, ()> for State {
    fn event(
        state: &mut Self,
        _: &WlRegistry,
        event: wl_registry::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            wl_registry::Event::Global {
                name,
                interface,
                version,
            } => {
                state.globals.insert(interface, (name, version));
            }
            wl_registry::Event::GlobalRemove { name } => {
                state.globals.retain(|_, (global, _)| *global != name);
            }
            _ => {}
        }
    }
}

impl Dispatch<WlCallback, u64> for State {
    fn event(
        state: &mut Self,
        _: &WlCallback,
        event: wl_callback::Event,
        serial: &u64,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if matches!(event, wl_callback::Event::Done { .. }) {
            state.sync_done = Some(*serial);
        }
    }
}

impl Dispatch<ExtForeignToplevelListV1, ()> for State {
    fn event(
        state: &mut Self,
        _: &ExtForeignToplevelListV1,
        event: ext_foreign_toplevel_list_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if matches!(event, ext_foreign_toplevel_list_v1::Event::Finished) {
            state.ext_list_finished = true;
        }
    }

    event_created_child!(State, ExtForeignToplevelListV1, [
        EVT_TOPLEVEL_OPCODE => (ExtForeignToplevelHandleV1, ()),
    ]);
}

impl Dispatch<ExtForeignToplevelHandleV1, ()> for State {
    fn event(
        state: &mut Self,
        handle: &ExtForeignToplevelHandleV1,
        event: ext_foreign_toplevel_handle_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if matches!(event, ext_foreign_toplevel_handle_v1::Event::Closed) {
            state.ext_toplevels.remove(&handle.id());
            handle.destroy();
            return;
        }
        let toplevel = state
            .ext_toplevels
            .entry(handle.id())
            .or_insert_with(|| ExtToplevel {
                handle: handle.clone(),
                info: ExtInfo::default(),
            });
        match event {
            ext_foreign_toplevel_handle_v1::Event::Title { title } => {
                toplevel.info.pending.title = title;
            }
            ext_foreign_toplevel_handle_v1::Event::AppId { app_id } => {
                toplevel.info.pending.app_id = app_id;
            }
            ext_foreign_toplevel_handle_v1::Event::Done => {
                toplevel.info.current = Some(toplevel.info.pending.clone());
            }
            _ => {}
        }
    }
}

impl Dispatch<ZwlrForeignToplevelManagerV1, ()> for State {
    fn event(
        _: &mut Self,
        _: &ZwlrForeignToplevelManagerV1,
        _: zwlr_foreign_toplevel_manager_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }

    event_created_child!(State, ZwlrForeignToplevelManagerV1, [
        WLR_EVT_TOPLEVEL_OPCODE => (ZwlrForeignToplevelHandleV1, ()),
    ]);
}

impl Dispatch<ZwlrForeignToplevelHandleV1, ()> for State {
    fn event(
        state: &mut Self,
        handle: &ZwlrForeignToplevelHandleV1,
        event: zwlr_foreign_toplevel_handle_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if matches!(event, zwlr_foreign_toplevel_handle_v1::Event::Closed) {
            state.wlr_toplevels.remove(&handle.id());
            handle.destroy();
            return;
        }
        let toplevel = state.wlr_toplevels.entry(handle.id()).or_default();
        match event {
            zwlr_foreign_toplevel_handle_v1::Event::Title { title } => {
                toplevel.pending.metadata.title = title;
            }
            zwlr_foreign_toplevel_handle_v1::Event::AppId { app_id } => {
                toplevel.pending.metadata.app_id = app_id;
            }
            zwlr_foreign_toplevel_handle_v1::Event::State { state: bytes } => {
                toplevel.pending.activated = bytes
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .map(|bytes| u32::from_ne_bytes(*bytes))
                    .any(|value| value == zwlr_foreign_toplevel_handle_v1::State::Activated as u32);
            }
            zwlr_foreign_toplevel_handle_v1::Event::Done => {
                toplevel.current = Some(toplevel.pending.clone());
            }
            _ => {}
        }
    }
}

// These three interfaces have no events; the macro's unreachable!() body
// asserts that contract instead of silently accepting a malformed stream.
delegate_noop!(State: ExtForeignToplevelImageCaptureSourceManagerV1);
delegate_noop!(State: ExtImageCaptureSourceV1);
delegate_noop!(State: ExtImageCopyCaptureManagerV1);

impl Dispatch<ExtImageCopyCaptureSessionV1, ()> for State {
    fn event(
        state: &mut Self,
        session: &ExtImageCopyCaptureSessionV1,
        event: ext_image_copy_capture_session_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        use ext_image_copy_capture_session_v1::Event;
        if !matches!(event, Event::Done | Event::Stopped) && state.progress.constraints.done {
            state.progress.constraints = Constraints::default();
        }
        match event {
            Event::BufferSize { width, height } => {
                state.progress.constraints.size = Some((width, height));
            }
            Event::ShmFormat { format } => {
                state.progress.constraints.offered.push(format);
                if let WEnum::Value(wayland) = format {
                    state
                        .progress
                        .constraints
                        .formats
                        .extend(frame::ShmFormat::from_wayland(wayland));
                }
            }
            Event::Done => state.progress.constraints.done = true,
            Event::Stopped => {
                super::failure(
                    state.progress.stage,
                    "session_stopped",
                    "the compositor stopped the session",
                );
                state.progress.error = Some(CaptureError::Failed);
                session.destroy();
            }
            _ => {}
        }
    }
}

impl Dispatch<ExtImageCopyCaptureFrameV1, ()> for State {
    fn event(
        state: &mut Self,
        frame: &ExtImageCopyCaptureFrameV1,
        event: ext_image_copy_capture_frame_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        use ext_image_copy_capture_frame_v1::Event;
        match event {
            Event::Transform { transform } => match transform.into_result() {
                Ok(transform) => state.progress.transform = Some(transform),
                Err(value) => {
                    super::failure(
                        state.progress.stage,
                        "transform_event",
                        format_args!("unknown value {value}"),
                    );
                    state.progress.error = Some(CaptureError::Failed);
                }
            },
            Event::Ready => {
                state.progress.ready = true;
                frame.destroy();
            }
            Event::Failed { reason } => {
                let error = match reason.into_result() {
                    Ok(FailureReason::Stopped) => CaptureError::Empty,
                    _ => CaptureError::Failed,
                };
                if matches!(error, CaptureError::Failed) {
                    super::failure(
                        state.progress.stage,
                        "frame_failed",
                        format_args!("reason={reason:?}"),
                    );
                }
                state.progress.error = Some(error);
                frame.destroy();
            }
            _ => {}
        }
    }
}

// wl_shm and wl_buffer do emit events, but this one-shot capture has nothing
// to do with format or release notifications, so they are ignored.
delegate_noop!(State: ignore WlShm);
delegate_noop!(State: WlShmPool);
delegate_noop!(State: ignore WlBuffer);
