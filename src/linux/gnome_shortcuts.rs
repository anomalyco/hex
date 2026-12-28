//! Hex's own GNOME custom keyboard shortcuts, for GNOME without a
//! GlobalShortcuts portal (GNOME 46 and older, #781): entries in GNOME
//! Settings › Keyboard › Custom Shortcuts that run `hex` commands. Hex owns
//! only the entries under its own paths (`…/custom-keybindings/hex-*/`) and
//! leaves every other custom shortcut alone. GNOME runs a custom shortcut on
//! the key press only, so dictation toggles there.

use color_eyre::eyre::Result;

use crate::app_settings::{AppSettings, HotkeyBinding};
use crate::desktop::host::DesktopShortcuts;
use crate::linux::gsettings::{
    gsettings, string_list, string_list_text, string_text, string_value,
};

const LIST_SCHEMA: &str = "org.gnome.settings-daemon.plugins.media-keys";
const ENTRY_SCHEMA: &str = "org.gnome.settings-daemon.plugins.media-keys.custom-keybinding";
const BASE: &str = "/org/gnome/settings-daemon/plugins/media-keys/custom-keybindings/";
/// Every entry Hex may write, by path name.
const ENTRIES: [&str; 5] = [
    "hex-dictation",
    "hex-paste-last",
    "hex-typed-text",
    "hex-annotate",
    "hex-model-switch",
];

/// One custom shortcut: its path name, its name in GNOME Settings, the `hex`
/// arguments it runs, and its GTK accelerator.
#[derive(Debug, PartialEq)]
struct Entry {
    id: &'static str,
    name: &'static str,
    arguments: &'static str,
    accelerator: String,
}

/// Whether Hex's entries should exist, or `None` while a starting listener
/// hasn't said how it gets its shortcuts. They stand in for a missing
/// shortcuts portal only: once the portal (or X11) binds the shortcuts, an
/// entry on the same key would also run `hex dictation toggle` on every press
/// and repeat, stopping the hold the portal just started (#931). While the
/// portal's approval dialog waits, the portal is about to bind them, so the
/// entries are left as they are rather than written and removed (#4568).
pub(crate) fn wanted(requested: bool, shortcuts: Option<DesktopShortcuts>) -> Option<bool> {
    match shortcuts {
        _ if !requested => Some(false),
        Some(DesktopShortcuts::Commands) => Some(true),
        Some(DesktopShortcuts::Portal(_) | DesktopShortcuts::Registered) => Some(false),
        Some(DesktopShortcuts::Unregistered | DesktopShortcuts::AwaitingApproval) | None => None,
    }
}

/// Writes Hex's entries for `settings`' shortcuts, starting `hex`, and
/// removes Hex's entries it no longer has a shortcut for. An entry already
/// listed keeps its key, which the person may have changed in GNOME Settings.
/// Only what differs is written: every write makes GNOME's shortcut daemon
/// rebuild its keys, and a burst of them can leave it holding a stale key
/// that no shortcut fires through (#3207, #3681).
pub(crate) fn install(settings: &AppSettings, hex: &std::path::Path) -> Result<()> {
    let entries = entries(settings);
    let listed = listed()?;
    let command_path = hex.to_string_lossy();
    for entry in &entries {
        let path = format!("{ENTRY_SCHEMA}:{BASE}{}/", entry.id);
        let command = format!("{} {}", shell_word(&command_path), entry.arguments);
        set_if_changed(&path, "name", entry.name)?;
        set_if_changed(&path, "command", &command)?;
        if !listed.contains(&format!("{BASE}{}/", entry.id)) {
            set_if_changed(&path, "binding", &entry.accelerator)?;
        }
    }
    let kept = entries.iter().map(|entry| entry.id).collect::<Vec<_>>();
    write_list(&listed, &kept)
}

/// Removes every entry Hex wrote.
pub(crate) fn remove() -> Result<()> {
    write_list(&listed()?, &[])
}

fn listed() -> Result<Vec<String>> {
    Ok(string_list(&gsettings(&[
        "get",
        LIST_SCHEMA,
        "custom-keybindings",
    ])?))
}

/// Sets the string `key` of the entry at `path` to `value`, unless it
/// already holds it.
fn set_if_changed(path: &str, key: &str, value: &str) -> Result<()> {
    let current = gsettings(&["get", path, key]).ok();
    if current.as_deref().and_then(string_value).as_deref() == Some(value) {
        return Ok(());
    }
    gsettings(&["set", path, key, &string_text(value)])?;
    Ok(())
}

