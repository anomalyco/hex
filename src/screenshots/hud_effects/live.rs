//! Bounded live-display feed for HUD recording effects.
//!
//! The Rune overlay draws the pointer itself; this feed supplies only the
//! sanitized pulses, labels, and ink strokes with their expiry so live display
//! and final compositing share one timeline.

use std::collections::VecDeque;

use super::model::{
    CLICK_PULSE_MS, ClickEvent, KEY_LABEL_MS, KeyEvent, LiveEffects, LiveStroke, StrokeEvent,
};

const LIVE_CLICKS: usize = 64;
const LIVE_KEYS: usize = 32;

#[derive(Default)]
pub(crate) struct LiveFeed {
    clicks: VecDeque<ClickEvent>,
    keys: VecDeque<KeyEvent>,
    strokes: Vec<LiveStroke>,
    active_shift: Option<LiveStroke>,
    active_draw: Option<LiveStroke>,
}

fn fresh(host_ns: u64, now_host_ns: u64, ttl_ms: u64) -> bool {
    let ttl_ns = ttl_ms.saturating_mul(1_000_000);
    now_host_ns.saturating_sub(host_ns) < ttl_ns
}

impl LiveFeed {
    pub(crate) fn clear(&mut self) {
        self.clicks.clear();
        self.keys.clear();
        self.strokes.clear();
        self.active_shift = None;
        self.active_draw = None;
    }

    pub(crate) fn push_click(&mut self, click: ClickEvent, now_host_ns: u64) {
        self.clicks
            .retain(|existing| fresh(existing.host_ns, now_host_ns, CLICK_PULSE_MS));
        if self.clicks.len() >= LIVE_CLICKS {
            self.clicks.pop_front();
        }
        self.clicks.push_back(click);
    }

    pub(crate) fn push_key(&mut self, key: KeyEvent, now_host_ns: u64) {
        self.keys
            .retain(|existing| fresh(existing.host_ns, now_host_ns, KEY_LABEL_MS));
        if self.keys.len() >= LIVE_KEYS {
            self.keys.pop_front();
        }
        self.keys.push_back(key);
    }

    pub(crate) fn push_stroke(&mut self, stroke: StrokeEvent, now_host_ns: u64) {
        self.strokes.retain(|existing| {
            existing.ttl_ms == 0 || fresh(existing.host_ns, now_host_ns, existing.ttl_ms)
        });
        self.strokes.push(LiveStroke {
            host_ns: stroke.host_ns,
            ttl_ms: stroke.ttl_ms,
            points: stroke.points,
            active: false,
        });
    }

    pub(crate) fn set_active(&mut self, shift: Option<LiveStroke>, draw: Option<LiveStroke>) {
        self.active_shift = shift;
        self.active_draw = draw;
    }

    pub(crate) fn snapshot(&self, now_host_ns: u64) -> LiveEffects {
        let mut strokes = Vec::new();
        if let Some(stroke) = &self.active_shift {
            strokes.push(stroke.clone());
        }
        if let Some(stroke) = &self.active_draw {
            strokes.push(stroke.clone());
        }
        strokes.extend(
            self.strokes
                .iter()
                .filter(|stroke| {
                    stroke.ttl_ms == 0 || fresh(stroke.host_ns, now_host_ns, stroke.ttl_ms)
                })
                .cloned(),
        );
        LiveEffects {
            clicks: self
                .clicks
                .iter()
                .copied()
                .filter(|click| fresh(click.host_ns, now_host_ns, CLICK_PULSE_MS))
                .collect(),
            keys: self
                .keys
                .iter()
                .filter(|key| fresh(key.host_ns, now_host_ns, KEY_LABEL_MS))
                .cloned()
                .collect(),
            strokes,
        }
    }
}
