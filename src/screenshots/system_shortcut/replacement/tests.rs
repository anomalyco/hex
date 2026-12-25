use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use anyhow::{Result, bail};
use serde_json::{Value, json};

use super::{Platform, TARGET_IDS, Targets, backup, replace_with, restore_with};
use crate::app_settings::{AppSettings, HotkeyBinding, HotkeyKey, HotkeyModifiers, ModifierSide};

const CMD_SHIFT: u64 = 0x12_0000;

struct FakePlatform {
    entries: BTreeMap<u32, Value>,
    preflights: usize,
    reads: usize,
    writes: Vec<BTreeMap<u32, Option<Value>>>,
    activations: usize,
    fail_preflight: bool,
    fail_write_calls: BTreeMap<usize, usize>,
    fail_activation_calls: BTreeSet<usize>,
    corrupt_after_write_calls: BTreeMap<usize, (u32, Value)>,
}

impl FakePlatform {
    fn empty() -> Self {
        Self::new(std::iter::empty::<(u32, Value)>())
    }

    fn new(entries: impl IntoIterator<Item = (u32, Value)>) -> Self {
        Self {
            entries: entries.into_iter().collect(),
            preflights: 0,
            reads: 0,
            writes: Vec::new(),
            activations: 0,
            fail_preflight: false,
            fail_write_calls: BTreeMap::new(),
            fail_activation_calls: BTreeSet::new(),
            corrupt_after_write_calls: BTreeMap::new(),
        }
    }

    fn apply(entries: &mut BTreeMap<u32, Value>, id: u32, value: &Option<Value>) {
        match value {
            Some(value) => {
                entries.insert(id, value.clone());
            }
            None => {
                entries.remove(&id);
            }
        }
    }
}

impl Platform for FakePlatform {
    fn preflight(&mut self) -> Result<()> {
        self.preflights += 1;
        if self.fail_preflight {
            bail!("injected activation availability failure");
        }
        Ok(())
    }

    fn read_entries(&mut self, ids: &[u32]) -> Result<BTreeMap<u32, Option<Value>>> {
        self.reads += 1;
        Ok(ids
            .iter()
            .map(|&id| (id, self.entries.get(&id).cloned()))
            .collect())
    }

    fn write_entries(&mut self, changes: &BTreeMap<u32, Option<Value>>) -> Result<()> {
        let call = self.writes.len() + 1;
        self.writes.push(changes.clone());
        if let Some(apply) = self.fail_write_calls.remove(&call) {
            for (index, (id, value)) in changes.iter().enumerate() {
                if index >= apply {
                    break;
                }
                Self::apply(&mut self.entries, *id, value);
            }
            bail!("injected write failure on call {call}");
        }
        for (id, value) in changes {
            Self::apply(&mut self.entries, *id, value);
        }
        if let Some((id, value)) = self.corrupt_after_write_calls.remove(&call) {
            self.entries.insert(id, value);
        }
        Ok(())
    }

    fn activate(&mut self) -> Result<()> {
        self.activations += 1;
        if self.fail_activation_calls.remove(&self.activations) {
            bail!("injected activation failure on call {}", self.activations);
        }
        Ok(())
    }
}

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(name: &str) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let path = std::env::temp_dir().join(format!(
            "hex-screenshot-replacement-{}-{}-{name}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&path).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
        Self { path }
    }

    fn backup(&self) -> PathBuf {
        self.path.join("backup.json")
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        if let Err(error) = fs::remove_dir_all(&self.path)
            && error.kind() != std::io::ErrorKind::NotFound
        {
            eprintln!(
                "could not remove screenshot replacement test folder {}: {error}",
                self.path.display()
            );
        }
    }
}

fn binding(code: u16, label: &str) -> HotkeyBinding {
    HotkeyBinding {
        modifiers: HotkeyModifiers {
            command: Some(ModifierSide::Either),
            option: Some(ModifierSide::Either),
            ..HotkeyModifiers::default()
        },
        key: Some(HotkeyKey {
            code,
            label: label.into(),
        }),
    }
}

