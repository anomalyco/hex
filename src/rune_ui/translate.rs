//! Focus-free result panel, sharing the card with the headless fixture.

mod view;
#[cfg(target_os = "macos")]
pub(crate) use live::*;

pub(super) fn preview(ui: &super::Ui, p: super::controls::Paint) -> Option<rune::El> {
    ui.translation_preview.as_ref().map(|result| {
        view::scene(result, super::glass::paint(p.k.dark, 1.0 / p.hair)).absolute(0.0, 0.0)
    })
}

#[cfg(target_os = "macos")]
mod live {
    use super::view;
    use crate::rune_ui::glass;
    use crate::translate;
    use crate::translate::ResultView;
    use rune::{
        Cx, DisplayTarget, El, KeyPolicy, OverlayHandle, OverlayInput, OverlayLevel,
        OverlayOptions, OverlayPlacement, OverlaySpec, Tx,
    };
    use std::sync::OnceLock;
    use std::time::{Duration, Instant};

    #[derive(Default)]
    struct Panel {
        result: Option<ResultView>,
        copied_until: Option<Instant>,
    }

    static PANEL: OnceLock<OverlayHandle<Panel>> = OnceLock::new();

    pub(crate) fn install<S: 'static>(app: &mut rune::App<S>) {
        if !translate::available() {
            return;
        }
        let size = (view::CARD_W, view::CARD_MAX_H);
        let spec = OverlaySpec::new("Hex Translate", size, panel)
            .options(OverlayOptions {
                placement: Some(OverlayPlacement::FullScreen),
                input: OverlayInput::Regions,
                keys: KeyPolicy::None,
                display: DisplayTarget::UnderPointer,
                level: OverlayLevel::AboveOverlays,
                #[cfg(hex_capture)]
                exclude_from_capture: !crate::capture_host::own_windows_recorded(),
                #[cfg(not(hex_capture))]
                exclude_from_capture: true,
                ..Default::default()
            })
            .release_gpu_when_hidden()
            .poll(|panel: &mut Panel, _, tx| {
                let Some(until) = panel.copied_until else {
                    return false;
                };
                if let Some(remaining) = until.checked_duration_since(Instant::now()) {
                    tx.wake_after(remaining);
                    return false;
                }
                panel.copied_until = None;
                true
            });
        let _ = PANEL.set(app.overlay(spec, Panel::default()));
    }

    #[cfg(hex_capture)]
    pub(crate) fn show_in_recordings(shown: bool) {
        if let Some(panel) = PANEL.get() {
            panel.set_exclude_from_capture(!shown);
        }
    }

    pub(crate) fn refresh() {
        let Some(overlay) = PANEL.get() else { return };
        let handle = overlay.clone();
        overlay.update(move |panel, tx| {
            // Read at display time: an older queued update must never reopen
            // the panel after Escape or a new recording.
            let was_open = panel.result.is_some();
            panel.result = translate::snapshot();
            tx.instant();
            if panel.result.is_none() {
                panel.copied_until = None;
                handle.hide();
            } else if !was_open {
                handle.fade_in(Duration::from_millis(120));
            }
        });
    }

    fn panel(s: &Panel, cx: &mut Cx<Panel>) -> El {
        let Some(result) = &s.result else {
            return rune::col();
        };
        let shown = view::Shown {
            view: result,
            copied: s.copied_until.is_some(),
        };
        view::stage(
            &shown,
            glass::paint(cx.system_dark(), cx.env().scale),
            perform,
        )
    }

    fn perform(panel: &mut Panel, act: view::Act, tx: &mut Tx) {
        match act {
            view::Act::Dismiss => translate::dismiss(),
            view::Act::ToggleSpeech => translate::toggle_speech(),
            view::Act::Copy => {
                let Some(result) = &panel.result else { return };
                if !result.translation.is_empty() {
                    tx.copy(result.translation.clone());
                    let duration = Duration::from_secs(2);
                    panel.copied_until = Some(Instant::now() + duration);
                    tx.wake_after(duration);
                }
            }
        }
    }
}
