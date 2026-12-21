//! Pure sanitized-effect state machine.
//!
//! Everything here is deterministic and clock-injected so tests can cover
//! privacy, clipping, stale timestamps, caps, ink timing, and live strokes
//! without devices or OS state. The event-tap hook sanitizes keys before
//! calling this; this core never sees raw key codes or typed text, only the
//! structured allowlisted key identity used to clear a held key on key-up.

use scrawl_capture::hud_fx::ShortcutKey;

use super::geometry::SelectionRect;
use super::keys::{ModifierBits, ShortcutLabel, pure_shift};
use super::model::*;

/// Pointer phase supplied by the Rune Draw overlay for persistent ink.
#[cfg(test)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum PointerPhase {
    Begin,
    Move,
    End,
    Cancel,
}

/// A sanitized input crossing the bounded tap-to-worker queue. Keys arrive
/// only after the synchronous policy has produced a structured
/// [`ShortcutLabel`]; no raw key code or event text is buffered.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum SanitizedInput {
    Click {
        host_ns: u64,
        x: f64,
        y: f64,
    },
    Key {
        host_ns: u64,
        chord: ShortcutLabel,
    },
    KeyUp {
        key: ShortcutKey,
    },
    Pointer {
        host_ns: u64,
        local: Option<[f64; 2]>,
        modifiers: ModifierBits,
    },
    Modifiers {
        host_ns: u64,
        modifiers: ModifierBits,
    },
    #[cfg(test)]
    DrawPointer {
        host_ns: u64,
        local: [f64; 2],
        phase: PointerPhase,
    },
    TapDisabled,
}

