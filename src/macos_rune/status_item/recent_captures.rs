//! Menu bar Recent Captures strip: divider above, up to three custom `NSView`
//! capture rows (thumbnail, title + metadata, inline Copy & Pin buttons), then
//! a plain `View History` item. Hidden when neither Screenshots nor Screen
//! recording is enabled or no matching captures exist on disk; cached by
//! `(captures::revision(), shots_on, rec_on, history_on, row labels)` while
//! every shown file still exists.

use std::path::PathBuf;

use crate::history::captures::{CaptureEntry, CaptureKind};

pub(super) const MAX_RECENT: usize = 3;
pub(super) use imp::RecentCaptures;

/// What the cached strip was built from: its inputs, its row labels, and the
/// shown files so an external delete or move rebuilds it even when the history
/// revision is unchanged.
#[cfg_attr(not(hex_capture), allow(dead_code))]
#[derive(Debug, PartialEq, Eq)]
struct CapturesCache {
    revision: u64,
    shots_on: bool,
    rec_on: bool,
    history_on: bool,
    copy_label: String,
    pin_label: String,
    paths: Vec<PathBuf>,
}

#[cfg_attr(not(hex_capture), allow(dead_code))]
impl CapturesCache {
    fn matches(
        &self,
        revision: u64,
        shots_on: bool,
        rec_on: bool,
        history_on: bool,
        copy_label: &str,
        pin_label: &str,
    ) -> bool {
        self.revision == revision
            && self.shots_on == shots_on
            && self.rec_on == rec_on
            && self.history_on == history_on
            && self.copy_label == copy_label
            && self.pin_label == pin_label
            && self.paths.iter().all(|path| path.exists())
    }
}

/// Short display title for a capture row, stripping Hex's `"Hex Screenshot "`
/// or `"Hex Recording "` filename prefix so timestamps remain legible.
#[cfg_attr(not(hex_capture), allow(dead_code))]
pub(super) fn format_title(entry: &CaptureEntry) -> String {
    let raw = entry.name();
    if let Some(name) = raw
        .strip_prefix("Hex Screenshot ")
        .or_else(|| raw.strip_prefix("Hex Recording "))
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        return name.to_owned();
    }
    if !raw.trim().is_empty() {
        raw
    } else {
        entry.kind.label().to_owned()
    }
}

/// Secondary metadata line (`"1440×900 · PNG"` for shots, `"00:18 · MP4"` for recordings).
#[cfg_attr(not(hex_capture), allow(dead_code))]
pub(super) fn format_meta(entry: &CaptureEntry) -> String {
    let ext = entry
        .file
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_uppercase);
    match entry.kind {
        CaptureKind::Shot => {
            let fmt = match ext.as_deref() {
                Some("JPEG") => "JPG",
                Some(other) if !other.is_empty() => other,
                _ => "PNG",
            };
            match entry.size {
                [w, h] if w > 0 && h > 0 => format!("{w}×{h} · {fmt}"),
                _ => fmt.to_owned(),
            }
        }
        CaptureKind::Recording => {
            let fmt = ext.as_deref().filter(|e| !e.is_empty()).unwrap_or("MP4");
            format!(
                "{} · {fmt}",
                crate::meeting::format_duration(entry.duration_ms)
            )
        }
    }
}

/// Filters saved captures to enabled labs and caps at [`MAX_RECENT`].
#[cfg_attr(not(hex_capture), allow(dead_code))]
pub(super) fn select_recent(
    entries: Vec<CaptureEntry>,
    shots_on: bool,
    rec_on: bool,
) -> Vec<CaptureEntry> {
    if !shots_on && !rec_on {
        return Vec::new();
    }
    entries
        .into_iter()
        .filter(|e| match e.kind {
            CaptureKind::Shot => shots_on,
            CaptureKind::Recording => rec_on,
        })
        .take(MAX_RECENT)
        .collect()
}

/// Centered source-crop `(x, y, w, h)` for aspect-fill drawing of `src` into `dst`.
#[cfg_attr(not(hex_capture), allow(dead_code))]
fn aspect_fill_crop((iw, ih): (f64, f64), (dw, dh): (f64, f64)) -> (f64, f64, f64, f64) {
    if iw <= 0.0 || ih <= 0.0 || dw <= 0.0 || dh <= 0.0 {
        return (0.0, 0.0, 0.0, 0.0);
    }
    let dst_aspect = dw / dh;
    if iw / ih > dst_aspect {
        let w = ih * dst_aspect;
        ((iw - w) * 0.5, 0.0, w, ih)
    } else {
        let h = iw / dst_aspect;
        (0.0, (ih - h) * 0.5, iw, h)
    }
}