fn settings() -> AppSettings {
    let mut settings = AppSettings::default();
    settings.labs.capture = true;
    settings.screenshots.record_hotkey = None;
    settings.screenshots.hotkey = binding(22, "6");
    settings.screenshots.area_hotkey = None;
    settings.screenshots.screen_hotkey = Some(binding(25, "9"));
    settings.screenshots.window_hotkey = Some(binding(26, "0"));
    settings.screenshots.history_hotkey = Some(binding(27, "-"));
    settings.screenshots.text_hotkey = Some(binding(19, "2"));
    settings
}

fn run_replace(
    platform: &mut FakePlatform,
    current: &AppSettings,
    backup_path: &Path,
    save_fails: bool,
) -> (Result<()>, Option<AppSettings>, usize) {
    let mut saved = None;
    let mut calls = 0;
    let result = replace_with(
        current,
        |next| {
            calls += 1;
            saved = Some(next.clone());
            if save_fails {
                bail!("injected save failure")
            }
            Ok(())
        },
        platform,
        backup_path,
    );
    (result, saved, calls)
}

fn run_restore(
    platform: &mut FakePlatform,
    current: &AppSettings,
    backup_path: &Path,
    save_fails: bool,
) -> (Result<()>, Option<AppSettings>, usize) {
    let mut saved = None;
    let mut calls = 0;
    let result = restore_with(
        current,
        |next| {
            calls += 1;
            saved = Some(next.clone());
            if save_fails {
                bail!("injected save failure")
            }
            Ok(())
        },
        platform,
        backup_path,
    );
    (result, saved, calls)
}

fn replaced(platform: &mut FakePlatform, current: &AppSettings, path: &Path) -> AppSettings {
    let (result, saved, calls) = run_replace(platform, current, path, false);
    result.unwrap();
    assert_eq!(calls, 1);
    saved.unwrap()
}

fn clipboard_entry() -> Value {
    json!({
        "enabled": 1,
        "value": {"parameters": [51, 20, 1441792], "type": "standard"}
    })
}

fn unrelated_entry() -> Value {
    json!({
        "enabled": 1,
        "value": {"parameters": [49, 49, 1048576], "type": "standard"}
    })
}

#[test]
fn replace_and_restore_round_trip_preserves_other_bindings_and_entries() {
    let dir = TempDir::new("round-trip");
    let path = dir.backup();
    let current = settings();
    let mut platform = FakePlatform::new([(29, clipboard_entry()), (64, unrelated_entry())]);
    let next = replaced(&mut platform, &current, &path);
    let targets = Targets::new();
    let mut expected = current.clone();
    expected.screenshots.hotkey = targets.toolbar.clone();
    expected.screenshots.area_hotkey = Some(targets.area.clone());
    expected.screenshots.screen_hotkey = Some(targets.screen.clone());
    assert_eq!(next, expected);
    assert_eq!(platform.activations, 1);
    assert_eq!(platform.writes.len(), 1);
    for id in TARGET_IDS {
        assert_eq!(platform.entries.get(&id), Some(&json!({"enabled": 0})));
    }
    assert_eq!(platform.entries.get(&29), Some(&clipboard_entry()));
    assert_eq!(platform.entries.get(&64), Some(&unrelated_entry()));
    assert!(backup::exists(&path));
    assert_eq!(
        fs::metadata(&path).unwrap().permissions().mode() & 0o777,
        0o600
    );
    assert_eq!(fs::read_dir(&dir.path).unwrap().count(), 1);

    let (result, restored, calls) = run_restore(&mut platform, &next, &path, false);
    result.unwrap();
    assert_eq!(calls, 1);
    assert_eq!(restored.unwrap(), current);
    for id in TARGET_IDS {
        assert!(!platform.entries.contains_key(&id));
    }
    assert_eq!(platform.entries.get(&29), Some(&clipboard_entry()));
    assert_eq!(platform.entries.get(&64), Some(&unrelated_entry()));
    assert_eq!(platform.activations, 2);
    assert_eq!(platform.writes.len(), 2);
    assert!(!backup::exists(&path));
}

