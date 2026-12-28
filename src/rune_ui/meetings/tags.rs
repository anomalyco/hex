//! Labs › Meeting tags in the Meetings pane: a finished recording's tags
//! under its title, the editor that adds them (suggesting tags used on other
//! recordings) and removes them, and the Recordings list's tag filter.

use super::*;
use crate::meeting::tags::{normalize, normalize_tag, same_tag};

/// Suggestions shown under the tag field at once.
const SUGGESTIONS: usize = 5;

pub(super) static TAG_ICON: rune::Icon = rune::Icon {
    name: "hex-tag",
    view: 16.0,
    body: r#"<path d="M2.5 3.5a1 1 0 0 1 1-1h4.1l5.9 5.9a1 1 0 0 1 0 1.4l-3.7 3.7a1 1 0 0 1-1.4 0L2.5 7.6z" fill="none" stroke="currentColor" stroke-width="1.3" stroke-linejoin="round"/><circle cx="5.5" cy="5.5" r="1.1" fill="currentColor"/>"#,
};

/// Whether the pane shows and edits tags.
pub(super) fn on(ui: &Ui) -> bool {
    crate::labs::Feature::MeetingTags.on(&ui.settings)
}

/// Every tag on any recording, once regardless of case, sorted.
pub(super) fn known(pane: &MeetingsPane) -> Vec<String> {
    let mut tags = normalize(pane.meetings.iter().flat_map(|meeting| meeting.tags.iter()));
    tags.sort_by_key(|tag| tag.to_lowercase());
    tags
}

/// Known tags for what is typed: those starting with it first, then those
/// containing it, leaving out tags the meeting already has.
pub(super) fn suggestions(known: &[String], typed: &str, attached: &[String]) -> Vec<String> {
    let typed = typed.trim().to_lowercase();
    if typed.is_empty() {
        return Vec::new();
    }
    let free = |tag: &&String| !attached.iter().any(|have| same_tag(have, tag));
    let lower = |tag: &String| tag.to_lowercase();
    let starts = known
        .iter()
        .filter(free)
        .filter(|tag| lower(tag).starts_with(&typed));
    let contains = known.iter().filter(free).filter(|tag| {
        let tag = lower(tag);
        !tag.starts_with(&typed) && tag.contains(&typed)
    });
    starts.chain(contains).take(SUGGESTIONS).cloned().collect()
}

/// What Enter adds for `typed`: the known tag it names, else the first
/// suggestion that starts with it, else `typed` itself as a new tag. A tag
/// that only contains `typed` mid-word is never picked by Enter.
pub(super) fn submitted(known: &[String], typed: &str, attached: &[String]) -> Option<String> {
    let typed = normalize_tag(typed)?;
    if let Some(tag) = known.iter().find(|tag| same_tag(tag, &typed)) {
        return Some(tag.clone());
    }
    let lower = typed.to_lowercase();
    Some(
        suggestions(known, &typed, attached)
            .into_iter()
            .find(|tag| tag.to_lowercase().starts_with(&lower))
            .unwrap_or(typed),
    )
}

/// Whether `meeting` shows the list's tag filter.
pub(super) fn matches_filter(meeting: &Meeting, filter: Option<&str>) -> bool {
    filter.is_none_or(|filter| meeting.tags.iter().any(|tag| same_tag(tag, filter)))
}

/// Saves `tags` on the meeting. Both hosts carry `SetTags` out before
/// `ask` returns, so once it succeeds the pane's copy takes the new list
/// right away, and keeps it over listings scanned before the save, so a
/// second quick add or remove builds on the first instead of undoing it.
fn send(ui: &mut Ui, id: &str, tags: Vec<String>) {
    let tags = normalize(tags);
    let saved = ask(
        ui,
        MeetingRequest::SetTags {
            id: id.to_string(),
            tags: tags.clone(),
        },
    );
    if !saved {
        return;
    }
    if let Some(meeting) = ui.meetings.meetings.iter_mut().find(|m| m.id == id) {
        meeting.tags = tags.clone();
    }
    ui.meetings
        .saved_tags
        .insert(id.to_string(), (tags, std::time::Instant::now()));
}