/// No-op stub for builds without `hex_capture`.
#[cfg(not(hex_capture))]
mod imp {
    use objc2_app_kit::{NSMenu, NSMenuItem};
    use objc2_foundation::MainThreadMarker;

    use crate::macos_rune::status_item::StatusItemTarget;

    pub(in super::super) struct RecentCaptures;

    impl RecentCaptures {
        pub(in super::super) fn install(
            _menu: &NSMenu,
            _before: Option<&NSMenuItem>,
            _target: &StatusItemTarget,
            _mtm: MainThreadMarker,
        ) -> Self {
            Self
        }

        pub(in super::super) fn refresh(&self) {}
    }
}

#[cfg(hex_capture)]
mod imp {
    use std::cell::{Cell, RefCell};

    use objc2::rc::Retained;
    use objc2::runtime::{AnyObject, NSObjectProtocol, Sel};
    use objc2::{AnyThread, DefinedClass, MainThreadOnly, define_class, msg_send, sel};
    use objc2_app_kit::{
        NSAccessibility, NSAccessibilityMenuItemRole, NSAutoresizingMaskOptions, NSBezierPath,
        NSButton, NSButtonType, NSCellImagePosition, NSColor, NSCompositingOperation, NSEvent,
        NSFont, NSFontAttributeName, NSFontWeightMedium, NSFontWeightRegular,
        NSForegroundColorAttributeName, NSGraphicsContext, NSImage, NSImageScaling,
        NSImageSymbolConfiguration, NSImageSymbolScale, NSLineBreakMode, NSMenu, NSMenuItem,
        NSMutableParagraphStyle, NSParagraphStyleAttributeName, NSResponder,
        NSStringDrawingOptions, NSStringNSExtendedStringDrawing, NSTrackingArea,
        NSTrackingAreaOptions, NSView,
    };
    use objc2_foundation::{
        MainThreadMarker, NSAttributedStringKey, NSDictionary, NSObject, NSPoint, NSRect, NSSize,
        NSString,
    };

    use super::{
        CapturesCache, MAX_RECENT, aspect_fill_crop, format_meta, format_title, select_recent,
    };
    use crate::desktop::i18n::{menu_label as label, tr};
    use crate::history::captures::{self, CaptureEntry, CaptureKind};
    use crate::macos_rune::status_item::{StatusItemTarget, action_item};

    const ROW_W: f64 = 272.0;
    const ROW_H: f64 = 40.0;
    const PILL_X: f64 = 6.0;
    const THUMB_W: f64 = 36.0;
    const THUMB_H: f64 = 24.0;
    const BTN_SIZE: f64 = 22.0;

    /// The Recent Captures strip inside the macOS status bar `NSMenu`:
    /// a divider above, up to three custom-view rows, and `View History`.
    pub(in super::super) struct RecentCaptures {
        separator: Retained<NSMenuItem>,
        slots: [Retained<NSMenuItem>; MAX_RECENT],
        view_history: Retained<NSMenuItem>,
        view_history_title: RefCell<String>,
        cache: RefCell<Option<CapturesCache>>,
    }

    impl RecentCaptures {
        /// Inserts the divider, three custom-view slots, and `View History` into
        /// `menu` (before `before` when present, else appended), initially hidden.
        pub(in super::super) fn install(
            menu: &NSMenu,
            before: Option<&NSMenuItem>,
            target: &StatusItemTarget,
            mtm: MainThreadMarker,
        ) -> Self {
            let separator = NSMenuItem::separatorItem(mtm);
            let slots = std::array::from_fn(|_| NSMenuItem::new(mtm));
            let title = label("View History", tr("View history"));
            let view_history = action_item(target, &title, sel!(viewCaptureHistory:), mtm);
            let ordered = [&*separator, &slots[0], &slots[1], &slots[2], &view_history];
            let anchor = before.map(|a| menu.indexOfItem(a)).filter(|&i| i >= 0);
            for (offset, item) in ordered.iter().enumerate() {
                item.setHidden(true);
                if let Some(idx) = anchor {
                    menu.insertItem_atIndex(item, idx + offset as isize);
                } else {
                    menu.addItem(item);
                }
            }
            Self {
                separator,
                slots,
                view_history,
                view_history_title: RefCell::new(title),
                cache: RefCell::new(None),
            }
        }

