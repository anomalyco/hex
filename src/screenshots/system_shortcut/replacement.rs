//! Opt-in replacement of macOS's three screenshot shortcuts with Hex's.
//!
//! A person can confirm replacing macOS's ⇧⌘3 (full screen), ⇧⌘4 (direct
//! area), and ⇧⌘5 (capture toolbar) with Hex's matching actions. The macOS
//! symbolic hot keys live in the user-scoped `com.apple.symbolichotkeys`
//! preferences; only matching enabled screenshot entries are disabled, and
//! only the three corresponding Hex bindings are changed through `save`.
//! A durable owner-only backup records the exact previous macOS entries
//! (including absent and custom fields) and Hex bindings (including Off)
//! before anything changes. `restore` puts each item back only if it still
//! has the value this replacement wrote, so later user edits are preserved.

mod backup;
mod platform;
#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use anyhow::{Context, Result, anyhow, bail, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Number, Value};

use super::{COMMAND, MODIFIERS, SHIFT};
use crate::app_settings::{
    AppSettings, HotkeyBinding, HotkeyKey, HotkeyModifiers, HotkeySlot, ModifierSide,
};
use platform::MacPlatform;

const BACKUP_VERSION: u32 = 1;

const SCREEN_ID: u32 = 28;
const AREA_ID: u32 = 30;
const TOOLBAR_ID: u32 = 184;
const TARGET_IDS: [u32; 3] = [SCREEN_ID, AREA_ID, TOOLBAR_ID];

const SCREEN_KEY: (u16, &str) = (20, "3");
const AREA_KEY: (u16, &str) = (21, "4");
const TOOLBAR_KEY: (u16, &str) = (23, "5");

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Slot {
    Toolbar,
    Area,
    Screen,
}

const SLOTS: [Slot; 3] = [Slot::Toolbar, Slot::Area, Slot::Screen];

impl Slot {
    fn name(self) -> &'static str {
        match self {
            Self::Toolbar => "capture toolbar",
            Self::Area => "direct area",
            Self::Screen => "full screen",
        }
    }

    fn id(self) -> u32 {
        match self {
            Self::Toolbar => TOOLBAR_ID,
            Self::Area => AREA_ID,
            Self::Screen => SCREEN_ID,
        }
    }

    fn key_code(self) -> u16 {
        match self {
            Self::Toolbar => TOOLBAR_KEY.0,
            Self::Area => AREA_KEY.0,
            Self::Screen => SCREEN_KEY.0,
        }
    }

    fn key_label(self) -> &'static str {
        match self {
            Self::Toolbar => TOOLBAR_KEY.1,
            Self::Area => AREA_KEY.1,
            Self::Screen => SCREEN_KEY.1,
        }
    }

    fn hotkey_slot(self) -> HotkeySlot {
        match self {
            Self::Toolbar => HotkeySlot::Screenshot,
            Self::Area => HotkeySlot::ScreenshotArea,
            Self::Screen => HotkeySlot::ScreenshotScreen,
        }
    }

    fn chord_label(self) -> &'static str {
        match self {
            Self::Toolbar => "⇧⌘5",
            Self::Area => "⇧⌘4",
            Self::Screen => "⇧⌘3",
        }
    }
}

fn slot_for_id(id: u32) -> Option<Slot> {
    SLOTS.into_iter().find(|slot| slot.id() == id)
}

struct Targets {
    toolbar: HotkeyBinding,
    area: HotkeyBinding,
    screen: HotkeyBinding,
}

impl Targets {
    fn new() -> Self {
        Self {
            toolbar: command_shift(Slot::Toolbar),
            area: command_shift(Slot::Area),
            screen: command_shift(Slot::Screen),
        }
    }

    fn for_slot(&self, slot: Slot) -> &HotkeyBinding {
        match slot {
            Slot::Toolbar => &self.toolbar,
            Slot::Area => &self.area,
            Slot::Screen => &self.screen,
        }
    }
}

