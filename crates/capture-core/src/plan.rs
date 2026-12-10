//! What a recording captures, chosen entirely by the host.

use std::collections::HashSet;
use std::path::PathBuf;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::error::Error;

/// The manifest's name unless [`Names::manifest`] picks another. Every other file name comes
/// from [`Names`].
pub const MANIFEST_NAME: &str = "capture.json";

/// How long a [`Mic::Device`] usually warms up before recording starts.
pub const MIC_WARMUP: Duration = Duration::from_millis(1_500);

/// Everything one recording does.
pub struct Plan {
    /// Displays, windows and regions, each recorded to its own MP4. The first source owns audio.
    pub sources: Vec<SourcePlan>,
    pub cursor: CursorDrawing,
    pub audio: AudioPlan,
    /// Windows and apps to keep out of display sources. The core excludes nothing on its own.
    pub exclude: Exclusions,
    /// Frames per second for every source.
    pub fps: u32,
    /// The bundle directory. It must exist; the core writes only the named files and the manifest.
    pub dir: PathBuf,
    pub names: Names,
}

/// One thing to record.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(into = "SourceJson", from = "SourceJson")]
pub enum Source {
    /// A display by its `CGDirectDisplayID`.
    Display(u32),
    /// A window by its `CGWindowID`.
    Window(u32),
    /// Part of a display: `rect` is in the display's own points from its top-left corner (the
    /// stream's `sourceRect`). It is trimmed to the display.
    Region { display: u32, rect: Rect },
}

/// `{"kind": "display", "id": 1}`, `{"kind": "region", "display": 1, "rect": {...}}`.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "kind")]
enum SourceJson {
    Display { id: u32 },
    Window { id: u32 },
    Region { display: u32, rect: Rect },
}

impl From<Source> for SourceJson {
    fn from(source: Source) -> Self {
        match source {
            Source::Display(id) => Self::Display { id },
            Source::Window(id) => Self::Window { id },
            Source::Region { display, rect } => Self::Region { display, rect },
        }
    }
}

impl From<SourceJson> for Source {
    fn from(source: SourceJson) -> Self {
        match source {
            SourceJson::Display { id } => Self::Display(id),
            SourceJson::Window { id } => Self::Window(id),
            SourceJson::Region { display, rect } => Self::Region { display, rect },
        }
    }
}

/// A source, the size it records at, and how its video is encoded.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SourcePlan {
    pub source: Source,
    /// The longest side of the video in pixels, keeping the aspect. `None` records at the
    /// source's own pixels; a source is never scaled above them, nor above what its
    /// [`Encoder`] takes.
    pub long_edge: Option<u32>,
    pub encoder: Encoder,
    /// How much detail [`Encoder::H264`] and [`Encoder::Hevc`] keep, from 0 to 1; the system
    /// encoder ignores it.
    pub quality: f64,
}

/// [`SourcePlan::quality`] unless the host picks another: the knee measured on Retina text.
pub const HEVC_QUALITY: f64 = 0.7;

impl From<Source> for SourcePlan {
    fn from(source: Source) -> Self {
        Self {
            source,
            long_edge: None,
            encoder: Encoder::default(),
            quality: HEVC_QUALITY,
        }
    }
}

/// How a source's video is encoded.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Encoder {
    /// `ScreenCaptureKit`'s own recording output: H.264 at a rate the system picks, which keeps
    /// files small and starves fine text. A [`Mic::Device`] records into its movie.
    #[default]
    System,
    /// Hardware HEVC at a quality sized for crisp text, under a rate ceiling that grows with the
    /// picture: Rec. 709 tags, no B-frames, a keyframe at least every 2 s, frames only when the
    /// picture changes. At most 8192×4320 pixels (4320×8192 tall), the hardware encoder's limit;
    /// a larger source is scaled to fit.
    /// The movie holds video only: a plan with a [`Mic::Device`] is refused, and system audio
    /// goes only to [`Names::system_audio`].
    Hevc,
    /// Hardware H.264 High profile, which every browser, chat app and player shows in place:
    /// the same tags, keyframes and frame pacing as [`Encoder::Hevc`], and video only as it is.
    /// At most 4096 pixels a side and 4096×2304 in all (level 5.2, and the most the hardware
    /// encoder takes a side); a larger source is scaled to fit 3840×2160.
    H264,
}