#[test]
fn replace_disables_only_matching_entries_and_preserves_missing_and_custom_values() {
    let dir = TempDir::new("custom");
    let path = dir.backup();
    let current = settings();
    let custom_area = json!({
        "value": {"parameters": [52, 21, 1179648], "type": "standard"},
        "custom": {"keep": [1, "x"]}
    });
    let custom_toolbar = json!({
        "enabled": true,
        "value": {"parameters": [53, 23, 1703936], "type": "standard"}
    });
    let clipboard_29 = clipboard_entry();
    let clipboard_31 = json!({
        "enabled": true,
        "value": {"parameters": [52, 21, 1179648], "type": "standard"}
    });
    let mut platform = FakePlatform::new([
        (30, custom_area.clone()),
        (184, custom_toolbar.clone()),
        (29, clipboard_29.clone()),
        (31, clipboard_31.clone()),
    ]);
    let next = replaced(&mut platform, &current, &path);
    let loaded = backup::load(&path).unwrap();
    let changed: BTreeSet<u32> = loaded.os.iter().map(|change| change.id).collect();
    assert_eq!(changed, BTreeSet::from([28, 30]));
    let area_change = loaded.os.iter().find(|change| change.id == 30).unwrap();
    assert_eq!(area_change.before, Some(custom_area.clone()));
    let screen_change = loaded.os.iter().find(|change| change.id == 28).unwrap();
    assert_eq!(screen_change.before, None);

    let mut expected_area = custom_area.clone();
    expected_area["enabled"] = json!(0);
    assert_eq!(platform.entries.get(&30), Some(&expected_area));
    assert_eq!(platform.entries.get(&28), Some(&json!({"enabled": 0})));
    assert_eq!(platform.entries.get(&184), Some(&custom_toolbar));
    assert_eq!(platform.entries.get(&29), Some(&clipboard_29));
    assert_eq!(platform.entries.get(&31), Some(&clipboard_31));

    let (result, restored, _) = run_restore(&mut platform, &next, &path, false);
    result.unwrap();
    assert_eq!(restored.unwrap(), current);
    assert_eq!(platform.entries.get(&30), Some(&custom_area));
    assert!(!platform.entries.contains_key(&28));
    assert_eq!(platform.entries.get(&184), Some(&custom_toolbar));
    assert_eq!(platform.entries.get(&29), Some(&clipboard_29));
    assert_eq!(platform.entries.get(&31), Some(&clipboard_31));
    assert!(!backup::exists(&path));
}

#[test]
fn disabled_custom_and_later_edited_entries_are_never_clobbered() {
    let dir = TempDir::new("later-os");
    let path = dir.backup();
    let current = settings();
    let disabled_screen = json!({
        "enabled": 0,
        "value": {"parameters": [51, 20, CMD_SHIFT], "type": "standard"}
    });
    let custom_toolbar = json!({
        "enabled": 1,
        "value": {"parameters": [53, 23, 1048576], "type": "standard"}
    });
    let mut platform = FakePlatform::new([
        (28, disabled_screen.clone()),
        (184, custom_toolbar.clone()),
        (29, clipboard_entry()),
    ]);
    let next = replaced(&mut platform, &current, &path);
    let loaded = backup::load(&path).unwrap();
    assert_eq!(loaded.os.iter().map(|c| c.id).collect::<Vec<_>>(), vec![30]);
    assert_eq!(platform.entries.get(&28), Some(&disabled_screen));
    assert_eq!(platform.entries.get(&184), Some(&custom_toolbar));

    let later_screen = json!({
        "enabled": 1,
        "value": {"parameters": [51, 20, CMD_SHIFT], "type": "standard"}
    });
    let later_toolbar = json!({
        "enabled": 1,
        "value": {"parameters": [53, 23, 786432], "type": "standard"}
    });
    let later_area = json!({
        "enabled": 1,
        "value": {"parameters": [52, 21, 2097152], "type": "standard"}
    });
    platform.entries.insert(28, later_screen.clone());
    platform.entries.insert(184, later_toolbar.clone());
    platform.entries.insert(30, later_area.clone());

    let (result, restored, calls) = run_restore(&mut platform, &next, &path, false);
    result.unwrap();
    assert_eq!(calls, 1);
    assert_eq!(restored.unwrap(), current);
    assert_eq!(platform.entries.get(&28), Some(&later_screen));
    assert_eq!(platform.entries.get(&184), Some(&later_toolbar));
    assert_eq!(platform.entries.get(&30), Some(&later_area));
    assert_eq!(platform.entries.get(&29), Some(&clipboard_entry()));
    assert_eq!(platform.writes.len(), 1);
    assert_eq!(platform.activations, 1);
    assert!(!backup::exists(&path));
}

