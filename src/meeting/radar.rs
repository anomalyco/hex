//! Labs › Meeting radar: mute call playback to your ears while Hex keeps
//! recording and transcribing, and watch remote (`MeetingSource::System`)
//! transcript turns in two stages (0 ms local word-boundary matching first,
//! plus an optional throttled Jev semantic check over `crate::net`) with a
//! 25-second cooldown per trigger.

use std::collections::HashMap;
use std::fs;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, Instant, SystemTime};

#[path = "radar/jev.rs"]
mod jev;
#[cfg(test)]
pub(crate) use jev::{jev_request_body, parse_jev_match};

use super::{MeetingManifest, MeetingSource, Speakers, TranscriptEntry};

/// Minimum wait before firing a fresh alert for the same watched term again.
pub const COOLDOWN: Duration = Duration::from_secs(25);
/// Minimum wait between optional Stage 2 Jev semantic checks.
pub const JEV_THROTTLE: Duration = Duration::from_secs(15);
/// Trailing remote words sent to Stage 2 Jev when Stage 1 did not match.
pub const JEV_TRAILING_WORDS: usize = 60;
/// Maximum character length kept for a single watched term.
const MAX_TERM_CHARS: usize = 120;
/// Maximum character length of the 1-2 line context snippet on an alert card.
const CONTEXT_MAX_CHARS: usize = 140;
/// How recent an existing transcript line must be when Radar attaches mid-call.
const INITIAL_ATTACH_WINDOW_MS: u64 = 15_000;

/// Whether the active recording mutes call playback to the user's ears right
/// now. Cleared whenever a recording starts, stops, finishes, or the lab goes
/// off, so speakers can never stay muted past a meeting.
static PLAYBACK_MUTED: AtomicBool = AtomicBool::new(false);

type WakeFn = Arc<dyn Fn() + Send + Sync>;

/// Optional wake callback registered by the active macOS audio source so
/// toggling mute-to-ears swaps the tap immediately without waiting for poll.
static PLAYBACK_WAKE: LazyLock<Mutex<Option<WakeFn>>> = LazyLock::new(|| Mutex::new(None));

/// Whether call playback is muted to the user's ears right now: the
/// controller's switch AND Labs › Meeting radar still enabled.
pub fn playback_muted() -> bool {
    PLAYBACK_MUTED.load(Ordering::Acquire) && crate::labs::meeting_radar()
}

/// Sets the playback mute switch for the recording under way and wakes any
/// listening system-audio source so the change takes effect immediately.
pub(crate) fn set_playback_muted(muted: bool) {
    let was = PLAYBACK_MUTED.swap(muted, Ordering::AcqRel);
    if was != muted {
        wake_playback_source();
    }
}

/// Applies a mute-to-ears request while a recording runs with Labs › Meeting
/// radar enabled; an idle or disabled request leaves the switch untouched.
pub(crate) fn request_playback_mute(recording: bool, lab: bool, muted: bool) -> bool {
    if !recording || !lab {
        return false;
    }
    set_playback_muted(muted);
    true
}

/// Keeps the switch in step with Labs › Meeting radar: turning the lab off
/// clears the switch immediately so re-enabling later never re-mutes silently.
pub(crate) fn reconcile_lab(lab: bool) {
    if !lab {
        set_playback_muted(false);
    }
}

/// Registers (or clears) the active system-audio wake callback.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) fn set_playback_waker(waker: Option<WakeFn>) {
    *PLAYBACK_WAKE
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner()) = waker;
}

fn wake_playback_source() {
    let waker = PLAYBACK_WAKE
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .clone();
    if let Some(wake) = waker {
        wake();
    }
}

#[cfg(test)]
pub(crate) fn playback_mute_set() -> bool {
    PLAYBACK_MUTED.load(Ordering::Acquire)
}

/// Normalizes watched terms: trims whitespace and quotes, collapses internal
/// spaces, drops empty entries, and deduplicates case-insensitively while
/// preserving the user's preferred casing.
pub fn normalize_terms(raw: &[String]) -> Vec<String> {
    let mut seen = Vec::<String>::new();
    let mut out = Vec::new();
    for item in raw {
        let collapsed = item
            .trim()
            .trim_matches(['"', '\''])
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        if collapsed.is_empty() {
            continue;
        }
        let capped: String = collapsed.chars().take(MAX_TERM_CHARS).collect();
        let key = capped.to_lowercase();
        if !seen.contains(&key) {
            seen.push(key);
            out.push(capped);
        }
    }
    out
}

