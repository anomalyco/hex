//! `process.log` never records what a capture said or wrote (AGENTS.md:
//! event logs never hold dictated text, window titles, or payloads). Annotate
//! once logged each capture's whole summary Markdown, transcript included;
//! this reads every log call in the capture code and refuses a field or
//! format argument named for user text. Log a count (`summary_chars`,
//! `words`) instead.

use std::path::{Path, PathBuf};

/// Names that carry a capture's words, its window, or a prompt.
const FORBIDDEN: [&str; 9] = [
    "summary",
    "markdown",
    "transcript",
    "prompt",
    "body",
    "text",
    "ocr_text",
    "title",
    "window_title",
];

const LEVELS: [&str; 5] = ["trace", "debug", "info", "warn", "error"];

/// The capture code whose logs reach `process.log`.
const ROOTS: [&str; 8] = [
    "src/capture_host.rs",
    "src/capture_host",
    "src/dictation/ocr_capture.rs",
    "src/screenshots.rs",
    "src/screenshots",
    "crates/capture/src",
    "crates/capture-core/src",
    "crates/router/src",
];

fn sources(path: &Path, found: &mut Vec<PathBuf>) {
    if path.is_dir() {
        let mut entries: Vec<_> = std::fs::read_dir(path)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .collect();
        entries.sort();
        for entry in entries {
            sources(&entry, found);
        }
    } else if path.extension().is_some_and(|ext| ext == "rs") && !path.ends_with(file!()) {
        found.push(path.to_path_buf());
    }
}

/// The text between a macro's opening parenthesis at `open` and its match,
/// skipping string literals.
fn invocation(source: &str, open: usize) -> &str {
    let bytes = source.as_bytes();
    let (mut depth, mut at, mut in_string) = (0usize, open, false);
    while at < bytes.len() {
        match bytes[at] {
            b'\\' if in_string => at += 1,
            b'"' => in_string = !in_string,
            b'(' | b'[' | b'{' if !in_string => depth += 1,
            b')' | b']' | b'}' if !in_string => {
                depth -= 1;
                if depth == 0 {
                    return &source[open + 1..at];
                }
            }
            _ => {}
        }
        at += 1;
    }
    &source[open + 1..]
}

/// The macro's top-level arguments.
fn arguments(body: &str) -> Vec<&str> {
    let (mut parts, mut depth, mut start, mut in_string) = (Vec::new(), 0usize, 0, false);
    let bytes = body.as_bytes();
    let mut at = 0;
    while at < bytes.len() {
        match bytes[at] {
            b'\\' if in_string => at += 1,
            b'"' => in_string = !in_string,
            b'(' | b'[' | b'{' if !in_string => depth += 1,
            b')' | b']' | b'}' if !in_string => depth = depth.saturating_sub(1),
            b',' if !in_string && depth == 0 => {
                parts.push(&body[start..at]);
                start = at + 1;
            }
            _ => {}
        }
        at += 1;
    }
    parts.push(&body[start..]);
    parts
}

/// The field one argument records: `name = value`, `%name`, `?a.name`, or
/// a format argument.
fn field(argument: &str) -> Option<&str> {
    let argument = argument.trim();
    if argument.starts_with('"') || argument.is_empty() {
        return None;
    }
    let name = match argument.find('=') {
        Some(at) if !argument[at..].starts_with("==") => &argument[..at],
        _ => argument,
    };
    let name = name.trim().trim_start_matches(['%', '?']);
    Some(name.rsplit('.').next().unwrap_or(name).trim())
}

fn forbidden_in_argument(argument: &str) -> Option<&'static str> {
    let inline = argument.trim().starts_with('"').then(|| {
        FORBIDDEN
            .iter()
            .find(|name| argument.contains(&format!("{{{name}")))
            .copied()
    });
    let named = field(argument).and_then(|name| FORBIDDEN.iter().find(|&&f| f == name).copied());
    named.or(inline.flatten())
}

fn inspect_call(source: &str, call: &str, found: &mut Vec<String>) {
    for (at, _) in source.match_indices(call) {
        let before = source[..at].chars().next_back();
        if before.is_some_and(|ch| ch.is_alphanumeric() || ch == '_') {
            continue;
        }
        let body = invocation(source, at + call.len() - 1);
        let line = source[..at].lines().count();
        for argument in arguments(body) {
            let trimmed = argument.trim();
            if trimmed.starts_with("format!(") {
                let inner = invocation(trimmed, "format!".len());
                for fmt_arg in arguments(inner) {
                    if let Some(name) = forbidden_in_argument(fmt_arg) {
                        found.push(format!("{line}: {name}"));
                    }
                }
                continue;
            }
            if let Some(name) = forbidden_in_argument(trimmed) {
                found.push(format!("{line}: {name}"));
            }
        }
    }
}

/// Each forbidden field a log call in `source` records, as `line: name`.
fn leaks(source: &str) -> Vec<String> {
    let mut found = Vec::new();
    for level in LEVELS {
        let call = format!("{level}!(");
        inspect_call(source, &call, &mut found);
    }
    inspect_call(source, "scrawl_log(", &mut found);
    found
}

#[test]
fn capture_logs_never_record_capture_text() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut files = Vec::new();
    for path in ROOTS {
        sources(&root.join(path), &mut files);
    }
    assert!(files.len() > 20, "the capture sources were not found");
    let leaks: Vec<String> = files
        .iter()
        .flat_map(|file| {
            let source = std::fs::read_to_string(file).unwrap();
            let shown = file.strip_prefix(root).unwrap().display().to_string();
            leaks(&source)
                .into_iter()
                .map(move |leak| format!("{shown}:{leak}"))
        })
        .collect();
    assert!(
        leaks.is_empty(),
        "log a count, not the text, at:\n{}",
        leaks.join("\n")
    );
}

#[test]
fn the_lint_sees_fields_shorthands_and_format_arguments() {
    let leaky = r#"
        tracing::info!(bundle = %dir.display(), summary = %finished.summary, "written");
        tracing::warn!(%text, "failed");
        warn!(?state.transcript, "late");
        tracing::debug!("routed {prompt}");
        tracing::error!("routed {}", body);
        tracing::info!(small = count < 10, window_title = %w, "checked");
        scrawl_log(format!("deliver: sent to {}", pending.title));
        tracing::info!(ocr_text = %text, "local OCR");
    "#;
    let mut found = leaks(leaky);
    found.sort();
    assert_eq!(
        found,
        [
            "2: summary",
            "3: text",
            "4: transcript",
            "5: prompt",
            "6: body",
            "7: window_title",
            "8: title",
            "9: ocr_text"
        ]
    );
    let safe = r#"
        tracing::info!(summary_chars = summary.chars().count(), words, "written");
        tracing::info!(missing_transcript = reason.as_deref(), "finished");
        eprintln!("{text}");
    "#;
    assert!(leaks(safe).is_empty(), "{:?}", leaks(safe));
}
