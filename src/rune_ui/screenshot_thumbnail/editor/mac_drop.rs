//! Native macOS `NSDraggingDestination` on the screenshot editor overlay panel.
//!
//! Uses [`super::super::mac_drop`] to attach drag-and-drop to the editor panel's
//! content view so Finder files, browser images, and dragged Hex thumbnail cards
//! land directly on the screenshot canvas with exact drop coordinates.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;

use objc2::rc::{Retained, autoreleasepool};
use objc2::runtime::{AnyObject, Bool, Sel};
use objc2::sel;
use objc2_app_kit::{NSPasteboard, NSPasteboardItem};
use objc2_foundation::{NSArray, NSString};

use super::super::mac_drop::{
    FILE_URL, NS_DRAG_OPERATION_COPY, NS_DRAG_OPERATION_NONE, attach_content_view, drag_location,
    drag_pasteboard, drag_view, file_path,
};
use super::EDITOR;
use super::image_layer::is_image_path;

const IMAGE_TYPES: [&str; 6] = [
    "public.png",
    "public.jpeg",
    "public.tiff",
    "org.webmproject.webp",
    "public.heic",
    "com.compuserve.gif",
];

/// Registers image drag-and-drop on the overlay panel identified by `window_number`.
pub(super) fn attach(window_number: Option<u32>) {
    attach_content_view(
        window_number,
        "HexEditorDrops_",
        |b| {
            // SAFETY: selectors and signatures match AppKit's `NSDraggingDestination`.
            unsafe {
                b.add_method(
                    sel!(draggingEntered:),
                    entered as unsafe extern "C" fn(_, _, _) -> _,
                );
                b.add_method(
                    sel!(draggingUpdated:),
                    updated as unsafe extern "C" fn(_, _, _) -> _,
                );
                b.add_method(
                    sel!(draggingExited:),
                    exited as unsafe extern "C" fn(_, _, _),
                );
                b.add_method(
                    sel!(prepareForDragOperation:),
                    prepare as unsafe extern "C" fn(_, _, _) -> _,
                );
                b.add_method(
                    sel!(performDragOperation:),
                    perform as unsafe extern "C" fn(_, _, _) -> _,
                );
            }
        },
        |view| {
            let types = registered_types();
            view.registerForDraggedTypes(&NSArray::from_retained_slice(&types));
        },
    );
}

fn registered_types() -> Vec<Retained<NSString>> {
    [FILE_URL, "NSFilenamesPboardType"]
        .into_iter()
        .chain(IMAGE_TYPES)
        .map(NSString::from_str)
        .collect()
}

enum DragPayload {
    Files(Vec<PathBuf>),
    Images(Vec<Vec<u8>>),
    None,
}

fn read_pasteboard(pb: &NSPasteboard) -> DragPayload {
    let Some(items) = pb.pasteboardItems() else {
        return DragPayload::None;
    };
    let mut files = Vec::new();
    let mut images = Vec::new();
    let file_url_type = NSString::from_str(FILE_URL);
    for item in items.iter() {
        if let Some(url) = item.stringForType(&file_url_type)
            && let Some(path) = file_path(&url)
            && is_image_path(&path)
        {
            files.push(path);
            continue;
        }
        if let Some(bytes) = image_bytes_from_item(&item) {
            images.push(bytes);
        }
    }
    if !files.is_empty() {
        DragPayload::Files(files)
    } else if !images.is_empty() {
        DragPayload::Images(images)
    } else {
        DragPayload::None
    }
}

fn has_supported_image(pb: &NSPasteboard) -> bool {
    let Some(items) = pb.pasteboardItems() else {
        return false;
    };
    let file_url_type = NSString::from_str(FILE_URL);
    for item in items.iter() {
        if let Some(url) = item.stringForType(&file_url_type)
            && let Some(path) = file_path(&url)
            && is_image_path(&path)
        {
            return true;
        }
        let types: Vec<String> = item.types().iter().map(|t| t.to_string()).collect();
        if IMAGE_TYPES
            .iter()
            .any(|kind| types.iter().any(|t| t == kind))
        {
            return true;
        }
    }
    false
}