/// Parses a comma- or newline-separated watch-terms string into normalized terms.
pub fn parse_terms_input(raw: &str) -> Vec<String> {
    let parts: Vec<String> = raw.split([',', '\n', ';']).map(str::to_owned).collect();
    normalize_terms(&parts)
}

/// Formats normalized watch terms for the compact text input in Settings.
pub fn format_terms_input(terms: &[String]) -> String {
    terms.join(", ")
}

fn is_cjk(ch: char) -> bool {
    matches!(
        ch as u32,
        0x3040..=0x30FF
            | 0x3400..=0x4DBF
            | 0x4E00..=0x9FFF
            | 0xAC00..=0xD7AF
            | 0xF900..=0xFAFF
    )
}

/// Characters that form continuous word interiors in alphabetic scripts;
/// apostrophes, hyphens, spaces, and punctuation act as boundaries so `"Alex"`
/// matches `"Alex's"` while rejecting `"Alexander"`.
fn is_word_char(ch: char) -> bool {
    ch.is_alphanumeric() && !is_cjk(ch)
}

fn collapse_spaces_lower(text: &str) -> Vec<char> {
    let mut out = Vec::with_capacity(text.len());
    let mut in_space = false;
    for ch in text.chars() {
        if ch.is_whitespace() {
            if !in_space && !out.is_empty() {
                out.push(' ');
            }
            in_space = true;
        } else {
            in_space = false;
            out.extend(ch.to_lowercase());
        }
    }
    if out.last() == Some(&' ') {
        out.pop();
    }
    out
}

/// Stage 1 (`0 ms`, local deterministic): case-insensitive word-boundary match
/// of `text` against `terms`, returning the canonical configured term.
pub fn match_watch_term(text: &str, terms: &[String]) -> Option<String> {
    if text.trim().is_empty() || terms.is_empty() {
        return None;
    }
    let hay = collapse_spaces_lower(text);
    if hay.is_empty() {
        return None;
    }
    for term in terms {
        let needle = collapse_spaces_lower(term);
        if needle.is_empty() || needle.len() > hay.len() {
            continue;
        }
        let first_word = needle.first().copied().is_some_and(is_word_char);
        let last_word = needle.last().copied().is_some_and(is_word_char);
        let limit = hay.len() - needle.len();
        for start in 0..=limit {
            if hay[start..start + needle.len()] != needle[..] {
                continue;
            }
            let start_ok = !first_word || start == 0 || !is_word_char(hay[start - 1]);
            let end = start + needle.len();
            let end_ok = !last_word || end == hay.len() || !is_word_char(hay[end]);
            if start_ok && end_ok {
                return Some(term.clone());
            }
        }
    }
    None
}

/// One triggered Radar alert ready for the Meeting Pill's alert card.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RadarAlert {
    pub term: String,
    pub speaker: Option<String>,
    pub context: String,
    pub via_jev: bool,
}

/// What a detector pass reports to the recording pill.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum RadarUpdate {
    /// Fresh trigger outside the 25 s cooldown: show the alert card.
    Triggered(RadarAlert),
    /// Repeated mention inside the 25 s cooldown: refresh the snippet if the
    /// same alert is still visible, without re-opening a dismissed card.
    PreviewUpdated {
        term: String,
        speaker: Option<String>,
        context: String,
    },
}

/// Trailing ~`max_words` words across remote (`MeetingSource::System`) turns.
pub fn trailing_remote_words(entries: &[TranscriptEntry], max_words: usize) -> String {
    if max_words == 0 {
        return String::new();
    }
    let mut words = Vec::new();
    for entry in entries
        .iter()
        .rev()
        .filter(|entry| entry.source == MeetingSource::System)
    {
        let chunk: Vec<&str> = entry.text.split_whitespace().collect();
        if chunk.is_empty() {
            continue;
        }
        for word in chunk.into_iter().rev() {
            words.push(word);
            if words.len() >= max_words {
                words.reverse();
                return words.join(" ");
            }
        }
    }
    words.reverse();
    words.join(" ")
}

