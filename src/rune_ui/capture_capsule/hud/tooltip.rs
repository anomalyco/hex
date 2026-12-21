//! One owner per overlay. Keys are the Rune keys of the triggering controls.
use crate::rune_ui::controls::Paint;
use rune::{Align, El, Side, Tx, row, text};

const DELAY: f64 = 1.5;
const GAP: f32 = 8.0;
const RADIUS: f32 = 7.0;
const HEIGHT: f32 = 16.0 + 2.0 * 5.0;
pub(super) const CLEARANCE: f32 = HEIGHT + GAP;

#[derive(Default)]
pub(crate) struct Tooltip {
    owner: Option<&'static str>,
    label: String,
    due: Option<f64>,
    keyboard: bool,
}

impl Tooltip {
    /// SetupHost::tooltip can pass its anchor key and translated label here.
    /// The getter returns None during a drag or while a menu is open. Also
    /// call hide() when entering those states, before the next poll.
    pub(crate) fn bind<H: 'static>(
        button: El,
        key: &'static str,
        label: String,
        get: impl Fn(&mut H) -> Option<&mut Self> + Copy + 'static,
    ) -> El {
        let focus_label = label.clone();
        button
            .on_hover_change(move |host: &mut H, inside, tx| {
                if let Some(tip) = get(host) {
                    tip.hover(key, inside, tx);
                    if inside && tip.owner == Some(key) {
                        tip.label.clone_from(&label);
                    }
                }
            })
            .on_focus_change(move |host: &mut H, on, tx| {
                if let Some(tip) = get(host) {
                    tip.focus(key, on && tx.focus_visible());
                    if on && tip.owner == Some(key) {
                        tip.label.clone_from(&focus_label);
                    }
                }
            })
            .on_pressing_change(move |host: &mut H, down, _| {
                if down && let Some(tip) = get(host) {
                    tip.hide();
                }
            })
    }

    pub(crate) fn bound_view(&self, p: Paint) -> Option<El> {
        self.view(p, &self.label, None)
    }

    /// Call on press, drag start, menu open, or a change of surface.
    pub(crate) fn hide(&mut self) {
        *self = Self::default();
    }

    pub(crate) fn hover(&mut self, key: &'static str, inside: bool, tx: &mut Tx) {
        if self.keyboard {
            return;
        }
        if inside {
            let due = tx.clock() + DELAY;
            self.owner = Some(key);
            self.due = Some(due);
            tx.wake_at(due);
        } else if self.owner == Some(key) {
            self.hide();
        }
    }

    pub(crate) fn focus(&mut self, key: &'static str, visible: bool) {
        if visible {
            self.owner = Some(key);
            self.due = None;
            self.keyboard = true;
        } else if self.keyboard && self.owner == Some(key) {
            self.hide();
        }
    }

    /// Return true to invalidate the view when the delayed tooltip becomes visible.
    pub(crate) fn poll(&mut self, now: f64) -> bool {
        if self.due.is_some_and(|due| now >= due) {
            self.due = None;
            return true;
        }
        false
    }

    pub(crate) fn visible(&self) -> Option<&'static str> {
        self.owner.filter(|_| self.due.is_none())
    }

    /// Mount as a sibling of the panel, outside its rounded clip. Rune flips
    /// and clamps against the display, including after keyboard movement.
    pub(crate) fn view(&self, p: Paint, action: &str, visible_label: Option<&str>) -> Option<El> {
        let key = self.visible()?;
        if action.is_empty() || visible_label == Some(action) {
            return None;
        }
        Some(
            row()
                .key("hud-tooltip")
                .anchored_fit(key, Side::Top, Align::Center, GAP)
                .anchored_margin(4.0)
                .anchored_unscaled()
                .role("tooltip")
                .label(action)
                .radius(RADIUS)
                .fill(p.k.c.text_base)
                .center()
                .h(HEIGHT)
                .px(8.0)
                .child(
                    text(action)
                        .font(p.description())
                        .color(p.k.c.bg_base)
                        .a11y_hidden(),
                ),
        )
    }
}