        /// Rebuilds the custom rows only when `(captures::revision(), shots_on,
        /// rec_on, history_on, row labels)` changed or a shown file vanished.
        pub(in super::super) fn refresh(&self) {
            let Some(mtm) = MainThreadMarker::new() else {
                return;
            };
            let title = label("View History", tr("View history"));
            if *self.view_history_title.borrow() != title {
                self.view_history.setTitle(&NSString::from_str(&title));
                self.view_history_title.replace(title);
            }
            let shots_on = crate::labs::capture();
            let rec_on = crate::app_settings::screen_recording_on();
            let history_on = crate::app_settings::screenshot_settings().history_enabled;
            let revision = captures::revision();
            let copy_label = tr("Copy");
            let pin_label = tr("Pin to screen");
            let cached = self.cache.borrow().as_ref().is_some_and(|cache| {
                cache.matches(
                    revision, shots_on, rec_on, history_on, copy_label, pin_label,
                )
            });
            if cached {
                return;
            }
            let recent = if shots_on || rec_on {
                select_recent(captures::list(""), shots_on, rec_on)
            } else {
                Vec::new()
            };
            let paths = recent.iter().map(|entry| entry.file.clone()).collect();
            let visible = !recent.is_empty();
            self.separator.setHidden(!visible);
            self.view_history.setHidden(!visible);
            let mut entries = recent.into_iter();
            for slot in &self.slots {
                if let Some(entry) = entries.next() {
                    let row = CaptureRowView::new(entry, mtm, copy_label, pin_label);
                    let as_view: &NSView = &row;
                    slot.setView(Some(as_view));
                    slot.setHidden(false);
                } else {
                    slot.setView(None);
                    slot.setHidden(true);
                }
            }
            // Assign after AppKit calls so no `RefCell` borrow spans a callback.
            self.cache.replace(Some(CapturesCache {
                revision,
                shots_on,
                rec_on,
                history_on,
                copy_label: copy_label.to_owned(),
                pin_label: pin_label.to_owned(),
                paths,
            }));
        }
    }

    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    enum HoveredButton {
        None,
        Copy,
        Pin,
    }

    struct CaptureRowIvars {
        entry: CaptureEntry,
        title: Retained<NSString>,
        meta: Retained<NSString>,
        thumbnail: Option<Retained<NSImage>>,
        copy_button: Retained<NSButton>,
        pin_button: Option<Retained<NSButton>>,
        hovered: Cell<bool>,
        hovered_button: Cell<HoveredButton>,
    }

    define_class!(
        #[unsafe(super(NSView, NSResponder, NSObject))]
        #[thread_kind = MainThreadOnly]
        #[ivars = CaptureRowIvars]
        struct CaptureRowView;

        unsafe impl NSObjectProtocol for CaptureRowView {}

        impl CaptureRowView {
            #[unsafe(method(isFlipped))]
            fn is_flipped(&self) -> bool { true }
            #[unsafe(method(drawRect:))]
            fn draw_rect(&self, _dirty_rect: NSRect) { self.draw_row(); }
            #[unsafe(method(viewDidMoveToWindow))]
            fn view_did_move_to_window(&self) {
                // SAFETY: `CaptureRowView` inherits from `NSView`.
                unsafe { let _: () = msg_send![super(self), viewDidMoveToWindow]; }
                self.set_hover_state(false, HoveredButton::None);
            }
            #[unsafe(method(mouseEntered:))]
            fn mouse_entered(&self, event: &NSEvent) { self.hover_event(event); }
            #[unsafe(method(mouseMoved:))]
            fn mouse_moved(&self, event: &NSEvent) { self.hover_event(event); }
            #[unsafe(method(mouseExited:))]
            fn mouse_exited(&self, _event: &NSEvent) {
                self.set_hover_state(false, HoveredButton::None);
            }
            #[unsafe(method(mouseDown:))]
            fn mouse_down(&self, _event: &NSEvent) {}
            #[unsafe(method(mouseUp:))]
            fn mouse_up(&self, event: &NSEvent) {
                let pt = self.convertPoint_fromView(event.locationInWindow(), None);
                if point_in_rect(pt, self.bounds()) {
                    match self.button_at(pt) {
                        HoveredButton::Copy => self.trigger_copy(),
                        HoveredButton::Pin => self.trigger_pin(),
                        HoveredButton::None => self.trigger_open(),
                    }
                }
            }
            #[unsafe(method(copyCapture:))]
            fn copy_capture(&self, _sender: &AnyObject) { self.trigger_copy(); }
            #[unsafe(method(pinCapture:))]
            fn pin_capture(&self, _sender: &AnyObject) { self.trigger_pin(); }
        }
    );

