//! Labs › Meeting details in Markdown: the exported Markdown's YAML
//! frontmatter also names the meeting's id, start, duration, named
//! participants, and calendar attendees, so a tool reading the export folder
//! can pick meetings without opening every transcript (issue 4333).

use super::MeetingManifest;

/// The frontmatter keys this lab writes, in the order they appear.
const KEYS: [&str; 5] = [
    "id",
    "started",
    "duration_seconds",
    "participants",
    "attendees",
];

/// A new export's frontmatter while Labs › Meeting details in Markdown is on.
pub(super) fn with_frontmatter(markdown: String, manifest: &MeetingManifest) -> String {
    if !crate::labs::meeting_export_details() {
        return markdown;
    }
    apply_frontmatter(&markdown, manifest)
}

/// `markdown` with this lab's keys set from `manifest`. Other frontmatter
/// keys (such as `tags:`) stay as they are, after these.
pub(super) fn apply_frontmatter(markdown: &str, manifest: &MeetingManifest) -> String {
    let block = details_block(manifest);
    let lines: Vec<&str> = markdown.split_inclusive('\n').collect();
    let is_fence = |line: &str| line.trim_end() == "---";
    let close = lines
        .first()
        .filter(|line| is_fence(line))
        .and_then(|_| lines.iter().skip(1).position(|line| is_fence(line)))
        .map(|offset| offset + 1);
    let Some(close) = close else {
        return format!("---\n{block}---\n\n{markdown}");
    };
    let mut kept = String::new();
    let mut in_ours = false;
    for line in &lines[1..close] {
        let continues = line.starts_with([' ', '\t', '-']) || line.trim().is_empty();
        if in_ours && continues {
            continue;
        }
        in_ours = KEYS.iter().any(|key| {
            line.strip_prefix(key)
                .is_some_and(|rest| rest.starts_with(':'))
        });
        if !in_ours {
            kept.push_str(line);
        }
    }
    if !kept.is_empty() && !kept.ends_with('\n') {
        kept.push('\n');
    }
    let rest: String = lines[close + 1..].concat();
    format!("{}{block}{kept}{}{rest}", lines[0], lines[close])
}

/// The lab's keys as YAML, strings double-quoted.
fn details_block(manifest: &MeetingManifest) -> String {
    let mut block = format!("id: {}\n", quoted(&manifest.id));
    block.push_str(&format!(
        "started: {}\n",
        quoted(&utc_iso(manifest.created_at_ms))
    ));
    if let Some(duration) = manifest.duration_ms {
        block.push_str(&format!("duration_seconds: {}\n", duration / 1_000));
    }
    let participants = names(
        manifest
            .speakers
            .0
            .iter()
            .filter_map(|speaker| speaker.name.as_ref())
            .map(|name| name.as_str()),
    );
    block.push_str(&list("participants", &participants));
    let attendees = names(
        manifest
            .calendar
            .iter()
            .flat_map(|calendar| calendar.attendees.iter())
            .map(String::as_str),
    );
    if !attendees.is_empty() {
        block.push_str(&list("attendees", &attendees));
    }
    block
}

/// Each nonblank name once, ignoring case, control characters made spaces.
fn names<'a>(raw: impl Iterator<Item = &'a str>) -> Vec<String> {
    let mut kept: Vec<String> = Vec::new();
    for name in raw {
        let name = name
            .chars()
            .map(|c| if c.is_control() { ' ' } else { c })
            .collect::<String>()
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        if !name.is_empty()
            && !kept
                .iter()
                .any(|seen| seen.to_lowercase() == name.to_lowercase())
        {
            kept.push(name);
        }
    }
    kept
}

/// `key:` as a YAML block list, or `key: []` when empty.
fn list(key: &str, items: &[String]) -> String {
    if items.is_empty() {
        return format!("{key}: []\n");
    }
    let mut block = format!("{key}:\n");
    for item in items {
        block.push_str(&format!("  - {}\n", quoted(item)));
    }
    block
}

fn quoted(text: &str) -> String {
    format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\""))
}

/// `2026-12-22T13:48:49Z` for a Unix time in milliseconds.
fn utc_iso(milliseconds: u64) -> String {
    let seconds = milliseconds / 1_000;
    let days = (seconds / 86_400) as i64;
    let of_day = seconds % 86_400;
    // Howard Hinnant's days-to-civil, for the proleptic Gregorian calendar.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        of_day / 3_600,
        of_day / 60 % 60,
        of_day % 60
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn utc_times_are_iso_8601() {
        assert_eq!(utc_iso(0), "1970-01-01T00:00:00Z");
        assert_eq!(utc_iso(1_798_033_729_000), "2026-12-23T13:48:49Z");
        assert_eq!(utc_iso(951_782_400_000), "2000-02-29T00:00:00Z");
    }

    fn manifest() -> MeetingManifest {
        let track = serde_json::json!({
            "file": "system.wav", "sample_rate": 16000, "first_pts_us": 0,
            "last_pts_us": 0, "first_arrival_us": 0, "samples": 0, "dropped_packets": 0
        });
        let mut manifest: MeetingManifest = serde_json::from_value(serde_json::json!({
            "schema_version": 1,
            "id": "1798033729000-1001",
            "title": "Launch sync",
            "status": "complete",
            "created_at_ms": 1_798_033_729_000u64,
            "duration_ms": 1_805_400,
            "system": track,
            "microphone": track,
            "echo_suppressed_utterances": 0,
            "calendar": { "title": "Launch sync", "attendees": ["Alex Kim", " ", "Sam \"S\" Lee"] }
        }))
        .unwrap();
        let alex = super::super::speakers::SpeakerName::parse("Alex Kim").unwrap();
        let priya = super::super::speakers::SpeakerName::parse("Priya").unwrap();
        let source = super::super::speakers::NameSource::CallApp;
        manifest.speakers.add(alex, source);
        manifest.speakers.add(priya, source);
        manifest
    }

    const DETAILS: &str = concat!(
        "id: \"1798033729000-1001\"\n",
        "started: \"2026-12-23T13:48:49Z\"\n",
        "duration_seconds: 1805\n",
        "participants:\n  - \"Alex Kim\"\n  - \"Priya\"\n",
        "attendees:\n  - \"Alex Kim\"\n  - \"Sam \\\"S\\\" Lee\"\n",
    );

    #[test]
    fn a_document_gains_details_and_keeps_its_other_keys() {
        let doc = "# Launch sync\n\n## Transcript\n";
        let added = apply_frontmatter(doc, &manifest());
        assert_eq!(added, format!("---\n{DETAILS}---\n\n{doc}"));
        // Rewriting replaces the old details and leaves tags alone.
        let tagged = "---\nid: \"old\"\nparticipants:\n  - \"Gone\"\ntags:\n  - \"Acme\"\n---\n\n# Launch sync\n";
        assert_eq!(
            apply_frontmatter(tagged, &manifest()),
            format!("---\n{DETAILS}tags:\n  - \"Acme\"\n---\n\n# Launch sync\n")
        );
        assert_eq!(apply_frontmatter(&added, &manifest()), added);
    }

    #[test]
    fn names_are_cleaned_and_kept_once() {
        assert_eq!(
            names(["Alex", " alex ", "", "Priya\n Shah"].into_iter()),
            vec!["Alex".to_string(), "Priya Shah".to_string()]
        );
    }
}
