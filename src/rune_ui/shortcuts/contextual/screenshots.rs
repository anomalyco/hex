//! Fixed keys on macOS screenshot surfaces, gated by the Labs that own them.

use super::super::{Entry, Ui};
use super::keys;
use crate::labs::Feature;

const PICKER: &str = "Screenshot picker and recording toolbar";
const CARDS: &str = "Screenshot thumbnails, history and pinned images";
const EDITOR: &str = "Screenshot editor";

pub(super) fn append(ui: &Ui, rows: &mut Vec<Entry>) {
    if !keys::is_mac(ui) {
        return;
    }
    let stills = keys::lab_on(ui, Feature::Screenshots);
    let recording = keys::lab_on(ui, Feature::ScreenRecording);
    if !stills && !recording {
        return;
    }
    let unified = stills && crate::labs::unified_picker(keys::lab_on(ui, Feature::UnifiedCapture));
    append_picker(ui, rows, recording, unified);
    append_cards(ui, rows, stills, recording);
    append_editor(ui, rows, stills, recording);
}

fn append_picker(ui: &Ui, rows: &mut Vec<Entry>, recording: bool, unified: bool) {
    rows.push(Entry::new(
        "shortcuts-screenshot-toggle-target",
        PICKER,
        "Switch area and window",
        "",
        keys::parts(&["Space"]),
        "space toggle switch area window picker screenshot recording",
    ));
    if unified {
        rows.push(Entry::new(
            "shortcuts-screenshot-flip-purpose",
            PICKER,
            "Switch screenshot and recording",
            "",
            keys::parts(&["Tab"]),
            "tab flip switch screenshot recording text unified capture mode",
        ));
        rows.push(Entry::new(
            "shortcuts-screenshot-full-display",
            PICKER,
            "Capture the full display",
            "",
            keys::parts(&[keys::enter(ui)]),
            "return enter full screen display shoot capture unified picker",
        ));
        if keys::annotate_on(ui) {
            rows.push(Entry::new(
                "shortcuts-screenshot-annotate-target",
                PICKER,
                "Annotate the target",
                "Hold",
                keys::parts(&[keys::shift(ui)]),
                "shift hold annotate target window unified picker",
            ));
        }
    }
    if recording && !unified {
        rows.push(Entry::new(
            "shortcuts-screenshot-record-target",
            PICKER,
            "Start recording the displayed target",
            "",
            keys::parts(&[keys::enter(ui)]),
            "return enter record toolbar recording displayed target",
        ));
    }
    rows.push(Entry::new(
        "shortcuts-screenshot-cancel",
        PICKER,
        "Close options, cancel picker or countdown, or close toolbar",
        "",
        keys::parts(&["Esc"]),
        "escape esc cancel close options picker countdown recording toolbar",
    ));
    if recording
        && !unified
        && let Some(binding) = ui.settings.screenshots.record_hotkey.as_ref()
    {
        let keys = binding.keycaps();
        if !keys.is_empty() {
            rows.push(Entry::new(
                "shortcuts-screenshot-close-toolbar",
                PICKER,
                "Close recording toolbar",
                "Press again",
                keys,
                "recording shortcut record stop close toolbar again",
            ));
        }
    }
}