    impl CaptureRowView {
        fn new(
            entry: CaptureEntry,
            mtm: MainThreadMarker,
            copy_label: &str,
            pin_label: &str,
        ) -> Retained<Self> {
            let (title_str, meta_str) = (format_title(&entry), format_meta(&entry));
            let thumbnail = captures::thumbnail(entry.id)
                .filter(|p| p.exists())
                .and_then(|p| {
                    let s = NSString::from_str(&p.to_string_lossy());
                    NSImage::initWithContentsOfFile(NSImage::alloc(), &s)
                });
            let (btn_y, copy_x) = ((ROW_H - BTN_SIZE) * 0.5, ROW_W - PILL_X - 6.0 - BTN_SIZE);
            let copy_button = make_action_button(
                "doc.on.doc",
                copy_label,
                rect(copy_x, btn_y, BTN_SIZE, BTN_SIZE),
                mtm,
            );
            let pin_button = (entry.kind == CaptureKind::Shot).then(|| {
                make_action_button(
                    "pin",
                    pin_label,
                    rect(copy_x - 4.0 - BTN_SIZE, btn_y, BTN_SIZE, BTN_SIZE),
                    mtm,
                )
            });
            let a11y = format!("{title_str}, {meta_str}");
            let this = Self::alloc(mtm).set_ivars(CaptureRowIvars {
                entry,
                title: NSString::from_str(&title_str),
                meta: NSString::from_str(&meta_str),
                thumbnail,
                copy_button,
                pin_button,
                hovered: Cell::new(false),
                hovered_button: Cell::new(HoveredButton::None),
            });
            // SAFETY: `CaptureRowView` subclasses `NSView`; `initWithFrame:` is designated.
            let view: Retained<Self> =
                unsafe { msg_send![super(this), initWithFrame: rect(0.0, 0.0, ROW_W, ROW_H)] };
            view.setAutoresizingMask(NSAutoresizingMaskOptions::ViewWidthSizable);
            let as_view: &NSView = &view;
            // SAFETY: `NSAccessibilityMenuItemRole` is an AppKit constant string.
            as_view.setAccessibilityRole(Some(unsafe { NSAccessibilityMenuItemRole }));
            as_view.setAccessibilityLabel(Some(&NSString::from_str(&a11y)));

            let target: &AnyObject = &view;
            let attach = |btn: &NSButton, action: Sel| {
                // SAFETY: `view` implements `action` and outlives `btn` (`NSControl` is unretained).
                unsafe {
                    btn.setTarget(Some(target));
                    btn.setAction(Some(action));
                }
                view.addSubview(btn);
            };
            attach(&view.ivars().copy_button, sel!(copyCapture:));
            if let Some(pin) = &view.ivars().pin_button {
                attach(pin, sel!(pinCapture:));
            }
            let opts = NSTrackingAreaOptions::MouseEnteredAndExited
                | NSTrackingAreaOptions::MouseMoved
                | NSTrackingAreaOptions::ActiveAlways
                | NSTrackingAreaOptions::InVisibleRect;
            // SAFETY: `NSTrackingArea` keeps an unretained owner; `view` owns the area.
            let area = unsafe {
                NSTrackingArea::initWithRect_options_owner_userInfo(
                    NSTrackingArea::alloc(),
                    NSRect::ZERO,
                    opts,
                    Some(target),
                    None,
                )
            };
            view.addTrackingArea(&area);
            view
        }

        fn hover_event(&self, event: &NSEvent) {
            let pt = self.convertPoint_fromView(event.locationInWindow(), None);
            self.set_hover_state(true, self.button_at(pt));
        }

        fn button_at(&self, pt: NSPoint) -> HoveredButton {
            let ivars = self.ivars();
            if point_in_rect(pt, ivars.copy_button.frame()) {
                HoveredButton::Copy
            } else if ivars
                .pin_button
                .as_ref()
                .is_some_and(|b| point_in_rect(pt, b.frame()))
            {
                HoveredButton::Pin
            } else {
                HoveredButton::None
            }
        }

