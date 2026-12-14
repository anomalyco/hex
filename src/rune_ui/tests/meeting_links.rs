//! Labs › Links in meeting transcripts in a meeting's detail, headless: off,
//! a turn shows its Markdown as written; on, the link shows as its label and
//! is a Tab stop; selection mode shows the label without opening it.

use super::*;

const ID: &str = "preview-notes";
const SOURCE: &str = "see [the doc](https://example.com/doc) first";

fn window(lab: bool) -> Runtime<Ui> {
    let mut rt = runtime("meetings", true, PANE_SIZE);
    rt.state.settings.labs.meeting_transcript_links = lab;
    let meeting = rt
        .state
        .meetings
        .meetings
        .iter_mut()
        .find(|meeting| meeting.id == ID)
        .unwrap();
    let crate::rune_ui::meetings::Transcript::Loaded { turns, .. } = &meeting.transcript else {
        panic!("the fixture meeting has a transcript");
    };
    let mut turns = turns.to_vec();
    turns[0].text = SOURCE.into();
    meeting.transcript = crate::rune_ui::meetings::Transcript::loaded(turns);
    rt.state.meetings.selected = Some(ID.into());
    rt.invalidate();
    settle(&mut rt);
    rt
}

fn first_turn_text(rt: &Runtime<Ui>) -> String {
    rt.elements()
        .into_iter()
        .find(|e| e.path.contains("turn0") && e.key.as_deref() == Some("text"))
        .and_then(|e| e.text)
        .expect("the first turn's words are drawn")
}

/// The first turn's links: each one's URL, accessible name, and whether it
/// is a Tab stop.
fn first_turn_links(rt: &Runtime<Ui>) -> Vec<(String, String, bool)> {
    rt.elements()
        .into_iter()
        .filter(|e| e.path.contains("turn0") && e.role == "link")
        .map(|e| {
            (
                e.key.unwrap_or_default(),
                e.accessible_name.unwrap_or_default(),
                e.focusable,
            )
        })
        .collect()
}

#[test]
fn off_the_turn_shows_the_markdown_as_written() {
    let rt = window(false);
    assert_eq!(first_turn_text(&rt), SOURCE);
    assert!(first_turn_links(&rt).is_empty());
}

#[test]
fn on_the_link_shows_as_its_label_and_is_a_tab_stop() {
    let rt = window(true);
    assert_eq!(first_turn_text(&rt), "see the doc first");
    assert_eq!(
        first_turn_links(&rt),
        vec![(
            "https://example.com/doc".to_owned(),
            "the doc".to_owned(),
            true
        )]
    );
}

#[test]
fn selection_mode_shows_the_label_without_a_link() {
    let mut rt = window(true);
    tap(&mut rt, "meeting-select-lines");
    assert!(rt.state.meetings.selection.active());
    assert_eq!(first_turn_text(&rt), "see the doc first");
    assert!(
        first_turn_links(&rt).is_empty(),
        "pressing the row selects the turn, so its links don't open"
    );
    let row = rt
        .elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some("select-turn0"))
        .expect("the first turn is selectable");
    assert_eq!(row.description.as_deref(), Some("see the doc first"));
}
