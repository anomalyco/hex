//! Presentation and display changes for the display-sized cards overlay.
use super::*;
/// The cards' overlay, as the screenshot thread holds it.
#[derive(Clone)]
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) struct Thumbnail {
    overlay: OverlayHandle<Cards>,
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
impl Thumbnail {
    /// Adds the overlay, hidden, made the first time it shows.
    pub(crate) fn install<S: 'static>(app: &mut rune::App<S>) -> Self {
        let spec = OverlaySpec::new("Hex screenshot", NOMINAL, card::view)
            .interactive(true)
            .options(rune::OverlayOptions {
                display: rune::DisplayTarget::UnderPointer,
                exclude_from_capture: !crate::capture_host::own_windows_recorded(),
                input: rune::OverlayInput::Regions,
                placement: Some(OverlayPlacement::FullScreen),
                keys: KeyPolicy::OnDemand,
                ..Default::default()
            })
            .frame_latency(1)
            .release_gpu_when_hidden()
            .poll(poll)
            .on_created(|created| {
                #[cfg(target_os = "macos")]
                trash_drop::attach(created.window_number);
                #[cfg(not(target_os = "macos"))]
                let _ = created;
            });
        let overlay = app.overlay(spec, Cards::default());
        let handle = overlay.clone();
        overlay.update(move |s, _| {
            #[cfg(target_os = "macos")]
            {
                s.observer = Some(DisplayObserver::new(handle.clone()));
            }
            s.overlay = Some(handle);
        });
        let _ = CARDS.set(overlay.clone());
        Self { overlay }
    }

    /// Shows the shot `taken` nearest the corner of its display, above any
    /// before it, flying in from where it was taken. Safe from any thread;
    /// waits for the decode.
    pub(crate) fn show(&self, taken: Taken) {
        self.present(taken, None, None, false);
    }

    /// Shows the recording `taken`, from its first frame, as [`Self::show`]
    /// does a shot. Nothing talks over it: it already has its words.
    pub(crate) fn show_recording(&self, taken: Taken, recording: Recording) {
        self.present(taken, Some(recording), None, false);
    }

    /// Brings back the card closed last, nearest the corner of the display
    /// the cards were last on. Safe from any thread.
    pub(crate) fn restore(&self) {
        let handle = self.overlay.clone();
        self.overlay.update(move |s, tx| {
            s.position(s.display_id, s.screen);
            if s.restore() {
                if s.reduced.get() || system_reduced_motion() {
                    s.land();
                }
                handle.show();
                tx.animated();
                tx.wake_after(Duration::ZERO);
            }
        });
    }

    /// What `key` does to the card under the pointer, if any. Safe from
    /// any thread.
    pub(crate) fn key(&self, key: CardKey) {
        self.overlay.update(move |s, tx| {
            if s.deletion.is_some() {
                if key == CardKey::Close {
                    s.cancel_delete(tx);
                }
                return;
            }
            if let Some(id) = s.hovered.or(s.focused) {
                s.act(id, key, tx);
            }
        });
    }

    /// The shutter: a flash over `rect` of the display `display_id` (`screen`
    /// points large), just shot. Skipped under Reduce Motion so an empty
    /// overlay window is never shown. Safe from any thread.
    pub(crate) fn flash(&self, display_id: Option<u32>, screen: (f32, f32), rect: [f32; 4]) {
        let handle = self.overlay.clone();
        self.overlay.update(move |s, tx| {
            if s.reduced.get() || system_reduced_motion() {
                return;
            }
            s.leaving = None;
            s.position(display_id, screen);
            s.flash = Some(shutter::Flash::over(rect, screen));
            handle.show();
            tx.animated();
            tx.wake_after(Duration::ZERO);
        });
    }

    /// Dismisses an in-flight shutter flash when encoding or saving its shot
    /// fails, hiding the overlay immediately if no cards are showing.
    pub(crate) fn cancel_flash(&self) {
        let handle = self.overlay.clone();
        self.overlay.update(move |s, tx| {
            if s.flash.take().is_some() {
                if s.cards.is_empty() && !s.trash.swallowing() {
                    s.leaving = None;
                    handle.hide();
                } else {
                    tx.wake_after(Duration::ZERO);
                }
            }
        });
    }

    /// For Save off. The delivery guard's Drop releases this consumer.
    pub(crate) fn show_leased(&self, taken: Taken, recording: Option<Recording>, guard: Lease) {
        self.present(taken, recording, Some(guard), false);
    }

    /// A durable recording card whose guard only keeps private sources alive.
    /// Closing drops that guard, yet the durable movie card remains restorable.
    pub(crate) fn show_recording_with_sources(
        &self,
        taken: Taken,
        recording: Recording,
        guard: Lease,
    ) {
        self.present(taken, Some(recording), Some(guard), true);
    }

    fn present(
        &self,
        taken: Taken,
        recording: Option<Recording>,
        lease: Option<Lease>,
        restorable_lease: bool,
    ) {
        let Taken {
            path,
            width,
            height,
            rgba,
            sharp,
            full_size,
            scale,
            display_id,
            screen,
            capture,
        } = taken;
        let identity = files::Identity::read(&path);
        let images = rune::ImageCache::new(std::sync::Arc::new(|| {}));
        let image = images.rgba(width, height, rgba);
        let sharp = sharp.map(|(w, h, rgba)| images.rgba(w, h, rgba));
        if image.wait().is_err() {
            return;
        }
        let sharp = sharp.filter(|sharp| sharp.wait().is_ok());
        let handle = self.overlay.clone();
        self.overlay.update(move |s, tx| {
            s.position(display_id, screen);
            // A vanished source display has no matching capture coordinates.
            let capture = capture.filter(|_| display_id.is_none() || display_id == s.display_id);
            let shot = Shot {
                path,
                image,
                size: [width, height],
                full_size,
                scale: scale.max(1.0),
                recording,
            };
            let reduced = s.reduced.get() || system_reduced_motion();
            s.insert_with(shot, capture, sharp, identity, lease, restorable_lease);
            if reduced {
                s.land();
            }
            handle.show();
            tx.animated();
            tx.wake_after(Duration::ZERO);
        });
    }
}

