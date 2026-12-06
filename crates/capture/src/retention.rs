//! Keeps Hex's annotation folder from growing forever.
//!
//! A bundle's prompt (`summary.md`, `annotation.json`, `contact-sheet.png`, `frames/`) is small;
//! its video, audio and full-size frames are nearly all of its size. After `mediaDays` the heavy
//! media (and `zoom/` sheets made from it) goes to the Trash and the prompt stays; after
//! `bundleDays` the whole bundle goes.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
#[cfg(not(windows))]
use std::process::Command;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};

use crate::log::scrawl_log;

/// Marks a bundle to keep forever.
pub const PINNED: &str = ".pinned";
/// Present on this Mac while a bundle's heavy media streams to another one.
pub const MEDIA_SENDING: &str = ".media-sending";
/// Written when the heavy media went to the Trash: when, and after how many days.
pub const MEDIA_CLEANED: &str = ".media-cleaned";
/// Where media waits, beside the bundles, while it moves to the Trash.
const STAGING: &str = ".hex-annotation-staging";

const DAY_MS: u64 = 24 * 60 * 60 * 1000;
/// A sync marker older than this belongs to a copy that died.
const STALE_MARKER: Duration = Duration::from_secs(24 * 60 * 60);
/// Made from the heavy media (`zoom` sheets and frame ranges), so it goes with it.
const DERIVED_MEDIA: [&str; 1] = ["zoom"];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Policy {
    /// Days to keep video, audio and full-size frames; `None` keeps them.
    #[serde(default = "default_media_days")]
    pub media_days: Option<u32>,
    /// Days to keep the bundle itself; `None` keeps it.
    #[serde(default = "default_bundle_days")]
    pub bundle_days: Option<u32>,
}

fn default_media_days() -> Option<u32> {
    Some(7)
}

fn default_bundle_days() -> Option<u32> {
    Some(30)
}

impl Default for Policy {
    fn default() -> Self {
        Preset::Week.policy()
    }
}

/// The choices in Keep Recordings settings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Preset {
    Week,
    Month,
    Forever,
}

impl Preset {
    pub const ALL: [Self; 3] = [Self::Week, Self::Month, Self::Forever];

    pub fn label(self) -> &'static str {
        match self {
            Self::Week => "Video for 7 Days",
            Self::Month => "Video for 30 Days",
            Self::Forever => "Forever",
        }
    }

    pub fn policy(self) -> Policy {
        let (media_days, bundle_days) = match self {
            Self::Week => (Some(7), Some(30)),
            Self::Month => (Some(30), Some(90)),
            Self::Forever => (None, None),
        };
        Policy {
            media_days,
            bundle_days,
        }
    }
}

impl Policy {
    pub fn preset(&self) -> Option<Preset> {
        Preset::ALL.into_iter().find(|p| p.policy() == *self)
    }
}

/// Output dimensions and byte sizes returned by `scrawl-helper shrink` (`helper::reencode`).
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Shrunk {
    pub before: u64,
    pub after: u64,
    pub width: u32,
    pub height: u32,
    pub ms: u64,
}

// MARK: Busy tracking

static BUSY: Mutex<BTreeSet<PathBuf>> = Mutex::new(BTreeSet::new());
static RECORDING: AtomicUsize = AtomicUsize::new(0);

/// Holds a bundle out of cleanup while Hex works on it.
pub struct Claim(PathBuf);

/// Claims `dir` unless something else already has.
pub fn claim(dir: &Path) -> Option<Claim> {
    let key = dir.canonicalize().unwrap_or_else(|_| dir.to_path_buf());
    let inserted = BUSY
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(key.clone());
    inserted.then(|| Claim(key))
}

fn is_claimed(dir: &Path) -> bool {
    let key = dir.canonicalize().unwrap_or_else(|_| dir.to_path_buf());
    BUSY.lock()
        .unwrap_or_else(|e| e.into_inner())
        .contains(&key)
}

impl Drop for Claim {
    fn drop(&mut self) {
        BUSY.lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&self.0);
    }
}

/// Held by a running capture; cleanup waits until none is.
pub struct Recording(());

impl Recording {
    pub fn start() -> Self {
        RECORDING.fetch_add(1, Ordering::AcqRel);
        Self(())
    }
}

impl Drop for Recording {
    fn drop(&mut self) {
        RECORDING.fetch_sub(1, Ordering::AcqRel);
    }
}