fn append_cards(ui: &Ui, rows: &mut Vec<Entry>, stills: bool, recording: bool) {
    let cards = (stills && ui.settings.screenshots.quick_access)
        || (recording && ui.settings.screenshots.record_quick_access);
    if cards {
        rows.extend([
            Entry::new(
                "shortcuts-screenshot-card-copy",
                CARDS,
                "Copy a thumbnail",
                "",
                keys::parts(&["⌘", "C"]),
                "thumbnail card copy clipboard screenshot recording",
            ),
            Entry::new(
                "shortcuts-screenshot-card-edit",
                CARDS,
                "Edit a thumbnail",
                "",
                keys::parts(&["⌘", "E"]),
                "thumbnail card edit annotate open video editor screenshot recording",
            ),
            Entry::new(
                "shortcuts-screenshot-card-reveal",
                CARDS,
                "Reveal a thumbnail in Finder",
                "",
                keys::parts(&["⌘", "S"]),
                "thumbnail card reveal show in finder file screenshot recording",
            ),
            Entry::new(
                "shortcuts-screenshot-card-close",
                CARDS,
                "Close a thumbnail",
                "",
                keys::parts(&["⌘", "W", "Esc"]),
                "thumbnail card close dismiss escape screenshot recording",
            ),
            Entry::new(
                "shortcuts-screenshot-card-keep",
                CARDS,
                "Keep and close a hovered thumbnail",
                "",
                keys::parts(&[keys::enter(ui)]),
                "thumbnail card keep return enter close hovered",
            ),
        ]);
    }
    if stills && crate::dev_build::is_dev_build() && ui.settings.screenshots.history_enabled {
        rows.extend([
            Entry::new(
                "shortcuts-screenshot-history-previous",
                CARDS,
                "Select the previous screenshot in history",
                "",
                keys::parts(&["←", "↑"]),
                "history previous older up left select screenshot",
            ),
            Entry::new(
                "shortcuts-screenshot-history-next",
                CARDS,
                "Select the next screenshot in history",
                "",
                keys::parts(&["→", "↓"]),
                "history next newer right down select screenshot",
            ),
            Entry::new(
                "shortcuts-screenshot-history-edit",
                CARDS,
                "Edit the selected screenshot from history",
                "",
                keys::parts(&[keys::enter(ui)]),
                "history edit annotate open return enter",
            ),
            Entry::new(
                "shortcuts-screenshot-history-copy",
                CARDS,
                "Copy the selected screenshot from history",
                "",
                keys::parts(&["⌘", "C"]),
                "history copy clipboard",
            ),
            Entry::new(
                "shortcuts-screenshot-history-save",
                CARDS,
                "Save the selected screenshot as…",
                "",
                keys::parts(&["⌘", "S"]),
                "history save as export file command s",
            ),
            Entry::new(
                "shortcuts-screenshot-history-close",
                CARDS,
                "Close screenshot history",
                "",
                keys::parts(&["⌘", "W", "Esc"]),
                "history close dismiss escape",
            ),
        ]);
    }
    if stills {
        rows.extend([
            Entry::new(
                "shortcuts-screenshot-pin-zoom-in",
                CARDS,
                "Zoom in on a pinned image",
                "",
                keys::parts(&["+", "="]),
                "pin pinned image zoom in bigger enlarge plus equals",
            ),
            Entry::new(
                "shortcuts-screenshot-pin-zoom-out",
                CARDS,
                "Zoom out of a pinned image",
                "",
                keys::parts(&["-"]),
                "pin pinned image zoom out smaller shrink minus",
            ),
            Entry::new(
                "shortcuts-screenshot-pin-move",
                CARDS,
                "Move a pinned image",
                "",
                keys::parts(&["↑", "↓", "←", "→"]),
                "pin pinned image move arrows nudge position",
            ),
            Entry::new(
                "shortcuts-screenshot-pin-move-farther",
                CARDS,
                "Move a pinned image farther",
                "",
                keys::parts(&[keys::shift(ui), "↑", "↓", "←", "→"]),
                "pin pinned image shift arrows move farther larger step",
            ),
            Entry::new(
                "shortcuts-screenshot-pin-close",
                CARDS,
                "Close a pinned image",
                "",
                keys::parts(&["⌘", "W", "Esc"]),
                "pin pinned image close dismiss escape",
            ),
        ]);
    }
}