        fn set_hover_state(&self, hovered: bool, button: HoveredButton) {
            let ivars = self.ivars();
            if ivars.hovered.get() == hovered && ivars.hovered_button.get() == button {
                return;
            }
            ivars.hovered.set(hovered);
            ivars.hovered_button.set(button);
            let tint = |which: HoveredButton| match (hovered, button == which) {
                (true, true) => NSColor::alternateSelectedControlTextColor(),
                (true, false) => {
                    NSColor::alternateSelectedControlTextColor().colorWithAlphaComponent(0.82)
                }
                (false, true) => NSColor::labelColor(),
                (false, false) => NSColor::secondaryLabelColor(),
            };
            ivars
                .copy_button
                .setContentTintColor(Some(&tint(HoveredButton::Copy)));
            if let Some(pin) = &ivars.pin_button {
                pin.setContentTintColor(Some(&tint(HoveredButton::Pin)));
            }
            self.setNeedsDisplay(true);
        }

        fn dismiss_menu(&self) {
            // SAFETY: the enclosing menu is alive while tracking this item.
            if let Some(item) = self.enclosingMenuItem()
                && let Some(menu) = unsafe { item.menu() }
            {
                menu.cancelTracking();
            }
        }

        fn trigger_copy(&self) {
            self.dismiss_menu();
            let (file, rec) = (
                self.ivars().entry.file.clone(),
                self.ivars().entry.kind == CaptureKind::Recording,
            );
            if let Err(error) = std::thread::Builder::new()
                .name("hex-menu-copy-capture".into())
                .spawn(move || {
                    if let Err(error) = crate::screenshots::save::copy_saved(&file, rec) {
                        tracing::warn!(%error, path = %file.display(), "could not copy capture");
                    }
                })
            {
                tracing::warn!(%error, "could not spawn capture copy worker");
            }
        }

        fn trigger_pin(&self) {
            self.dismiss_menu();
            if self.ivars().entry.kind == CaptureKind::Shot {
                crate::rune_ui::screenshot_pin::open(self.ivars().entry.file.clone());
            }
        }

        fn trigger_open(&self) {
            self.dismiss_menu();
            let e = &self.ivars().entry;
            match e.kind {
                CaptureKind::Shot => crate::rune_ui::screenshot_thumbnail::editor::open_with(
                    e.file.clone(),
                    e.words.clone(),
                ),
                CaptureKind::Recording => {
                    crate::rune_ui::screenshot_thumbnail::editor::open_recording(
                        e.file.clone(),
                        recording_editor_words(e),
                    );
                }
            }
        }

        fn draw_row(&self) {
            let (ivars, bounds) = (self.ivars(), self.bounds());
            let hovered = ivars.hovered.get();
            if hovered {
                let pill = rect(
                    PILL_X,
                    1.0,
                    (bounds.size.width - PILL_X * 2.0).max(0.0),
                    (bounds.size.height - 2.0).max(0.0),
                );
                NSColor::selectedContentBackgroundColor().setFill();
                rounded_path(pill, 6.0).fill();
            }
            let button_pill = match ivars.hovered_button.get() {
                HoveredButton::Copy => Some(ivars.copy_button.frame()),
                HoveredButton::Pin => ivars.pin_button.as_ref().map(|b| b.frame()),
                HoveredButton::None => None,
            };
            if let Some(frame) = button_pill {
                let fill = if hovered {
                    NSColor::whiteColor().colorWithAlphaComponent(0.22)
                } else {
                    NSColor::labelColor().colorWithAlphaComponent(0.08)
                };
                fill.setFill();
                NSBezierPath::bezierPathWithOvalInRect(frame).fill();
            }
            let thumb_x = PILL_X + 8.0;
            let thumb = rect(
                thumb_x,
                (bounds.size.height - THUMB_H) * 0.5,
                THUMB_W,
                THUMB_H,
            );
            draw_thumbnail(thumb, ivars.thumbnail.as_deref(), ivars.entry.kind, hovered);

            let text_x = thumb_x + THUMB_W + 8.0;
            let buttons_left = ivars.pin_button.as_ref().map_or_else(
                || ivars.copy_button.frame().origin.x,
                |b| b.frame().origin.x,
            );
            let text_w = (buttons_left - 8.0 - text_x).max(0.0);
            if text_w > 0.0 {
                let para = NSMutableParagraphStyle::new();
                para.setLineBreakMode(NSLineBreakMode::ByTruncatingTail);
                // SAFETY: `NSFontWeightMedium` and `NSFontWeightRegular` are AppKit constants.
                let t_font = NSFont::systemFontOfSize_weight(12.5, unsafe { NSFontWeightMedium });
                let m_font = NSFont::systemFontOfSize_weight(10.5, unsafe { NSFontWeightRegular });
                let (fg, sub) = if hovered {
                    let fg = NSColor::alternateSelectedControlTextColor();
                    let sub = fg.colorWithAlphaComponent(0.80);
                    (fg, sub)
                } else {
                    (NSColor::labelColor(), NSColor::secondaryLabelColor())
                };
                draw_text(
                    &ivars.title,
                    rect(text_x, 5.0, text_w, 16.0),
                    &t_font,
                    &fg,
                    &para,
                );
                draw_text(
                    &ivars.meta,
                    rect(text_x, 21.0, text_w, 14.0),
                    &m_font,
                    &sub,
                    &para,
                );
            }
        }
    }

