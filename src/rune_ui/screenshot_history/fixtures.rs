//! Synthetic V9 gallery data. Only the opt-in renders need pixels.
use super::{CaptureKey, Command, Filter, Listing, Panel, SIZE, Shot};
use rune::{Image, ImageCache, Tx};
use std::path::PathBuf;
use std::sync::Arc;

#[derive(Clone, Copy)]
pub(super) enum Sample {
    Empty,
    One,
    Sparse,
    Everyday,
    Today,
    Burst,
    Busy,
    Full,
}

// Local day offset, seconds after midnight, recording length in seconds.
const EVERYDAY: [(usize, usize, u64); 20] = [
    (0, 56571, 0),
    (0, 56528, 8),
    (0, 56340, 0),
    (0, 47880, 6),
    (0, 47520, 0),
    (0, 41040, 0),
    (0, 40860, 0),
    (0, 40620, 5),
    (0, 32880, 0),
    (0, 32640, 0),
    (1, 63360, 0),
    (1, 63000, 5),
    (1, 51300, 0),
    (1, 51060, 7),
    (1, 33480, 0),
    (2, 58560, 0),
    (2, 48120, 0),
    (2, 48000, 9),
    (2, 36240, 0),
    (2, 35940, 0),
];

impl Sample {
    // Keep the source slots separate. The rail merges adjacent slots using
    // minute buckets, including the extra recording in Today's second slot.
    fn entries(self) -> Vec<(usize, usize, usize)> {
        let mut entries = Vec::new();
        match self {
            Self::Empty => {}
            Self::One => entries.push((0, EVERYDAY[0].1, 0)),
            Self::Sparse => {
                for (day, asset) in [(0, 0), (7, 13), (18, 8), (26, 16)] {
                    entries.push((day, EVERYDAY[asset].1, asset));
                }
            }
            Self::Everyday => {
                for (asset, &(day, sec, _)) in EVERYDAY.iter().enumerate() {
                    entries.push((day, sec, asset));
                }
            }
            Self::Busy => {
                for i in 0..120 {
                    let sec = match i % 30 {
                        n @ 0..17 => 56571 - n * 21,
                        n @ 17..25 => 43390 - (n - 17) * 64,
                        n => 32212 - (n - 25) * 70,
                    };
                    entries.push((i / 30, sec, (i * 7 + i / 20) % 20));
                }
            }
            Self::Today | Self::Burst | Self::Full => {
                let slots: &[usize] = match self {
                    Self::Today => &[8, 3, 1, 5, 2, 4, 1, 4, 3, 2, 2, 5, 3, 4, 1, 2, 4, 2],
                    Self::Burst => &[80],
                    _ => &[12, 3, 5, 14, 1, 7, 8],
                };
                let stills = [0, 2, 4, 5, 6, 8, 9, 10, 12, 14, 15, 16, 18, 19];
                let full = matches!(self, Self::Full);
                let today = matches!(self, Self::Today);
                for day in 0..if full { 10 } else { 1 } {
                    for (g, &size) in slots.iter().enumerate() {
                        let start = 71280 - g * if today { 2130 } else { 4750 };
                        let recording = today && g == 1;
                        for n in 0..size + usize::from(recording) {
                            let i = entries.len();
                            let asset = if recording && n == 1 {
                                1
                            } else if full {
                                (i * 7 + day) % 20
                            } else {
                                stills[(i * 3 + g) % stills.len()]
                            };
                            entries.push((day, start - n * (550 / size), asset));
                        }
                    }
                }
            }
        }
        entries
    }

    pub(super) fn panel(self) -> Panel {
        let mut days = [0; 27];
        let mut rows = Vec::new();
        for (day, sec, asset) in self.entries() {
            if days[day] == 0 {
                let date = if day < 18 {
                    format!("2026-11-{:02}", 18 - day)
                } else {
                    format!("2026-10-{:02}", 49 - day)
                };
                days[day] = crate::meeting::query::parse_time(&date, 0, false).unwrap();
            }
            let duration_ms = EVERYDAY[asset].2 * 1000;
            let id = rows.len() as u64 + 1;
            rows.push(Shot {
                key: if duration_ms == 0 {
                    CaptureKey::Screenshot(id)
                } else {
                    CaptureKey::Recording(id)
                },
                at_ms: days[day] + sec as u64 * 1000,
                original: PathBuf::new(),
                thumbnail: PathBuf::new(),
                duration_ms,
                has_audio: asset == 1,
                file: None,
            });
        }
        panel(rows)
    }
}