/// How long a save outranks listings that don't show it yet: a few of the
/// feed's one-second rescans, so a change made elsewhere still shows soon.
const SAVED_FOR: std::time::Duration = std::time::Duration::from_secs(5);

/// Tags the pane saved, by meeting, with when they were saved.
pub(super) type Saved = std::collections::HashMap<String, (Vec<String>, std::time::Instant)>;

/// Applies tags saved from the pane to a fresh listing until the listing
/// reports them itself, and forgets those of meetings that are gone or
/// saved more than [`SAVED_FOR`] ago.
pub(super) fn keep_saved(saved: &mut Saved, meetings: &mut [Meeting]) {
    saved.retain(|id, (tags, at)| {
        let Some(meeting) = meetings.iter_mut().find(|meeting| &meeting.id == id) else {
            return false;
        };
        if meeting.tags == *tags || at.elapsed() > SAVED_FOR {
            return false;
        }
        meeting.tags = tags.clone();
        true
    });
}

fn add(ui: &mut Ui, id: &str, tag: String) {
    let Some(meeting) = ui.meetings.meeting(id) else {
        return;
    };
    let mut tags = meeting.tags.clone();
    if !tags.iter().any(|have| same_tag(have, &tag)) {
        tags.push(tag);
        send(ui, id, tags);
    }
    ui.meetings.tag_draft = TextEdit::default();
}

fn remove(ui: &mut Ui, id: &str, tag: &str) {
    let Some(meeting) = ui.meetings.meeting(id) else {
        return;
    };
    let tags = meeting
        .tags
        .iter()
        .filter(|have| !same_tag(have, tag))
        .cloned()
        .collect();
    send(ui, id, tags);
}

fn submit(ui: &mut Ui) {
    let Some(id) = ui.meetings.tagging.clone() else {
        return;
    };
    let attached = ui
        .meetings
        .meeting(&id)
        .map(|meeting| meeting.tags.clone())
        .unwrap_or_default();
    let known = known(&ui.meetings);
    if let Some(tag) = submitted(&known, &ui.meetings.tag_draft.text, &attached) {
        add(ui, &id, tag);
    }
}

fn start(ui: &mut Ui, tx: &mut Tx, id: String) {
    ui.meetings.tagging = Some(id);
    ui.meetings.tag_draft = TextEdit::default();
    ui.meetings.renaming = None;
    ui.open = None;
    tx.focus("meeting-tag-field", false);
}

fn small(label: &str, variant: ButtonVariant) -> Button {
    Button::new(label)
        .variant(variant)
        .control_size(ControlSize::Small)
}

/// The meeting's tags under its title: each tag filters the list by it,
/// and Edit tags opens the editor. `None` while the lab is off or the
/// meeting is still recording.
pub(super) fn block(ui: &Ui, p: Paint, meeting: &Meeting) -> Option<El> {
    if !on(ui) || meeting.status.is_active() {
        return None;
    }
    let pane = &ui.meetings;
    if pane.tagging.as_deref() == Some(meeting.id.as_str()) {
        return Some(editor(ui, p, meeting));
    }
    let id = meeting.id.clone();
    let edit = small(
        if meeting.tags.is_empty() {
            tr("Add tag")
        } else {
            tr("Edit tags")
        },
        ButtonVariant::GhostMuted,
    )
    .icon(&TAG_ICON)
    .on_press(move |ui: &mut Ui, tx: &mut Tx| start(ui, tx, id.clone()))
    .build(p.k)
    .key("meeting-edit-tags");
    let tags = meeting.tags.iter().enumerate().map(|(index, tag)| {
        let filter = tag.clone();
        small(tag, ButtonVariant::Neutral)
            .pressed(
                pane.tag_filter
                    .as_deref()
                    .is_some_and(|on| same_tag(on, tag)),
            )
            .help(tr("Show recordings with this tag"))
            .on_press(move |ui: &mut Ui| ui.meetings.tag_filter = Some(filter.clone()))
            .build(p.k)
            .key(format!("meeting-tag-{index}"))
    });
    Some(
        row()
            .key("meeting-tags")
            .label(tr("Tags"))
            .flex_wrap()
            .gap(6.0)
            .center_y()
            .children(tags)
            .child(edit),
    )
}