/// Trailing 1-2 lines of remote speech up through `up_to_end_ms`.
pub fn remote_context_snippet(entries: &[TranscriptEntry], up_to_end_ms: Option<u64>) -> String {
    let mut parts = Vec::new();
    let mut chars = 0usize;
    for entry in entries
        .iter()
        .rev()
        .filter(|entry| entry.source == MeetingSource::System)
        .filter(|entry| up_to_end_ms.is_none_or(|end| entry.end_ms <= end))
    {
        let trimmed = entry.text.trim();
        if trimmed.is_empty() {
            continue;
        }
        chars += trimmed.chars().count() + usize::from(!parts.is_empty());
        parts.push(trimmed);
        if parts.len() >= 2 || chars >= CONTEXT_MAX_CHARS {
            break;
        }
    }
    parts.reverse();
    let joined = parts.join(" ");
    if joined.chars().count() <= CONTEXT_MAX_CHARS {
        return joined;
    }
    let tail_chars: Vec<char> = joined.chars().collect();
    let start = tail_chars.len().saturating_sub(CONTEXT_MAX_CHARS);
    let slice: String = tail_chars[start..].iter().collect();
    let trimmed = slice
        .find(char::is_whitespace)
        .map_or(slice.as_str(), |idx| slice[idx..].trim_start());
    format!("…{trimmed}")
}

/// Pure, deterministic 2-stage state machine shared by live sessions and tests.
pub struct RadarDetector {
    meeting_id: Option<String>,
    cursor_end_ms: u64,
    cursor_tail: String,
    initialized: bool,
    cooldowns: HashMap<String, Instant>,
    last_jev_at: Option<Instant>,
    last_jev_excerpt: String,
}

impl Default for RadarDetector {
    fn default() -> Self {
        Self::new()
    }
}

/// Input handed to an asynchronous Stage 2 Jev check.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct JevCheck {
    pub meeting_id: String,
    pub excerpt: String,
    pub terms: Vec<String>,
    pub speaker: Option<String>,
    pub context: String,
}

impl RadarDetector {
    pub fn new() -> Self {
        Self {
            meeting_id: None,
            cursor_end_ms: 0,
            cursor_tail: String::new(),
            initialized: false,
            cooldowns: HashMap::new(),
            last_jev_at: None,
            last_jev_excerpt: String::new(),
        }
    }

    pub fn reset(&mut self) {
        *self = Self::new();
    }

    /// Evaluates `entries` at `now`, returning an immediate Stage 1 update (if
    /// any) or an optional throttled Stage 2 `JevCheck` to run off-thread when
    /// Stage 1 did not fire.
    pub fn step(
        &mut self,
        meeting_id: &str,
        entries: &[TranscriptEntry],
        terms: &[String],
        speakers: &Speakers,
        opencode_locked: bool,
        now: Instant,
    ) -> (Option<RadarUpdate>, Option<JevCheck>) {
        if self.meeting_id.as_deref() != Some(meeting_id) {
            self.reset();
            self.meeting_id = Some(meeting_id.to_owned());
        }
        let normalized = normalize_terms(terms);
        if normalized.is_empty() {
            self.advance_cursor(entries);
            return (None, None);
        }

        if !self.initialized {
            self.initialized = true;
            let max_system_end = entries
                .iter()
                .rev()
                .find(|e| e.source == MeetingSource::System)
                .map_or(0, |e| e.end_ms);
            // Attaching mid-meeting ignores remote turns older than 15 s while
            // still inspecting fresh speech near the live edge.
            self.cursor_end_ms = max_system_end.saturating_sub(INITIAL_ATTACH_WINDOW_MS);
        }

        let prev_end = self.cursor_end_ms;
        let prev_tail = self.cursor_tail.clone();
        let start_cut = entries.partition_point(|entry| entry.start_ms < prev_end);
        let mut scan_from = start_cut;
        while scan_from > 0 {
            let prev = &entries[scan_from - 1];
            if entries
                .get(scan_from)
                .is_some_and(|cur| prev.start_ms > cur.start_ms)
            {
                scan_from = 0;
                break;
            }
            if prev.source == MeetingSource::System
                && prev.end_ms < prev_end
                && prev_end.saturating_sub(prev.start_ms) > 60_000
            {
                break;
            }
            scan_from -= 1;
        }
        let mut fresh_remote = Vec::new();
        for entry in &entries[scan_from..] {
            if entry.source == MeetingSource::System
                && (entry.end_ms > prev_end
                    || (entry.end_ms == prev_end && prev_end > 0 && entry.text != prev_tail))
            {
                fresh_remote.push(entry);
            }
        }
        self.advance_cursor(entries);

        if fresh_remote.is_empty() {
            return (None, None);
        }

        // Stage 1: 0 ms deterministic word-boundary scan on remote turns only.
        for entry in &fresh_remote {
            if let Some(matched) = match_watch_term(&entry.text, &normalized) {
                let speaker = resolve_speaker(entry, speakers);
                let context = remote_context_snippet(entries, Some(entry.end_ms));
                let update = self.record_trigger(matched, speaker, context, false, now);
                return (Some(update), None);
            }
        }

        // Stage 2: optional non-blocking Jev check when unlocked and throttled (15 s).
        if opencode_locked {
            return (None, None);
        }
        if self
            .last_jev_at
            .is_some_and(|last| now.saturating_duration_since(last) < JEV_THROTTLE)
        {
            return (None, None);
        }
        let excerpt = trailing_remote_words(entries, JEV_TRAILING_WORDS);
        if excerpt.split_whitespace().count() < 3 || excerpt == self.last_jev_excerpt {
            return (None, None);
        }
        self.last_jev_at = Some(now);
        self.last_jev_excerpt = excerpt.clone();
        let latest = fresh_remote.last().copied();
        let speaker = latest.and_then(|entry| resolve_speaker(entry, speakers));
        let context = remote_context_snippet(entries, latest.map(|entry| entry.end_ms));
        (
            None,
            Some(JevCheck {
                meeting_id: meeting_id.to_owned(),
                excerpt,
                terms: normalized,
                speaker,
                context,
            }),
        )
    }