pub(super) fn pin_display(overlay: &OverlayHandle<Cards>, display_id: Option<u32>) {
    #[cfg(target_os = "macos")]
    let target = display_id.map_or(rune::DisplayTarget::UnderPointer, |id| {
        rune::DisplayTarget::Native(rune::NativeDisplayId::MacOS(id))
    });
    #[cfg(not(target_os = "macos"))]
    let target = {
        let _ = display_id;
        rune::DisplayTarget::UnderPointer
    };
    overlay.set_display(target);
}

#[cfg(target_os = "macos")]
fn system_reduced_motion() -> bool {
    unsafe {
        use objc2::{class, msg_send};
        let workspace: *mut objc2::runtime::AnyObject =
            msg_send![class!(NSWorkspace), sharedWorkspace];
        let reduced: objc2::runtime::Bool =
            msg_send![workspace, accessibilityDisplayShouldReduceMotion];
        reduced.as_bool()
    }
}

#[cfg(not(target_os = "macos"))]
fn system_reduced_motion() -> bool {
    false
}

/// Settings reconciliation can move a visible stack without another capture.
#[cfg(target_os = "macos")]
#[allow(dead_code)]
pub(crate) fn reconcile_stack() {
    if let Some(handle) = CARDS.get() {
        handle.update(|s, tx| {
            s.sync_settings();
            if s.cards.is_empty() {
                return;
            }
            s.position(s.display_id, s.screen);
            tx.wake_after(Duration::ZERO);
        });
    }
}

#[cfg(target_os = "macos")]
pub(super) struct DisplayObserver(
    objc2::rc::Retained<objc2::runtime::ProtocolObject<dyn objc2::runtime::NSObjectProtocol>>,
);

#[cfg(target_os = "macos")]
impl DisplayObserver {
    fn new(handle: OverlayHandle<Cards>) -> Self {
        use objc2_app_kit::NSApplicationDidChangeScreenParametersNotification;
        use objc2_foundation::{NSNotification, NSNotificationCenter};
        let block = block2::RcBlock::new(move |_: std::ptr::NonNull<NSNotification>| {
            handle.update(|s, tx| {
                if s.cards.is_empty() && s.flash.is_none() {
                    return;
                }
                s.flash = None;
                s.position(s.display_id, s.screen);
                tx.wake_after(Duration::ZERO);
            });
        });
        // SAFETY: NotificationCenter copies the block; only the sendable
        // overlay handle crosses threads, and Rune calls update on main.
        Self(unsafe {
            NSNotificationCenter::defaultCenter().addObserverForName_object_queue_usingBlock(
                Some(NSApplicationDidChangeScreenParametersNotification),
                None,
                None,
                &block,
            )
        })
    }
}

#[cfg(target_os = "macos")]
impl Drop for DisplayObserver {
    fn drop(&mut self) {
        // SAFETY: this is the token from the same notification center.
        unsafe {
            objc2_foundation::NSNotificationCenter::defaultCenter().removeObserver(self.0.as_ref())
        };
    }
}
