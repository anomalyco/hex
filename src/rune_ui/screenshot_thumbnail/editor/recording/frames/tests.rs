use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::Arc;

use super::Frames;
use super::cache::{Cache, Key};
use super::plan::{
    bounded_strip_times, clamp_us, nearest_distinct, neighbor_grid, neighbor_times, refine_times,
};
use super::seconds_to_us;

#[test]
fn microsecond_conversion_rounds_and_rejects_invalid_seconds() {
    assert_eq!(seconds_to_us(0.0), Some(0));
    assert_eq!(seconds_to_us(0.5), Some(500_000));
    assert_eq!(seconds_to_us(0.000_001), Some(1));
    assert_eq!(seconds_to_us(-0.001), None);
    assert_eq!(seconds_to_us(f64::NAN), None);
    assert_eq!(seconds_to_us(f64::INFINITY), None);
}

#[test]
fn neighbor_grid_clamps_and_stays_ordered() {
    let step = 33_333;
    assert_eq!(
        neighbor_grid(0, step, 1_000_000),
        [0, 0, 0, 0, step, 2 * step, 3 * step]
    );
    let middle = neighbor_grid(500_000, step, 1_000_000);
    assert_eq!(middle[3], 500_000);
    assert!(middle.windows(2).all(|pair| pair[0] < pair[1]));
    let tail = neighbor_grid(999_999, step, 1_000_000);
    assert_eq!(tail[3], 999_999);
    assert_eq!(tail[6], 1_000_000);
    assert_eq!(
        neighbor_times(100_000, step, 1_000_000),
        [1, 33_334, 66_667, 133_333, 166_666, 199_999]
    );
    assert_eq!(clamp_us(2_000_000, 1_000_000), 1_000_000);
}

#[test]
fn vfr_actual_timestamps_pick_nearest_distinct_neighbors() {
    let center = 125_000;
    let points = [
        (125_000, 125_000),
        (92_000, 125_000),
        (0, 0),
        (400_000, 500_000),
        (600_000, 625_000),
        (900_000, 900_000),
        (1_000_000, 900_000),
    ];
    let (left, right) = nearest_distinct(center, &points);
    assert_eq!(left, vec![(0, 0)]);
    assert_eq!(
        right,
        vec![(400_000, 500_000), (600_000, 625_000), (900_000, 900_000)]
    );

    let (_, same_actual) = nearest_distinct(
        0,
        &[(100, 100), (90, 100), (300, 300), (200, 200), (400, 400)],
    );
    assert_eq!(
        same_actual,
        vec![(100, 100), (200, 200), (300, 300)],
        "duplicates collapse to the closest request and cap at three"
    );
}

#[test]
fn refinement_expands_from_actual_and_requested_edges() {
    let step = 100_000;
    let duration = 5_000_000;
    let center = 1_000_000;
    let points = [
        (800_000, center),
        (600_000, center),
        (400_000, center),
        (1_200_000, 1_300_000),
        (1_400_000, 1_300_000),
        (1_600_000, 1_300_000),
    ];
    let tried: BTreeSet<u64> = [
        400_000, 600_000, 800_000, 1_000_000, 1_200_000, 1_400_000, 1_600_000,
    ]
    .into_iter()
    .collect();
    assert!(nearest_distinct(center, &points).0.is_empty());
    let candidates = refine_times(center, step, duration, &points, &tried);
    assert!(candidates.contains(&300_000));
    assert!(candidates.contains(&200_000));
    assert!(candidates.contains(&0));
    assert!(candidates.contains(&1_500_000));
    assert!(candidates.contains(&1_700_000));
    assert!(!candidates.contains(&1_400_000));
    assert!(candidates.iter().all(|at| !tried.contains(at)));
    assert!(candidates.iter().all(|&at| at <= duration));
}

#[test]
fn strip_times_are_sorted_unique_clamped_and_bounded() {
    let times = bounded_strip_times(&[5_000_000, 100, 100, 0], 1_000_000, 24);
    assert_eq!(times, vec![0, 100, 1_000_000]);
    let many: Vec<u64> = (0..100).collect();
    let bounded = bounded_strip_times(&many, 1_000, 24);
    assert_eq!(bounded.len(), 24);
    assert_eq!(bounded.first(), Some(&0));
    assert_eq!(bounded.last(), Some(&99));
    assert!(bounded.windows(2).all(|pair| pair[0] < pair[1]));
    assert!(bounded_strip_times(&many, 1_000, 0).is_empty());
}

#[test]
fn cache_is_bounded_by_entries_and_bytes_with_lru_touch() {
    let mut cache = Cache::<u32>::new(2, 1000);
    let a = Key::new(1, 10);
    let b = Key::new(1, 20);
    let c = Key::new(1, 30);
    cache.insert(a, 1, 10);
    cache.insert(b, 2, 10);
    cache.touch(a);
    cache.insert(c, 3, 10);
    assert!(cache.lookup(b).is_none());
    assert_eq!(cache.lookup(a), Some(&1));
    assert_eq!(cache.lookup(c), Some(&3));
    assert_eq!(cache.len(), 2);

    cache.insert(a, 4, 40);
    assert_eq!(cache.len(), 2);
    assert_eq!(cache.bytes(), 50);
    assert_eq!(cache.lookup(a), Some(&4));

    let mut bytes = Cache::<u32>::new(8, 100);
    bytes.insert(a, 1, 60);
    bytes.insert(b, 2, 60);
    assert_eq!(bytes.len(), 1);
    assert_eq!(bytes.lookup(b), Some(&2));
    bytes.insert(c, 3, 500);
    assert_eq!(bytes.lookup(c), Some(&3));
    bytes.insert(Key::new(1, 40), 4, 500);
    assert_eq!(bytes.len(), 1);
}

#[test]
fn frames_exposes_microsecond_clock_and_defaults_without_decoding() {
    let waker: rune::Waker = Arc::new(|| {});
    let guard: Arc<dyn Send + Sync> = Arc::new(());
    let frames = Frames::new(
        PathBuf::from("/nonexistent/recording.mp4"),
        Some(guard),
        1_000_000,
        0,
        waker,
    );
    assert_eq!(
        frames.movie(),
        std::path::Path::new("/nonexistent/recording.mp4")
    );
    assert_eq!(frames.duration_us(), 1_000_000);
    assert_eq!(frames.frame_us(), super::DEFAULT_FRAME_US);
    assert!(frames.precision_frames().is_none());
    assert!(frames.hover_shot().is_none());
    assert!(frames.shot_at(0).is_none());
}
