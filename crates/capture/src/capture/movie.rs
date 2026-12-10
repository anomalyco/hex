//! How a screen capture's movie is recorded: compact for an Annotate
//! capture, or full quality at a size, frame rate, and codec.

/// How a screen capture's movie is recorded (macOS; elsewhere always compact).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum MovieQuality {
    #[default]
    Compact,
    Full(MovieSize),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MovieSize {
    pub one_x: bool,
    pub long_edge: Option<u32>,
    pub fps: u32,
    pub quality: u8,
    pub codec: MovieCodec,
    pub system_audio: bool,
}

/// What a full-quality movie is encoded as.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum MovieCodec {
    /// Plays in place everywhere a movie is dropped: browsers, chat apps, every player.
    #[default]
    H264,
    /// Smaller, and a 5K display's every pixel; fewer places play it.
    Hevc,
}

impl Default for MovieSize {
    fn default() -> Self {
        Self {
            one_x: false,
            long_edge: None,
            fps: 60,
            quality: 70,
            codec: MovieCodec::default(),
            system_audio: false,
        }
    }
}

impl MovieSize {
    pub fn long_edge_for(self, points: (f64, f64)) -> Option<u32> {
        let longest = points.0.max(points.1);
        let one_x =
            (self.one_x && longest.is_finite() && longest >= 1.0).then(|| longest.round() as u32);
        match (one_x, self.long_edge) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        }
    }
}