/// Lists Hex's entries `kept` (and every entry that isn't Hex's) in GNOME's
/// custom shortcuts, and resets Hex's others. The list is written only when
/// it changes.
fn write_list(listed: &[String], kept: &[&str]) -> Result<()> {
    let (reset, paths) = list_after(listed, kept);
    for id in reset {
        gsettings(&["reset-recursively", &format!("{ENTRY_SCHEMA}:{BASE}{id}/")])?;
    }
    if paths == listed {
        return Ok(());
    }
    let paths = paths.iter().map(String::as_str).collect::<Vec<_>>();
    gsettings(&[
        "set",
        LIST_SCHEMA,
        "custom-keybindings",
        &string_list_text(&paths),
    ])?;
    Ok(())
}

/// For GNOME's custom shortcut list `listed`: Hex's listed entries to reset
/// (those not `kept`), and the list with only Hex's `kept` entries. Entries
/// keep their order, so an unchanged list comes back equal.
fn list_after(listed: &[String], kept: &[&str]) -> (Vec<&'static str>, Vec<String>) {
    let ours = |path: &str| {
        ENTRIES
            .iter()
            .find(|id| path == format!("{BASE}{id}/"))
            .copied()
    };
    let mut reset = Vec::new();
    let mut paths = Vec::new();
    for path in listed {
        match ours(path) {
            Some(id) if !kept.contains(&id) => {
                if !reset.contains(&id) {
                    reset.push(id);
                }
            }
            // Only Hex's own duplicates go; the person's entries stay as
            // they are.
            Some(_) if paths.contains(path) => {}
            _ => paths.push(path.clone()),
        }
    }
    for id in kept {
        let path = format!("{BASE}{id}/");
        if !paths.contains(&path) {
            paths.push(path);
        }
    }
    (reset, paths)
}

/// Hex's entries for the shortcuts `settings` records. A shortcut GNOME
/// can't bind (modifiers alone, a mouse button) gets none.
fn entries(settings: &AppSettings) -> Vec<Entry> {
    let mut entries = Vec::new();
    let mut add = |id, name, arguments, binding: Option<&HotkeyBinding>| {
        if let Some(accelerator) = binding.and_then(accelerator) {
            entries.push(Entry {
                id,
                name,
                arguments,
                accelerator,
            });
        }
    };
    add(
        "hex-dictation",
        "Hex: dictation",
        "dictation toggle",
        Some(&settings.dictation_hotkey),
    );
    add(
        "hex-paste-last",
        "Hex: paste last dictation",
        "paste-last",
        settings.paste_last_hotkey.as_ref(),
    );
    // Only while Labs › Transform typed text is on and its key is bound.
    if settings.labs.typed_text {
        add(
            "hex-typed-text",
            "Hex: transform typed text",
            "typed-text",
            settings.active_typed_text_hotkey(),
        );
    }
    // Labs › Model switch shortcut: one key swaps the dictation model.
    add(
        "hex-model-switch",
        "Hex: switch speech model",
        "model switch",
        settings.active_model_switch_hotkey(),
    );
    #[cfg(hex_capture)]
    if settings.capture.enabled {
        add(
            "hex-annotate",
            "Hex: annotate",
            "annotate toggle",
            Some(&settings.capture.hotkey),
        );
    }
    entries
}

/// `binding` as a GTK accelerator (`<Control><Alt>space`), when GNOME can
/// bind it.
fn accelerator(binding: &HotkeyBinding) -> Option<String> {
    let key = binding.key.as_ref().filter(|key| !key.is_mouse())?;
    let mut accelerator = String::new();
    let modifiers = &binding.modifiers;
    for (held, name) in [
        (modifiers.control.is_some(), "<Control>"),
        (modifiers.option.is_some(), "<Alt>"),
        (modifiers.shift.is_some(), "<Shift>"),
        (modifiers.command.is_some(), "<Super>"),
    ] {
        if held {
            accelerator.push_str(name);
        }
    }
    accelerator.push_str(&crate::linux::input::keysym(&key.name())?.name);
    Some(accelerator)
}

