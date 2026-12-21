//! Recording options are snapshot values. Only page navigation lives in the view.

use super::contract::{
    HudAction, HudCameraFrame, HudOption, HudOptions, HudSnapshot, HudVisibility,
};
use crate::app_settings::{MaxResolution, RecordingCodec, RecordingQuality};
use crate::desktop::i18n::tr;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Page {
    Size,
    Rate,
    Codec,
    Quality,
    CameraFrame,
}

impl Page {
    pub(super) const ALL: [Self; 5] = [
        Self::Size,
        Self::Rate,
        Self::Codec,
        Self::Quality,
        Self::CameraFrame,
    ];

    pub(super) fn title(self) -> &'static str {
        match self {
            Self::Size => tr("Maximum size"),
            Self::Rate => tr("Frame rate"),
            Self::Codec => tr("Video codec"),
            Self::Quality => tr("Quality"),
            Self::CameraFrame => tr("Camera frame"),
        }
    }

    pub(super) fn hint(self) -> &'static str {
        match self {
            Self::Size => {
                tr("The recording keeps its aspect ratio. Original applies no size limit.")
            }
            Self::Rate => tr("60 fps keeps motion smooth. 30 fps produces smaller files."),
            Self::Codec => {
                tr("H.264 works with more players. HEVC saves space and supports up to 5K.")
            }
            Self::Quality => tr("Higher quality keeps small text sharper and increases file size."),
            Self::CameraFrame => {
                tr("Applies to the camera overlay. Its size adapts to the selected area.")
            }
        }
    }

    pub(super) fn choices(self) -> Vec<HudOption> {
        match self {
            Self::Size => MaxResolution::ALL.map(HudOption::MaxResolution).into(),
            Self::Rate => [60, 30].map(HudOption::Fps).into(),
            Self::Codec => RecordingCodec::ALL.map(HudOption::Codec).into(),
            Self::Quality => RecordingQuality::ALL.map(HudOption::Quality).into(),
            Self::CameraFrame => HudCameraFrame::ALL.map(HudOption::CameraFrame).into(),
        }
    }

    pub(super) fn current(self, s: &HudSnapshot) -> HudOption {
        match self {
            Self::Size => HudOption::MaxResolution(s.options.max_resolution),
            Self::Rate => HudOption::Fps(s.options.fps),
            Self::Codec => HudOption::Codec(s.options.codec),
            Self::Quality => HudOption::Quality(s.options.quality),
            Self::CameraFrame => HudOption::CameraFrame(s.camera_frame),
        }
    }
}

pub(super) fn label(option: HudOption) -> &'static str {
    match option {
        HudOption::MaxResolution(MaxResolution::Original) => tr("Original"),
        HudOption::MaxResolution(size) => size.name(),
        HudOption::Fps(60) => tr("60 fps"),
        HudOption::Fps(_) => tr("30 fps"),
        HudOption::Codec(codec) => codec.name(),
        HudOption::Quality(quality) => tr(quality.name()),
        HudOption::CameraFrame(frame) => tr(frame.name()),
        HudOption::OneX(_) => unreachable!("the resolution toggle has no subpage"),
    }
}

/// Send together so the host can persist once and reconcile preview once.
/// Restoring defaults keeps tiles visible and turns per-take effects off.
pub(super) fn defaults() -> Vec<HudAction> {
    let video = HudOptions::default();
    let tiles = HudVisibility::default();
    vec![
        HudAction::Option(HudOption::OneX(video.scale_to_1x)),
        HudAction::Option(HudOption::MaxResolution(video.max_resolution)),
        HudAction::Option(HudOption::Fps(video.fps)),
        HudAction::Option(HudOption::Codec(video.codec)),
        HudAction::Option(HudOption::Quality(video.quality)),
        HudAction::Option(HudOption::CameraFrame(HudCameraFrame::default())),
        HudAction::ShowClicks(tiles.show_clicks),
        HudAction::ShowShortcuts(tiles.show_shortcuts),
        HudAction::ClickHighlights(false),
        HudAction::Keystrokes(false),
    ]
}