#[test]
fn restore_keeps_later_hex_binding_edits_and_restores_untouched_slots() {
    let dir = TempDir::new("later-hex");
    let path = dir.backup();
    let current = settings();
    let mut platform = FakePlatform::empty();
    let next = replaced(&mut platform, &current, &path);
    let mut edited = next.clone();
    edited.screenshots.hotkey = binding(24, "7");
    edited.screenshots.screen_hotkey = None;
    let (result, restored, calls) = run_restore(&mut platform, &edited, &path, false);
    result.unwrap();
    assert_eq!(calls, 1);
    let mut expected = current.clone();
    expected.screenshots.hotkey = edited.screenshots.hotkey.clone();
    expected.screenshots.screen_hotkey = None;
    assert_eq!(restored.unwrap(), expected);
    assert!(platform.entries.is_empty());
    assert!(!backup::exists(&path));
}

#[test]
fn replace_rejects_conflicting_hex_bindings_before_any_change() {
    let dir = TempDir::new("conflict");
    let path = dir.backup();
    let current = settings();
    let targets = Targets::new();
    for conflict in [
        targets.toolbar.clone(),
        targets.area.clone(),
        targets.screen.clone(),
    ] {
        let mut current = current.clone();
        if conflict == targets.toolbar {
            current.labs.capture = true;
            current.screenshots.record_hotkey = Some(conflict);
        } else {
            current.screenshots.window_hotkey = Some(conflict);
        }
        let mut platform = FakePlatform::empty();
        let (result, saved, calls) = run_replace(&mut platform, &current, &path, false);
        assert!(result.is_err());
        assert!(saved.is_none());
        assert_eq!(calls, 0);
        assert_eq!(platform.reads, 0);
        assert!(platform.writes.is_empty());
        assert_eq!(platform.activations, 0);
        assert!(!backup::exists(&path));
    }

    let mut current = settings();
    current.screenshots.text_hotkey = Some(targets.area.clone());
    let mut platform = FakePlatform::empty();
    let (result, saved, calls) = run_replace(&mut platform, &current, &path, false);
    assert!(result.is_err());
    assert!(saved.is_none());
    assert_eq!(calls, 0);
    assert_eq!(platform.reads, 0);
    assert!(platform.writes.is_empty());
    assert_eq!(platform.activations, 0);
    assert!(!backup::exists(&path));
}

#[test]
fn replace_requires_capture_lab_but_not_a_dev_build() {
    let dir = TempDir::new("gates");
    let path = dir.backup();
    let mut off = settings();
    off.labs.capture = false;
    let mut platform = FakePlatform::empty();
    let (result, saved, calls) = run_replace(&mut platform, &off, &path, false);
    assert!(result.is_err());
    assert!(saved.is_none());
    assert_eq!(calls, 0);
    assert_eq!(platform.reads, 0);
    assert!(platform.writes.is_empty());
    assert_eq!(platform.activations, 0);
    assert!(!backup::exists(&path));

    let _stable = crate::dev_build::pretend_stable();
    let current = settings();
    let mut platform = FakePlatform::empty();
    let next = replaced(&mut platform, &current, &path);
    assert_eq!(
        next.screenshots.area_hotkey,
        Some(Targets::new().area.clone())
    );
    assert!(backup::exists(&path));
}