    fn rect(x: f64, y: f64, w: f64, h: f64) -> NSRect {
        NSRect::new(NSPoint::new(x, y), NSSize::new(w, h))
    }

    fn rounded_path(r: NSRect, radius: f64) -> Retained<NSBezierPath> {
        NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(r, radius, radius)
    }

    fn point_in_rect(pt: NSPoint, r: NSRect) -> bool {
        pt.x >= r.origin.x
            && pt.x <= r.origin.x + r.size.width
            && pt.y >= r.origin.y
            && pt.y <= r.origin.y + r.size.height
    }

    fn draw_thumbnail(r: NSRect, image: Option<&NSImage>, kind: CaptureKind, hovered: bool) {
        NSGraphicsContext::saveGraphicsState_class();
        let clip = rounded_path(r, 4.0);
        clip.addClip();
        if let Some(image) = image {
            let s = image.size();
            let (sx, sy, sw, sh) =
                aspect_fill_crop((s.width, s.height), (r.size.width, r.size.height));
            // SAFETY: `hints` is `None`; drawing inside the active `drawRect:` context.
            unsafe {
                image.drawInRect_fromRect_operation_fraction_respectFlipped_hints(
                    r,
                    rect(sx, sy, sw, sh),
                    NSCompositingOperation::SourceOver,
                    1.0,
                    true,
                    None,
                );
            }
        } else {
            let fill = if hovered {
                NSColor::whiteColor().colorWithAlphaComponent(0.18)
            } else {
                NSColor::quaternaryLabelColor()
            };
            fill.setFill();
            clip.fill();
        }
        if kind == CaptureKind::Recording {
            let (cx, cy) = (
                r.origin.x + r.size.width * 0.5,
                r.origin.y + r.size.height * 0.5,
            );
            NSColor::blackColor()
                .colorWithAlphaComponent(0.55)
                .setFill();
            NSBezierPath::bezierPathWithOvalInRect(rect(cx - 7.0, cy - 7.0, 14.0, 14.0)).fill();
            let tri = NSBezierPath::bezierPath();
            tri.moveToPoint(NSPoint::new(cx - 2.0, cy - 3.5));
            tri.lineToPoint(NSPoint::new(cx - 2.0, cy + 3.5));
            tri.lineToPoint(NSPoint::new(cx + 3.6, cy));
            tri.closePath();
            NSColor::whiteColor()
                .colorWithAlphaComponent(0.95)
                .setFill();
            tri.fill();
        }
        NSGraphicsContext::restoreGraphicsState_class();

        let b_rect = rect(
            r.origin.x + 0.25,
            r.origin.y + 0.25,
            r.size.width - 0.5,
            r.size.height - 0.5,
        );
        let border = rounded_path(b_rect, 3.75);
        let stroke = if hovered {
            NSColor::whiteColor().colorWithAlphaComponent(0.25)
        } else {
            NSColor::labelColor().colorWithAlphaComponent(0.14)
        };
        stroke.setStroke();
        border.setLineWidth(0.5);
        border.stroke();
    }

