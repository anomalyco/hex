//! Versioned, self-contained `effects.json` contract for the recording compositor.
//!
//! Everything here is plain serde data: it compiles on every platform, holds no
//! paths, no UI types and no macOS-only APIs. Clean and camera video paths are
//! passed separately to [`crate::hud_fx::bake`]; the timeline only carries the
//! recording spec, resolved theme tokens, the clean source's host-clock start,
//! sanitized effect events on the Mach host clock, and camera timing.

use anyhow::{Result, bail};
use serde::{Deserialize, Serialize};

/// Current [`Timeline`] schema version.
pub const TIMELINE_VERSION: u32 = 1;

/// Default camera overlay top reserve, in points, from the v15 metric table.
pub const DEFAULT_CAMERA_TOP_PT: f64 = 48.0;

const fn default_camera_top_pt() -> f64 {
    DEFAULT_CAMERA_TOP_PT
}

/// Whole-clip visibility mask. Bits are frozen for the helper CLI:
/// camera = 1, drawing = 2, clicks = 4, shortcuts = 8.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Visibility {
    pub camera: bool,
    pub drawing: bool,
    pub clicks: bool,
    pub shortcuts: bool,
}

impl Visibility {
    /// Every effect hidden; compositing returns the clean picture untouched.
    pub const CLEAN: Self = Self {
        camera: false,
        drawing: false,
        clicks: false,
        shortcuts: false,
    };

    /// Every effect shown.
    pub const ALL: Self = Self {
        camera: true,
        drawing: true,
        clicks: true,
        shortcuts: true,
    };

    #[must_use]
    pub const fn new(camera: bool, drawing: bool, clicks: bool, shortcuts: bool) -> Self {
        Self {
            camera,
            drawing,
            clicks,
            shortcuts,
        }
    }

    #[must_use]
    pub const fn is_clean(self) -> bool {
        !(self.camera || self.drawing || self.clicks || self.shortcuts)
    }

    /// Helper mask bits: camera 1, drawing 2, clicks 4, shortcuts 8.
    #[must_use]
    pub const fn bits(self) -> u8 {
        (self.camera as u8)
            | ((self.drawing as u8) << 1)
            | ((self.clicks as u8) << 2)
            | ((self.shortcuts as u8) << 3)
    }

    /// Decodes the low four mask bits; upper bits are ignored.
    #[must_use]
    pub const fn from_bits(bits: u8) -> Self {
        Self {
            camera: bits & 1 != 0,
            drawing: bits & 2 != 0,
            clicks: bits & 4 != 0,
            shortcuts: bits & 8 != 0,
        }
    }
}

/// Video codec for the re-encoded video-only bake. Audio is always muxed by delivery.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Codec {
    #[serde(rename = "h264")]
    H264,
    #[serde(rename = "hevc")]
    Hevc,
}

/// Camera PiP frame shape.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum CameraFrame {
    #[default]
    #[serde(rename = "circle")]
    Circle,
    #[serde(rename = "square")]
    Square,
    #[serde(rename = "portrait")]
    Portrait,
}

/// One RGB theme token resolved by the HUD/editor from the native kit theme.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rgb {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

impl Rgb {
    #[must_use]
    pub const fn new(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b }
    }
}

/// Resolved theme tokens needed by the compositor; no UI/theme lookup happens in the helper.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Theme {
    /// `bg_base`: camera border and shortcut label text.
    pub base: Rgb,
    /// `text_base`: shortcut label pill background.
    pub ink: Rgb,
    /// `danger.fg`: click pulse and ink strokes.
    pub danger: Rgb,
    /// `layer_02`: camera mask layer fill.
    pub layer: Rgb,
}

/// Recording spec captured when the take started; the helper validates it against the clean movie.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TimelineSpec {
    /// Encoded clean-video pixel width.
    pub width: u32,
    /// Encoded clean-video pixel height.
    pub height: u32,
    /// Backing pixels per point (`2.0` on Retina); converts selection-local points to pixels.
    pub scale: f64,
    /// Recording frame rate; frames keep the clean movie's own (possibly VFR) timestamps.
    pub fps: u32,
    /// Output video codec for the bake.
    pub codec: Codec,
    /// Encoder quality 0..=1 (for example High = 0.7).
    pub quality: f64,
    /// Camera PiP shape.
    pub camera_frame: CameraFrame,
    /// Top reserve in points for the camera geometry formula; 48 unless the HUD policy passes 88.
    #[serde(default = "default_camera_top_pt")]
    pub camera_top_pt: f64,
}

/// One active camera interval on the Mach host clock, half-open `[start_ns, end_ns)`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CameraSpan {
    pub start_ns: u64,
    pub end_ns: u64,
}

