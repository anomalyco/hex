//! Live OpenCode session catalog (discovered strictly through
//! desktop::opencode_service over loopback, never spawning or probing any
//! binary), warm 5 s RAM cache, 16-entry MRU stack for "go back", and
//! deterministic < 1 ms Tier 0 local session matcher.

use std::collections::VecDeque;
use std::path::Path;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use serde::Deserialize;

const CACHE_TTL: Duration = Duration::from_secs(5);
const DISCOVERY_BUDGET: Duration = Duration::from_millis(200);
const REQUEST_BUDGET: Duration = Duration::from_millis(200);
pub(crate) const MAX_MRU_ENTRIES: usize = 16;
const AMBIGUITY_MARGIN: i32 = 15;
const MAX_ECHO_LABEL_CHARS: usize = 28;

/// Generic single-word English/dev nouns and title-leading verbs that must not
/// trigger a session switch from bare "go to <word>" / "switch to <word>"
/// unless the speaker explicitly said "session", "tab", "agent", or "thread".
#[rustfmt::skip]
const GENERIC_SINGLE_WORDS: &[&str] = &[
    "main", "master", "dev", "prod", "production", "staging", "local", "test", "tests",
    "docs", "site", "web", "app", "api", "auth", "login", "user", "users", "audio",
    "checkout", "browser", "current", "active", "new", "old", "fix", "bug", "issue",
    "plan", "code", "file", "files", "page", "view", "mode", "config", "branch",
    "add", "make", "build", "run", "check", "write", "read", "open", "close", "move",
    "keep", "drop", "clean", "refactor", "debug", "update", "remove", "delete", "create",
    "review", "merge", "push", "pull", "ship", "release", "deploy", "start", "stop",
];

/// One open root OpenCode session candidate.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct SessionCandidate {
    pub(crate) id: String,
    pub(crate) title: String,
    pub(crate) directory: Option<String>,
    pub(crate) updated_ms: u64,
    pub(crate) viewed_ms: Option<u64>,
}

impl SessionCandidate {
    pub(crate) fn display_label(&self) -> String {
        let raw = if !self.title.trim().is_empty() {
            self.title.trim()
        } else if let Some(folder) = self.directory.as_deref().and_then(folder_leaf) {
            folder
        } else {
            self.id.as_str()
        };
        compact_label(raw)
    }
}

/// Snapshot of OpenCode service reachability and open root sessions.
#[derive(Clone, Debug, Default)]
pub(crate) struct SessionCatalog {
    pub(crate) service_running: bool,
    pub(crate) sessions: Vec<SessionCandidate>,
}

/// Entry stored on the bounded MRU session stack.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct MruEntry {
    pub(crate) id: String,
    pub(crate) label: String,
}

/// Bounded 16-entry MRU stack supporting "go back".
#[derive(Clone, Debug, Default)]
pub(crate) struct MruStack {
    entries: VecDeque<MruEntry>,
}

impl MruStack {
    pub(crate) const fn new() -> Self {
        Self {
            entries: VecDeque::new(),
        }
    }

    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.entries.len()
    }

    /// Records a switch to target. When the stack is empty and prior_active
    /// names a different open session, seeds prior_active below target so the
    /// very first "go back" can return to where the user started.
    pub(crate) fn record_switch(&mut self, target: MruEntry, prior_active: Option<MruEntry>) {
        if self.entries.is_empty()
            && let Some(prior) = prior_active
            && prior.id != target.id
        {
            self.entries.push_back(prior);
        }
        self.entries.retain(|entry| entry.id != target.id);
        if self.entries.len() >= MAX_MRU_ENTRIES {
            self.entries.pop_front();
        }
        self.entries.push_back(target);
    }

    /// Pops the current top session and returns the previous session when at
    /// least two entries exist on the stack.
    pub(crate) fn go_back(&mut self) -> Option<MruEntry> {
        if self.entries.len() < 2 {
            return None;
        }
        self.entries.pop_back();
        self.entries.back().cloned()
    }
}

/// Outcome of deterministic Tier 0 local session matching.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum SessionMatch {
    Matched(MruEntry),
    Ambiguous,
    None,
}

