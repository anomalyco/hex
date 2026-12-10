use std::fs;
use std::path::{Path, PathBuf};

use super::super::{MeetingListArgs, MeetingsCommand, meetings_to};
use super::*;

const NOW: u64 = 1_792_700_000_000;

/// A support folder holding a copy of the meeting fixtures.
fn support() -> PathBuf {
    let root = std::env::temp_dir().join(format!(
        "hex-meeting-tags-cli-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/meetings");
    for meeting in fs::read_dir(fixtures).unwrap().flatten() {
        let target = root.join("meetings").join(meeting.file_name());
        fs::create_dir_all(&target).unwrap();
        for file in fs::read_dir(meeting.path()).unwrap().flatten() {
            fs::copy(file.path(), target.join(file.file_name())).unwrap();
        }
    }
    root
}

fn run(root: &Path, command: MeetingsCommand, on: bool) -> Result<serde_json::Value> {
    let mut out = Vec::new();
    meetings_to(root, &command, NOW, on, &mut out)?;
    Ok(serde_json::from_slice(&out).unwrap())
}

fn add(id: &str, tag: &str) -> MeetingsCommand {
    MeetingsCommand::Tags(TagsCommand::Add {
        id: id.into(),
        tag: tag.into(),
        json: true,
    })
}

fn search(tag: Option<&str>) -> MeetingsCommand {
    MeetingsCommand::Search {
        query: "cron".into(),
        meeting: None,
        since: None,
        until: None,
        limit: 10,
        tag: tag.map(Into::into),
        json: true,
    }
}

fn ids(rows: &serde_json::Value, id: &str) -> Vec<String> {
    let mut ids: Vec<String> = rows
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row[id].as_str().unwrap().to_string())
        .collect();
    ids.dedup();
    ids
}

#[test]
fn tags_are_added_reused_listed_filtered_and_removed_like_the_picker() {
    let root = support();
    let weekly = "1790000000000-1001";
    let roadmap = "1790000500000-1002";

    let tagged = run(&root, add(weekly, "  Acme "), true).unwrap();
    assert_eq!(tagged["tags"], serde_json::json!(["Acme"]));
    run(&root, add(weekly, "Kickoff"), true).unwrap();
    // Another meeting reuses the existing spelling, whatever the case.
    let reused = run(&root, add(roadmap, "acme"), true).unwrap();
    assert_eq!(reused["tags"], serde_json::json!(["Acme"]));
    // Adding a tag the meeting has already changes nothing.
    let again = run(&root, add(weekly, "ACME"), true).unwrap();
    assert_eq!(again["tags"], serde_json::json!(["Acme", "Kickoff"]));

    let listed = run(
        &root,
        MeetingsCommand::Tags(TagsCommand::List {
            prefix: Some("AC".into()),
            json: true,
        }),
        true,
    )
    .unwrap();
    assert_eq!(
        listed["tags"],
        serde_json::json!([{"name": "Acme", "meetings": 2}])
    );

    // Rows carry their tags, `[]` for none, and `--tag` filters them.
    let list = |tag: Option<&str>| {
        run(
            &root,
            MeetingsCommand::List(MeetingListArgs {
                tag: tag.map(Into::into),
                json: true,
                ..Default::default()
            }),
            true,
        )
        .unwrap()
    };
    let all = list(None);
    let untagged = all["meetings"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["id"] == "1790001000000-1003")
        .unwrap();
    assert_eq!(untagged["tags"], serde_json::json!([]));
    assert_eq!(ids(&list(Some("kickoff"))["meetings"], "id"), [weekly]);

    // `--tag` narrows which meetings are searched; hits are still words.
    let everywhere = run(&root, search(None), true).unwrap();
    assert!(everywhere["meetings_searched"].as_u64().unwrap() > 1);
    let acme = run(&root, search(Some("ACME")), true).unwrap();
    assert_eq!(acme["meetings_searched"], 2);
    let hits = acme["hits"].as_array().unwrap();
    assert!(!hits.is_empty());
    assert!(
        hits.iter().all(|hit| hit["meeting"]["id"] == weekly),
        "{acme}"
    );
    assert!(
        hits[0]["snippet"].as_str().unwrap().contains("**"),
        "{acme}"
    );

    // Removing ignores case and leaves the other tags alone.
    let removed = run(
        &root,
        MeetingsCommand::Tags(TagsCommand::Remove {
            id: weekly.into(),
            tag: "acme".into(),
            json: true,
        }),
        true,
    )
    .unwrap();
    assert_eq!(removed["tags"], serde_json::json!(["Kickoff"]));
    let manifest: serde_json::Value = serde_json::from_slice(
        &fs::read(root.join("meetings").join(weekly).join("manifest.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(manifest["tags"], serde_json::json!(["Kickoff"]));
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn with_the_lab_off_tags_are_refused_and_rows_have_no_tags_field() {
    let root = support();
    let error = run(&root, add("1790000000000-1001", "Acme"), false).unwrap_err();
    assert!(
        error.to_string().contains("hex labs on meeting-tags"),
        "{error}"
    );
    assert!(run(&root, search(Some("Acme")), false).is_err());
    let list = run(
        &root,
        MeetingsCommand::List(MeetingListArgs {
            json: true,
            ..Default::default()
        }),
        false,
    )
    .unwrap();
    assert!(list["meetings"][0].get("tags").is_none(), "{list}");
    let manifest =
        fs::read_to_string(root.join("meetings/1790000000000-1001/manifest.json")).unwrap();
    assert!(!manifest.contains("Acme"));
    let _ = fs::remove_dir_all(&root);
}