/// Metadata for the separate `camera.mov`; no path is embedded in the timeline.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CameraTrack {
    /// Host-clock time of camera movie time zero (its PTS 0).
    pub start_ns: u64,
    /// Sorted, non-overlapping active host-clock spans `[start_ns, end_ns)`.
    pub spans: Vec<CameraSpan>,
}

/// A click at a selection-local point in points (top-left origin).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ClickEvent {
    pub x: f64,
    pub y: f64,
    pub host_ns: u64,
}

/// Kind of allowlisted shortcut identity.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ShortcutKind {
    #[serde(rename = "chord")]
    Chord,
    #[serde(rename = "special")]
    Special,
}

/// Strictly allowlisted physical key or bare special-key identities. No free-form text is allowed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ShortcutKey {
    #[serde(rename = "a")]
    A,
    #[serde(rename = "b")]
    B,
    #[serde(rename = "c")]
    C,
    #[serde(rename = "d")]
    D,
    #[serde(rename = "e")]
    E,
    #[serde(rename = "f")]
    F,
    #[serde(rename = "g")]
    G,
    #[serde(rename = "h")]
    H,
    #[serde(rename = "i")]
    I,
    #[serde(rename = "j")]
    J,
    #[serde(rename = "k")]
    K,
    #[serde(rename = "l")]
    L,
    #[serde(rename = "m")]
    M,
    #[serde(rename = "n")]
    N,
    #[serde(rename = "o")]
    O,
    #[serde(rename = "p")]
    P,
    #[serde(rename = "q")]
    Q,
    #[serde(rename = "r")]
    R,
    #[serde(rename = "s")]
    S,
    #[serde(rename = "t")]
    T,
    #[serde(rename = "u")]
    U,
    #[serde(rename = "v")]
    V,
    #[serde(rename = "w")]
    W,
    #[serde(rename = "x")]
    X,
    #[serde(rename = "y")]
    Y,
    #[serde(rename = "z")]
    Z,
    #[serde(rename = "digit0")]
    Digit0,
    #[serde(rename = "digit1")]
    Digit1,
    #[serde(rename = "digit2")]
    Digit2,
    #[serde(rename = "digit3")]
    Digit3,
    #[serde(rename = "digit4")]
    Digit4,
    #[serde(rename = "digit5")]
    Digit5,
    #[serde(rename = "digit6")]
    Digit6,
    #[serde(rename = "digit7")]
    Digit7,
    #[serde(rename = "digit8")]
    Digit8,
    #[serde(rename = "digit9")]
    Digit9,
    #[serde(rename = "minus")]
    Minus,
    #[serde(rename = "equal")]
    Equal,
    #[serde(rename = "bracket_left")]
    BracketLeft,
    #[serde(rename = "bracket_right")]
    BracketRight,
    #[serde(rename = "backslash")]
    Backslash,
    #[serde(rename = "semicolon")]
    Semicolon,
    #[serde(rename = "quote")]
    Quote,
    #[serde(rename = "comma")]
    Comma,
    #[serde(rename = "period")]
    Period,
    #[serde(rename = "slash")]
    Slash,
    #[serde(rename = "grave")]
    Grave,
    #[serde(rename = "escape")]
    Escape,
    #[serde(rename = "tab")]
    Tab,
    #[serde(rename = "return")]
    Return,
    #[serde(rename = "keypad_enter")]
    KeypadEnter,
    #[serde(rename = "delete")]
    Delete,
    #[serde(rename = "forward_delete")]
    ForwardDelete,
    #[serde(rename = "up")]
    Up,
    #[serde(rename = "down")]
    Down,
    #[serde(rename = "left")]
    Left,
    #[serde(rename = "right")]
    Right,
    #[serde(rename = "home")]
    Home,
    #[serde(rename = "end")]
    End,
    #[serde(rename = "page_up")]
    PageUp,
    #[serde(rename = "page_down")]
    PageDown,
    #[serde(rename = "f1")]
    F1,
    #[serde(rename = "f2")]
    F2,
    #[serde(rename = "f3")]
    F3,
    #[serde(rename = "f4")]
    F4,
    #[serde(rename = "f5")]
    F5,
    #[serde(rename = "f6")]
    F6,
    #[serde(rename = "f7")]
    F7,
    #[serde(rename = "f8")]
    F8,
    #[serde(rename = "f9")]
    F9,
    #[serde(rename = "f10")]
    F10,
    #[serde(rename = "f11")]
    F11,
    #[serde(rename = "f12")]
    F12,
}

