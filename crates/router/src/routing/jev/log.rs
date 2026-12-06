//! Jev decision log (`routing-decisions.jsonl`), user corrections, and human
//! route explanations.

use std::io::Write as _;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use serde_json::{Value, json};

use crate::env::log as scrawl_log;
use crate::routing::smart::{Candidate, Decision};

use super::{Band, PRICE_PER_M, Record, enabled, now_ms};

// MARK: The decisions log

/// Maximum size of `routing-decisions.jsonl` before trimming to its newest half.
const MAX_DECISION_LOG_BYTES: u64 = 2 * 1024 * 1024;

/// One line per decision and per correction, across captures: the host's log
/// ([`RouterDirs::log`](crate::RouterDirs)).
pub fn log_path() -> Option<PathBuf> {
    crate::env::get().dirs.log.clone()
}

fn append(line: &Value) {
    if let Err(err) = try_append(line) {
        scrawl_log(format!("routing (jev): couldn't log a decision: {err:#}"));
    }
}

fn try_append(line: &Value) -> Result<()> {
    let Some(path) = log_path() else {
        return Ok(());
    };
    append_capped(&path, line, MAX_DECISION_LOG_BYTES)
}

pub(super) fn append_capped(path: &Path, line: &Value, max_bytes: u64) -> Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mut file =
        crate::routing::undo::private(std::fs::OpenOptions::new().create(true).append(true))
            .open(path)
            .with_context(|| format!("couldn't open {}", path.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        file.set_permissions(std::fs::Permissions::from_mode(0o600))?;
    }
    writeln!(file, "{line}")?;
    if file.metadata().map(|m| m.len()).unwrap_or(0) > max_bytes {
        drop(file);
        trim_decision_log(path, (max_bytes / 2) as usize)?;
    }
    Ok(())
}

fn trim_decision_log(path: &Path, keep_bytes: usize) -> Result<()> {
    let bytes = std::fs::read(path)?;
    if bytes.len() <= keep_bytes {
        return Ok(());
    }
    let cut = bytes.len().saturating_sub(keep_bytes);
    let start = bytes[cut..]
        .iter()
        .position(|&b| b == b'\n')
        .map_or(cut, |nl| cut + nl + 1);
    let tmp = path.with_extension("jsonl.tmp");
    crate::routing::undo::write_private(&tmp, &bytes[start..])?;
    std::fs::rename(&tmp, path)?;
    Ok(())
}

fn bundle_name(dir: &Path) -> String {
    dir.file_name()
        .map_or_else(String::new, |n| n.to_string_lossy().into_owned())
}

fn session_json(c: &Candidate) -> Value {
    json!({"id": c.id, "title": c.label()})
}

/// What a log line is about: a capture's bundle, or a `scrawl router decide` decision.
#[derive(Clone, Copy, Debug)]
pub enum Subject<'a> {
    Bundle(&'a str),
    Decision(&'a str),
}

impl Subject<'_> {
    fn stamp(self, line: &mut Value) {
        match self {
            Self::Bundle(name) => line["bundle"] = json!(name),
            Self::Decision(id) => line["decision_id"] = json!(id),
        }
    }
}

/// The line logging a decision.
pub fn decision_line(
    kind: &str,
    subject: Subject,
    decision: &Decision,
    record: &Record,
    app: Option<&str>,
    time_ms: u64,
) -> Value {
    let to = match decision {
        Decision::Send { to, .. } => Some(session_json(&to.candidate)),
        Decision::Offer { choices } => choices.first().map(|c| session_json(&c.candidate)),
        Decision::Keep { .. } => None,
    };
    let band = match record.by.as_str() {
        "jev" => record.band,
        _ => Band::of(decision),
    };
    let mut line = json!({
        "time": time_ms,
        "kind": kind,
        "event": "decision",
        "decision": band.label(),
        "by": record.by,
        "to": to,
        "confidence": record.confidence,
        "any_fits": record.fits,
        "model": record.model,
        "ms": record.ms,
        "app": app,
    });
    if record.suggested {
        line["suggested"] = json!(true);
        line["would"] = json!(record.would.map(Band::label));
    }
    subject.stamp(&mut line);
    line
}

pub fn log_decision(dir: &Path, decision: &Decision, record: &Record, app: Option<&str>) {
    let name = bundle_name(dir);
    append(&decision_line(
        "capture",
        Subject::Bundle(&name),
        decision,
        record,
        app,
        now_ms(),
    ));
}

/// How Kit corrected a route.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    /// Not sent after all (Esc or ✕ during the countdown; Hex's cancel).
    Cancel,
    /// Sent somewhere else (a chip, `scrawl send --reroute`, Hex's picker).
    Redirect,
    /// Pasted instead.
    Paste,
    /// Edited before it went.
    Edit,
}

impl Action {
    pub const ALL: [Self; 4] = [Self::Cancel, Self::Redirect, Self::Paste, Self::Edit];

    /// `cancel`, `redirect`, `paste` or `edit`.
    pub fn parse(text: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|a| a.label() == text)
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Cancel => "cancel",
            Self::Redirect => "redirect",
            Self::Paste => "paste",
            Self::Edit => "edit",
        }
    }
}

/// A correction to a route. The app's captures and `scrawl router correct` both log through
/// [`Correction::log`].
#[derive(Clone, Copy, Debug)]
pub struct Correction<'a> {
    pub kind: &'a str,
    pub subject: Subject<'a>,
    pub action: Action,
    /// How, in the app: `escape`, `dismiss`, `paste`, `chip`, `reroute`.
    pub detail: Option<&'a str>,
    /// What routing chose: `(id, title)`.
    pub from: Option<(&'a str, &'a str)>,
    /// Where Kit put it instead.
    pub to: Option<(&'a str, &'a str)>,
    pub app: Option<&'a str>,
}