///Validates an OpenCode session identifier before building a deep link.
pub(crate) fn is_valid_session_id(id: &str) -> bool {
    id.starts_with("ses_")
        && id.len() > 4
        && id.len() <= 96
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

/// Picks the most recently viewed (or updated) open session distinct from
/// target_id to seed an empty MRU stack.
pub(crate) fn most_recent_other_session(
    sessions: &[SessionCandidate],
    target_id: &str,
) -> Option<MruEntry> {
    sessions
        .iter()
        .filter(|s| s.id != target_id && is_valid_session_id(&s.id))
        .max_by_key(|s| (s.viewed_ms.unwrap_or(0), s.updated_ms))
        .filter(|s| s.viewed_ms.is_some() || s.updated_ms > 0)
        .map(|s| MruEntry {
            id: s.id.clone(),
            label: s.display_label(),
        })
}

/// Matches query_tokens deterministically in < 1 ms against open sessions.
pub(crate) fn match_tier0(
    query_tokens: &[String],
    explicit_session_noun: bool,
    sessions: &[SessionCandidate],
) -> SessionMatch {
    if query_tokens.is_empty() || sessions.is_empty() {
        return SessionMatch::None;
    }
    if !explicit_session_noun
        && query_tokens.len() == 1
        && GENERIC_SINGLE_WORDS.contains(&query_tokens[0].as_str())
    {
        return SessionMatch::None;
    }

    let mut scored: Vec<(i32, u64, &SessionCandidate)> = Vec::new();
    for candidate in sessions {
        if !is_valid_session_id(&candidate.id) {
            continue;
        }
        if let Some(score) = score_candidate(query_tokens, explicit_session_noun, candidate) {
            let recency = candidate.viewed_ms.unwrap_or(candidate.updated_ms);
            scored.push((score, recency, candidate));
        }
    }
    if scored.is_empty() {
        return SessionMatch::None;
    }
    scored.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| b.1.cmp(&a.1)));

    let (best_score, _, best) = scored[0];
    if let Some((runner_score, _, _)) = scored.get(1)
        && best_score - *runner_score < AMBIGUITY_MARGIN
    {
        return SessionMatch::Ambiguous;
    }

    SessionMatch::Matched(MruEntry {
        id: best.id.clone(),
        label: best.display_label(),
    })
}

fn score_candidate(
    query: &[String],
    explicit_session_noun: bool,
    candidate: &SessionCandidate,
) -> Option<i32> {
    let mut title_tokens = normalize_tokens(&candidate.title);
    if title_tokens.len() > 1 && matches!(title_tokens.last().map(String::as_str), Some("session"))
    {
        title_tokens.pop();
    }
    let folder_tokens = candidate
        .directory
        .as_deref()
        .and_then(folder_leaf)
        .map(normalize_tokens)
        .unwrap_or_default();
    let repo_tokens = candidate
        .directory
        .as_deref()
        .and_then(worktree_repo_name)
        .map(normalize_tokens)
        .unwrap_or_default();

    if !title_tokens.is_empty() && title_tokens == query {
        return Some(100);
    }
    if (!folder_tokens.is_empty() && folder_tokens == query)
        || (!repo_tokens.is_empty() && repo_tokens == query)
    {
        return Some(96);
    }
    if query.len() >= 2 && title_tokens.starts_with(query) {
        return Some(90);
    }
    if query.len() == 1 && query[0].len() >= 3 && title_tokens.starts_with(query) {
        let generic = GENERIC_SINGLE_WORDS.contains(&query[0].as_str());
        if explicit_session_noun || !generic {
            return Some(88);
        }
    }
    if query[0].len() >= 3 && (folder_tokens.starts_with(query) || repo_tokens.starts_with(query)) {
        return Some(85);
    }
    None
}

fn normalize_tokens(input: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut current = String::new();
    for ch in input.chars() {
        if ch.is_alphanumeric() {
            current.extend(ch.to_lowercase());
        } else if !current.is_empty() {
            tokens.push(std::mem::take(&mut current));
        }
    }
    if !current.is_empty() {
        tokens.push(current);
    }
    tokens
}

fn folder_leaf(directory: &str) -> Option<&str> {
    Path::new(directory)
        .file_name()
        .and_then(|name| name.to_str())
        .filter(|name| !name.is_empty())
}

/// Extracts <repo> from .../worktrees/<repo>/<branch> paths.
fn worktree_repo_name(directory: &str) -> Option<&str> {
    let components: Vec<&str> = directory
        .split(['/', '\\'])
        .filter(|s| !s.is_empty())
        .collect();
    let idx = components.iter().rposition(|part| *part == "worktrees")?;
    components.get(idx + 1).copied()
}