// MARK: Planning

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    /// Move these heavy files out of the bundle and into the Trash.
    TrashMedia {
        bundle: PathBuf,
        items: Vec<PathBuf>,
    },
    /// Move the whole bundle to the Trash.
    TrashBundle(PathBuf),
}

fn modified_ago(path: &Path, now: SystemTime) -> Option<Duration> {
    let modified = path.metadata().ok()?.modified().ok()?;
    Some(now.duration_since(modified).unwrap_or_default())
}

#[cfg(unix)]
fn changed_ago(path: &Path, now: SystemTime) -> Option<Duration> {
    use std::os::unix::fs::MetadataExt;
    let meta = path.metadata().ok()?;
    let changed = UNIX_EPOCH + Duration::new(meta.ctime().max(0) as u64, meta.ctime_nsec() as u32);
    Some(now.duration_since(changed).unwrap_or_default())
}

#[cfg(windows)]
fn changed_ago(path: &Path, now: SystemTime) -> Option<Duration> {
    let changed =
        crate::win::shell::change_time(path).or_else(|| path.metadata().ok()?.modified().ok())?;
    Some(now.duration_since(changed).unwrap_or_default())
}

fn live_marker(dir: &Path, name: &str, now: SystemTime) -> bool {
    modified_ago(&dir.join(name), now).is_some_and(|ago| ago < STALE_MARKER)
}

fn plan_packages(captures: &Path, policy: &Policy, now: SystemTime) -> Vec<Action> {
    let now_ms = now
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64;
    let Ok(entries) = std::fs::read_dir(captures) else {
        return Vec::new();
    };
    let mut bundles: Vec<PathBuf> = entries
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| {
            p.extension()
                .is_some_and(|ext| ext == crate::bundle::EXTENSION)
                && std::fs::symlink_metadata(p).is_ok_and(|m| m.is_dir())
        })
        .collect();
    bundles.sort();
    let mut actions = Vec::new();
    for dir in bundles {
        if dir.join(PINNED).exists()
            || dir.join(crate::delivery::PENDING).exists()
            || is_claimed(&dir)
            || live_marker(&dir, crate::handoff::MEDIA_PENDING, now)
            || live_marker(&dir, MEDIA_SENDING, now)
        {
            continue;
        }
        // Neither the directory's age nor a partial/future manifest gives Hex ownership.
        let Ok(manifest) = crate::bundle::read_manifest(&dir) else {
            continue;
        };
        let created = manifest.created_at_ms;
        let age_ms = now_ms.saturating_sub(created);
        let unchanged_ms = changed_ago(&dir, now).map_or(0, |ago| ago.as_millis() as u64);
        if age_ms < DAY_MS || unchanged_ms < DAY_MS {
            continue;
        }
        let due = |days: Option<u32>| days.is_some_and(|d| age_ms >= u64::from(d.max(1)) * DAY_MS);
        if due(policy.bundle_days) {
            actions.push(Action::TrashBundle(dir));
            continue;
        }
        if due(policy.media_days) {
            let items: Vec<PathBuf> = crate::handoff::HEAVY_MEDIA
                .iter()
                .chain(&DERIVED_MEDIA)
                .chain(std::iter::once(&crate::recover::PARTIAL_AUDIO))
                .map(|rel| dir.join(rel))
                .filter(|p| p.exists())
                .collect();
            if !items.is_empty() {
                actions.push(Action::TrashMedia { bundle: dir, items });
            }
        }
    }
    actions
}

// MARK: Doing it

pub type Trasher<'a> = &'a dyn Fn(&Path) -> Result<()>;

#[cfg(windows)]
pub fn trash(path: &Path) -> Result<()> {
    crate::win::shell::recycle(path)?;
    ensure!(
        !path.exists(),
        "Could not move {} to the Recycle Bin",
        path.display()
    );
    Ok(())
}

#[cfg(not(windows))]
pub fn trash(path: &Path) -> Result<()> {
    let output = Command::new("/usr/bin/trash")
        .arg(path)
        .output()
        .context("Could not run /usr/bin/trash")?;
    ensure!(
        output.status.success() && !path.exists(),
        "Could not move {} to the Trash: {}",
        path.display(),
        String::from_utf8_lossy(&output.stderr).trim()
    );
    Ok(())
}