pub(super) fn stills(ids: &[u64]) -> Vec<Shot> {
    ids.iter()
        .map(|&id| Shot {
            key: CaptureKey::Screenshot(id),
            at_ms: 1_795_262_400_000 + id,
            original: PathBuf::new(),
            thumbnail: PathBuf::new(),
            duration_ms: 0,
            has_audio: false,
            file: None,
        })
        .collect()
}

pub(super) fn panel(rows: Vec<Shot>) -> Panel {
    let mut s = Panel {
        open: true,
        size: SIZE,
        ..Panel::default()
    };
    assert!(s.replace(0, Listing::Ready(rows)));
    s
}

#[derive(Clone, Copy)]
pub(super) enum State {
    Browse(Filter),
    Hover,
    Context,
    Confirm,
    Inspect(usize),
}

pub(super) fn render(sample: Sample, state: State, size: (f32, f32)) -> Panel {
    let mut s = sample.panel();
    s.size = size;
    let tx = &mut Tx::default();
    match state {
        State::Browse(filter) => s.set_filter(filter, tx),
        // Drive these with Rune input once the cards have been laid out.
        State::Hover | State::Context => {}
        State::Confirm => s.command(&s.rows[0].identity(), Command::Remove, tx),
        State::Inspect(at) => s.command(&s.rows[at].identity(), Command::Inspect, tx),
    }
    // Install only after selection and filtering, so no file decode is requested.
    // Share at most twenty distinct pixel buffers even in the 500-item fixture.
    let cache = ImageCache::new(Arc::new(|| {}));
    let entries = sample.entries();
    let asset = |key| {
        let (CaptureKey::Screenshot(id) | CaptureKey::Recording(id)) = key;
        entries[id as usize - 1].2
    };
    if s.inspecting {
        s.preview = Some(synthetic(&cache, asset(s.selected().unwrap().key), 8));
    } else {
        let mut images = vec![None; EVERYDAY.len()];
        for row in s.rows.iter() {
            let index = asset(row.key);
            let image = images[index].get_or_insert_with(|| synthetic(&cache, index, 3));
            s.thumbs.get_mut().push_back((row.key, image.clone()));
        }
    }
    // Leave the file decoder disconnected, including on any LRU miss.
    s
}

// Raster-only sample content. Alternate maps, a dark sequencer, charts and
// colour swatches; include portrait and widescreen captures to exercise Fit.
fn synthetic(cache: &ImageCache, index: usize, scale: u32) -> Image {
    let (width, height) = match index {
        16 => (64, 128),
        1 | 5 | 7 | 11 => (160, 90),
        _ => (160, 100),
    };
    let (w, h) = (width * scale, height * scale);
    let colors = [
        [42_u8, 96, 164],
        [33, 125, 105],
        [174, 84, 70],
        [95, 81, 153],
        [188, 127, 48],
    ];
    let [r, g, b] = colors[index % colors.len()];
    let mut rgba = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            let (u, v) = (x * 160 / w, y * 100 / h);
            let tint = ((u + v) / 5) as u8;
            let curve = 65 - u / 5 + (u + 7 * index as u32).abs_diff(87) % 24 / 2;
            let rgb = match (index % 4, u, v) {
                (0, _, _) if v.abs_diff(curve) < 2 => [210, 89, 45],
                (0, _, _) if u + v < 70 => [150, 208, 222],
                (0, _, _) if (u + 2 * v) % 29 < 2 => [245, 242, 213],
                (0, _, _) => [169 + tint, 194 + tint, 148 + tint],
                (1, 12..148, 18..80) if u == 92 => [252, 204, 104],
                (1, 12..148, 18..80) if v % 16 < 13 && (u + v / 16 * 8) % 41 < 36 => {
                    colors[(v as usize / 16 + index) % colors.len()]
                }
                (1, _, _) => [35, 36, 45],
                (2, 20..140, 22..78) => colors[((u - 20) / 24) as usize],
                (_, 16..144, 12..20) => [226, 230, 235],
                (_, 16..44, 20..88) => [236, 239, 242],
                (_, 51..82, 27..31) => [57, 65, 78],
                (_, 51..109, 34..36) => [194, 201, 209],
                (_, 51..133, 40..80) if v.abs_diff(curve) <= 1 => [r, g, b],
                (_, 51..133, 40..80) if v > curve => [215, 231, 240],
                (_, 16..144, 20..88) => [252, 252, 253],
                _ => [r + tint, g + tint, b + tint],
            };
            rgba.extend(rgb);
            rgba.push(255);
        }
    }
    let image = cache.rgba(w, h, rgba);
    assert_eq!(image.wait().unwrap(), [w, h]);
    image
}