    /// Applies an asynchronous Stage 2 Jev match back into the cooldown table.
    pub fn apply_jev_match(
        &mut self,
        meeting_id: &str,
        matched_term: String,
        speaker: Option<String>,
        context: String,
        now: Instant,
    ) -> Option<RadarUpdate> {
        if self.meeting_id.as_deref() != Some(meeting_id) {
            return None;
        }
        Some(self.record_trigger(matched_term, speaker, context, true, now))
    }

    fn record_trigger(
        &mut self,
        term: String,
        speaker: Option<String>,
        context: String,
        via_jev: bool,
        now: Instant,
    ) -> RadarUpdate {
        let key = term.to_lowercase();
        if let Some(&last) = self.cooldowns.get(&key)
            && now.saturating_duration_since(last) < COOLDOWN
        {
            return RadarUpdate::PreviewUpdated {
                term,
                speaker,
                context,
            };
        }
        self.cooldowns.insert(key, now);
        RadarUpdate::Triggered(RadarAlert {
            term,
            speaker,
            context,
            via_jev,
        })
    }

    fn is_initialized_for(&self, meeting_id: &str) -> bool {
        self.initialized && self.meeting_id.as_deref() == Some(meeting_id)
    }

    fn advance_cursor(&mut self, entries: &[TranscriptEntry]) {
        if let Some(last) = entries
            .iter()
            .rev()
            .find(|entry| entry.source == MeetingSource::System)
            && last.end_ms >= self.cursor_end_ms
        {
            self.cursor_end_ms = last.end_ms;
            self.cursor_tail = last.text.clone();
        }
    }
}

fn resolve_speaker(entry: &TranscriptEntry, speakers: &Speakers) -> Option<String> {
    let id = entry.speaker.as_ref()?;
    speakers.name(id).map(|name| name.as_str().to_owned())
}

struct CompletedJev {
    meeting_id: String,
    matched: String,
    speaker: Option<String>,
    context: String,
}

/// Live per-pill Radar session: zero threads while Labs › Meeting radar is off,
/// cached `manifest.json` speaker resolution, and non-blocking Stage 2 Jev.
#[derive(Default)]
pub struct RadarSession {
    detector: RadarDetector,
    manifest_id: Option<String>,
    manifest_modified: Option<SystemTime>,
    speakers: Speakers,
    last_terms: Vec<String>,
    checked_named_len: usize,
    saw_named_speaker: bool,
    in_flight: Arc<AtomicBool>,
    completed: Arc<Mutex<Option<CompletedJev>>>,
}

impl RadarSession {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn reset(&mut self) {
        self.detector.reset();
        self.manifest_id = None;
        self.manifest_modified = None;
        self.speakers = Speakers::default();
        self.last_terms.clear();
        self.checked_named_len = 0;
        self.saw_named_speaker = false;
        *self
            .completed
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = None;
    }

