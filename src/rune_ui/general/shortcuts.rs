//! A shortcut's row in General and the other panes' shortcut cards: the
//! recorder, its Reset action, and what the desktop's shortcuts portal
//! granted.

use super::*;
use crate::app_settings::HotkeyBinding;
use controls::PushSize;

/// A shortcut's row with what a shortcuts portal granted, and the note when
/// the desktop kept it.
pub(in crate::rune_ui) fn shortcut_rows(
    ui: &Ui,
    p: Paint,
    key: &str,
    glyph: &'static rune::Icon,
    title: &str,
    target: ShortcutTarget,
    purpose: Option<&str>,
) -> Vec<CardRow> {
    let mut control = row()
        .key(format!("{key}-control"))
        .gap(4.0)
        .center_y()
        .child(keys_button(ui, p, target));
    // Paste last dictation's default, offered while the shortcut is
    // something else or off. Cancel's default, Escape, can't be recorded
    // (Escape ends the recorder), so Reset is how it comes back.
    let default = match target {
        ShortcutTarget::PasteLast => Some(HotkeyBinding::paste_last_default()),
        ShortcutTarget::Cancel => Some(HotkeyBinding::cancel_default()),
        _ => None,
    };
    if let Some(default) = default {
        let current = s::binding(&ui.settings, target);
        if current != Some(&default) {
            let key = format!("restore-{key}");
            let separator = if cfg!(target_os = "macos") { "" } else { "+" };
            let hint = tr_fill("Reset to {}", &default.keycaps().join(separator));
            let restore = move |ui: &mut Ui| s::restore_default(ui, target, default.clone());
            let reset = rune_kit::Button::new(tr("Reset"))
                .variant(rune_kit::ButtonVariant::GhostMuted)
                .leading_with(|color| {
                    rune::icon(&rune_theme_opencode::icons::RESET, controls::METRICS.icon)
                        .color(color)
                        .a11y_hidden()
                })
                .on_press(restore)
                .build_small_push(p.k)
                .h(KeySize::Small.height())
                .label(tr("Reset"))
                .description(hint.clone())
                .help(hint)
                .key(key);
            control = row().gap(8.0).center_y().child(reset).child(control);
        }
    }
    let mut rows: Vec<CardRow> = vec![
        icon_described_row(
            p,
            key,
            glyph,
            title,
            s::granted(ui, p, target)
                .or_else(|| purpose.map(|purpose| (purpose.to_string(), p.muted()))),
            control,
        )
        .into(),
    ];
    rows.extend(s::refused_note(ui, p, target).map(CardRow::from));
    rows.extend(s::gnome_clash_note(ui, p, target).map(CardRow::from));
    rows
}
