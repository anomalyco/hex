//! Labs › Meeting tags: the user's own labels on a recording, kept in its
//! manifest and, while the lab is on, in the exported Markdown's YAML
//! frontmatter as `tags:`.

use std::path::Path;

use color_eyre::eyre::{Result, eyre};

use super::MeetingManifest;
use super::write::MeetingWrite;
use super::write::markdown::{RewritePolicy, rewrite};

/// At most this many tags on one recording.
pub const MAX_TAGS: usize = 20;
/// A tag longer than this many characters is cut.
const MAX_TAG_CHARS: usize = 64;

/// One tag as Hex keeps it: whitespace collapsed to single spaces, control
/// characters dropped, and at most [`MAX_TAG_CHARS`] characters. `None` when
/// nothing is left.
pub fn normalize_tag(raw: &str) -> Option<String> {
    let cleaned: String = raw
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let tag = cleaned
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(MAX_TAG_CHARS)
        .collect::<String>()
        .trim_end()
        .to_string();
    (!tag.is_empty()).then_some(tag)
}

/// Normalized tags in their order, each once regardless of case (the first
/// spelling wins), at most [`MAX_TAGS`].
pub fn normalize<S: AsRef<str>>(tags: impl IntoIterator<Item = S>) -> Vec<String> {
    let mut kept: Vec<String> = Vec::new();
    for tag in tags
        .into_iter()
        .filter_map(|tag| normalize_tag(tag.as_ref()))
    {
        if kept.len() == MAX_TAGS {
            break;
        }
        if !kept.iter().any(|seen| same_tag(seen, &tag)) {
            kept.push(tag);
        }
    }
    kept
}

/// Whether two tags are the same label, ignoring case.
pub fn same_tag(left: &str, right: &str) -> bool {
    left.to_lowercase() == right.to_lowercase()
}

/// Replaces a finished meeting's tags. While Labs › Meeting tags is on, the
/// exported Markdown's frontmatter follows; a missing export is left alone.
pub fn set_tags(id: &str, tags: &[String]) -> Result<MeetingManifest> {
    set_tags_in(&super::root()?.join(id), tags, crate::labs::meeting_tags())
}

pub(crate) fn set_tags_in(
    directory: &Path,
    tags: &[String],
    frontmatter: bool,
) -> Result<MeetingManifest> {
    let tags = normalize(tags);
    // A Markdown failure is the closure's value, not its error, so the
    // manifest still saves the tags (as a rename keeps its title).
    let (manifest, markdown_error) = MeetingWrite::claim(directory)?.update(|manifest| {
        // The recorder rewrites a recording's manifest as it finishes, which
        // would drop tags saved meanwhile.
        if manifest.status.is_active() || super::meeting_is_active(directory) != Some(false) {
            return Err(eyre!("Stop the recording before tagging it"));
        }
        manifest.tags = tags;
        let Some(path) = manifest
            .export_path
            .clone()
            .filter(|path| frontmatter && path.exists())
        else {
            return Ok(None);
        };
        let tags = manifest.tags.clone();
        let written = rewrite(
            &path,
            &mut manifest.export_sha256,
            RewritePolicy::MergeKnownSections,
            |markdown| apply_frontmatter(markdown, &tags),
        );
        Ok(written.err().inspect(|error| {
            tracing::warn!(%error, meeting = manifest.id, "could not tag meeting Markdown");
        }))
    })?;
    match markdown_error {
        Some(error) => Err(error.wrap_err("Tagged, but the Markdown was not updated")),
        None => Ok(manifest),
    }
}

/// `tags:` as a YAML block list, each tag double-quoted.
fn tags_block(tags: &[String]) -> String {
    let mut block = String::from("tags:\n");
    for tag in tags {
        let quoted = tag.replace('\\', "\\\\").replace('"', "\\\"");
        block.push_str(&format!("  - \"{quoted}\"\n"));
    }
    block
}