    fn draw_text(
        text: &NSString,
        r: NSRect,
        font: &NSFont,
        color: &NSColor,
        para: &NSMutableParagraphStyle,
    ) {
        // SAFETY: AppKit attribute key constants live for the entire process.
        let keys: [&NSAttributedStringKey; 3] = unsafe {
            [
                NSFontAttributeName,
                NSForegroundColorAttributeName,
                NSParagraphStyleAttributeName,
            ]
        };
        let vals: [&AnyObject; 3] = [font, color, para];
        let attrs: Retained<NSDictionary<NSAttributedStringKey, AnyObject>> =
            NSDictionary::from_slices(&keys, &vals);
        let opts = NSStringDrawingOptions::UsesLineFragmentOrigin
            | NSStringDrawingOptions::TruncatesLastVisibleLine;
        // SAFETY: `attrs` maps `NSAttributedStringKey`s to `NSFont`/`NSColor`/`NSParagraphStyle`.
        unsafe { text.drawWithRect_options_attributes_context(r, opts, Some(&attrs), None) };
    }

    fn make_action_button(
        symbol: &str,
        label_text: &str,
        frame: NSRect,
        mtm: MainThreadMarker,
    ) -> Retained<NSButton> {
        let image = NSImage::imageWithSystemSymbolName_accessibilityDescription(
            &NSString::from_str(symbol),
            Some(&NSString::from_str(label_text)),
        )
        .map(|img| {
            // SAFETY: `NSFontWeightMedium` is an AppKit constant float.
            let cfg = NSImageSymbolConfiguration::configurationWithPointSize_weight_scale(
                12.0,
                unsafe { NSFontWeightMedium },
                NSImageSymbolScale::Medium,
            );
            let styled = img.imageWithSymbolConfiguration(&cfg).unwrap_or(img);
            styled.setTemplate(true);
            styled
        })
        .unwrap_or_else(|| NSImage::initWithSize(NSImage::alloc(), NSSize::new(14.0, 14.0)));
        // SAFETY: `target` and `action` are wired immediately by `CaptureRowView::new`.
        let btn = unsafe { NSButton::buttonWithImage_target_action(&image, None, None, mtm) };
        btn.setBordered(false);
        btn.setButtonType(NSButtonType::MomentaryChange);
        btn.setImagePosition(NSCellImagePosition::ImageOnly);
        btn.setImageScaling(NSImageScaling::ScaleProportionallyDown);
        btn.setContentTintColor(Some(&NSColor::secondaryLabelColor()));
        let ns_label = NSString::from_str(label_text);
        btn.setToolTip(Some(&ns_label));
        btn.setAccessibilityLabel(Some(&ns_label));
        btn.setFrame(frame);
        btn.setAutoresizingMask(NSAutoresizingMaskOptions::ViewMinXMargin);
        btn
    }