/// The open editor: the tags with their remove buttons, the field, the
/// suggestions for what is typed, and Done.
fn editor(ui: &Ui, p: Paint, meeting: &Meeting) -> El {
    let pane = &ui.meetings;
    let id = meeting.id.clone();
    let attached = meeting.tags.iter().enumerate().map(|(index, tag)| {
        let (id, tag_name) = (id.clone(), tag.clone());
        small(tag, ButtonVariant::Neutral)
            .icon(p.k.glyph.close)
            .help(tr_fill("Remove {}", tag))
            .on_press(move |ui: &mut Ui| remove(ui, &id, &tag_name))
            .build(p.k)
            .key(format!("meeting-remove-tag-{index}"))
    });
    let full = meeting.tags.len() >= crate::meeting::tags::MAX_TAGS;
    let field = (!full).then(|| {
        TextInput::new(&pane.tag_draft)
            .label(tr("Add tag"))
            .placeholder(tr("Add tag"))
            .width(Some(180.0))
            .on_edit(|ui: &mut Ui| &mut ui.meetings.tag_draft)
            .on_submit(|ui: &mut Ui, _| submit(ui))
            .build(p.k)
            .key("meeting-tag-field")
    });
    let done = small(tr("Done"), ButtonVariant::Neutral)
        .on_press(|ui: &mut Ui| {
            // Done keeps what is typed, as Return does, then closes.
            submit(ui);
            ui.meetings.tagging = None;
        })
        .build(p.k)
        .key("meeting-tags-done");
    let typed = pane.tag_draft.text.trim();
    let known = known(pane);
    let offered = suggestions(&known, typed, &meeting.tags);
    let new_tag = normalize_tag(typed).filter(|typed| {
        !known.iter().any(|tag| same_tag(tag, typed))
            && !meeting.tags.iter().any(|tag| same_tag(tag, typed))
    });
    let mut choices: Vec<El> = offered
        .into_iter()
        .enumerate()
        .map(|(index, tag)| {
            let (id, label) = (id.clone(), tag.clone());
            small(&label, ButtonVariant::GhostMuted)
                .icon(&TAG_ICON)
                .on_press(move |ui: &mut Ui| add(ui, &id, tag.clone()))
                .build(p.k)
                .key(format!("meeting-tag-suggestion-{index}"))
        })
        .collect();
    if let Some(tag) = new_tag.filter(|_| !full) {
        let id = id.clone();
        choices.push(
            small(&tr_fill("Add “{}”", &tag), ButtonVariant::GhostMuted)
                .on_press(move |ui: &mut Ui| add(ui, &id, tag.clone()))
                .build(p.k)
                .key("meeting-tag-new"),
        );
    }
    col()
        .key("meeting-tags")
        .label(tr("Tags"))
        .gap(8.0)
        .child(
            row()
                .key("meeting-tags-editing")
                .flex_wrap()
                .gap(6.0)
                .center_y()
                .children(attached)
                .children(field)
                .child(done),
        )
        .children((!choices.is_empty()).then(|| {
            row()
                .key("meeting-tag-suggestions")
                .flex_wrap()
                .gap(6.0)
                .center_y()
                .children(choices)
        }))
}