impl ShortcutKey {
    #[must_use]
    pub const fn is_physical(self) -> bool {
        matches!(
            self,
            Self::A
                | Self::B
                | Self::C
                | Self::D
                | Self::E
                | Self::F
                | Self::G
                | Self::H
                | Self::I
                | Self::J
                | Self::K
                | Self::L
                | Self::M
                | Self::N
                | Self::O
                | Self::P
                | Self::Q
                | Self::R
                | Self::S
                | Self::T
                | Self::U
                | Self::V
                | Self::W
                | Self::X
                | Self::Y
                | Self::Z
                | Self::Digit0
                | Self::Digit1
                | Self::Digit2
                | Self::Digit3
                | Self::Digit4
                | Self::Digit5
                | Self::Digit6
                | Self::Digit7
                | Self::Digit8
                | Self::Digit9
                | Self::Minus
                | Self::Equal
                | Self::BracketLeft
                | Self::BracketRight
                | Self::Backslash
                | Self::Semicolon
                | Self::Quote
                | Self::Comma
                | Self::Period
                | Self::Slash
                | Self::Grave
        )
    }

    #[must_use]
    pub const fn is_special(self) -> bool {
        !self.is_physical()
    }

    /// Canonical display label for this strict key identity.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::A => "A",
            Self::B => "B",
            Self::C => "C",
            Self::D => "D",
            Self::E => "E",
            Self::F => "F",
            Self::G => "G",
            Self::H => "H",
            Self::I => "I",
            Self::J => "J",
            Self::K => "K",
            Self::L => "L",
            Self::M => "M",
            Self::N => "N",
            Self::O => "O",
            Self::P => "P",
            Self::Q => "Q",
            Self::R => "R",
            Self::S => "S",
            Self::T => "T",
            Self::U => "U",
            Self::V => "V",
            Self::W => "W",
            Self::X => "X",
            Self::Y => "Y",
            Self::Z => "Z",
            Self::Digit0 => "0",
            Self::Digit1 => "1",
            Self::Digit2 => "2",
            Self::Digit3 => "3",
            Self::Digit4 => "4",
            Self::Digit5 => "5",
            Self::Digit6 => "6",
            Self::Digit7 => "7",
            Self::Digit8 => "8",
            Self::Digit9 => "9",
            Self::Minus => "-",
            Self::Equal => "=",
            Self::BracketLeft => "[",
            Self::BracketRight => "]",
            Self::Backslash => "\\",
            Self::Semicolon => ";",
            Self::Quote => "'",
            Self::Comma => ",",
            Self::Period => ".",
            Self::Slash => "/",
            Self::Grave => "`",
            Self::Escape => "Esc",
            Self::Tab => "⇥",
            Self::Return => "↩",
            Self::KeypadEnter => "↩",
            Self::Delete => "⌫",
            Self::ForwardDelete => "⌦",
            Self::Up => "↑",
            Self::Down => "↓",
            Self::Left => "←",
            Self::Right => "→",
            Self::Home => "Home",
            Self::End => "End",
            Self::PageUp => "PgUp",
            Self::PageDown => "PgDn",
            Self::F1 => "F1",
            Self::F2 => "F2",
            Self::F3 => "F3",
            Self::F4 => "F4",
            Self::F5 => "F5",
            Self::F6 => "F6",
            Self::F7 => "F7",
            Self::F8 => "F8",
            Self::F9 => "F9",
            Self::F10 => "F10",
            Self::F11 => "F11",
            Self::F12 => "F12",
        }
    }
}

/// A structured shortcut identity: either a Cmd/Ctrl-modified physical key or an
/// allowlisted special key (optionally modified). No arbitrary text field exists.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Shortcut {
    pub kind: ShortcutKind,
    pub key: ShortcutKey,
    #[serde(default)]
    pub command: bool,
    #[serde(default)]
    pub control: bool,
    #[serde(default)]
    pub shift: bool,
    #[serde(default)]
    pub option: bool,
}

impl Shortcut {
    #[must_use]
    pub const fn chord(
        key: ShortcutKey,
        command: bool,
        control: bool,
        shift: bool,
        option: bool,
    ) -> Self {
        Self {
            kind: ShortcutKind::Chord,
            key,
            command,
            control,
            shift,
            option,
        }
    }

    #[must_use]
    pub const fn special(key: ShortcutKey) -> Self {
        Self::special_with_modifiers(key, false, false, false, false)
    }

    #[must_use]
    pub const fn special_with_modifiers(
        key: ShortcutKey,
        command: bool,
        control: bool,
        shift: bool,
        option: bool,
    ) -> Self {
        Self {
            kind: ShortcutKind::Special,
            key,
            command,
            control,
            shift,
            option,
        }
    }