/// The most [`Encoder::H264`] records at a source's own pixels: a side, and in all.
const H264_NATIVE: (f64, f64) = (4_096.0, 4_096.0 * 2_304.0);
/// What a larger source is scaled to fit: 4K UHD's side and pixels.
const H264_FIT: (f64, f64) = (3_840.0, 3_840.0 * 2_160.0);

impl Encoder {
    /// How much a `long`×`short` pixel frame shrinks to be one the encoder takes: 1 when it
    /// already is.
    fn fit(self, long: f64, short: f64) -> f64 {
        match self {
            Self::System => 1.0,
            Self::Hevc => (8_192.0 / long).min(4_320.0 / short).min(1.0),
            Self::H264 if long <= H264_NATIVE.0 && long * short <= H264_NATIVE.1 => 1.0,
            Self::H264 => (H264_FIT.0 / long)
                .min((H264_FIT.1 / (long * short)).sqrt())
                .min(1.0),
        }
    }

    /// The codec the core's own writer encodes with; none for the system's recording output.
    pub(crate) const fn codec(self) -> Option<crate::av_writer::ScreenCodec> {
        match self {
            Self::System => None,
            Self::Hevc => Some(crate::av_writer::ScreenCodec::Hevc),
            Self::H264 => Some(crate::av_writer::ScreenCodec::H264),
        }
    }
}

/// A rectangle in points.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl Rect {
    pub(crate) fn is_valid(self) -> bool {
        self.x.is_finite()
            && self.y.is_finite()
            && self.width.is_finite()
            && self.height.is_finite()
            && self.width > 0.0
            && self.height > 0.0
    }

    /// The part of `self` inside `bounds`, if any.
    pub(crate) fn intersection(self, bounds: Self) -> Option<Self> {
        let x = self.x.max(bounds.x);
        let y = self.y.max(bounds.y);
        let right = (self.x + self.width).min(bounds.x + bounds.width);
        let bottom = (self.y + self.height).min(bounds.y + bounds.height);
        let rect = Self {
            x,
            y,
            width: right - x,
            height: bottom - y,
        };
        rect.is_valid().then_some(rect)
    }
}

/// The encoded size of a source `points` large at `scale` pixels per point, with its long edge at
/// most `long_edge` pixels. Never above the source's own pixels or what `encoder` takes; both
/// sides even, as H.264 and HEVC want.
#[must_use]
pub(crate) fn output_size(
    points: (f64, f64),
    scale: f64,
    long_edge: Option<u32>,
    encoder: Encoder,
) -> Option<(u32, u32)> {
    let (width, height) = points;
    if !(width.is_finite() && height.is_finite() && width > 0.0 && height > 0.0) {
        return None;
    }
    let native = if scale.is_finite() && scale > 0.0 {
        scale
    } else {
        1.0
    };
    let scale = long_edge.map_or(native, |edge| {
        (f64::from(edge) / width.max(height)).min(native)
    });
    let scale = scale * encoder.fit(width.max(height) * scale, width.min(height) * scale);
    let side = |points: f64| {
        let pixels = (points * scale).round();
        if !pixels.is_finite() || pixels > f64::from(u32::MAX) {
            return None;
        }
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        Some(((pixels as u32) & !1).max(2))
    };
    Some((side(width)?, side(height)?))
}

/// Whether the cursor is drawn into the video.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CursorDrawing {
    /// Left out of the pixels.
    #[default]
    Hidden,
    /// Drawn into the pixels by `ScreenCaptureKit`.
    Baked,
}

#[derive(Clone, Debug, Default)]
pub struct AudioPlan {
    pub mic: Mic,
    /// The system's audio output, captured on the first source's stream.
    pub system: bool,
}

/// Where microphone audio comes from.
#[derive(Clone, Debug, Default)]
pub enum Mic {
    /// No microphone. `ScreenCaptureKit`'s microphone capture stays off.
    #[default]
    None,
    /// `ScreenCaptureKit` opens this Core Audio device (by unique ID) and records it as a track in
    /// the first source's MP4. The first source's recording starts `warmup` after its stream,
    /// usually [`MIC_WARMUP`], so the microphone is already delivering audio; `start` blocks for
    /// it.
    Device { id: String, warmup: Duration },
}

/// What display and region sources leave out. Window sources capture only their window, so
/// exclusions do not apply to them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Exclusions {
    /// Window IDs.
    pub windows: Vec<u32>,
    /// Process IDs of apps whose every window is left out.
    pub apps: Vec<i32>,
}