/// `markdown` with its frontmatter's `tags:` set to `tags`. Other
/// frontmatter keys stay as they are. A document without frontmatter gains
/// one only when there are tags, and one whose frontmatter held only tags
/// loses it once none are left.
pub(super) fn apply_frontmatter(markdown: &str, tags: &[String]) -> String {
    let lines: Vec<&str> = markdown.split_inclusive('\n').collect();
    let is_fence = |line: &str| line.trim_end() == "---";
    let close = lines
        .first()
        .filter(|line| is_fence(line))
        .and_then(|_| lines.iter().skip(1).position(|line| is_fence(line)))
        .map(|offset| offset + 1);
    let Some(close) = close else {
        if tags.is_empty() {
            return markdown.to_string();
        }
        return format!("---\n{}---\n\n{markdown}", tags_block(tags));
    };
    let mut kept = String::new();
    let mut placed = false;
    let mut in_tags = false;
    for line in &lines[1..close] {
        let continues = line.starts_with([' ', '\t', '-']) || line.trim().is_empty();
        if in_tags && continues {
            continue;
        }
        in_tags = false;
        if let Some(value) = line.strip_prefix("tags:") {
            in_tags = value.trim().is_empty();
            if !tags.is_empty() && !placed {
                kept.push_str(&tags_block(tags));
                placed = true;
            }
            continue;
        }
        kept.push_str(line);
    }
    if !tags.is_empty() && !placed {
        if !kept.is_empty() && !kept.ends_with('\n') {
            kept.push('\n');
        }
        kept.push_str(&tags_block(tags));
    }
    let rest: String = lines[close + 1..].concat();
    if kept.trim().is_empty() {
        return rest
            .strip_prefix("\r\n")
            .or_else(|| rest.strip_prefix('\n'))
            .unwrap_or(&rest)
            .to_string();
    }
    format!("{}{kept}{}{rest}", lines[0], lines[close])
}