/// `word` as one argument for GNOME, which splits the command as a shell
/// would.
fn shell_word(word: &str) -> String {
    if word
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || "/._-+".contains(c))
    {
        return word.into();
    }
    format!("'{}'", word.replace('\'', "'\\''"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app_settings::{HotkeyKey, HotkeyModifiers};

    fn chord(modifiers: HotkeyModifiers, key: &str) -> HotkeyBinding {
        HotkeyBinding {
            modifiers,
            key: Some(HotkeyKey::named(key)),
        }
    }

    #[test]
    fn shortcuts_read_as_gtk_accelerators() {
        assert_eq!(
            accelerator(&chord(HotkeyModifiers::control(), "space")).as_deref(),
            Some("<Control>space")
        );
        assert_eq!(
            accelerator(&chord(HotkeyModifiers::control_option(), "v")).as_deref(),
            Some("<Control><Alt>v")
        );
        assert_eq!(
            accelerator(&chord(HotkeyModifiers::default(), "f9")).as_deref(),
            Some("F9")
        );
        let modifiers_only = HotkeyBinding {
            modifiers: HotkeyModifiers::option(),
            key: None,
        };
        assert_eq!(accelerator(&modifiers_only), None);
    }

    /// #931: the entries only stand in for a missing portal; with the portal
    /// bound they'd toggle on every press and repeat.
    #[test]
    fn entries_exist_only_without_the_portal() {
        assert_eq!(wanted(true, Some(DesktopShortcuts::Commands)), Some(true));
        assert_eq!(
            wanted(true, Some(DesktopShortcuts::Portal(Vec::new()))),
            Some(false)
        );
        assert_eq!(
            wanted(true, Some(DesktopShortcuts::Registered)),
            Some(false)
        );
        assert_eq!(wanted(true, Some(DesktopShortcuts::Unregistered)), None);
        assert_eq!(
            wanted(true, Some(DesktopShortcuts::AwaitingApproval)),
            None,
            "a pending approval dialog leaves GNOME's entries alone (#4568)"
        );
        assert_eq!(wanted(true, None), None);
        assert_eq!(wanted(false, Some(DesktopShortcuts::Commands)), Some(false));
        assert_eq!(wanted(false, None), Some(false));
    }

    /// #3681: a restart with the same shortcuts leaves GNOME's list as it
    /// was, so nothing is written; only Hex's dropped entries are reset.
    #[test]
    fn an_unchanged_list_is_left_alone() {
        let own = |name: &str| format!("{BASE}{name}/");
        let listed = [
            own("custom0"),
            own("hex-dictation"),
            own("custom1"),
            own("hex-paste-last"),
        ];
        let (reset, paths) = list_after(&listed, &["hex-paste-last", "hex-dictation"]);
        assert!(reset.is_empty());
        assert_eq!(paths, listed);

        let (reset, paths) = list_after(&listed, &["hex-dictation", "hex-model-switch"]);
        assert_eq!(reset, ["hex-paste-last"]);
        assert_eq!(
            paths,
            [
                own("custom0"),
                own("hex-dictation"),
                own("custom1"),
                own("hex-model-switch"),
            ]
        );

        let (reset, paths) = list_after(&listed, &[]);
        assert_eq!(reset, ["hex-dictation", "hex-paste-last"]);
        assert_eq!(paths, [own("custom0"), own("custom1")]);

        // A duplicate of Hex's goes; a duplicate of the person's stays.
        let doubled = [
            own("custom0"),
            own("hex-dictation"),
            own("custom0"),
            own("hex-dictation"),
        ];
        let (reset, paths) = list_after(&doubled, &["hex-dictation"]);
        assert!(reset.is_empty());
        assert_eq!(
            paths,
            [own("custom0"), own("hex-dictation"), own("custom0")]
        );
    }

    #[test]
    fn dictation_toggles_and_paths_quote() {
        let settings = AppSettings {
            dictation_hotkey: chord(HotkeyModifiers::control(), "space"),
            paste_last_hotkey: None,
            ..AppSettings::default()
        };
        let entries = entries(&settings);
        assert_eq!(entries[0].arguments, "dictation toggle");
        assert!(entries.iter().all(|entry| entry.id != "hex-paste-last"));
        assert_eq!(
            shell_word("/home/a/.local/bin/hex"),
            "/home/a/.local/bin/hex"
        );
        assert_eq!(shell_word("/home/a b/hex"), "'/home/a b/hex'");
    }

    /// Transform typed text gets a `hex typed-text` entry only while its lab
    /// is on and its shortcut is bound; paste-last stays as it was.
    #[test]
    fn typed_text_joins_the_commands_only_while_its_lab_is_on() {
        let mut settings = AppSettings {
            dictation_hotkey: chord(HotkeyModifiers::control(), "space"),
            paste_last_hotkey: Some(chord(HotkeyModifiers::control_option(), "v")),
            typed_text_hotkey: Some(chord(HotkeyModifiers::control_option(), "t")),
            ..AppSettings::default()
        };
        let off = entries(&settings);
        assert!(off.iter().all(|entry| entry.id != "hex-typed-text"));
        assert!(off.iter().any(|entry| entry.id == "hex-paste-last"));

        settings.labs.typed_text = true;
        let on = entries(&settings);
        let typed = on
            .iter()
            .find(|entry| entry.id == "hex-typed-text")
            .expect("typed text entry");
        assert_eq!(typed.arguments, "typed-text");
        assert_eq!(typed.accelerator, "<Control><Alt>t");

        settings.typed_text_hotkey = None;
        assert!(
            entries(&settings)
                .iter()
                .all(|entry| entry.id != "hex-typed-text")
        );
    }
}
