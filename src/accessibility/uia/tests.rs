//! UI Automation's attributes as snapshot nodes. Nothing here is a real
//! person or a real Slack id.

use super::*;

fn attributes(
    control_type: i32,
    name: Option<&str>,
    class: Option<&str>,
    id: Option<&str>,
) -> Attributes {
    Attributes {
        control_type,
        name: name.map(str::to_owned),
        class_name: class.map(str::to_owned),
        automation_id: id.map(str::to_owned),
    }
}

#[test]
fn a_grid_cell_reads_as_a_cell_with_its_dom_id_classes_and_label() {
    let tile = node(attributes(
        UIA_DataItemControlTypeId.0,
        Some("View Priya's profile"),
        Some("p-huddle_peer_tile  c-tile--active "),
        Some("huddle-grid-gridcell-c0nn_U0BBBBBBB02"),
    ));
    assert_eq!(tile.role.as_deref(), Some("AXCell"));
    assert_eq!(tile.title.as_deref(), Some("View Priya's profile"));
    assert_eq!(tile.value, None);
    assert_eq!(
        tile.dom_id.as_deref(),
        Some("huddle-grid-gridcell-c0nn_U0BBBBBBB02")
    );
    assert_eq!(tile.dom_classes, ["p-huddle_peer_tile", "c-tile--active"]);
}

#[test]
fn text_is_its_name_as_a_value() {
    let text = node(attributes(
        UIA_TextControlTypeId.0,
        Some("Priya"),
        None,
        None,
    ));
    assert_eq!(text.role.as_deref(), Some("AXStaticText"));
    assert_eq!(text.value.as_deref(), Some("Priya"));
    assert_eq!(text.title, None);
}

#[test]
fn blank_attributes_are_left_out_and_long_ones_keep_their_head() {
    let blank = node(attributes(
        UIA_GroupControlTypeId.0,
        Some("  "),
        Some(""),
        Some(""),
    ));
    assert_eq!(blank.role.as_deref(), Some("AXGroup"));
    assert_eq!((blank.title, blank.dom_id), (None, None));
    assert!(blank.dom_classes.is_empty());

    let long = "x".repeat(MAX_STRING_CHARS * 2);
    let classes = vec!["c"; MAX_CLASSES * 2].join(" ");
    let capped = node(attributes(0, Some(&long), Some(&classes), Some(&long)));
    assert_eq!(capped.role, None);
    assert_eq!(capped.title.unwrap().chars().count(), MAX_STRING_CHARS);
    assert_eq!(capped.dom_id.unwrap().chars().count(), MAX_STRING_CHARS);
    assert_eq!(capped.dom_classes.len(), MAX_CLASSES);
}

#[test]
fn the_window_limit_counts_only_wanted_windows() {
    // A browser's many other windows come first in z-order; the one wanted
    // sits after more of them than the limit, and is still found.
    let windows = (0..MAX_WINDOWS * 3).chain([1_000, 1_001]);
    assert_eq!(
        first_wanted(windows, |window| window >= 1_000),
        [1_000, 1_001]
    );
    // And no more than the limit of wanted windows are kept, in order.
    let kept = first_wanted(0..MAX_WINDOWS * 2, |_| true);
    assert_eq!(kept, (0..MAX_WINDOWS).collect::<Vec<_>>());
}
