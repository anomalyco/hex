//! Shared AppKit `NSDraggingDestination` view-subclassing and pasteboard
//! helpers for screenshot overlay panels (corner Trash target and editor).
//!
//! Rune installs `NSDraggingDestination` on ordinary windows, not overlay
//! panels, so screenshot overlays attach an ivar-free subclass to their panel's
//! content view to receive file and image drops with exact view coordinates.

use std::ffi::CStr;
use std::path::PathBuf;

use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject, ClassBuilder};
use objc2::{MainThreadMarker, msg_send};
use objc2_app_kit::{NSApplication, NSPasteboard, NSView};
use objc2_foundation::{NSPoint, NSString, NSURL};

pub(super) const FILE_URL: &str = "public.file-url";
pub(super) const NS_DRAG_OPERATION_NONE: usize = 0;
pub(super) const NS_DRAG_OPERATION_COPY: usize = 1;

/// Resolves the live `NSView` content view for `window_number` on the main
/// thread and swaps its `isa` once to an ivar-free subclass prefixed with
/// `prefix`. Calls `after` to register dragged types when attached.
pub(super) fn attach_content_view(
    window_number: Option<u32>,
    prefix: &str,
    register: impl FnOnce(&mut ClassBuilder),
    after: impl FnOnce(&NSView),
) {
    let Some(number) = window_number else {
        return;
    };
    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    objc2::rc::autoreleasepool(|_| {
        let app = NSApplication::sharedApplication(mtm);
        let Some(window) = app.windowWithWindowNumber(number as isize) else {
            return;
        };
        let Some(view) = window.contentView() else {
            return;
        };
        let view_obj: &AnyObject = &view;
        // SAFETY: called on the main thread while the panel and its content view are live.
        if unsafe { subclass_view(view_obj, prefix, register) } {
            after(&view);
        }
    });
}

unsafe fn has_subclass(obj: &AnyObject, prefix: &[u8]) -> bool {
    let mut cls: Option<&AnyClass> = Some(obj.class());
    while let Some(c) = cls {
        if c.name().to_bytes().starts_with(prefix) {
            return true;
        }
        cls = c.superclass();
    }
    false
}

unsafe fn kvo_observed(obj: &AnyObject) -> bool {
    let name: &CStr = obj.class().name();
    name.to_bytes().starts_with(b"NSKVONotifying_")
}

unsafe fn subclass_view(
    view: &AnyObject,
    prefix: &str,
    register: impl FnOnce(&mut ClassBuilder),
) -> bool {
    // SAFETY: `view` is a live ObjC content view on the main thread.
    if unsafe { has_subclass(view, prefix.as_bytes()) } {
        return true;
    }
    if unsafe { has_subclass(view, b"RuneDrops_") } {
        return false;
    }
    if unsafe { kvo_observed(view) } {
        tracing::warn!(
            prefix,
            class = %view.class().name().to_string_lossy(),
            "skipping drag-destination subclass on KVO-observed content view"
        );
        return false;
    }
    let base = view.class();
    let Ok(name) = std::ffi::CString::new(format!("{prefix}{}", base.name().to_string_lossy()))
    else {
        return false;
    };
    let class = match ClassBuilder::new(&name, base) {
        Some(mut b) => {
            register(&mut b);
            b.register()
        }
        None => match AnyClass::get(&name) {
            Some(c) => c,
            None => return false,
        },
    };
    // SAFETY: swaps only this instance's isa to an ivar-free subclass of its exact class.
    unsafe { AnyObject::set_class(view, class) };
    true
}

pub(super) fn file_path(url: &NSString) -> Option<PathBuf> {
    let url = NSURL::URLWithString(url)?;
    let url = url.filePathURL()?;
    Some(PathBuf::from(url.path()?.to_string()))
}

pub(super) unsafe fn drag_location(view: &NSView, info: &AnyObject) -> [f32; 2] {
    // SAFETY: `info` is a live `NSDraggingInfo` passed by AppKit on the main thread.
    let p: NSPoint = unsafe { msg_send![info, draggingLocation] };
    let p = view.convertPoint_fromView(p, None);
    let y = if view.isFlipped() {
        p.y
    } else {
        view.bounds().size.height - p.y
    };
    [p.x as f32, y as f32]
}

pub(super) unsafe fn drag_pasteboard(info: &AnyObject) -> Option<Retained<NSPasteboard>> {
    // SAFETY: `info` is a live `NSDraggingInfo` passed by AppKit on the main thread.
    unsafe { msg_send![info, draggingPasteboard] }
}

pub(super) unsafe fn drag_view(this: &AnyObject) -> &NSView {
    // SAFETY: installed only on an `NSView` subclass.
    unsafe { &*(this as *const AnyObject).cast::<NSView>() }
}
