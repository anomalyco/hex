//! Native macOS `NSDraggingDestination` on the screenshot cards overlay panel
//! for Labs › Unified capture's drag-to-Trash target.
//!
//! Uses [`super::mac_drop`] so dragged thumbnail cards (`DragItem::within_app()`)
//! can land on the panel's Trash zone while unrelated files are ignored.

use std::cell::Cell;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use std::ptr::NonNull;
use std::sync::atomic::{AtomicU32, Ordering};

use objc2::rc::autoreleasepool;
use objc2::runtime::{AnyClass, AnyObject, Bool, Sel};
use objc2::{ClassType, MainThreadMarker, msg_send, sel};
use objc2_app_kit::{NSApplication, NSDraggingItem, NSEvent, NSPasteboardItem, NSView};
use objc2_foundation::{NSArray, NSDictionary, NSPoint, NSRect, NSSize, NSString};

use super::mac_drop::{
    FILE_URL, NS_DRAG_OPERATION_COPY, NS_DRAG_OPERATION_NONE, attach_content_view, drag_location,
    drag_pasteboard, drag_view, file_path,
};
use super::trash_zone::{self, Pull};
use super::{CARDS, files};

/// The cards' panel, for [`pointer`]; 0 before it's made.
static WINDOW: AtomicU32 = AtomicU32::new(0);

thread_local! {
    /// Tracks whether AppKit's drag image is currently restyled below 1.0×,
    /// kept separate from `trash_zone::pull()` so the overlay's poll cannot
    /// clear `shrunk` behind `draggingUpdated:`'s back.
    static RESTYLED: Cell<bool> = const { Cell::new(false) };
}