    pub fn observe(
        &mut self,
        meeting_id: &str,
        entries: &[TranscriptEntry],
        entries_changed: bool,
    ) -> Option<RadarUpdate> {
        if !crate::labs::meeting_radar() {
            self.reset();
            return None;
        }
        let now = Instant::now();
        if let Some(done) = self
            .completed
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .take()
            && let Some(update) = self.detector.apply_jev_match(
                &done.meeting_id,
                done.matched,
                done.speaker,
                done.context,
                now,
            )
        {
            return Some(update);
        }

        let terms = crate::labs::meeting_radar_terms();
        if !entries_changed
            && self.detector.is_initialized_for(meeting_id)
            && terms == self.last_terms
        {
            return None;
        }
        self.last_terms.clone_from(&terms);

        self.refresh_speakers_if_needed(meeting_id, entries);
        let locked =
            crate::policy::Policy::current().locks(crate::policy::Lock::OpenCodeProcessing);
        let (stage1, stage2) =
            self.detector
                .step(meeting_id, entries, &terms, &self.speakers, locked, now);
        if stage1.is_some() {
            return stage1;
        }
        if let Some(check) = stage2
            && !self.in_flight.swap(true, Ordering::AcqRel)
        {
            let in_flight = Arc::clone(&self.in_flight);
            let completed = Arc::clone(&self.completed);
            let _ = std::thread::Builder::new()
                .name("meeting-radar-jev".into())
                .spawn(move || {
                    let matched = jev::call_jev_gateway(&check);
                    if let Some(matched) = matched
                        && crate::labs::meeting_radar()
                    {
                        *completed
                            .lock()
                            .unwrap_or_else(|poisoned| poisoned.into_inner()) =
                            Some(CompletedJev {
                                meeting_id: check.meeting_id,
                                matched,
                                speaker: check.speaker,
                                context: check.context,
                            });
                    }
                    in_flight.store(false, Ordering::Release);
                });
        }
        None
    }

    fn refresh_speakers_if_needed(&mut self, meeting_id: &str, entries: &[TranscriptEntry]) {
        if self.manifest_id.as_deref() != Some(meeting_id) {
            self.manifest_id = Some(meeting_id.to_owned());
            self.manifest_modified = None;
            self.speakers = Speakers::default();
            self.checked_named_len = 0;
            self.saw_named_speaker = false;
        }
        if !self.saw_named_speaker {
            let from = if entries.len() >= self.checked_named_len {
                self.checked_named_len
            } else {
                0
            };
            self.saw_named_speaker = entries[from..]
                .iter()
                .rev()
                .any(|e| e.source == MeetingSource::System && e.speaker.is_some());
            self.checked_named_len = entries.len();
            if !self.saw_named_speaker {
                return;
            }
        }
        let Ok(root) = super::root() else {
            return;
        };
        let path = root.join(meeting_id).join("manifest.json");
        let modified = fs::metadata(&path).and_then(|m| m.modified()).ok();
        if modified.is_some() && modified == self.manifest_modified {
            return;
        }
        if let Ok(bytes) = fs::read(&path)
            && let Ok(manifest) = serde_json::from_slice::<MeetingManifest>(&bytes)
        {
            self.speakers = manifest.speakers;
            self.manifest_modified = modified;
        }
    }
}

#[cfg(test)]
#[path = "radar_tests.rs"]
mod tests;

#[cfg(test)]
mod scale_tests {
    use super::*;

    #[test]
    fn detector_binary_searches_live_edge_of_six_thousand_turn_transcript() {
        let mut detector = RadarDetector::new();
        let terms = parse_terms_input("Phoenix");
        let speakers = Speakers::default();
        let t0 = Instant::now();

        let mut entries: Vec<TranscriptEntry> = (0..6_000_u64)
            .map(|i| TranscriptEntry {
                source: if i % 4 == 0 {
                    MeetingSource::Microphone
                } else {
                    MeetingSource::System
                },
                start_ms: i * 2_400,
                end_ms: i * 2_400 + 1_900,
                text: "Routine status discussion without watched keywords.".into(),
                speaker: None,
            })
            .collect();

        let (initial, _) = detector.step("m-scale", &entries, &terms, &speakers, true, t0);
        assert_eq!(initial, None);

        entries.push(TranscriptEntry {
            source: MeetingSource::System,
            start_ms: 6_000 * 2_400,
            end_ms: 6_000 * 2_400 + 2_000,
            text: "Can someone check the Phoenix deployment status?".into(),
            speaker: None,
        });
        let started = Instant::now();
        let (hit, _) = detector.step(
            "m-scale",
            &entries,
            &terms,
            &speakers,
            true,
            t0 + Duration::from_secs(2),
        );
        assert!(started.elapsed() < Duration::from_millis(20));
        assert!(matches!(
            hit,
            Some(RadarUpdate::Triggered(RadarAlert { ref term, .. })) if term == "Phoenix"
        ));
    }
}