#[test]
fn restore_does_not_require_the_capture_lab() {
    let dir = TempDir::new("restore-gates");
    let path = dir.backup();
    let current = settings();
    let mut platform = FakePlatform::empty();
    let next = replaced(&mut platform, &current, &path);
    let mut off = next.clone();
    off.labs.capture = false;
    let mut platform = FakePlatform::empty();
    let (result, restored, calls) = run_restore(&mut platform, &off, &path, false);
    result.unwrap();
    assert_eq!(calls, 1);
    let mut expected = off.clone();
    expected.screenshots.hotkey = current.screenshots.hotkey.clone();
    expected.screenshots.area_hotkey = current.screenshots.area_hotkey.clone();
    expected.screenshots.screen_hotkey = current.screenshots.screen_hotkey.clone();
    assert_eq!(restored.unwrap(), expected);
    assert!(!backup::exists(&path));
}

#[test]
fn existing_backup_is_never_overwritten() {
    let dir = TempDir::new("existing");
    let path = dir.backup();
    fs::write(&path, b"existing backup bytes").unwrap();
    let current = settings();
    let mut platform = FakePlatform::empty();
    let (result, saved, calls) = run_replace(&mut platform, &current, &path, false);
    assert!(result.is_err());
    assert!(saved.is_none());
    assert_eq!(calls, 0);
    assert_eq!(platform.reads, 0);
    assert!(platform.writes.is_empty());
    assert_eq!(platform.activations, 0);
    assert_eq!(fs::read(&path).unwrap(), b"existing backup bytes");
}

#[test]
fn missing_or_corrupt_backup_fails_safely() {
    let dir = TempDir::new("corrupt");
    let path = dir.backup();
    let current = settings();
    let mut platform = FakePlatform::empty();
    let (result, saved, calls) = run_restore(&mut platform, &current, &path, false);
    assert!(result.is_err());
    assert!(saved.is_none());
    assert_eq!(calls, 0);
    assert_eq!(platform.reads, 0);
    assert!(platform.writes.is_empty());
    assert_eq!(platform.activations, 0);

    let corrupt_files: [&[u8]; 3] = [
        b"{not json",
        br#"{"version":1,"hex":{},"os":[]}"#,
        br#"{"version":99,"hex":{},"os":[]}"#,
    ];
    for corrupt in corrupt_files {
        fs::write(&path, corrupt).unwrap();
        assert!(backup::exists(&path));
        let mut platform = FakePlatform::empty();
        let (result, saved, calls) = run_restore(&mut platform, &current, &path, false);
        assert!(result.is_err());
        assert!(saved.is_none());
        assert_eq!(calls, 0);
        assert_eq!(platform.reads, 0);
        assert!(platform.writes.is_empty());
        assert_eq!(platform.activations, 0);
        assert_eq!(fs::read(&path).unwrap(), corrupt);

        let (result, saved, calls) = run_replace(&mut platform, &current, &path, false);
        assert!(result.is_err());
        assert!(saved.is_none());
        assert_eq!(calls, 0);
        assert_eq!(platform.reads, 0);
        assert!(platform.writes.is_empty());
        assert_eq!(platform.activations, 0);
        assert_eq!(fs::read(&path).unwrap(), corrupt);
    }
}

#[test]
fn preflight_failure_leaves_replace_preferences_backup_and_save_untouched() {
    let dir = TempDir::new("preflight-replace");
    let path = dir.backup();
    let current = settings();
    let mut platform = FakePlatform::empty();
    platform.fail_preflight = true;
    let (result, saved, calls) = run_replace(&mut platform, &current, &path, false);
    assert!(result.is_err());
    assert!(saved.is_none());
    assert_eq!(calls, 0);
    assert_eq!(platform.preflights, 1);
    assert_eq!(platform.reads, 1);
    assert!(platform.writes.is_empty());
    assert_eq!(platform.activations, 0);
    assert!(platform.entries.is_empty());
    assert!(!backup::exists(&path));
}

