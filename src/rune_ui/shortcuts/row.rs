use super::Entry;
use crate::desktop::i18n::tr;
use crate::rune_ui::controls::{
    FLAT_KEYCAP_GAP, KEY_GAP, KeySize, METRICS, Paint, flat_keycap, key_paint, keycap, setting_row,
};
use rune::{El, row, text};

fn spoken(key: &str) -> &str {
    tr(match key {
        "⌘" => "Command",
        "⌥" => "Option",
        "⇧" => "Shift",
        "⌃" => "Control",
        "↑" => "Up",
        "↓" => "Down",
        "←" => "Left",
        "→" => "Right",
        "↩" | "⏎" => "Return",
        "⎋" | "Esc" => "Escape",
        "⇥" => "Tab",
        "⌫" => "Backspace",
        "⇪" => "Caps Lock",
        other => other,
    })
}

pub(super) fn view(p: Paint, entry: &Entry) -> El {
    let hint = |label: &str| text(label).font(p.description()).color(p.muted()).wrap();
    let mut value = row()
        .key("shortcut")
        .min_h(METRICS.nav_h)
        .center_y()
        .justify_end()
        .flex_wrap()
        .gaps(4.0, if p.rows_v2 { FLAT_KEYCAP_GAP } else { KEY_GAP })
        .pr(2.0)
        .a11y_hidden();
    let mut description = Vec::new();
    if entry.keys.is_empty() {
        let unassigned = tr("Not assigned");
        value = value.child(hint(unassigned));
        description.push(unassigned);
    } else {
        if !entry.gesture.is_empty() {
            let gesture = tr(entry.gesture);
            value = value.child(hint(gesture).mr(8.0 - KEY_GAP));
            description.push(gesture);
        }
        let paint = key_paint(p);
        for (index, key) in entry.keys.iter().enumerate() {
            let legend = match key.as_str() {
                "Escape" | "⎋" => "Esc",
                other => other,
            };
            value = value.child(if p.rows_v2 {
                flat_keycap(p, index, tr(legend), false)
            } else {
                keycap(paint, index, tr(legend), KeySize::Small, false)
            });
            description.push(spoken(key));
        }
    }
    // A search result can focus its row without adding a Tab stop per shortcut.
    setting_row(p, entry.id, tr(entry.action), None, value)
        .test_id("shortcut-reference")
        .role("group")
        .description(description.join(" "))
        .focusable(true)
        .tab_index(-1)
        .keyboard_focus_only()
}
