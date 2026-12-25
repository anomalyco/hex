//! The settings window owns Knobs. Only the resolved numbers cross into
//! the recording overlay, which reads them on its next layout pass.
use std::sync::RwLock;

use rune::tok::space;

use super::{Group, Knob, Knobs, METRICS, Ui};
use crate::labs::Feature;

const INSET: f32 = space::S3 / 2.0;

const fn padding(name: &'static str, default: f32) -> Knob {
    Knob::new(name, 0.0, space::S3, default).step(space::S1 / 2.0)
}

const EDGE: Knob = padding("Editor sides", INSET);
const HEADER: Knob = padding("Editor header padding", INSET);
const PLAYBACK: Knob = padding("Playback sides", INSET);
const TRANSPORT: Knob = padding("Playback vertical padding", space::S2);
const PRECISION: Knob =
    Knob::new("Precision to timeline", 0.0, METRICS.nav_h, METRICS.row_px).step(space::S2);
const WELL_X: Knob = padding("Timeline sides", INSET);
const WELL_Y: Knob = padding("Timeline vertical padding", space::S2);
const BORDER: Knob = Knob::choice("Timeline border", &["None", "0.5 pt", "1 pt"], 1);
const STROKE: Knob = Knob::choice("Timeline border color", &["Muted", "Base", "Strong"], 0);
const GRIP: Knob = Knob::choice("Trim handle height", &["16", "24", "32", "48", "64"], 4);
const FOOTER: Knob =
    Knob::new("Editor footer padding", 0.0, METRICS.row_px, space::S3).step(space::S1);

pub(super) const GROUP: Group = Group::new(
    "Recording editor",
    "knobs-recording-panel-only",
    &[
        EDGE, HEADER, PLAYBACK, TRANSPORT, PRECISION, WELL_X, WELL_Y, BORDER, STROKE, GRIP, FOOTER,
    ],
);

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tuning {
    pub edge: f32,
    pub header: f32,
    pub playback_delta: f32,
    pub transport: f32,
    pub precision: f32,
    pub well_x: f32,
    pub well_y: f32,
    pub border: f32,
    pub stroke: u8,
    pub grip: f32,
    pub footer: f32,
}

fn read(k: &Knobs) -> Option<Tuning> {
    if !GROUP
        .knobs
        .iter()
        .any(|knob| k.values.contains_key(knob.name))
    {
        return None;
    }
    let heights = [
        METRICS.row_px,
        space::S6,
        METRICS.nav_h,
        2.0 * space::S6,
        2.0 * METRICS.nav_h,
    ];
    Some(Tuning {
        edge: k.get(&EDGE),
        header: k.get(&HEADER),
        // The transport already reserves its default inset on both sides.
        playback_delta: k.get(&PLAYBACK) - PLAYBACK.default,
        transport: k.get(&TRANSPORT),
        precision: k.get(&PRECISION),
        well_x: k.get(&WELL_X),
        well_y: k.get(&WELL_Y),
        border: k.get(&BORDER) * 0.5,
        stroke: k.get(&STROKE) as u8,
        grip: heights[k.get(&GRIP) as usize],
        footer: k.get(&FOOTER),
    })
}

static CURRENT: RwLock<Option<Tuning>> = RwLock::new(None);

pub(super) fn enabled(ui: &Ui) -> bool {
    crate::dev_build::is_local_build()
        && Feature::Capture.on_this_os()
        && Feature::Capture.on(&ui.settings)
}

pub(super) fn publish(ui: &Ui) {
    let next = if enabled(ui) { read(&ui.knobs) } else { None };
    *CURRENT.write().unwrap_or_else(|e| e.into_inner()) = next;
}

pub fn current() -> Option<Tuning> {
    *CURRENT.read().unwrap_or_else(|e| e.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recording_knobs_require_the_capture_lab_in_each_layout() {
        let mut ui = Ui::fixture_base();
        for capture in [false, true] {
            ui.settings.labs.capture = capture;
            for v2 in [false, true] {
                let has_group = || {
                    super::super::groups(&ui, v2)
                        .iter()
                        .any(|group| group.name == GROUP.name)
                };
                assert_eq!(has_group(), capture);
            }
        }
        {
            let _stable = crate::dev_build::pretend_stable();
            ui.settings.labs.capture = true;
            for v2 in [false, true] {
                assert!(
                    !super::super::groups(&ui, v2)
                        .iter()
                        .any(|group| group.name == GROUP.name)
                );
            }
        }
    }

    #[test]
    fn recording_knobs_ignore_unrelated_edits_and_reset() {
        let mut k = Knobs::default();
        k.set(&padding("Other", 0.0), space::S2);
        assert_eq!(read(&k), None);
        k.set(&GRIP, 1.0);
        let tuned = read(&k).unwrap();
        assert_eq!(tuned.grip, space::S6);
        assert_eq!(tuned.playback_delta, 0.0);
        assert_eq!(tuned.border, 0.5);
        assert_eq!(tuned.precision, METRICS.row_px);
        k.reset_knob(&GRIP);
        assert_eq!(read(&k), None);
        k.values.clear();
        assert_eq!(read(&k), None);
    }
}