#[test]
fn restore_preflight_failure_keeps_backup_and_preferences() {
    let dir = TempDir::new("preflight-restore");
    let path = dir.backup();
    let current = settings();
    let mut platform = FakePlatform::empty();
    let next = replaced(&mut platform, &current, &path);
    platform.fail_preflight = true;
    let (result, saved, calls) = run_restore(&mut platform, &next, &path, false);
    assert!(result.is_err());
    assert!(saved.is_none());
    assert_eq!(calls, 0);
    assert_eq!(platform.preflights, 2);
    assert!(backup::exists(&path));
    for id in TARGET_IDS {
        assert_eq!(platform.entries.get(&id), Some(&json!({"enabled": 0})));
    }
    assert_eq!(platform.writes.len(), 1);
    assert_eq!(platform.activations, 1);

    platform.fail_preflight = false;
    let (result, restored, calls) = run_restore(&mut platform, &next, &path, false);
    result.unwrap();
    assert_eq!(calls, 1);
    assert_eq!(restored.unwrap(), current);
    assert_eq!(platform.preflights, 3);
    assert!(platform.entries.is_empty());
    assert_eq!(platform.writes.len(), 2);
    assert_eq!(platform.activations, 2);
    assert!(!backup::exists(&path));
}

#[test]
fn activation_failure_rolls_back_replace() {
    let dir = TempDir::new("activation-failure");
    let path = dir.backup();
    let current = settings();
    let mut platform = FakePlatform::empty();
    platform.fail_activation_calls.insert(1);
    let (result, saved, calls) = run_replace(&mut platform, &current, &path, false);
    assert!(result.is_err());
    assert!(saved.is_none());
    assert_eq!(calls, 0);
    assert!(platform.entries.is_empty());
    assert_eq!(platform.writes.len(), 2);
    assert_eq!(platform.activations, 1);
    assert!(!backup::exists(&path));
}

#[test]
fn partial_write_and_verification_failures_roll_back_replace() {
    let dir = TempDir::new("write-failure");
    let path = dir.backup();
    let current = settings();

    let mut platform = FakePlatform::empty();
    platform.fail_write_calls.insert(1, 1);
    let (result, saved, calls) = run_replace(&mut platform, &current, &path, false);
    assert!(result.is_err());
    assert!(saved.is_none());
    assert_eq!(calls, 0);
    assert!(platform.entries.is_empty());
    assert_eq!(platform.writes.len(), 2);
    assert_eq!(platform.activations, 0);
    assert!(!backup::exists(&path));

    let mut platform = FakePlatform::empty();
    platform
        .corrupt_after_write_calls
        .insert(1, (30, json!({"enabled": 1})));
    let (result, saved, calls) = run_replace(&mut platform, &current, &path, false);
    assert!(result.is_err());
    assert!(saved.is_none());
    assert_eq!(calls, 0);
    assert!(platform.entries.is_empty());
    assert_eq!(platform.writes.len(), 2);
    assert_eq!(platform.activations, 0);
    assert!(!backup::exists(&path));
}

#[test]
fn save_failure_rolls_back_replace() {
    let dir = TempDir::new("save-failure");
    let path = dir.backup();
    let current = settings();
    let mut platform = FakePlatform::empty();
    let (result, saved, calls) = run_replace(&mut platform, &current, &path, true);
    assert!(result.is_err());
    assert!(saved.is_some());
    assert_eq!(calls, 1);
    assert!(platform.entries.is_empty());
    assert_eq!(platform.writes.len(), 2);
    assert_eq!(platform.activations, 2);
    assert!(!backup::exists(&path));
}