fn image_bytes_from_item(item: &NSPasteboardItem) -> Option<Vec<u8>> {
    for kind in IMAGE_TYPES {
        let key = NSString::from_str(kind);
        if let Some(data) = item.dataForType(&key)
            && !data.is_empty()
        {
            return Some(data.to_vec());
        }
    }
    None
}

fn set_hover(over: bool) {
    if let Some(editor) = EDITOR.get() {
        editor.app.update(move |s, tx| {
            if s.on && s.clip.is_none() && s.drop_hover != over {
                s.drop_hover = over;
                tx.instant();
            }
        });
    }
}

unsafe extern "C" fn entered(_this: &AnyObject, _sel: Sel, info: &AnyObject) -> usize {
    catch_unwind(AssertUnwindSafe(|| {
        autoreleasepool(|_| {
            // SAFETY: `info` is a live `NSDraggingInfo` on the main thread.
            let ok = unsafe { drag_pasteboard(info) }.is_some_and(|pb| has_supported_image(&pb));
            set_hover(ok);
            if ok {
                NS_DRAG_OPERATION_COPY
            } else {
                NS_DRAG_OPERATION_NONE
            }
        })
    }))
    .unwrap_or(NS_DRAG_OPERATION_NONE)
}

unsafe extern "C" fn updated(_this: &AnyObject, _sel: Sel, info: &AnyObject) -> usize {
    catch_unwind(AssertUnwindSafe(|| {
        autoreleasepool(|_| {
            // SAFETY: `info` is a live `NSDraggingInfo` on the main thread.
            let ok = unsafe { drag_pasteboard(info) }.is_some_and(|pb| has_supported_image(&pb));
            set_hover(ok);
            if ok {
                NS_DRAG_OPERATION_COPY
            } else {
                NS_DRAG_OPERATION_NONE
            }
        })
    }))
    .unwrap_or(NS_DRAG_OPERATION_NONE)
}

unsafe extern "C" fn exited(_this: &AnyObject, _sel: Sel, _info: *mut AnyObject) {
    let _ = catch_unwind(AssertUnwindSafe(|| {
        set_hover(false);
    }));
}

unsafe extern "C" fn prepare(_this: &AnyObject, _sel: Sel, info: &AnyObject) -> Bool {
    catch_unwind(AssertUnwindSafe(|| {
        autoreleasepool(|_| {
            // SAFETY: `info` is a live `NSDraggingInfo` on the main thread.
            let ok = unsafe { drag_pasteboard(info) }.is_some_and(|pb| has_supported_image(&pb));
            Bool::new(ok)
        })
    }))
    .unwrap_or(Bool::NO)
}

unsafe extern "C" fn perform(this: &AnyObject, _sel: Sel, info: &AnyObject) -> Bool {
    catch_unwind(AssertUnwindSafe(|| {
        autoreleasepool(|_| {
            set_hover(false);
            // SAFETY: `this` is our subclassed `NSView` and `info` is a live `NSDraggingInfo`.
            let point = unsafe { drag_location(drag_view(this), info) };
            let Some(pb) = (unsafe { drag_pasteboard(info) }) else {
                return Bool::NO;
            };
            let payload = read_pasteboard(&pb);
            let Some(editor) = EDITOR.get() else {
                return Bool::NO;
            };
            match payload {
                DragPayload::Files(files) => {
                    editor.app.update(move |s, tx| {
                        let at = s.overlay_point_to_canvas(point);
                        s.drop_image_files(&files, at, tx);
                    });
                    Bool::YES
                }
                DragPayload::Images(images) => {
                    editor.app.update(move |s, tx| {
                        let at = s.overlay_point_to_canvas(point);
                        s.spawn_decode_bytes(images, at, tx);
                    });
                    Bool::YES
                }
                DragPayload::None => Bool::NO,
            }
        })
    }))
    .unwrap_or(Bool::NO)
}