impl Correction<'_> {
    pub fn line(&self, time_ms: u64) -> Value {
        let session =
            |s: Option<(&str, &str)>| s.map(|(id, title)| json!({"id": id, "title": title}));
        let mut line = json!({
            "time": time_ms,
            "kind": self.kind,
            "event": "correction",
            "action": self.action.label(),
            "from": session(self.from),
            "to": session(self.to),
            "app": self.app,
        });
        if let Some(detail) = self.detail {
            line["detail"] = json!(detail);
        }
        self.subject.stamp(&mut line);
        line
    }

    pub fn log(&self) {
        if let Err(err) = write_correction(&self.line(now_ms())) {
            scrawl_log(format!("routing (jev): correction not logged: {err:#}"));
        }
    }
}

/// Checks a correction line against the schema and appends it. Every
/// correction comes through here: the app's, `scrawl router correct` and `scrawl router log`.
pub fn write_correction(line: &Value) -> Result<()> {
    check(line)?;
    append(line);
    Ok(())
}

/// The schema check [`write_correction`] makes.
pub fn check(line: &Value) -> Result<()> {
    let text = |key: &str| line.get(key).and_then(Value::as_str);
    if !line.is_object() {
        bail!("a correction is a JSON object");
    }
    if !matches!(text("kind"), Some("capture" | "dictation")) {
        bail!("kind must be capture or dictation");
    }
    // An undo (`scrawl router undo`) is a correction made after the send.
    if !matches!(text("event"), Some("correction" | "undo")) {
        bail!("event must be correction or undo");
    }
    let action = text("action").unwrap_or_default();
    if Action::parse(action).is_none() {
        bail!("action must be cancel, redirect, paste or edit, not {action:?}");
    }
    if ["decision_id", "item_id", "bundle"]
        .iter()
        .all(|key| text(key).is_none_or(str::is_empty))
    {
        bail!("a correction needs a decision_id, an item_id or a bundle");
    }
    if !line.get("time").is_some_and(Value::is_u64) {
        bail!("time must be epoch milliseconds");
    }
    for key in ["from", "to"] {
        match line.get(key) {
            None | Some(Value::Null) => {}
            Some(session) if session.get("id").and_then(Value::as_str).is_some() => {}
            Some(_) => bail!("{key} must be null or {{\"id\", \"title\"}}"),
        }
    }
    if action == "redirect" && line.get("to").is_none_or(Value::is_null) {
        bail!("a redirect needs to");
    }
    Ok(())
}

/// What routing suggested for a bundle: the session a send went or an offer pointed to.
fn suggested(dir: &Path) -> Option<(String, String)> {
    let value: Value =
        serde_json::from_slice(&std::fs::read(dir.join(crate::routing::RECORD)).ok()?).ok()?;
    let decision = value.get("decision")?;
    let candidate = match decision.get("kind")?.as_str()? {
        "send" => decision.pointer("/to/candidate")?,
        "offer" => decision.pointer("/choices/0/candidate")?,
        _ => return None,
    };
    Some((
        candidate.get("id")?.as_str()?.to_owned(),
        candidate
            .get("title")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_owned(),
    ))
}

/// Logs Kit undoing or overriding a capture's route (with Jev routing on): `detail` is how
/// (`escape`, `dismiss`, `paste`, `chip`, `reroute`). A chip that matches the suggestion is a
/// redirect whose `from` and `to` match: a confirmation.
pub fn correct_capture(dir: &Path, action: Action, detail: &str, to: Option<(&str, &str)>) {
    if !enabled() {
        return;
    }
    let from = suggested(dir);
    let app = crate::bundle::load_bundle(dir)
        .ok()
        .and_then(|(_, bundle)| bundle.target.app);
    Correction {
        kind: "capture",
        subject: Subject::Bundle(&bundle_name(dir)),
        action,
        detail: Some(detail),
        from: from
            .as_ref()
            .map(|(id, title)| (id.as_str(), title.as_str())),
        to,
        app: app.as_deref(),
    }
    .log();
}

// MARK: Explaining

pub fn explain(record: &Record) -> String {
    use std::fmt::Write as _;
    let mut out = String::new();
    let _ = write!(out, "Jev       {} · {}", record.band.label(), record.reason);
    if let Some(model) = &record.model {
        let _ = write!(out, " · {model}");
    }
    if let Some(ms) = record.ms {
        let _ = write!(out, " · {ms} ms");
    }
    if let Some(tokens) = record.input_tokens {
        let _ = write!(
            out,
            " · {tokens} tokens (${:.5})",
            tokens as f64 * PRICE_PER_M / 1e6
        );
    }
    out.push('\n');
    if let Some(error) = &record.error {
        let _ = writeln!(out, "          error: {error}");
    }
    if let (Some(c), Some(f)) = (record.confidence, record.fits) {
        let _ = writeln!(out, "          confidence {c:.2} · fits {f:.2}");
    }
    for pick in record.probabilities.iter().take(5) {
        let _ = writeln!(
            out,
            "          {:>5.2}  {:<4} {} ({})",
            pick.p, pick.t, pick.title, pick.session
        );
    }
    if !record.chips.is_empty() {
        let chips: Vec<String> = record
            .chips
            .iter()
            .map(|c| format!("{} ({})", c.title, c.from))
            .collect();
        let _ = writeln!(out, "          chips: {}", chips.join(" · "));
    }
    out
}

/// The `jev` section of a bundle's `routing.json`, when it has one.
pub fn read_record(dir: &Path) -> Option<Record> {
    let value: Value =
        serde_json::from_slice(&std::fs::read(dir.join(crate::routing::RECORD)).ok()?).ok()?;
    serde_json::from_value(value.get("jev")?.clone()).ok()
}