fn command_shift(slot: Slot) -> HotkeyBinding {
    HotkeyBinding {
        modifiers: HotkeyModifiers {
            command: Some(ModifierSide::Either),
            shift: Some(ModifierSide::Either),
            ..HotkeyModifiers::default()
        },
        key: Some(HotkeyKey {
            code: slot.key_code(),
            label: slot.key_label().into(),
        }),
    }
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
struct BindingChange {
    before: Option<HotkeyBinding>,
    after: Option<HotkeyBinding>,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
struct HexBackup {
    toolbar: BindingChange,
    area: BindingChange,
    screen: BindingChange,
}

impl HexBackup {
    fn change(&self, slot: Slot) -> &BindingChange {
        match slot {
            Slot::Toolbar => &self.toolbar,
            Slot::Area => &self.area,
            Slot::Screen => &self.screen,
        }
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
struct OsChange {
    id: u32,
    /// `None` means the entry was missing (macOS's implicit default).
    before: Option<Value>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
struct Backup {
    version: u32,
    hex: HexBackup,
    os: Vec<OsChange>,
}

impl Backup {
    fn validate(&self) -> Result<()> {
        ensure!(
            self.version == BACKUP_VERSION,
            "unsupported backup version {}",
            self.version
        );
        let targets = Targets::new();
        for slot in SLOTS {
            let change = self.hex.change(slot);
            let expected_after = Some(targets.for_slot(slot).clone());
            ensure!(
                change.after == expected_after,
                "backup's applied {} shortcut does not match the replacement",
                slot.name()
            );
            if slot == Slot::Toolbar {
                ensure!(
                    change.before.is_some(),
                    "backup's previous capture toolbar shortcut is missing"
                );
            }
        }
        let mut seen = BTreeSet::new();
        for change in &self.os {
            let Some(slot) = slot_for_id(change.id) else {
                bail!("backup changes unexpected symbolic hotkey {}", change.id);
            };
            ensure!(
                seen.insert(change.id),
                "backup changes symbolic hotkey {} more than once",
                change.id
            );
            if let Some(before) = &change.before {
                ensure!(
                    before.is_object(),
                    "backup's original symbolic hotkey {} is not a dictionary",
                    change.id
                );
                ensure!(
                    entry_matches_target(slot, Some(before))?,
                    "backup's original symbolic hotkey {} was not an enabled screenshot shortcut",
                    change.id
                );
            }
        }
        Ok(())
    }
}

fn settings_binding(settings: &AppSettings, slot: Slot) -> Option<&HotkeyBinding> {
    match slot {
        Slot::Toolbar => Some(&settings.screenshots.hotkey),
        Slot::Area => settings.screenshots.area_hotkey.as_ref(),
        Slot::Screen => settings.screenshots.screen_hotkey.as_ref(),
    }
}

fn set_settings_binding(
    settings: &mut AppSettings,
    slot: Slot,
    binding: Option<HotkeyBinding>,
) -> Result<()> {
    match slot {
        Slot::Toolbar => {
            settings.screenshots.hotkey =
                binding.context("backup has no previous capture toolbar shortcut")?;
        }
        Slot::Area => settings.screenshots.area_hotkey = binding,
        Slot::Screen => settings.screenshots.screen_hotkey = binding,
    }
    Ok(())
}

fn with_targets(current: &AppSettings, targets: &Targets) -> AppSettings {
    let mut next = current.clone();
    next.screenshots.hotkey = targets.toolbar.clone();
    next.screenshots.area_hotkey = Some(targets.area.clone());
    next.screenshots.screen_hotkey = Some(targets.screen.clone());
    next
}

fn preflight_conflicts(current: &AppSettings, next: &AppSettings, targets: &Targets) -> Result<()> {
    for slot in SLOTS {
        if next.hotkey_in_use(slot.hotkey_slot(), targets.for_slot(slot)) {
            bail!(
                "Hex's {} shortcut ({}) is already in use by another shortcut; change or turn that shortcut off first",
                slot.name(),
                slot.chord_label()
            );
        }
    }
    if let Some(text) = current.active_screenshot_text_hotkey() {
        for slot in SLOTS {
            if text.overlaps(targets.for_slot(slot)) {
                bail!(
                    "Hex's text shortcut is already using {}; change or turn it off first",
                    slot.chord_label()
                );
            }
        }
    }
    Ok(())
}

fn ensure_dev_macos(current: &AppSettings, require_screenshots_lab: bool) -> Result<()> {
    ensure!(
        cfg!(target_os = "macos"),
        "replacing macOS screenshot shortcuts is only available on macOS"
    );
    ensure!(
        crate::dev_build::is_dev_build(),
        "replacing macOS screenshot shortcuts is only available in developer builds"
    );
    if require_screenshots_lab {
        ensure!(
            current.labs.screenshots,
            "turn on Labs › Screenshots before replacing macOS screenshot shortcuts"
        );
    }
    Ok(())
}

trait Platform {
    fn preflight(&mut self) -> Result<()>;
    fn read_entries(&mut self, ids: &[u32]) -> Result<BTreeMap<u32, Option<Value>>>;
    fn write_entries(&mut self, changes: &BTreeMap<u32, Option<Value>>) -> Result<()>;
    fn activate(&mut self) -> Result<()>;
}

fn read_all(platform: &mut dyn Platform, ids: &[u32]) -> Result<BTreeMap<u32, Option<Value>>> {
    let entries = platform.read_entries(ids)?;
    for &id in ids {
        ensure!(
            entries.contains_key(&id),
            "symbolic hotkey reader omitted entry {id}"
        );
    }
    Ok(entries)
}

fn entry_matches_target(slot: Slot, entry: Option<&Value>) -> Result<bool> {
    let Some(entry) = entry else {
        return Ok(true);
    };
    let entry = entry
        .as_object()
        .ok_or_else(|| anyhow!("symbolic hotkey {} is not a dictionary", slot.id()))?;
    if !entry_enabled(slot, entry)? {
        return Ok(false);
    }
    let (code, modifiers) = entry_chord(slot, entry)?;
    Ok(code == slot.key_code() && (modifiers & MODIFIERS) == (COMMAND | SHIFT))
}

fn entry_enabled(slot: Slot, entry: &Map<String, Value>) -> Result<bool> {
    match entry.get("enabled") {
        None => Ok(true),
        Some(Value::Bool(enabled)) => Ok(*enabled),
        Some(Value::Number(number)) => Ok(number_as_i64(number).is_some_and(|value| value != 0)),
        Some(_) => bail!("symbolic hotkey {} has an invalid enabled value", slot.id()),
    }
}

fn entry_chord(slot: Slot, entry: &Map<String, Value>) -> Result<(u16, u64)> {
    let default = (slot.key_code(), COMMAND | SHIFT);
    let Some(value) = entry.get("value") else {
        return Ok(default);
    };
    let value = value
        .as_object()
        .ok_or_else(|| anyhow!("symbolic hotkey {} has an invalid value", slot.id()))?;
    let Some(parameters) = value.get("parameters") else {
        return Ok(default);
    };
    let parameters = parameters
        .as_array()
        .ok_or_else(|| anyhow!("symbolic hotkey {} has invalid parameters", slot.id()))?;
    if parameters.len() < 3 {
        bail!("symbolic hotkey {} has too few parameters", slot.id());
    }
    let code = parameters[1]
        .as_number()
        .and_then(number_as_i64)
        .and_then(|code| u16::try_from(code).ok())
        .ok_or_else(|| anyhow!("symbolic hotkey {} has an invalid key code", slot.id()))?;
    let modifiers = parameters[2]
        .as_number()
        .and_then(number_as_u64)
        .ok_or_else(|| anyhow!("symbolic hotkey {} has invalid modifiers", slot.id()))?;
    Ok((code, modifiers))
}

fn number_as_i64(number: &Number) -> Option<i64> {
    number
        .as_i64()
        .or_else(|| number.as_u64().and_then(|value| i64::try_from(value).ok()))
        .or_else(|| {
            number
                .as_f64()
                .filter(|value| value.is_finite() && value.fract() == 0.0)
                .map(|value| value as i64)
        })
}

fn number_as_u64(number: &Number) -> Option<u64> {
    number
        .as_u64()
        .or_else(|| number.as_i64().and_then(|value| u64::try_from(value).ok()))
        .or_else(|| {
            number
                .as_f64()
                .filter(|value| value.is_finite() && value.fract() == 0.0 && *value >= 0.0)
                .map(|value| value as u64)
        })
}

fn disabled_entry(before: Option<&Value>) -> Value {
    let mut entry = match before {
        Some(Value::Object(entry)) => entry.clone(),
        _ => Map::new(),
    };
    entry.insert("enabled".into(), Value::from(0));
    Value::Object(entry)
}

fn plan_disable(entries: &BTreeMap<u32, Option<Value>>) -> Result<Vec<OsChange>> {
    let mut changes = Vec::new();
    for slot in SLOTS {
        let before = entries
            .get(&slot.id())
            .cloned()
            .ok_or_else(|| anyhow!("symbolic hotkey reader omitted entry {}", slot.id()))?;
        if entry_matches_target(slot, before.as_ref())? {
            changes.push(OsChange {
                id: slot.id(),
                before,
            });
        }
    }
    Ok(changes)
}

fn verify_changes(
    platform: &mut dyn Platform,
    expected: &BTreeMap<u32, Option<Value>>,
) -> Result<()> {
    let ids: Vec<u32> = expected.keys().copied().collect();
    let actual = read_all(platform, &ids)?;
    for (id, expected) in expected {
        let actual = actual
            .get(id)
            .ok_or_else(|| anyhow!("symbolic hotkey reader omitted entry {id}"))?;
        ensure!(
            actual == expected,
            "macOS symbolic hotkey {id} did not verify after writing"
        );
    }
    Ok(())
}

fn apply_changes(
    platform: &mut dyn Platform,
    changes: &BTreeMap<u32, Option<Value>>,
) -> Result<bool> {
    if changes.is_empty() {
        return Ok(false);
    }
    platform
        .write_entries(changes)
        .context("could not write macOS symbolic hotkey preferences")?;
    verify_changes(platform, changes)?;
    platform
        .activate()
        .context("could not apply macOS symbolic hotkey preferences")?;
    Ok(true)
}

/// Puts every entry in `targets` that does not already hold its target
/// value back to that value. Used to roll back a failed edit immediately, so
/// it also repairs a value the platform normalized or only partially wrote.
fn revert_changes(
    platform: &mut dyn Platform,
    targets: &BTreeMap<u32, Option<Value>>,
    reactivate: bool,
) -> Result<()> {
    if targets.is_empty() {
        return Ok(());
    }
    let ids: Vec<u32> = targets.keys().copied().collect();
    let current = read_all(platform, &ids)?;
    let mut changes = BTreeMap::new();
    for (id, target) in targets {
        let now = current
            .get(id)
            .cloned()
            .ok_or_else(|| anyhow!("symbolic hotkey reader omitted entry {id}"))?;
        if now != *target {
            changes.insert(*id, target.clone());
        }
    }
    if changes.is_empty() {
        return Ok(());
    }
    platform
        .write_entries(&changes)
        .context("could not roll back macOS symbolic hotkey preferences")?;
    verify_changes(platform, &changes)?;
    if reactivate {
        platform
            .activate()
            .context("could not reapply macOS symbolic hotkey preferences")?;
    }
    Ok(())
}

fn replace_rollback_targets(os_changes: &[OsChange]) -> BTreeMap<u32, Option<Value>> {
    os_changes
        .iter()
        .map(|change| (change.id, change.before.clone()))
        .collect()
}

fn finish_replace_failure(
    backup_path: &Path,
    primary: anyhow::Error,
    rollback: Result<()>,
) -> Result<()> {
    match rollback {
        Ok(()) => match backup::remove(backup_path) {
            Ok(()) => Err(primary),
            Err(remove_error) => Err(primary.context(format!(
                "could not remove the shortcut backup after rollback; restore it before trying again: {remove_error:#}"
            ))),
        },
        Err(rollback_error) => Err(primary.context(format!(
            "could not fully roll back macOS screenshot shortcut changes (backup kept at {}): {rollback_error:#}",
            backup_path.display()
        ))),
    }
}

fn replace_with(
    current: &AppSettings,
    save: impl FnOnce(&AppSettings) -> Result<()>,
    platform: &mut dyn Platform,
    backup_path: &Path,
) -> Result<()> {
    ensure_dev_macos(current, true)?;
    let targets = Targets::new();
    let next = with_targets(current, &targets);
    preflight_conflicts(current, &next, &targets)?;
    ensure!(
        !backup::exists(backup_path),
        "a macOS screenshot shortcut backup already exists at {}; restore it first",
        backup_path.display()
    );
    let entries = read_all(platform, &TARGET_IDS)?;
    let os = plan_disable(&entries)?;
    let hex = HexBackup {
        toolbar: BindingChange {
            before: Some(current.screenshots.hotkey.clone()),
            after: Some(targets.toolbar.clone()),
        },
        area: BindingChange {
            before: current.screenshots.area_hotkey.clone(),
            after: Some(targets.area.clone()),
        },
        screen: BindingChange {
            before: current.screenshots.screen_hotkey.clone(),
            after: Some(targets.screen.clone()),
        },
    };
    let backup = Backup {
        version: BACKUP_VERSION,
        hex,
        os,
    };
    backup.validate()?;
    let changes: BTreeMap<u32, Option<Value>> = backup
        .os
        .iter()
        .map(|change| (change.id, Some(disabled_entry(change.before.as_ref()))))
        .collect();
    if !changes.is_empty() {
        platform
            .preflight()
            .context("could not prepare macOS symbolic hotkey activation")?;
    }
    backup::write_new(backup_path, &backup)?;
    let rollback_targets = replace_rollback_targets(&backup.os);
    let activated = match apply_changes(platform, &changes) {
        Ok(activated) => activated,
        Err(error) => {
            let rollback = revert_changes(platform, &rollback_targets, false);
            return finish_replace_failure(backup_path, error, rollback);
        }
    };
    if let Err(error) = save(&next) {
        let rollback = revert_changes(platform, &rollback_targets, activated);
        return finish_replace_failure(
            backup_path,
            error.context("could not save Hex's screenshot shortcut settings"),
            rollback,
        );
    }
    Ok(())
}

fn restore_with(
    current: &AppSettings,
    save: impl FnOnce(&AppSettings) -> Result<()>,
    platform: &mut dyn Platform,
    backup_path: &Path,
) -> Result<()> {
    ensure_dev_macos(current, false)?;
    ensure!(
        backup::exists(backup_path),
        "no macOS screenshot shortcut backup exists to restore"
    );
    let backup = backup::load(backup_path)?;
    let os_ids: Vec<u32> = backup.os.iter().map(|change| change.id).collect();
    let current_entries = if os_ids.is_empty() {
        BTreeMap::new()
    } else {
        read_all(platform, &os_ids)?
    };
    let mut os_restore = BTreeMap::new();
    let mut restore_rollback = BTreeMap::new();
    for change in &backup.os {
        let applied = Some(disabled_entry(change.before.as_ref()));
        let now = current_entries
            .get(&change.id)
            .cloned()
            .ok_or_else(|| anyhow!("symbolic hotkey reader omitted entry {}", change.id))?;
        if now == applied && now != change.before {
            os_restore.insert(change.id, change.before.clone());
            restore_rollback.insert(change.id, applied);
        }
    }
    let mut next = current.clone();
    let mut hex_changed = false;
    for slot in SLOTS {
        let change = backup.hex.change(slot);
        let current_binding = settings_binding(current, slot).cloned();
        if current_binding == change.after && current_binding != change.before {
            set_settings_binding(&mut next, slot, change.before.clone())?;
            hex_changed = true;
        }
    }
    if !os_restore.is_empty()
        && let Err(error) = platform.preflight()
    {
        return Err(error.context(format!(
            "could not prepare macOS symbolic hotkey activation; backup kept at {}",
            backup_path.display()
        )));
    }
    let os_activated = match apply_changes(platform, &os_restore) {
        Ok(activated) => activated,
        Err(error) => {
            let rollback = revert_changes(platform, &restore_rollback, false);
            return Err(match rollback {
                Ok(()) => error.context(format!(
                    "could not restore macOS screenshot shortcuts; backup kept at {}",
                    backup_path.display()
                )),
                Err(rollback_error) => error.context(format!(
                    "could not restore macOS screenshot shortcuts and could not roll them back (backup kept at {}): {rollback_error:#}",
                    backup_path.display()
                )),
            });
        }
    };
    if hex_changed && let Err(error) = save(&next) {
        let rollback = revert_changes(platform, &restore_rollback, os_activated);
        return Err(match rollback {
            Ok(()) => error.context(format!(
                "could not save Hex's restored screenshot shortcuts; backup kept at {}",
                backup_path.display()
            )),
            Err(rollback_error) => error.context(format!(
                "could not save Hex's restored screenshot shortcuts and could not reapply the replaced shortcuts (backup kept at {}): {rollback_error:#}",
                backup_path.display()
            )),
        });
    }
    backup::remove(backup_path).with_context(|| {
        format!(
            "macOS screenshot shortcuts were restored, but the backup at {} could not be removed",
            backup_path.display()
        )
    })?;
    Ok(())
}

/// Whether a replacement backup file exists. A corrupt backup still counts,
/// so callers offer restore and `restore` can report the corruption safely.
pub(crate) fn has_backup() -> bool {
    match backup::path() {
        Ok(path) => backup::exists(&path),
        Err(_) => false,
    }
}

/// Replaces macOS's ⇧⌘3, ⇧⌘4, and ⇧⌘5 with Hex's full screen, direct area,
/// and capture toolbar shortcuts, saving Hex's new bindings through `save`.
/// Does nothing unless this is a developer build on macOS with Labs ›
/// Screenshots on, the target Hex bindings do not conflict, and no backup
/// already exists.
pub(crate) fn replace(
    current: &AppSettings,
    save: impl FnOnce(&AppSettings) -> anyhow::Result<()>,
) -> anyhow::Result<()> {
    let path = backup::path()?;
    let mut platform = MacPlatform;
    replace_with(current, save, &mut platform, &path)
}

/// Restores the macOS screenshot entries and Hex bindings saved by
/// `replace`, without overwriting edits made after the replacement.
pub(crate) fn restore(
    current: &AppSettings,
    save: impl FnOnce(&AppSettings) -> anyhow::Result<()>,
) -> anyhow::Result<()> {
    let path = backup::path()?;
    let mut platform = MacPlatform;
    restore_with(current, save, &mut platform, &path)
}