    fn recording_editor_words(
        entry: &CaptureEntry,
    ) -> Vec<crate::rune_ui::screenshot_thumbnail::editor::clip::Word> {
        use crate::rune_ui::screenshot_thumbnail::editor::clip::Word;
        if !entry.timed.is_empty() {
            return entry
                .timed
                .iter()
                .map(|w| Word {
                    t0: w.t0,
                    t1: w.t1,
                    text: w.text.clone(),
                })
                .collect();
        }
        scrawl_capture::transcribe::spread_words(&entry.words, 0, entry.duration_ms)
            .1
            .into_iter()
            .map(|w| Word {
                t0: w.t0,
                t1: w.t1,
                text: w.text,
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shot(id: u64, file: &str, size: [u32; 2]) -> CaptureEntry {
        CaptureEntry {
            id,
            at_ms: id * 1_000,
            kind: CaptureKind::Shot,
            file: PathBuf::from(file),
            size,
            duration_ms: 0,
            words: String::new(),
            timed: Vec::new(),
        }
    }

    fn recording(id: u64, file: &str, duration_ms: u64) -> CaptureEntry {
        CaptureEntry {
            id,
            at_ms: id * 1_000,
            kind: CaptureKind::Recording,
            file: PathBuf::from(file),
            size: [1920, 1080],
            duration_ms,
            words: String::new(),
            timed: Vec::new(),
        }
    }

    #[test]
    fn format_title_strips_hex_prefixes_and_preserves_custom_names() {
        let s = shot(
            1,
            "/tmp/Hex Screenshot 2026-12-21 at 14.51.09.png",
            [1440, 900],
        );
        assert_eq!(format_title(&s), "2026-12-21 at 14.51.09");

        let r = recording(2, "/tmp/Hex Recording 2026-12-21 at 14.55.00.mp4", 18_000);
        assert_eq!(format_title(&r), "2026-12-21 at 14.55.00");

        let custom = shot(3, "/tmp/Quarterly Dashboard.png", [800, 600]);
        assert_eq!(format_title(&custom), "Quarterly Dashboard");

        let bare_prefix = shot(4, "/tmp/Hex Screenshot.png", [800, 600]);
        assert_eq!(format_title(&bare_prefix), "Hex Screenshot");

        let empty = shot(5, "", [800, 600]);
        assert_eq!(format_title(&empty), "Screenshot");
    }

    #[test]
    fn format_meta_renders_dimensions_or_duration_and_format() {
        let png = shot(
            1,
            "/tmp/Hex Screenshot 2026-12-21 at 14.51.09.png",
            [1440, 900],
        );
        assert_eq!(format_meta(&png), "1440×900 · PNG");

        let jpg = shot(
            2,
            "/tmp/Hex Screenshot 2026-12-21 at 14.51.09.jpg",
            [2560, 1440],
        );
        assert_eq!(format_meta(&jpg), "2560×1440 · JPG");

        let jpeg = shot(3, "/tmp/photo.jpeg", [1200, 800]);
        assert_eq!(format_meta(&jpeg), "1200×800 · JPG");

        let unknown_size = shot(4, "/tmp/no-dims.png", [0, 0]);
        assert_eq!(format_meta(&unknown_size), "PNG");

        let rec = recording(5, "/tmp/Hex Recording 2026-12-21 at 14.55.00.mp4", 18_000);
        assert_eq!(format_meta(&rec), "00:18 · MP4");

        let long_rec = recording(6, "/tmp/demo.mov", 125_000);
        assert_eq!(format_meta(&long_rec), "02:05 · MOV");
    }

    #[test]
    fn select_recent_filters_by_lab_flags_and_caps_at_three() {
        let entries = vec![
            shot(5, "/tmp/5.png", [100, 100]),
            recording(4, "/tmp/4.mp4", 5_000),
            shot(3, "/tmp/3.png", [100, 100]),
            recording(2, "/tmp/2.mp4", 10_000),
            shot(1, "/tmp/1.png", [100, 100]),
        ];

        assert!(select_recent(entries.clone(), false, false).is_empty());

        let both = select_recent(entries.clone(), true, true);
        let both_ids: Vec<u64> = both.iter().map(|e| e.id).collect();
        assert_eq!(both_ids, vec![5, 4, 3]);

        let shots_only = select_recent(entries.clone(), true, false);
        let shot_ids: Vec<u64> = shots_only.iter().map(|e| e.id).collect();
        assert_eq!(shot_ids, vec![5, 3, 1]);

        let recs_only = select_recent(entries, false, true);
        let rec_ids: Vec<u64> = recs_only.iter().map(|e| e.id).collect();
        assert_eq!(rec_ids, vec![4, 2]);
    }

    #[test]
    fn cache_invalidates_when_a_shown_file_disappears_or_labels_change() {
        let folder = std::env::temp_dir().join(format!("hex-recent-cache-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let file = folder.join("shot.png");
        std::fs::write(&file, b"x").unwrap();
        let cache = CapturesCache {
            revision: 1,
            shots_on: true,
            rec_on: false,
            history_on: false,
            copy_label: "Copy".into(),
            pin_label: "Pin to screen".into(),
            paths: vec![file.clone()],
        };
        assert!(cache.matches(1, true, false, false, "Copy", "Pin to screen"));
        assert!(!cache.matches(2, true, false, false, "Copy", "Pin to screen"));
        assert!(!cache.matches(1, true, false, false, "Copier", "Pin to screen"));
        assert!(!cache.matches(1, true, false, false, "Copy", "Épingler"));
        std::fs::remove_file(&file).unwrap();
        assert!(!cache.matches(1, true, false, false, "Copy", "Pin to screen"));
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn aspect_fill_crop_centers_on_dominant_axis() {
        assert_eq!(
            aspect_fill_crop((240.0, 120.0), (36.0, 24.0)),
            (30.0, 0.0, 180.0, 120.0)
        );
        assert_eq!(
            aspect_fill_crop((120.0, 240.0), (36.0, 24.0)),
            (0.0, 80.0, 120.0, 80.0)
        );
        assert_eq!(
            aspect_fill_crop((0.0, 100.0), (36.0, 24.0)),
            (0.0, 0.0, 0.0, 0.0)
        );
    }
}