fn append_editor(ui: &Ui, rows: &mut Vec<Entry>, stills: bool, recording: bool) {
    if stills {
        for (id, tool, key, alias) in [
            (
                "shortcuts-screenshot-editor-tool-pen",
                "Pick the pen tool",
                "P",
                "pen draw ink tool still image",
            ),
            (
                "shortcuts-screenshot-editor-tool-arrow",
                "Pick the arrow tool",
                "A",
                "arrow tool still image",
            ),
            (
                "shortcuts-screenshot-editor-tool-box",
                "Pick the box tool",
                "B",
                "box rectangle tool still image",
            ),
            (
                "shortcuts-screenshot-editor-tool-text",
                "Pick the text tool",
                "T",
                "text tool still image",
            ),
            (
                "shortcuts-screenshot-editor-tool-redact",
                "Pick the redaction tool",
                "R",
                "redact redaction tool still image",
            ),
            (
                "shortcuts-screenshot-editor-tool-crop",
                "Pick the crop tool",
                "C",
                "crop tool still image",
            ),
        ] {
            rows.push(Entry::new(id, EDITOR, tool, "", keys::parts(&[key]), alias));
        }
    }
    rows.push(Entry::new(
        "shortcuts-screenshot-editor-undo",
        EDITOR,
        "Undo",
        "",
        keys::parts(&["⌘", "Z"]),
        "undo edit revert",
    ));
    rows.push(Entry::new(
        "shortcuts-screenshot-editor-redo",
        EDITOR,
        "Redo",
        "",
        keys::parts(&["⌘", keys::shift(ui), "Z"]),
        "redo reapply",
    ));
    rows.push(Entry::new(
        "shortcuts-screenshot-editor-copy",
        EDITOR,
        "Copy the result",
        "",
        keys::parts(&["⌘", "C"]),
        "copy result export clipboard still recording",
    ));
    rows.push(Entry::new(
        "shortcuts-screenshot-editor-save",
        EDITOR,
        "Export or save the result",
        "",
        keys::parts(&["⌘", "S"]),
        "export save result still recording",
    ));
    if stills {
        rows.push(Entry::new(
            "shortcuts-screenshot-editor-paste-layer",
            EDITOR,
            "Paste an image layer",
            "",
            keys::parts(&["⌘", "V"]),
            "paste image layer clipboard overlay still editor",
        ));
        rows.push(Entry::new(
            "shortcuts-screenshot-editor-remove-layer",
            EDITOR,
            "Remove the selected layer",
            "",
            keys::parts(&["Backspace", "Delete"]),
            "remove delete selected image layer",
        ));
        rows.push(Entry::new(
            "shortcuts-screenshot-editor-finish-text",
            EDITOR,
            "Finish a text mark",
            "",
            keys::parts(&[keys::enter(ui), "Esc"]),
            "finish text mark return enter escape",
        ));
    }
    rows.push(Entry::new(
        "shortcuts-screenshot-editor-send-type",
        EDITOR,
        "Type to search send destinations",
        "",
        keys::parts(&["Type text"]),
        "send search sessions destinations type filter",
    ));
    rows.push(Entry::new(
        "shortcuts-screenshot-editor-send-select",
        EDITOR,
        "Select a send destination",
        "",
        keys::parts(&["↑", "↓"]),
        "send select destination session up down arrows",
    ));
    rows.push(Entry::new(
        "shortcuts-screenshot-editor-send",
        EDITOR,
        "Send to the selected destination",
        "",
        keys::parts(&[keys::enter(ui)]),
        "send destination session return enter",
    ));
    rows.push(Entry::new(
        "shortcuts-screenshot-editor-send-close",
        EDITOR,
        "Close the send destination list",
        "",
        keys::parts(&["Esc"]),
        "close send destination list escape esc",
    ));
    if recording {
        rows.push(Entry::new(
            "shortcuts-screenshot-editor-play",
            EDITOR,
            "Play or pause a recording",
            "",
            keys::parts(&["Space"]),
            "play pause video recording editor trim space",
        ));
    }
    rows.push(Entry::new(
        "shortcuts-screenshot-editor-cancel",
        EDITOR,
        "Cancel narration, deselect a layer, or close the editor",
        "",
        keys::parts(&["Esc"]),
        "escape esc cancel narration deselect layer close editor",
    ));
}