#[test]
fn failed_replace_rollback_keeps_backup_and_restore_recovers() {
    let dir = TempDir::new("recover-replace");
    let path = dir.backup();
    let current = settings();
    let mut platform = FakePlatform::new([(29, clipboard_entry())]);
    platform.fail_write_calls.insert(1, 1);
    platform.fail_write_calls.insert(2, 0);
    let (result, saved, calls) = run_replace(&mut platform, &current, &path, false);
    assert!(result.is_err());
    assert!(saved.is_none());
    assert_eq!(calls, 0);
    assert!(backup::exists(&path));
    assert_eq!(platform.entries.get(&28), Some(&json!({"enabled": 0})));
    assert!(!platform.entries.contains_key(&30));
    assert!(!platform.entries.contains_key(&184));
    assert_eq!(platform.writes.len(), 2);
    assert_eq!(platform.activations, 0);

    let (result, saved, calls) = run_restore(&mut platform, &current, &path, false);
    result.unwrap();
    assert!(saved.is_none());
    assert_eq!(calls, 0);
    assert_eq!(
        platform.entries.keys().copied().collect::<Vec<_>>(),
        vec![29]
    );
    assert_eq!(platform.entries.get(&29), Some(&clipboard_entry()));
    assert_eq!(platform.writes.len(), 3);
    assert_eq!(platform.activations, 1);
    assert!(!backup::exists(&path));
}

#[test]
fn failed_reactivation_after_save_failure_keeps_backup_for_recovery() {
    let dir = TempDir::new("reactivate-failure");
    let path = dir.backup();
    let current = settings();
    let mut platform = FakePlatform::empty();
    platform.fail_activation_calls.insert(2);
    let (result, saved, calls) = run_replace(&mut platform, &current, &path, true);
    assert!(result.is_err());
    assert!(saved.is_some());
    assert_eq!(calls, 1);
    assert!(backup::exists(&path));
    assert!(platform.entries.is_empty());
    assert_eq!(platform.writes.len(), 2);
    assert_eq!(platform.activations, 2);

    let (result, saved, calls) = run_restore(&mut platform, &current, &path, false);
    result.unwrap();
    assert!(saved.is_none());
    assert_eq!(calls, 0);
    assert!(platform.entries.is_empty());
    assert!(!backup::exists(&path));
}

#[test]
fn restore_activation_failure_rolls_back_and_keeps_backup() {
    let dir = TempDir::new("restore-activation");
    let path = dir.backup();
    let current = settings();
    let mut platform = FakePlatform::empty();
    let next = replaced(&mut platform, &current, &path);
    platform.fail_activation_calls.insert(2);
    let (result, saved, calls) = run_restore(&mut platform, &next, &path, false);
    assert!(result.is_err());
    assert!(saved.is_none());
    assert_eq!(calls, 0);
    assert!(backup::exists(&path));
    for id in TARGET_IDS {
        assert_eq!(platform.entries.get(&id), Some(&json!({"enabled": 0})));
    }
    assert_eq!(platform.writes.len(), 3);
    assert_eq!(platform.activations, 2);

    let (result, restored, calls) = run_restore(&mut platform, &next, &path, false);
    result.unwrap();
    assert_eq!(calls, 1);
    assert_eq!(restored.unwrap(), current);
    assert!(platform.entries.is_empty());
    assert_eq!(platform.writes.len(), 4);
    assert_eq!(platform.activations, 3);
    assert!(!backup::exists(&path));
}

#[test]
fn restore_save_failure_rolls_back_os_and_keeps_backup() {
    let dir = TempDir::new("restore-save");
    let path = dir.backup();
    let current = settings();
    let mut platform = FakePlatform::empty();
    let next = replaced(&mut platform, &current, &path);
    let (result, saved, calls) = run_restore(&mut platform, &next, &path, true);
    assert!(result.is_err());
    assert!(saved.is_some());
    assert_eq!(calls, 1);
    assert!(backup::exists(&path));
    for id in TARGET_IDS {
        assert_eq!(platform.entries.get(&id), Some(&json!({"enabled": 0})));
    }
    assert_eq!(platform.writes.len(), 3);
    assert_eq!(platform.activations, 3);

    let (result, restored, calls) = run_restore(&mut platform, &next, &path, false);
    result.unwrap();
    assert_eq!(calls, 1);
    assert_eq!(restored.unwrap(), current);
    assert!(platform.entries.is_empty());
    assert_eq!(platform.writes.len(), 4);
    assert_eq!(platform.activations, 4);
    assert!(!backup::exists(&path));
}