    /// Fails closed for chords without Cmd/Ctrl or chords using a special key; special keys may
    /// carry modifiers (Shift+Arrow, Cmd+Tab) because their identity is still allowlisted.
    pub fn validate(&self) -> Result<()> {
        match self.kind {
            ShortcutKind::Chord => {
                if !self.key.is_physical() {
                    bail!("hud_fx shortcut chord key is not a physical key");
                }
                if !(self.command || self.control) {
                    bail!("hud_fx shortcut chord needs Command or Control");
                }
            }
            ShortcutKind::Special => {
                if !self.key.is_special() {
                    bail!("hud_fx special shortcut key is not allowlisted");
                }
            }
        }
        Ok(())
    }

    /// Canonical label matching the Swift renderer and the static shortcut tokens
    /// (`⌃⌥⇧⌘` order, then the key label).
    #[must_use]
    pub fn label(&self) -> String {
        let mut label = String::new();
        if self.control {
            label.push('⌃');
        }
        if self.option {
            label.push('⌥');
        }
        if self.shift {
            label.push('⇧');
        }
        if self.command {
            label.push('⌘');
        }
        label.push_str(self.key.label());
        label
    }
}

/// A shortcut event on the host clock.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct KeyEvent {
    pub shortcut: Shortcut,
    pub host_ns: u64,
}

/// An ink stroke in selection-local points (top-left origin).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StrokeEvent {
    pub points: Vec<[f64; 2]>,
    pub host_ns: u64,
    /// `0` persists for the rest of the movie; positive values expire after that many milliseconds.
    pub ttl_ms: u64,
}

/// Sanitized effect events for one recording.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Effects {
    #[serde(default)]
    pub clicks: Vec<ClickEvent>,
    #[serde(default)]
    pub keys: Vec<KeyEvent>,
    #[serde(default)]
    pub strokes: Vec<StrokeEvent>,
}

/// The complete self-contained `effects.json`: versioned spec, theme tokens, clean start,
/// sanitized events and optional camera timing. Never contains file paths.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Timeline {
    pub version: u32,
    /// Mach host clock time of clean movie time zero (PTS 0).
    pub clean_start_ns: u64,
    pub spec: TimelineSpec,
    pub theme: Theme,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub camera: Option<CameraTrack>,
    pub effects: Effects,
}

impl Timeline {
    /// Validates schema invariants before writing or baking. Messages are static and never echo
    /// event payloads.
    pub fn validate(&self) -> Result<()> {
        if self.version != TIMELINE_VERSION {
            bail!("unsupported hud_fx timeline version");
        }
        if self.spec.width < 2
            || self.spec.height < 2
            || self.spec.width % 2 != 0
            || self.spec.height % 2 != 0
        {
            bail!("hud_fx spec size must be positive and even");
        }
        if !self.spec.scale.is_finite() || self.spec.scale <= 0.0 {
            bail!("hud_fx spec scale must be positive and finite");
        }
        if self.spec.fps == 0 {
            bail!("hud_fx spec fps must be positive");
        }
        if !self.spec.quality.is_finite() || !(0.0..=1.0).contains(&self.spec.quality) {
            bail!("hud_fx spec quality must be between 0 and 1");
        }
        if !self.spec.camera_top_pt.is_finite() || self.spec.camera_top_pt < 0.0 {
            bail!("hud_fx camera top must be finite and non-negative");
        }
        if let Some(camera) = &self.camera {
            let mut previous_end = None;
            for span in &camera.spans {
                if span.start_ns >= span.end_ns {
                    bail!("hud_fx camera span must be non-empty");
                }
                if span.start_ns < camera.start_ns {
                    bail!("hud_fx camera span starts before camera time zero");
                }
                if let Some(previous_end) = previous_end
                    && span.start_ns < previous_end
                {
                    bail!("hud_fx camera spans must be sorted and non-overlapping");
                }
                previous_end = Some(span.end_ns);
            }
        }
        for click in &self.effects.clicks {
            if !click.x.is_finite() || !click.y.is_finite() {
                bail!("hud_fx click coordinates must be finite");
            }
        }
        for key in &self.effects.keys {
            key.shortcut.validate()?;
        }
        for stroke in &self.effects.strokes {
            if stroke.points.is_empty() {
                bail!("hud_fx ink stroke needs at least one point");
            }
            for point in &stroke.points {
                if !point[0].is_finite() || !point[1].is_finite() {
                    bail!("hud_fx ink stroke points must be finite");
                }
            }
        }
        Ok(())
    }
}