/// File names inside [`Plan::dir`], one per artifact the host wants.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Names {
    /// One MP4 per source, in source order.
    pub videos: Vec<String>,
    /// A separate AAC file of system audio.
    pub system_audio: Option<String>,
    /// The manifest, [`MANIFEST_NAME`] when unset. Hosts that share one directory between
    /// recordings name it per recording.
    pub manifest: Option<String>,
}

impl Names {
    /// The manifest's file name.
    #[must_use]
    pub fn manifest_name(&self) -> &str {
        self.manifest.as_deref().unwrap_or(MANIFEST_NAME)
    }

    pub(crate) fn validate(&self, sources: usize, plan_audio: &AudioPlan) -> Result<(), Error> {
        if self.videos.len() != sources {
            return Err(Error::InvalidNames(format!(
                "{} video names for {sources} sources",
                self.videos.len()
            )));
        }
        if self.system_audio.is_some() && !plan_audio.system {
            return Err(Error::InvalidNames(
                "a system audio file needs system audio in the plan".into(),
            ));
        }
        let manifest = self.manifest_name();
        if !is_plain_name(manifest) {
            return Err(Error::InvalidNames(format!(
                "{manifest:?} is not a plain file name"
            )));
        }
        let mut seen = HashSet::new();
        for name in self.all() {
            if !is_plain_name(name) {
                return Err(Error::InvalidNames(format!(
                    "{name:?} is not a plain file name"
                )));
            }
            if name == manifest {
                return Err(Error::InvalidNames(format!("{manifest} is the manifest")));
            }
            if !seen.insert(name) {
                return Err(Error::InvalidNames(format!("{name:?} is used twice")));
            }
        }
        Ok(())
    }

    pub(crate) fn all(&self) -> impl Iterator<Item = &str> {
        self.videos
            .iter()
            .map(String::as_str)
            .chain(self.system_audio.as_deref())
    }
}