pub(crate) fn compact_label(label: &str) -> String {
    let trimmed = label.trim();
    let count = trimmed.chars().count();
    if count <= MAX_ECHO_LABEL_CHARS {
        return trimmed.to_owned();
    }
    let head: String = trimmed.chars().take(MAX_ECHO_LABEL_CHARS - 1).collect();
    format!("{head}\u{2026}")
}

struct CachedCatalog {
    fetched_at: Option<Instant>,
    catalog: SessionCatalog,
}

static CACHE: Mutex<CachedCatalog> = Mutex::new(CachedCatalog {
    fetched_at: None,
    catalog: SessionCatalog {
        service_running: false,
        sessions: Vec::new(),
    },
});
static REFRESHING: AtomicBool = AtomicBool::new(false);

/// Warms the 5 s session cache on a short-lived background thread when stale.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) fn warm_cache_async() {
    {
        let guard = CACHE.lock().unwrap_or_else(|e| e.into_inner());
        if guard.fetched_at.is_some_and(|at| at.elapsed() < CACHE_TTL) {
            return;
        }
    }
    if REFRESHING
        .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
        .is_err()
    {
        return;
    }
    let _ = std::thread::Builder::new()
        .name("hex-voice-remote-sessions".into())
        .spawn(|| {
            let fresh = fetch_live_catalog();
            let mut guard = CACHE.lock().unwrap_or_else(|e| e.into_inner());
            guard.catalog = fresh;
            guard.fetched_at = Some(Instant::now());
            REFRESHING.store(false, Ordering::Release);
        });
}

/// Returns the warm cached catalog, or fetches synchronously within a tight
/// loopback deadline when cold.
pub(crate) fn current_catalog() -> SessionCatalog {
    {
        let guard = CACHE.lock().unwrap_or_else(|e| e.into_inner());
        if guard.fetched_at.is_some_and(|at| at.elapsed() < CACHE_TTL) {
            return guard.catalog.clone();
        }
    }
    let fresh = fetch_live_catalog();
    let mut guard = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    guard.catalog = fresh.clone();
    guard.fetched_at = Some(Instant::now());
    fresh
}

#[derive(Deserialize)]
struct WireSession {
    id: String,
    #[serde(default)]
    title: String,
    #[serde(default, rename = "parentID")]
    parent_id: Option<String>,
    #[serde(default)]
    time: WireTime,
    #[serde(default)]
    location: Option<WireLocation>,
    #[serde(default)]
    directory: Option<String>,
}

#[derive(Default, Deserialize)]
struct WireLocation {
    #[serde(default)]
    directory: Option<String>,
}

#[derive(Default, Deserialize)]
struct WireTime {
    #[serde(default)]
    updated: u64,
    #[serde(default)]
    viewed: Option<u64>,
    #[serde(default)]
    archived: Option<u64>,
}

fn fetch_live_catalog() -> SessionCatalog {
    let cancelled = AtomicBool::new(false);
    let Ok(service) =
        crate::desktop::opencode_service::find_cancellable(DISCOVERY_BUDGET, &cancelled)
    else {
        return SessionCatalog {
            service_running: false,
            sessions: Vec::new(),
        };
    };
    let Ok(response) = service.request(
        "GET",
        "/api/session",
        None,
        None,
        REQUEST_BUDGET,
        &cancelled,
    ) else {
        return SessionCatalog {
            service_running: true,
            sessions: Vec::new(),
        };
    };
    if response.status != 200 {
        return SessionCatalog {
            service_running: true,
            sessions: Vec::new(),
        };
    }
    let sessions = parse_sessions_json(&response.body);
    SessionCatalog {
        service_running: true,
        sessions,
    }
}

pub(crate) fn parse_sessions_json(body: &[u8]) -> Vec<SessionCandidate> {
    let Ok(wire) = serde_json::from_slice::<Vec<WireSession>>(body) else {
        return Vec::new();
    };
    wire.into_iter()
        .filter(|s| {
            s.parent_id.is_none() && s.time.archived.is_none() && is_valid_session_id(&s.id)
        })
        .map(|s| {
            let directory = s
                .location
                .and_then(|l| l.directory)
                .or(s.directory)
                .filter(|d| !d.is_empty());
            SessionCandidate {
                id: s.id,
                title: s.title,
                directory,
                updated_ms: s.time.updated,
                viewed_ms: s.time.viewed,
            }
        })
        .collect()
}