fn size_of(path: &Path) -> u64 {
    let Ok(meta) = std::fs::symlink_metadata(path) else {
        return 0;
    };
    if meta.is_dir() {
        std::fs::read_dir(path)
            .map(|entries| {
                entries
                    .filter_map(Result::ok)
                    .map(|e| size_of(&e.path()))
                    .sum()
            })
            .unwrap_or(0)
    } else {
        meta.len()
    }
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Report {
    pub media_trashed: usize,
    pub bundles_trashed: usize,
    pub freed: u64,
    pub shrunk: usize,
    pub errors: usize,
}

fn trash_media(bundle: &Path, items: &[PathBuf], days: u32, trasher: Trasher) -> Result<u64> {
    let name = bundle
        .file_stem()
        .context("Bundle has no name")?
        .to_string_lossy();
    let staging_root = bundle
        .parent()
        .context("Bundle has no parent")?
        .join(STAGING);
    let staging = staging_root.join(format!("{name} media"));
    std::fs::create_dir_all(&staging)?;
    let result = stage_and_trash(bundle, items, days, &staging, trasher);
    if result.is_err() {
        restore_staged(&staging, bundle);
        let _ = std::fs::remove_dir(&staging);
    }
    let _ = std::fs::remove_dir(&staging_root);
    result
}

fn stage_and_trash(
    bundle: &Path,
    items: &[PathBuf],
    days: u32,
    staging: &Path,
    trasher: Trasher,
) -> Result<u64> {
    let mut freed = 0;
    let mut moved = Vec::new();
    for item in items {
        let Some(file) = item.file_name() else {
            continue;
        };
        let destination = staging.join(file);
        ensure!(
            !destination.exists(),
            "{} is already staged for the Trash",
            destination.display()
        );
        freed += size_of(item);
        std::fs::rename(item, &destination)
            .with_context(|| format!("Could not stage {}", item.display()))?;
        moved.push(file.to_string_lossy().into_owned());
    }
    trasher(staging)?;
    let note = serde_json::json!({
        "cleanedAtMs": crate::pipeline::now_epoch_ms(),
        "afterDays": days,
        "trashed": moved,
    });
    crate::routing::undo::write_private(
        &bundle.join(MEDIA_CLEANED),
        &serde_json::to_vec_pretty(&note)?,
    )?;
    Ok(freed)
}

fn staged_stem(staging: &Path) -> Option<String> {
    let name = staging.file_name()?.to_string_lossy();
    name.strip_suffix(" media").map(str::to_owned)
}

fn restore_staged(staging: &Path, bundle: &Path) -> usize {
    let Ok(entries) = std::fs::read_dir(staging) else {
        return 0;
    };
    let mut restored = 0;
    for entry in entries.filter_map(|entry| entry.ok()) {
        let destination = bundle.join(entry.file_name());
        if destination.exists() {
            continue;
        }
        if std::fs::rename(entry.path(), &destination).is_ok() {
            restored += 1;
        }
    }
    restored
}

fn recover_staging(captures: &Path, trasher: Trasher, now: SystemTime) -> usize {
    let root = captures.join(STAGING);
    if !std::fs::symlink_metadata(&root).is_ok_and(|m| m.is_dir()) {
        return 0;
    }
    let Ok(entries) = std::fs::read_dir(&root) else {
        return 0;
    };
    let mut staged: Vec<PathBuf> = entries
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .filter(|path| std::fs::symlink_metadata(path).is_ok_and(|m| m.is_dir()))
        .collect();
    staged.sort();
    let mut restored = 0;
    for staging in staged {
        let Some(stem) = staged_stem(&staging) else {
            continue;
        };
        let bundle = captures.join(format!("{stem}.{}", crate::bundle::EXTENSION));
        if bundle.exists() && crate::bundle::read_manifest(&bundle).is_err() {
            continue;
        }
        if bundle.is_dir() {
            let Some(_claim) = claim(&bundle) else {
                continue;
            };
            if live_marker(&bundle, crate::handoff::MEDIA_PENDING, now)
                || live_marker(&bundle, MEDIA_SENDING, now)
            {
                continue;
            }
            let count = restore_staged(&staging, &bundle);
            if count > 0 {
                let _ = std::fs::remove_file(bundle.join(MEDIA_CLEANED));
                restored += count;
            }
        } else if !bundle.exists()
            && let Err(error) = trasher(&staging)
        {
            scrawl_log(format!(
                "retention: staged media for {} kept: {error:#}",
                bundle.display()
            ));
            continue;
        }
        let _ = std::fs::remove_dir(&staging);
    }
    let _ = std::fs::remove_dir(&root);
    restored
}

pub fn apply(actions: &[Action], policy: &Policy, trasher: Trasher) -> Report {
    let mut report = Report::default();
    for action in actions {
        let bundle = match action {
            Action::TrashMedia { bundle, .. } | Action::TrashBundle(bundle) => bundle,
        };
        let Some(_claim) = claim(bundle) else {
            continue;
        };
        let now = SystemTime::now();
        if live_marker(bundle, crate::handoff::MEDIA_PENDING, now)
            || live_marker(bundle, MEDIA_SENDING, now)
            || bundle.join(PINNED).exists()
            || bundle.join(crate::delivery::PENDING).exists()
        {
            continue;
        }
        let result = match action {
            Action::TrashMedia { bundle, items } => {
                trash_media(bundle, items, policy.media_days.unwrap_or(0), trasher).map(|freed| {
                    report.media_trashed += 1;
                    report.freed += freed;
                })
            }
            Action::TrashBundle(bundle) => {
                let size = size_of(bundle);
                trasher(bundle).map(|()| {
                    report.bundles_trashed += 1;
                    report.freed += size;
                })
            }
        };
        if let Err(error) = result {
            report.errors += 1;
            scrawl_log(format!("retention: {}: {error:#}", bundle.display()));
        }
    }
    report
}

/// Hex never consumes the legacy staging area, loose files, or `.scrawl`
/// bundles in a shared root. A full, supported manifest is required.
pub fn clean_annotations(root: &Path, policy: &Policy, trash: Trasher) -> Report {
    let now = SystemTime::now();
    recover_staging(root, trash, now);
    apply(&plan_packages(root, policy, now), policy, trash)
}

/// Why a bundle's video is gone, for errors that need it.
pub fn missing_media_reason(dir: &Path) -> Option<String> {
    let note: serde_json::Value =
        serde_json::from_slice(&std::fs::read(dir.join(MEDIA_CLEANED)).ok()?).ok()?;
    let days = note
        .get("afterDays")
        .and_then(serde_json::Value::as_u64)
        .unwrap_or(0);
    Some(if days > 0 {
        format!(
            "The bundle's video was cleaned up after {days} days and is in the Trash \
             (Hex Settings › Annotate sets how long video is kept)"
        )
    } else {
        "The bundle's video was cleaned up and is in the Trash".to_owned()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(tag: &str) -> Self {
            let dir = std::env::temp_dir().join(format!(
                "scrawl-retention-{tag}-{}-{}",
                std::process::id(),
                crate::pipeline::make_bundle_id()
            ));
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn later() -> SystemTime {
        SystemTime::now() + Duration::from_secs(25 * 3600)
    }

    fn ms(time: SystemTime) -> u64 {
        time.duration_since(UNIX_EPOCH).unwrap().as_millis() as u64
    }

    fn bundle(captures: &Path, name: &str, days: f64) -> PathBuf {
        let dir = captures.join(format!("{name}.{}", crate::bundle::EXTENSION));
        std::fs::create_dir_all(dir.join("frames")).unwrap();
        let mut b: crate::model::ScrawlBundle = serde_json::from_slice(include_bytes!(
            "../../../tests/fixtures/annotations/marked-v1.json"
        ))
        .unwrap();
        b.id = name.into();
        b.created_at_ms = ms(later()) - (days * DAY_MS as f64) as u64;
        b.video = Some("recording.mp4".into());
        crate::bundle::publish(&dir, &b).unwrap();
        std::fs::write(dir.join("summary.md"), "summary").unwrap();
        std::fs::write(dir.join("contact-sheet.png"), "png").unwrap();
        std::fs::write(dir.join("frames/frame-01.png"), "png").unwrap();
        std::fs::write(dir.join("recording.mp4"), vec![0u8; 1_000]).unwrap();
        std::fs::write(dir.join("audio.wav"), vec![0u8; 100]).unwrap();
        dir
    }

    fn marker(dir: &Path, name: &str, at: SystemTime) {
        let file = std::fs::File::create(dir.join(name)).unwrap();
        file.set_modified(at).unwrap();
    }

    #[test]
    fn hex_annotation_retention_never_claims_a_legacy_partial_or_future_package() {
        let tmp = TempDir::new("hex-owners");
        let b: crate::model::ScrawlBundle = serde_json::from_slice(include_bytes!(
            "../../../tests/fixtures/annotations/marked-v1.json"
        ))
        .unwrap();
        let new = tmp.0.join("own.hexannotation");
        let future = tmp.0.join("future.hexannotation");
        let partial = tmp.0.join("partial.hexannotation");
        let old = tmp.0.join("old.scrawl");
        for dir in [&new, &future, &partial, &old] {
            std::fs::create_dir(dir).unwrap();
        }
        crate::bundle::publish(&new, &b).unwrap();
        crate::bundle::publish(&old, &b).unwrap();
        let mut manifest: serde_json::Value =
            serde_json::from_slice(&std::fs::read(new.join("annotation.json")).unwrap()).unwrap();
        manifest["formatVersion"] = 9.into();
        std::fs::write(future.join("annotation.json"), manifest.to_string()).unwrap();
        let actions = plan_packages(
            &tmp.0,
            &Policy {
                bundle_days: Some(1),
                media_days: Some(1),
            },
            SystemTime::now() + Duration::from_secs(365 * 86400),
        );
        assert_eq!(actions, [Action::TrashBundle(new)]);
    }

    #[test]
    fn old_media_and_older_bundles_are_planned_for_the_trash() {
        let tmp = TempDir::new("plan");
        bundle(&tmp.0, "fresh", 0.5);
        bundle(&tmp.0, "week", 3.0);
        let old = bundle(&tmp.0, "old", 8.0);
        std::fs::create_dir_all(old.join("frames-full")).unwrap();
        std::fs::create_dir_all(old.join("zoom")).unwrap();
        let ancient = bundle(&tmp.0, "ancient", 31.0);
        assert_eq!(
            plan_packages(&tmp.0, &Policy::default(), later()),
            vec![
                Action::TrashBundle(ancient),
                Action::TrashMedia {
                    bundle: old.clone(),
                    items: vec![
                        old.join("recording.mp4"),
                        old.join("audio.wav"),
                        old.join("frames-full"),
                        old.join("zoom")
                    ],
                },
            ]
        );
        assert!(plan_packages(&tmp.0, &Preset::Forever.policy(), later()).is_empty());
    }

    #[test]
    fn pinned_syncing_and_busy_bundles_are_left_alone() {
        let tmp = TempDir::new("guards");
        let pinned = bundle(&tmp.0, "pinned", 40.0);
        std::fs::write(pinned.join(PINNED), "").unwrap();
        let pending = bundle(&tmp.0, "pending", 40.0);
        marker(
            &pending,
            crate::handoff::MEDIA_PENDING,
            later() - Duration::from_secs(3600),
        );
        let sending = bundle(&tmp.0, "sending", 40.0);
        marker(&sending, MEDIA_SENDING, later() - Duration::from_secs(3600));
        let undelivered = bundle(&tmp.0, "undelivered", 40.0);
        marker(
            &undelivered,
            crate::delivery::PENDING,
            later() - Duration::from_secs(40 * 24 * 3600),
        );
        let busy = bundle(&tmp.0, "busy", 40.0);
        let held = claim(&busy).unwrap();
        assert!(claim(&busy).is_none(), "one claim at a time");
        assert!(plan_packages(&tmp.0, &Policy::default(), later()).is_empty());
        drop(held);
        assert_eq!(
            plan_packages(&tmp.0, &Policy::default(), later()),
            vec![Action::TrashBundle(busy)]
        );
    }

    #[test]
    fn failed_trashing_puts_the_media_back_and_marks_nothing() {
        let tmp = TempDir::new("trash-fails");
        let captures = tmp.0.join("captures");
        let old = bundle(&captures, "old", 8.0);
        let actions = plan_packages(&captures, &Policy::default(), later());
        assert_eq!(actions.len(), 1);
        let refuse = |_: &Path| -> Result<()> { anyhow::bail!("there is no trash here") };
        let report = apply(&actions, &Policy::default(), &refuse);
        assert_eq!(report.errors, 1);
        assert_eq!((report.media_trashed, report.bundles_trashed), (0, 0));
        for kept in ["recording.mp4", "audio.wav", "frames/frame-01.png"] {
            assert!(old.join(kept).is_file(), "{kept} back in the bundle");
        }
        assert!(!old.join(MEDIA_CLEANED).exists());
    }
}