impl SanitizedInput {
    pub(crate) fn host_ns(self) -> Option<u64> {
        match self {
            Self::Click { host_ns, .. }
            | Self::Key { host_ns, .. }
            | Self::Pointer { host_ns, .. }
            | Self::Modifiers { host_ns, .. } => Some(host_ns),
            #[cfg(test)]
            Self::DrawPointer { host_ns, .. } => Some(host_ns),
            Self::KeyUp { .. } | Self::TapDisabled => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct RecorderConfig {
    pub(crate) session_id: u64,
    pub(crate) generation: u64,
    pub(crate) start_host_ns: u64,
    pub(crate) selection: SelectionRect,
    pub(crate) enabled: EffectMask,
    pub(crate) shift_held_at_start: bool,
}

struct StrokeBuilder {
    ttl_ms: u64,
    last_host_ns: u64,
    points: Vec<[f64; 2]>,
}

impl StrokeBuilder {
    fn new(ttl_ms: u64, host_ns: u64) -> Self {
        Self {
            ttl_ms,
            last_host_ns: host_ns,
            points: Vec::new(),
        }
    }

    fn span(&self) -> f64 {
        let Some(first) = self.points.first() else {
            return 0.0;
        };
        self.points.iter().fold(0.0_f64, |span, point| {
            let dx = point[0] - first[0];
            let dy = point[1] - first[1];
            span.max(dx.hypot(dy))
        })
    }
}

pub(crate) struct RecorderCore {
    config: RecorderConfig,
    enabled: EffectMask,
    enabled_any: EffectMask,
    stopped: bool,
    clicks: Vec<ClickEvent>,
    keys: Vec<KeyEvent>,
    strokes: Vec<StrokeEvent>,
    dropped: DroppedCounts,
    held_tokens: Vec<ShortcutKey>,
    total_points: usize,
    await_shift_release: bool,
    shift_live: Option<StrokeBuilder>,
    draw_live: Option<StrokeBuilder>,
    draw_mode: bool,
    draw_was_enabled: bool,
    #[cfg(test)]
    last_draw_host_ns: Option<u64>,
}

impl RecorderCore {
    pub(crate) fn new(config: RecorderConfig) -> Self {
        Self {
            config,
            enabled: config.enabled,
            enabled_any: config.enabled,
            stopped: false,
            clicks: Vec::new(),
            keys: Vec::new(),
            strokes: Vec::new(),
            dropped: DroppedCounts::default(),
            held_tokens: Vec::new(),
            total_points: 0,
            await_shift_release: config.shift_held_at_start,
            shift_live: None,
            draw_live: None,
            draw_mode: false,
            draw_was_enabled: false,
            #[cfg(test)]
            last_draw_host_ns: None,
        }
    }

    pub(crate) fn set_enabled(&mut self, mask: EffectMask) {
        self.enabled = mask;
        self.enabled_any.merge(mask);
        if !mask.drawing {
            if let Some(builder) = self.shift_live.take() {
                self.cancel_builder(builder);
            }
            if let Some(builder) = self.draw_live.take() {
                self.cancel_builder(builder);
            }
        }
        if !mask.keys {
            self.held_tokens.clear();
        }
    }

    pub(crate) fn set_draw(&mut self, on: bool, host_ns: u64) {
        if self.draw_mode == on {
            return;
        }
        if on {
            self.draw_mode = true;
            self.draw_was_enabled = true;
        } else {
            self.draw_mode = false;
            if let Some(builder) = self.draw_live.take() {
                self.finish_builder(builder, host_ns);
            }
        }
    }

    pub(crate) fn tap_disabled(&mut self) {
        if let Some(builder) = self.shift_live.take() {
            let at = builder.last_host_ns;
            self.finish_builder(builder, at);
        }
        if let Some(builder) = self.draw_live.take() {
            let at = builder.last_host_ns;
            self.finish_builder(builder, at);
        }
        self.held_tokens.clear();
        // Fail closed until Shift is observed released.
        self.await_shift_release = true;
    }

    pub(crate) fn ingest(&mut self, input: SanitizedInput, now_host_ns: u64) {
        if self.stopped {
            return;
        }
        if let SanitizedInput::TapDisabled = input {
            self.tap_disabled();
            return;
        }
        if let SanitizedInput::KeyUp { key } = input {
            self.held_tokens.retain(|held| *held != key);
            return;
        }
        let Some(host_ns) = input.host_ns() else {
            return;
        };
        #[cfg(test)]
        let accepted = if matches!(input, SanitizedInput::DrawPointer { .. }) {
            self.accept_overlay_time(host_ns, now_host_ns)
        } else {
            self.accept_time(host_ns, now_host_ns)
        };
        #[cfg(not(test))]
        let accepted = self.accept_time(host_ns, now_host_ns);
        if !accepted {
            return;
        }
        match input {
            SanitizedInput::Click { host_ns, x, y } => self.click(host_ns, x, y),
            SanitizedInput::Key { host_ns, chord } => self.key_down(host_ns, chord),
            SanitizedInput::Pointer {
                host_ns,
                local,
                modifiers,
            } => self.pointer(host_ns, local, modifiers),
            SanitizedInput::Modifiers { host_ns, modifiers } => {
                self.modifiers(host_ns, modifiers);
            }
            #[cfg(test)]
            SanitizedInput::DrawPointer {
                host_ns,
                local,
                phase,
            } => self.draw_pointer(host_ns, local, phase),
            SanitizedInput::KeyUp { .. } | SanitizedInput::TapDisabled => {}
        }
    }

    /// Accepts a finished Rune-overlay stroke in selection-local logical
    /// points (`Body::Stroke`). `host_ns` is preserved as the stroke's display
    /// start (persistent Draw uses its pointer-down time, so it may legitimately
    /// be older than the tap's short stale window); it still must fall inside
    /// the take and not be in the future.
    pub(crate) fn ingest_finished_stroke(
        &mut self,
        host_ns: u64,
        ttl_ms: u64,
        points: Vec<[f64; 2]>,
        now_host_ns: u64,
    ) {
        if self.stopped || !self.enabled.drawing {
            return;
        }
        if host_ns < self.config.start_host_ns
            || host_ns > now_host_ns.saturating_add(FUTURE_TOLERANCE_NS)
        {
            return;
        }
        let mut clipped = Vec::with_capacity(points.len().min(MAX_POINTS_PER_STROKE));
        for point in points {
            if let Some(point) = self.config.selection.clipped_point(point) {
                clipped.push(point);
            }
        }
        if clipped.is_empty() {
            return;
        }
        let clipped = Self::bound_points(clipped);
        if self.strokes.len() >= MAX_STROKES {
            self.dropped.strokes = self.dropped.strokes.saturating_add(1);
            return;
        }
        let remaining = MAX_TOTAL_STROKE_POINTS.saturating_sub(self.total_points);
        if remaining == 0 {
            self.dropped.points = self
                .dropped
                .points
                .saturating_add(u64::try_from(clipped.len()).unwrap_or(u64::MAX));
            return;
        }
        let mut clipped = clipped;
        if clipped.len() > remaining {
            let overflow = clipped.len() - remaining;
            self.dropped.points = self
                .dropped
                .points
                .saturating_add(u64::try_from(overflow).unwrap_or(u64::MAX));
            clipped.truncate(remaining);
        }
        self.total_points = self.total_points.saturating_add(clipped.len());
        self.draw_was_enabled = true;
        self.strokes.push(StrokeEvent {
            host_ns,
            ttl_ms,
            points: clipped,
        });
    }

    fn bound_points(points: Vec<[f64; 2]>) -> Vec<[f64; 2]> {
        if points.len() <= MAX_POINTS_PER_STROKE {
            return points;
        }
        let last = points.len() - 1;
        let denominator = MAX_POINTS_PER_STROKE - 1;
        (0..MAX_POINTS_PER_STROKE)
            .map(|index| points[index * last / denominator])
            .collect()
    }

    pub(crate) fn finish(&mut self, stop_host_ns: u64) -> EffectsData {
        let stop = stop_host_ns.max(self.config.start_host_ns);
        if !self.stopped {
            self.stopped = true;
            if let Some(builder) = self.shift_live.take() {
                self.finish_builder(builder, stop);
            }
            if let Some(builder) = self.draw_live.take() {
                self.finish_builder(builder, stop);
            }
            self.held_tokens.clear();
        }
        self.clicks.retain(|click| click.host_ns <= stop);
        self.keys.retain(|key| key.host_ns <= stop);
        self.strokes.retain(|stroke| stroke.host_ns <= stop);
        self.clicks.sort_by_key(|click| click.host_ns);
        self.keys.sort_by_key(|key| key.host_ns);
        self.strokes.sort_by_key(|stroke| stroke.host_ns);
        let captured = EffectMask {
            clicks: self.enabled_any.clicks,
            keys: self.enabled_any.keys,
            drawing: !self.strokes.is_empty() || self.draw_was_enabled,
        };
        EffectsData {
            version: EFFECTS_SCHEMA_VERSION,
            session_id: self.config.session_id,
            generation: self.config.generation,
            start_host_ns: self.config.start_host_ns,
            stop_host_ns: stop,
            target: self.config.selection,
            enabled: self.enabled_any,
            captured,
            dropped: self.dropped,
            clicks: std::mem::take(&mut self.clicks),
            keys: std::mem::take(&mut self.keys),
            strokes: std::mem::take(&mut self.strokes),
        }
    }

    pub(crate) fn click_count(&self) -> usize {
        self.clicks.len()
    }

    pub(crate) fn key_count(&self) -> usize {
        self.keys.len()
    }

    pub(crate) fn stroke_count(&self) -> usize {
        self.strokes.len()
    }

    pub(crate) fn clicks_since(&self, from: usize) -> &[ClickEvent] {
        &self.clicks[from.min(self.clicks.len())..]
    }

    pub(crate) fn keys_since(&self, from: usize) -> &[KeyEvent] {
        &self.keys[from.min(self.keys.len())..]
    }

    pub(crate) fn strokes_since(&self, from: usize) -> &[StrokeEvent] {
        &self.strokes[from.min(self.strokes.len())..]
    }

    pub(crate) fn active_live_strokes(&self) -> (Option<LiveStroke>, Option<LiveStroke>) {
        let live = |builder: &StrokeBuilder| LiveStroke {
            host_ns: builder.last_host_ns,
            ttl_ms: builder.ttl_ms,
            points: builder.points.clone(),
            active: true,
        };
        (
            self.shift_live.as_ref().map(live),
            self.draw_live.as_ref().map(live),
        )
    }

    fn accept_time(&self, host_ns: u64, now_host_ns: u64) -> bool {
        if host_ns < self.config.start_host_ns {
            return false;
        }
        if now_host_ns.saturating_sub(host_ns) > MAX_EVENT_AGE_NS {
            return false;
        }
        if host_ns > now_host_ns.saturating_add(FUTURE_TOLERANCE_NS) {
            return false;
        }
        true
    }

    /// Overlay Draw strokes arrive only when the pointer lifts and carry the
    /// pointer-down time on every point, so a long persistent gesture can
    /// legitimately be older than the tap's short stale window. It must still
    /// belong to this take and not be in the future.
    #[cfg(test)]
    fn accept_overlay_time(&self, host_ns: u64, now_host_ns: u64) -> bool {
        host_ns >= self.config.start_host_ns
            && host_ns <= now_host_ns.saturating_add(FUTURE_TOLERANCE_NS)
    }

    fn click(&mut self, host_ns: u64, x: f64, y: f64) {
        if !self.enabled.clicks {
            return;
        }
        let Some(point) = self.config.selection.clipped_point([x, y]) else {
            return;
        };
        if self.clicks.len() >= MAX_CLICKS {
            self.dropped.clicks = self.dropped.clicks.saturating_add(1);
            return;
        }
        self.clicks.push(ClickEvent {
            host_ns,
            x: point[0],
            y: point[1],
        });
    }

    fn key_down(&mut self, host_ns: u64, chord: ShortcutLabel) {
        if !self.enabled.keys || self.held_tokens.contains(&chord.key) {
            return;
        }
        if self.keys.len() >= MAX_KEYS {
            self.dropped.keys = self.dropped.keys.saturating_add(1);
            self.held_tokens.push(chord.key);
            return;
        }
        self.held_tokens.push(chord.key);
        self.keys.push(KeyEvent {
            shortcut: chord.to_shortcut(),
            host_ns,
        });
    }

    fn pointer(&mut self, host_ns: u64, local: Option<[f64; 2]>, modifiers: ModifierBits) {
        if !self.enabled.drawing {
            return;
        }
        let pure = pure_shift(
            modifiers.shift,
            modifiers.other_modifiers(),
            &mut self.await_shift_release,
        );
        if pure {
            let Some(point) = local.and_then(|point| self.config.selection.clipped_point(point))
            else {
                return;
            };
            let mut builder = self
                .shift_live
                .take()
                .unwrap_or_else(|| StrokeBuilder::new(SHIFT_INK_TTL_MS, host_ns));
            let first = builder.points.is_empty();
            Self::push_point(
                &mut builder,
                point,
                host_ns,
                first,
                &mut self.total_points,
                &mut self.dropped,
            );
            self.shift_live = Some(builder);
        } else if let Some(builder) = self.shift_live.take() {
            self.finish_builder(builder, host_ns);
        }
    }

    fn modifiers(&mut self, host_ns: u64, modifiers: ModifierBits) {
        if !self.enabled.drawing {
            return;
        }
        let pure = pure_shift(
            modifiers.shift,
            modifiers.other_modifiers(),
            &mut self.await_shift_release,
        );
        if !pure && let Some(builder) = self.shift_live.take() {
            self.finish_builder(builder, host_ns);
        }
    }

    #[cfg(test)]
    fn draw_pointer(&mut self, host_ns: u64, local: [f64; 2], phase: PointerPhase) {
        if !self.enabled.drawing || !self.draw_mode {
            return;
        }
        if self.last_draw_host_ns.is_some_and(|last| host_ns < last) {
            return;
        }
        let Some(point) = self.config.selection.clipped_point(local) else {
            return;
        };
        self.last_draw_host_ns = Some(host_ns);
        match phase {
            PointerPhase::Begin => {
                if let Some(previous) = self.draw_live.take() {
                    self.finish_builder(previous, host_ns);
                }
                self.draw_was_enabled = true;
                let mut builder = StrokeBuilder::new(0, host_ns);
                Self::push_point(
                    &mut builder,
                    point,
                    host_ns,
                    true,
                    &mut self.total_points,
                    &mut self.dropped,
                );
                self.draw_live = Some(builder);
            }
            PointerPhase::Move => {
                if let Some(mut builder) = self.draw_live.take() {
                    Self::push_point(
                        &mut builder,
                        point,
                        host_ns,
                        false,
                        &mut self.total_points,
                        &mut self.dropped,
                    );
                    self.draw_live = Some(builder);
                }
            }
            PointerPhase::End => {
                if let Some(mut builder) = self.draw_live.take() {
                    Self::push_point(
                        &mut builder,
                        point,
                        host_ns,
                        false,
                        &mut self.total_points,
                        &mut self.dropped,
                    );
                    self.finish_builder(builder, host_ns);
                }
            }
            PointerPhase::Cancel => {
                if let Some(builder) = self.draw_live.take() {
                    self.cancel_builder(builder);
                }
            }
        }
    }

    fn push_point(
        builder: &mut StrokeBuilder,
        point: [f64; 2],
        host_ns: u64,
        first_always: bool,
        total_points: &mut usize,
        dropped: &mut DroppedCounts,
    ) {
        builder.last_host_ns = builder.last_host_ns.max(host_ns);
        if !first_always && let Some(last) = builder.points.last() {
            let distance = (point[0] - last[0]).hypot(point[1] - last[1]);
            if distance < MIN_POINT_STEP_PT {
                return;
            }
        }
        if builder.points.len() >= MAX_POINTS_PER_STROKE || *total_points >= MAX_TOTAL_STROKE_POINTS
        {
            dropped.points = dropped.points.saturating_add(1);
            return;
        }
        builder.points.push(point);
        *total_points = (*total_points).saturating_add(1);
    }

    fn finish_builder(&mut self, mut builder: StrokeBuilder, host_ns: u64) {
        let valid = builder.points.len() >= 2 && builder.span() >= MIN_STROKE_SPAN_PT;
        if !valid {
            self.cancel_builder(builder);
            return;
        }
        if self.strokes.len() >= MAX_STROKES {
            self.dropped.strokes = self.dropped.strokes.saturating_add(1);
            self.cancel_builder(builder);
            return;
        }
        let finished_at = host_ns.max(builder.last_host_ns);
        let points = std::mem::take(&mut builder.points);
        self.strokes.push(StrokeEvent {
            host_ns: finished_at,
            ttl_ms: builder.ttl_ms,
            points,
        });
    }

    fn cancel_builder(&mut self, builder: StrokeBuilder) {
        self.total_points = self.total_points.saturating_sub(builder.points.len());
    }
}
