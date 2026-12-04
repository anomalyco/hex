//! Native macOS `NSDraggingDestination` on the screenshot cards overlay panel
//! for Labs › Unified capture's drag-to-Trash target.
//!
//! Uses [`super::mac_drop`] so dragged thumbnail cards (`DragItem::within_app()`)
//! can land on the panel's Trash zone while unrelated files are ignored.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;

use objc2::rc::autoreleasepool;
use objc2::runtime::{AnyObject, Bool, Sel};
use objc2::sel;
use objc2_foundation::{NSArray, NSString};

use super::mac_drop::{
    FILE_URL, NS_DRAG_OPERATION_COPY, NS_DRAG_OPERATION_NONE, attach_content_view, drag_location,
    drag_pasteboard, drag_view, file_path,
};
use super::{CARDS, CardKey, trash_zone};

/// Registers card drag-to-Trash handling on the cards overlay panel identified
/// by `window_number`.
pub(super) fn attach(window_number: Option<u32>) {
    attach_content_view(
        window_number,
        "HexCardTrash_",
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
            let types = [NSString::from_str(FILE_URL)];
            view.registerForDraggedTypes(&NSArray::from_retained_slice(&types));
        },
    );
}

fn pasteboard_file(info: &AnyObject) -> Option<PathBuf> {
    // SAFETY: `info` is a live `NSDraggingInfo` passed by AppKit on the main thread.
    let pb = unsafe { drag_pasteboard(info) }?;
    let items = pb.pasteboardItems()?;
    let file_url_type = NSString::from_str(FILE_URL);
    for item in items.iter() {
        if let Some(url) = item.stringForType(&file_url_type)
            && let Some(path) = file_path(&url)
        {
            return Some(path);
        }
    }
    None
}

fn set_hover(over: bool) {
    if !trash_zone::set_hover(over) {
        return;
    }
    if let Some(overlay) = CARDS.get() {
        overlay.update(move |s, tx| s.trash_hover(over, tx));
    }
}

unsafe fn drag_over(this: &AnyObject, info: &AnyObject) -> bool {
    // SAFETY: `this` is our subclassed `NSView` and `info` is a live `NSDraggingInfo`.
    let point = unsafe { drag_location(drag_view(this), info) };
    pasteboard_file(info).is_some_and(|path| trash_zone::over(point, &path))
}

unsafe extern "C" fn entered(this: &AnyObject, _sel: Sel, info: &AnyObject) -> usize {
    catch_unwind(AssertUnwindSafe(|| {
        autoreleasepool(|_| {
            // SAFETY: AppKit passed live `this` and `info` on the main thread.
            let over = unsafe { drag_over(this, info) };
            set_hover(over);
            if over {
                NS_DRAG_OPERATION_COPY
            } else {
                NS_DRAG_OPERATION_NONE
            }
        })
    }))
    .unwrap_or(NS_DRAG_OPERATION_NONE)
}

unsafe extern "C" fn updated(this: &AnyObject, _sel: Sel, info: &AnyObject) -> usize {
    catch_unwind(AssertUnwindSafe(|| {
        autoreleasepool(|_| {
            // SAFETY: AppKit passed live `this` and `info` on the main thread.
            let over = unsafe { drag_over(this, info) };
            set_hover(over);
            if over {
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

unsafe extern "C" fn prepare(this: &AnyObject, _sel: Sel, info: &AnyObject) -> Bool {
    catch_unwind(AssertUnwindSafe(|| {
        autoreleasepool(|_| {
            // SAFETY: AppKit passed live `this` and `info` on the main thread.
            Bool::new(unsafe { drag_over(this, info) })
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
            let Some(path) = pasteboard_file(info) else {
                return Bool::NO;
            };
            let Some(id) = trash_zone::take_if_over(point, &path) else {
                return Bool::NO;
            };
            let Some(overlay) = CARDS.get() else {
                return Bool::NO;
            };
            overlay.update(move |s, tx| s.act(id, CardKey::Trash, tx));
            Bool::YES
        })
    }))
    .unwrap_or(Bool::NO)
}