/// Registers card drag-to-Trash handling on the cards overlay panel identified
/// by `window_number`.
pub(super) fn attach(window_number: Option<u32>) {
    if let Some(number) = window_number {
        WINDOW.store(number, Ordering::Release);
    }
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

/// Where the pointer is on the cards' panel, in its points from the top
/// left, wherever on the display it is. Main thread only; none before the
/// panel is made.
pub(super) fn pointer() -> Option<[f32; 2]> {
    let number = WINDOW.load(Ordering::Acquire);
    if number == 0 {
        return None;
    }
    let mtm = MainThreadMarker::new()?;
    autoreleasepool(|_| {
        let window =
            NSApplication::sharedApplication(mtm).windowWithWindowNumber(number as isize)?;
        let frame = window.frame();
        let at = NSEvent::mouseLocation();
        Some([
            (at.x - frame.origin.x) as f32,
            (frame.origin.y + frame.size.height - at.y) as f32,
        ])
    })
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

/// Shows the drag's picture at `frame` (the panel's points, from the top left).
///
/// # Safety
/// `view` is the panel's content view and `info` a live `NSDraggingInfo`,
/// on the main thread inside a dragging-destination callback.
unsafe fn restyle(view: &NSView, info: &AnyObject, [x, y, w, h]: [f32; 4]) {
    let top = if view.isFlipped() {
        f64::from(y)
    } else {
        view.bounds().size.height - f64::from(y + h)
    };
    let frame = NSRect::new(
        NSPoint::new(f64::from(x), top),
        NSSize::new(f64::from(w.max(1.0)), f64::from(h.max(1.0))),
    );
    let class: &AnyClass = NSPasteboardItem::class();
    // SAFETY: a class is an object; AppKit reads the array as `NSArray<Class>`.
    let class: &AnyObject = unsafe { &*std::ptr::from_ref(class).cast::<AnyObject>() };
    let classes = NSArray::from_slice(&[class]);
    let options = NSDictionary::<NSString, AnyObject>::new();
    let block = block2::RcBlock::new(
        move |item: NonNull<NSDraggingItem>, _index: isize, _stop: *mut Bool| {
            // SAFETY: AppKit passes a live `NSDraggingItem` for the call.
            let item = unsafe { item.as_ref() };
            let contents = item
                .imageComponents()
                .and_then(|components| components.firstObject())
                .and_then(|component| component.contents());
            match contents {
                // SAFETY: `contents` is the image AppKit already draws for it.
                Some(contents) => unsafe {
                    item.setDraggingFrame_contents(frame, Some(&contents));
                },
                None => item.setDraggingFrame(frame),
            }
        },
    );
    // SAFETY: the selector and argument types are `NSDraggingInfo`'s; the
    // block doesn't escape the call.
    let _: () = unsafe {
        msg_send![
            info,
            enumerateDraggingItemsWithOptions: 0usize,
            forView: view,
            classes: &*classes,
            searchOptions: &*options,
            usingBlock: &*block,
        ]
    };
}

/// What the drag `info` over the panel asks of the zone, its picture
/// restyled to match; none for anything but the dragged card's own file.
///
/// # Safety
/// `this` is the subclassed content view and `info` a live `NSDraggingInfo`.
unsafe fn drag_pull(this: &AnyObject, info: &AnyObject) -> Option<Pull> {
    // SAFETY: the caller's.
    let view = unsafe { drag_view(this) };
    let point = unsafe { drag_location(view, info) };
    let pull = trash_zone::track_file(point, &pasteboard_file(info)?)?;
    let was_restyled = RESTYLED.with(Cell::get);
    if pull.shrunk || was_restyled {
        // SAFETY: the caller's.
        unsafe { restyle(view, info, pull.frame) };
        RESTYLED.with(|r| r.set(pull.shrunk));
    }
    Some(pull)
}

fn operation(pull: Option<Pull>) -> usize {
    if pull.is_some_and(|pull| pull.locked) {
        NS_DRAG_OPERATION_COPY
    } else {
        NS_DRAG_OPERATION_NONE
    }
}

unsafe extern "C" fn entered(this: &AnyObject, _sel: Sel, info: &AnyObject) -> usize {
    catch_unwind(AssertUnwindSafe(|| {
        // SAFETY: AppKit passed live `this` and `info` on the main thread.
        autoreleasepool(|_| operation(unsafe { drag_pull(this, info) }))
    }))
    .unwrap_or(NS_DRAG_OPERATION_NONE)
}

unsafe extern "C" fn updated(this: &AnyObject, _sel: Sel, info: &AnyObject) -> usize {
    catch_unwind(AssertUnwindSafe(|| {
        // SAFETY: AppKit passed live `this` and `info` on the main thread.
        autoreleasepool(|_| operation(unsafe { drag_pull(this, info) }))
    }))
    .unwrap_or(NS_DRAG_OPERATION_NONE)
}

unsafe extern "C" fn exited(this: &AnyObject, _sel: Sel, info: &AnyObject) {
    let _ = catch_unwind(AssertUnwindSafe(|| {
        autoreleasepool(|_| {
            // SAFETY: AppKit passed live `this` and `info` on the main thread.
            let view = unsafe { drag_view(this) };
            let point = unsafe { drag_location(view, info) };
            if let Some(path) = pasteboard_file(info)
                && let Some(frame) = trash_zone::exit_file(point, &path)
                && RESTYLED.with(|r| r.replace(false))
            {
                unsafe { restyle(view, info, frame) };
            } else {
                RESTYLED.with(|r| r.set(false));
            }
        });
    }));
}

unsafe extern "C" fn prepare(this: &AnyObject, _sel: Sel, info: &AnyObject) -> Bool {
    catch_unwind(AssertUnwindSafe(|| {
        autoreleasepool(|_| {
            // SAFETY: AppKit passed live `this` and `info` on the main thread.
            let pull = unsafe { drag_pull(this, info) };
            Bool::new(pull.is_some_and(|pull| pull.locked))
        })
    }))
    .unwrap_or(Bool::NO)
}

unsafe extern "C" fn perform(this: &AnyObject, _sel: Sel, info: &AnyObject) -> Bool {
    catch_unwind(AssertUnwindSafe(|| {
        autoreleasepool(|_| {
            let Some(overlay) = CARDS.get() else {
                return Bool::NO;
            };
            // SAFETY: `this` is our subclassed `NSView` and `info` is a live `NSDraggingInfo`.
            let point = unsafe { drag_location(drag_view(this), info) };
            let Some(path) = pasteboard_file(info) else {
                return Bool::NO;
            };
            let Some((id, from)) = trash_zone::take(point, &path) else {
                return Bool::NO;
            };
            RESTYLED.with(|r| r.set(false));
            // AppKit's picture goes with the drop; the overlay draws it on
            // from there, into the bin.
            overlay.update(move |s, tx| {
                if let Some(path) = s.swallow(id, from, tx) {
                    files::trash(path);
                }
            });
            Bool::YES
        })
    }))
    .unwrap_or(Bool::NO)
}