fn is_plain_name(name: &str) -> bool {
    !name.is_empty()
        && name != "."
        && name != ".."
        && !name.contains(['/', '\\', '\0'])
        && !name.starts_with('.')
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(videos: &[&str]) -> Names {
        Names {
            videos: videos.iter().map(|name| (*name).to_owned()).collect(),
            ..Names::default()
        }
    }

    #[test]
    fn names_must_be_plain_distinct_and_one_per_source() {
        let audio = AudioPlan::default();
        assert!(names(&["recording.mp4"]).validate(1, &audio).is_ok());
        assert!(names(&["recording.mp4"]).validate(2, &audio).is_err());
        assert!(names(&["a.mp4", "a.mp4"]).validate(2, &audio).is_err());
        assert!(names(&["../a.mp4"]).validate(1, &audio).is_err());
        assert!(names(&[".hidden.mp4"]).validate(1, &audio).is_err());
        assert!(names(&[MANIFEST_NAME]).validate(1, &audio).is_err());
    }

    #[test]
    fn a_named_manifest_frees_capture_json_and_takes_its_place() {
        let audio = AudioPlan::default();
        let named = |videos: &[&str], manifest: &str| Names {
            manifest: Some(manifest.to_owned()),
            ..names(videos)
        };
        assert!(
            named(&[MANIFEST_NAME], "a.capture.json")
                .validate(1, &audio)
                .is_ok()
        );
        assert!(named(&["a.mp4"], "a.mp4").validate(1, &audio).is_err());
        assert!(named(&["a.mp4"], "../a.json").validate(1, &audio).is_err());
    }

    #[test]
    fn output_size_caps_the_long_edge_and_keeps_the_aspect() {
        let system = Encoder::System;
        assert_eq!(
            output_size((1_728.0, 1_117.0), 2.0, Some(2_560), system),
            Some((2_560, 1_654))
        );
        assert_eq!(
            output_size((1_728.0, 1_117.0), 2.0, None, system),
            Some((3_456, 2_234))
        );
        assert_eq!(
            output_size((1_920.0, 1_080.0), 1.0, Some(2_560), system),
            Some((1_920, 1_080))
        );
        assert_eq!(
            output_size((480.0, 320.0), 2.0, Some(1_280), system),
            Some((960, 640))
        );
        assert_eq!(
            output_size((600.0, 1_600.0), 2.0, Some(1_280), system),
            Some((480, 1_280))
        );
        assert_eq!(output_size((0.0, 100.0), 2.0, None, system), None);
        assert_eq!(output_size((f64::NAN, 100.0), 2.0, None, system), None);
    }

    #[test]
    fn hevc_records_native_pixels_up_to_the_hardware_limit() {
        let hevc = Encoder::Hevc;
        assert_eq!(
            output_size((2_545.0, 1_286.0), 2.0, None, hevc),
            Some((5_090, 2_572))
        );
        assert_eq!(
            output_size((3_008.0, 1_692.0), 2.0, None, hevc),
            Some((6_016, 3_384))
        );
        assert_eq!(
            output_size((6_016.0, 3_384.0), 2.0, None, hevc),
            Some((7_680, 4_320))
        );
        assert_eq!(
            output_size((2_400.0, 4_400.0), 2.0, None, hevc),
            Some((4_320, 7_920))
        );
        assert_eq!(
            output_size((3_008.0, 1_692.0), 2.0, None, Encoder::System),
            Some((6_016, 3_384))
        );
    }

    #[test]
    fn h264_records_native_retina_pixels_and_fits_a_larger_source_into_4k() {
        let h264 = Encoder::H264;
        // An area or a window up to 2048 points wide keeps every Retina pixel.
        assert_eq!(
            output_size((1_226.0, 663.0), 2.0, None, h264),
            Some((2_452, 1_326))
        );
        assert_eq!(
            output_size((2_048.0, 1_152.0), 2.0, None, h264),
            Some((4_096, 2_304))
        );
        assert_eq!(
            output_size((1_152.0, 2_048.0), 2.0, None, h264),
            Some((2_304, 4_096))
        );
        // A 5K or 6K display is past the hardware encoder's 4096: 4K UHD, as HEVC keeps 5K.
        assert_eq!(
            output_size((2_560.0, 1_440.0), 2.0, None, h264),
            Some((3_840, 2_160))
        );
        assert_eq!(
            output_size((3_008.0, 1_692.0), 2.0, None, h264),
            Some((3_840, 2_160))
        );
        assert_eq!(
            output_size((2_560.0, 1_440.0), 2.0, None, Encoder::Hevc),
            Some((5_120, 2_880))
        );
        // Within 4096 a side but more pixels than level 5.2 takes: 4K's pixels, its own shape.
        assert_eq!(
            output_size((2_048.0, 2_048.0), 2.0, None, h264),
            Some((2_880, 2_880))
        );
        // A long edge asked for still wins when it is smaller.
        assert_eq!(
            output_size((2_560.0, 1_440.0), 2.0, Some(1_920), h264),
            Some((1_920, 1_080))
        );
        assert_eq!(
            output_size((2_560.0, 1_440.0), 2.0, Some(2_560), h264),
            Some((2_560, 1_440))
        );
    }

    #[test]
    fn regions_are_trimmed_to_their_display() {
        let display = Rect {
            x: 0.0,
            y: 0.0,
            width: 1_728.0,
            height: 1_117.0,
        };
        let rect = Rect {
            x: -100.0,
            y: 100.0,
            width: 300.0,
            height: 200.0,
        };
        assert_eq!(
            rect.intersection(display),
            Some(Rect {
                x: 0.0,
                y: 100.0,
                width: 200.0,
                height: 200.0
            })
        );
        let outside = Rect {
            x: 2_000.0,
            y: 0.0,
            width: 10.0,
            height: 10.0,
        };
        assert_eq!(outside.intersection(display), None);
    }

    #[test]
    fn source_json_is_tagged_by_kind() {
        let display = serde_json::to_value(Source::Display(1)).unwrap();
        assert_eq!(display, serde_json::json!({ "kind": "display", "id": 1 }));
        let region = Source::Region {
            display: 2,
            rect: Rect {
                x: 10.0,
                y: 20.0,
                width: 300.0,
                height: 200.0,
            },
        };
        let json = serde_json::to_value(region).unwrap();
        assert_eq!(json["kind"], "region");
        assert_eq!(json["display"], 2);
        assert_eq!(json["rect"]["width"], 300.0);
        assert_eq!(serde_json::from_value::<Source>(json).unwrap(), region);
    }

    #[test]
    fn audio_files_need_the_audio_they_hold() {
        let mut system_file = names(&["recording.mp4"]);
        system_file.system_audio = Some("system.m4a".into());
        assert!(system_file.validate(1, &AudioPlan::default()).is_err());
        assert!(
            system_file
                .validate(
                    1,
                    &AudioPlan {
                        mic: Mic::None,
                        system: true,
                    }
                )
                .is_ok()
        );
    }
}