/// The Recordings list's tag filter beside search: All recordings or one
/// tag. `None` while the lab is off or no recording has a tag.
pub(super) fn filter(ui: &Ui, p: Paint, layer: &mut Vec<El>) -> Option<El> {
    if !on(ui) {
        return None;
    }
    let pane = &ui.meetings;
    let known = known(pane);
    if known.is_empty() {
        return None;
    }
    let open = ui.open == Some(Menu::MeetingTagFilter);
    let current = pane.tag_filter.as_deref();
    let mut menu = KitMenu::new("meeting-tag-filter-menu")
        .placement(Placement::BottomEnd)
        .gutter(4.0)
        .min_width(180.0)
        .open(open)
        .on_close(|ui: &mut Ui| ui.open = None)
        .item(
            MenuItem::new(tr("All recordings"))
                .checked(current.is_none())
                .on_select(|ui: &mut Ui| {
                    ui.open = None;
                    ui.meetings.tag_filter = None;
                }),
        )
        .separator();
    for tag in known {
        let checked = current.is_some_and(|on| same_tag(on, &tag));
        menu = menu.item(MenuItem::new(tag.clone()).checked(checked).on_select(
            move |ui: &mut Ui| {
                ui.open = None;
                ui.meetings.tag_filter = Some(tag.clone());
            },
        ));
    }
    let trigger = ld::quiet_action(
        p,
        "meeting-tag-filter",
        &TAG_ICON,
        current,
        tr("Filter by tag"),
        Some(open),
        |ui: &mut Ui, _| {
            ui.open = (ui.open != Some(Menu::MeetingTagFilter)).then_some(Menu::MeetingTagFilter);
        },
    );
    Some(menu.trigger(trigger).build(p.k, layer))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tags(list: &[&str]) -> Vec<String> {
        list.iter().map(|tag| tag.to_string()).collect()
    }

    #[test]
    fn typing_suggests_tags_from_other_recordings() {
        let known = tags(&["Acme", "Kickoff", "Website redesign", "Backpack"]);
        assert_eq!(suggestions(&known, "ac", &[]), tags(&["Acme", "Backpack"]));
        assert_eq!(
            suggestions(&known, "ac", &tags(&["acme"])),
            tags(&["Backpack"])
        );
        assert!(suggestions(&known, "  ", &[]).is_empty());
    }

    #[test]
    fn enter_reuses_a_known_tag_or_adds_a_new_one() {
        let known = tags(&["Acme", "Kickoff"]);
        assert_eq!(submitted(&known, "Ac", &[]).as_deref(), Some("Acme"));
        assert_eq!(
            submitted(&known, "kickoff", &[]).as_deref(),
            Some("Kickoff")
        );
        assert_eq!(
            submitted(&known, " Q3  plan ", &[]).as_deref(),
            Some("Q3 plan")
        );
        assert_eq!(submitted(&known, "   ", &[]), None);
        // Only a mid-word match: Enter adds what was typed.
        let backpack = tags(&["Backpack"]);
        assert_eq!(submitted(&backpack, "ac", &[]).as_deref(), Some("ac"));
        assert_eq!(
            submitted(&backpack, "back", &[]).as_deref(),
            Some("Backpack")
        );
    }

    /// A listing scanned before a save still shows the old tags; the pane
    /// keeps the saved ones until a listing reports them.
    #[test]
    fn saved_tags_outlast_a_stale_listing() {
        let mut meetings = MeetingsPane::fixture().meetings;
        let now = std::time::Instant::now();
        let mut saved = Saved::new();
        saved.insert("preview-notes".to_string(), (tags(&["Acme"]), now));
        saved.insert("gone".to_string(), (tags(&["Old"]), now));
        keep_saved(&mut saved, &mut meetings);
        assert_eq!(meetings[1].tags, tags(&["Acme"]));
        assert_eq!(saved.len(), 1, "a meeting that is gone is forgotten");
        // Once a listing reports the saved tags, the pane stops overriding.
        keep_saved(&mut saved, &mut meetings);
        assert!(saved.is_empty());
        // A save that no listing ever confirms stops overriding in time.
        let mut fresh = MeetingsPane::fixture().meetings;
        if let Some(long_ago) = now.checked_sub(SAVED_FOR * 2) {
            saved.insert("preview-notes".to_string(), (tags(&["Acme"]), long_ago));
            keep_saved(&mut saved, &mut fresh);
            assert_eq!(fresh[1].tags, tags(&["Anomaly Arcade", "Kickoff"]));
            assert!(saved.is_empty());
        }
    }

    #[test]
    fn the_filter_keeps_recordings_with_the_tag() {
        let pane = MeetingsPane::fixture();
        let shown = |filter: Option<&str>| {
            pane.meetings
                .iter()
                .filter(|meeting| matches_filter(meeting, filter))
                .map(|meeting| meeting.id.as_str())
                .collect::<Vec<_>>()
        };
        assert_eq!(shown(None).len(), pane.meetings.len());
        assert_eq!(
            shown(Some("anomaly arcade")),
            ["preview-notes", "preview-design"]
        );
        assert_eq!(shown(Some("Kickoff")), ["preview-notes"]);
        assert_eq!(known(&pane), tags(&["Anomaly Arcade", "Design", "Kickoff"]));
    }
}