/// A new export's frontmatter while Labs › Meeting tags is on.
pub(super) fn with_frontmatter(markdown: String, manifest: &MeetingManifest) -> String {
    if manifest.tags.is_empty() || !crate::labs::meeting_tags() {
        return markdown;
    }
    apply_frontmatter(&markdown, &manifest.tags)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tags(list: &[&str]) -> Vec<String> {
        list.iter().map(|tag| tag.to_string()).collect()
    }

    #[test]
    fn tags_are_trimmed_kept_once_and_capped() {
        assert_eq!(
            normalize(["  Acme ", "acme", "Website\n redesign", "", "Kickoff"]),
            tags(&["Acme", "Website redesign", "Kickoff"])
        );
        assert_eq!(normalize((0..30).map(|n| n.to_string())).len(), MAX_TAGS);
        assert_eq!(normalize_tag(&"x".repeat(100)).unwrap().chars().count(), 64);
    }

    #[test]
    fn a_document_without_frontmatter_gains_one_only_with_tags() {
        let doc = "# Kickoff\n\n## Transcript\n";
        assert_eq!(apply_frontmatter(doc, &[]), doc);
        let tagged = apply_frontmatter(doc, &tags(&["Acme", "Say \"hi\""]));
        assert_eq!(
            tagged,
            "---\ntags:\n  - \"Acme\"\n  - \"Say \\\"hi\\\"\"\n---\n\n# Kickoff\n\n## Transcript\n"
        );
        assert_eq!(apply_frontmatter(&tagged, &[]), doc);
    }

    #[test]
    fn other_frontmatter_keys_are_kept() {
        let doc = "---\nauthor: me\ntags:\n  - old\n  - older\nstatus: done\n---\n# Call\n";
        assert_eq!(
            apply_frontmatter(doc, &tags(&["Acme"])),
            "---\nauthor: me\ntags:\n  - \"Acme\"\nstatus: done\n---\n# Call\n"
        );
        assert_eq!(
            apply_frontmatter(doc, &[]),
            "---\nauthor: me\nstatus: done\n---\n# Call\n"
        );
        let inline = "---\ntags: [a, b]\n---\n# Call\n";
        assert_eq!(
            apply_frontmatter(inline, &tags(&["c"])),
            "---\ntags:\n  - \"c\"\n---\n# Call\n"
        );
        let untagged = "---\nauthor: me\n---\n# Call\n";
        assert_eq!(
            apply_frontmatter(untagged, &tags(&["c"])),
            "---\nauthor: me\ntags:\n  - \"c\"\n---\n# Call\n"
        );
    }

    /// A finished meeting with a Hex-written export, in its own folder.
    fn meeting(name: &str) -> (std::path::PathBuf, std::path::PathBuf, std::path::PathBuf) {
        let id = format!("tags-{name}-{}", std::process::id());
        let base = std::env::temp_dir().join(format!("hex-{id}"));
        let _ = std::fs::remove_dir_all(&base);
        let directory = base.join(&id);
        std::fs::create_dir_all(&directory).unwrap();
        let export = base.join("Kickoff.md");
        let markdown = "# Kickoff\n\n## Transcript\n\nHello.\n";
        std::fs::write(&export, markdown).unwrap();
        let manifest: MeetingManifest = serde_json::from_value(serde_json::json!({
            "schema_version": 1, "id": id, "title": "Kickoff", "status": "complete",
            "created_at_ms": 1_760_000_000_000_u64, "duration_ms": 60_000,
            "system": {"file": "system.wav", "samples": 0, "dropped_packets": 0},
            "microphone": {"file": "microphone.wav", "samples": 0, "dropped_packets": 0},
            "export_path": export,
            "export_sha256": super::super::text_sha256(markdown.as_bytes())
        }))
        .unwrap();
        super::super::write_manifest(&directory, &manifest).unwrap();
        (base, directory, export)
    }

    #[test]
    fn tagging_an_owned_export_writes_frontmatter_and_keeps_it_owned() {
        let (base, directory, export) = meeting("owned");
        let saved = set_tags_in(&directory, &tags(&["Acme", " acme ", "Kickoff"]), true).unwrap();
        assert_eq!(saved.tags, tags(&["Acme", "Kickoff"]));
        let on_disk = super::super::read_manifest(&directory).unwrap();
        assert_eq!(on_disk.tags, saved.tags);
        let text = std::fs::read_to_string(&export).unwrap();
        assert!(text.starts_with("---\ntags:\n  - \"Acme\"\n  - \"Kickoff\"\n---\n\n# Kickoff\n"));
        assert_eq!(on_disk.export_sha256, super::super::file_sha256(&export));
        // Removing every tag takes the frontmatter away again, still owned.
        let cleared = set_tags_in(&directory, &[], true).unwrap();
        assert!(cleared.tags.is_empty());
        assert_eq!(
            std::fs::read_to_string(&export).unwrap(),
            "# Kickoff\n\n## Transcript\n\nHello.\n"
        );
        assert_eq!(cleared.export_sha256, super::super::file_sha256(&export));
        std::fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn tagging_an_edited_export_merges_without_taking_ownership() {
        let (base, directory, export) = meeting("edited");
        let before = super::super::read_manifest(&directory)
            .unwrap()
            .export_sha256;
        std::fs::write(&export, "---\nauthor: me\n---\n# Kickoff\n\nMy notes.\n").unwrap();
        let saved = set_tags_in(&directory, &tags(&["Acme"]), true).unwrap();
        assert_eq!(
            std::fs::read_to_string(&export).unwrap(),
            "---\nauthor: me\ntags:\n  - \"Acme\"\n---\n# Kickoff\n\nMy notes.\n"
        );
        assert_eq!(saved.export_sha256, before);
        assert_ne!(saved.export_sha256, super::super::file_sha256(&export));
        std::fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn a_markdown_failure_still_saves_the_tags() {
        let (base, directory, export) = meeting("unreadable");
        std::fs::write(&export, [0xff, 0xfe, b'\n']).unwrap();
        let error = set_tags_in(&directory, &tags(&["Acme"]), true).unwrap_err();
        assert!(format!("{error:#}").contains("Tagged, but the Markdown was not updated"));
        assert_eq!(
            super::super::read_manifest(&directory).unwrap().tags,
            tags(&["Acme"])
        );
        assert_eq!(std::fs::read(&export).unwrap(), [0xff, 0xfe, b'\n']);
        std::fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn a_recording_meeting_is_not_tagged() {
        let (base, directory, _) = meeting("active");
        let mut manifest = super::super::read_manifest(&directory).unwrap();
        manifest.status = super::super::MeetingStatus::Transcribing;
        super::super::write_manifest(&directory, &manifest).unwrap();
        assert!(set_tags_in(&directory, &tags(&["Acme"]), true).is_err());
        assert!(
            super::super::read_manifest(&directory)
                .unwrap()
                .tags
                .is_empty()
        );
        std::fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn with_the_lab_off_the_export_is_left_alone() {
        let (base, directory, export) = meeting("off");
        let saved = set_tags_in(&directory, &tags(&["Acme"]), false).unwrap();
        assert_eq!(saved.tags, tags(&["Acme"]));
        assert!(!std::fs::read_to_string(&export).unwrap().contains("tags:"));
        std::fs::remove_dir_all(base).unwrap();
    }
}
