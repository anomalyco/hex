//! `hex meetings tags`: Labs › Meeting tags from the command line, with the
//! Meetings pane's rules: a tag is reused whatever its case, other tags stay
//! as they are, and the exported Markdown's frontmatter follows.

use std::io::Write;

use clap::Subcommand;
use color_eyre::eyre::{Result, eyre};

use crate::meeting::query::Library;
use crate::meeting::tags::{MAX_TAGS, normalize, normalize_tag, same_tag, set_tags_in};

#[derive(Subcommand, Debug)]
pub enum TagsCommand {
    /// List the tags on any meeting, sorted, each once regardless of case.
    List {
        /// Only tags starting with this, ignoring case.
        #[arg(long)]
        prefix: Option<String>,
        #[arg(long)]
        json: bool,
    },
    /// Tag a finished meeting, by id, unique prefix, or latest. A tag
    /// another meeting has, in any case, is reused as it is spelled there.
    Add {
        id: String,
        tag: String,
        #[arg(long)]
        json: bool,
    },
    /// Remove a tag (ignoring case) from a meeting, by id, unique prefix, or
    /// latest. Its other tags stay.
    Remove {
        id: String,
        tag: String,
        #[arg(long)]
        json: bool,
    },
}

/// Whether Labs › Meeting tags is on in the saved settings (this command
/// never applies them to the process). Unreadable settings read off.
pub(super) fn saved_on() -> bool {
    crate::app_settings::AppSettings::read()
        .is_ok_and(|settings| crate::labs::Feature::MeetingTags.saved_on(&settings))
}

/// Tag filters and edits are refused while Labs › Meeting tags is off.
pub(super) fn require_tags(on: bool) -> Result<()> {
    if on {
        Ok(())
    } else {
        Err(eyre!(
            "Meeting tags are a Labs feature and are off. Turn them on with `hex labs on meeting-tags` or in Settings › Labs."
        ))
    }
}

/// Every tag on any meeting with how many meetings carry it, once regardless
/// of case (the newest meeting's spelling wins), sorted ignoring case.
fn known(library: &Library) -> Result<Vec<(String, usize)>> {
    let meetings = library.scan()?.meetings;
    let mut tags = normalize_all(
        meetings
            .iter()
            .flat_map(|meeting| meeting.manifest.tags.iter()),
    );
    tags.sort_by_key(|tag| tag.to_lowercase());
    Ok(tags
        .into_iter()
        .map(|tag| {
            let count = meetings
                .iter()
                .filter(|meeting| {
                    meeting
                        .manifest
                        .tags
                        .iter()
                        .any(|have| same_tag(have, &tag))
                })
                .count();
            (tag, count)
        })
        .collect())
}

/// Like [`normalize`], without its cap on how many tags one meeting has.
fn normalize_all<'a>(tags: impl Iterator<Item = &'a String>) -> Vec<String> {
    let mut kept: Vec<String> = Vec::new();
    for tag in tags.filter_map(|tag| normalize_tag(tag)) {
        if !kept.iter().any(|seen| same_tag(seen, &tag)) {
            kept.push(tag);
        }
    }
    kept
}

/// The tags `meeting` has after adding `typed`, spelled as another meeting
/// already spells it.
fn added(current: &[String], typed: &str, known: &[(String, usize)]) -> Result<Vec<String>> {
    let tag = normalize_tag(typed).ok_or_else(|| eyre!("The tag is empty."))?;
    if current.iter().any(|have| same_tag(have, &tag)) {
        return Ok(current.to_vec());
    }
    if current.len() >= MAX_TAGS {
        return Err(eyre!("A meeting has at most {MAX_TAGS} tags."));
    }
    let tag = known
        .iter()
        .find(|(name, _)| same_tag(name, &tag))
        .map_or(tag, |(name, _)| name.clone());
    Ok(current.iter().cloned().chain([tag]).collect())
}

/// The tags `meeting` has after removing `typed`, ignoring case.
fn removed(current: &[String], typed: &str) -> Result<Vec<String>> {
    let tag = normalize_tag(typed).ok_or_else(|| eyre!("The tag is empty."))?;
    Ok(current
        .iter()
        .filter(|have| !same_tag(have, &tag))
        .cloned()
        .collect())
}

pub(super) fn run(library: &Library, command: &TagsCommand, out: &mut impl Write) -> Result<()> {
    match command {
        TagsCommand::List { prefix, json } => {
            let prefix = prefix.as_deref().unwrap_or_default().trim().to_lowercase();
            let tags: Vec<_> = known(library)?
                .into_iter()
                .filter(|(tag, _)| tag.to_lowercase().starts_with(&prefix))
                .collect();
            if *json {
                let tags: Vec<_> = tags
                    .iter()
                    .map(|(name, meetings)| serde_json::json!({"name": name, "meetings": meetings}))
                    .collect();
                return super::write_json(out, &serde_json::json!({"version": 1, "tags": tags}));
            }
            if tags.is_empty() {
                writeln!(out, "No tags.")?;
            }
            for (tag, meetings) in tags {
                writeln!(out, "{tag} ({meetings})")?;
            }
            Ok(())
        }
        TagsCommand::Add { id, tag, json } | TagsCommand::Remove { id, tag, json } => {
            let meeting = super::resolve(library, id)?;
            let current = &meeting.manifest.tags;
            let tags = match command {
                TagsCommand::Add { .. } => added(current, tag, &known(library)?)?,
                _ => removed(current, tag)?,
            };
            let tags = if normalize(&tags) == *current {
                tags
            } else {
                set_tags_in(&library.root().join(&meeting.id), &tags, true)?.tags
            };
            if *json {
                return super::write_json(
                    out,
                    &serde_json::json!({"version": 1, "id": meeting.id, "tags": tags}),
                );
            }
            if tags.is_empty() {
                writeln!(out, "{} has no tags.", meeting.id)?;
            } else {
                writeln!(out, "{}: {}", meeting.id, tags.join(", "))?;
            }
            Ok(())
        }
    }
}

#[cfg(test)]
#[path = "tags_tests.rs"]
mod tests;
