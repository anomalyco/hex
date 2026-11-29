//! Chromium 155 and 156's dropped ⌘V: which apps embed one, read from the
//! bundle once per running process.

use std::fs;
use std::ops::RangeInclusive;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

// Chromium 155 and 156 on macOS can drop a ⌘V that races its own pasteboard
// change notification, however long Hex waits first (#136, #212). The bug
// arrived with Chromium CL 8217390 and is fixed by CL 8503629 in 157.
const CLIPBOARD_RACE_CHROMIUM: RangeInclusive<u32> = 155..=156;

/// The last frontmost process scanned, by pid and bundle: a running app's
/// Chromium can't change until it relaunches, which gives it a new pid, so
/// back-to-back pastes into one app skip the `Contents/Frameworks` scan.
type Scanned = Option<(i32, PathBuf, bool)>;
static SCANNED: Mutex<Scanned> = Mutex::new(None);

/// Whether the app in front embeds a Chromium 155 or 156 framework.
pub(super) fn frontmost_has_clipboard_race() -> bool {
    let Some(bundle) = crate::dictation::context::frontmost_bundle_path() else {
        return false;
    };
    let pid = crate::dictation::context::frontmost_pid();
    scanned_once(&SCANNED, pid, &bundle, has_clipboard_race)
}

/// `scan`'s answer for `bundle`, reused while the same process (`pid`)
/// stays in front. An unknown pid always scans.
fn scanned_once(
    cache: &Mutex<Scanned>,
    pid: Option<i32>,
    bundle: &Path,
    scan: impl FnOnce(&Path) -> bool,
) -> bool {
    let mut cache = cache.lock().unwrap_or_else(|error| error.into_inner());
    if let (Some(pid), Some((cached_pid, cached_bundle, race))) = (pid, cache.as_ref())
        && *cached_pid == pid
        && cached_bundle == bundle
    {
        return *race;
    }
    let race = scan(bundle);
    *cache = pid.map(|pid| (pid, bundle.to_path_buf(), race));
    race
}

/// Whether the app at `bundle` embeds a Chromium 155 or 156 framework. Every
/// version found counts, so a browser that has staged an update before
/// relaunching is covered whichever version is running; typing works in any
/// version, so the wrong guess there costs nothing.
fn has_clipboard_race(bundle: &Path) -> bool {
    chromium_major_versions(bundle).any(|major| CLIPBOARD_RACE_CHROMIUM.contains(&major))
}

/// Chromium browsers (Chrome, Helium, Brave, Edge, Chromium itself and
/// most forks) ship `Contents/Frameworks/<Name> Framework.framework/Versions/
/// <major>.<minor>.<build>.<patch>/`. Electron's `Versions/A` has no version.
fn chromium_major_versions(bundle: &Path) -> impl Iterator<Item = u32> {
    fs::read_dir(bundle.join("Contents/Frameworks"))
        .into_iter()
        .flatten()
        .flatten()
        .filter(|framework| {
            framework
                .file_name()
                .to_str()
                .is_some_and(|name| name.ends_with("Framework.framework"))
        })
        .flat_map(|framework| fs::read_dir(framework.path().join("Versions")).into_iter())
        .flatten()
        .flatten()
        .filter_map(|version| chromium_major_version(version.file_name().to_str()?))
}

fn chromium_major_version(version: &str) -> Option<u32> {
    let components = version
        .split('.')
        .map(str::parse::<u32>)
        .collect::<Result<Vec<_>, _>>()
        .ok()?;
    match components[..] {
        [major, _, _, _] => Some(major),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_the_chromium_major_version_from_the_bundle_framework() {
        let root = std::env::temp_dir().join(format!("hex-chromium-{}", std::process::id()));
        let bundle = |name: &str, frameworks: &[(&str, &[&str])]| {
            let bundle = root.join(name);
            for (framework, versions) in frameworks {
                for version in *versions {
                    fs::create_dir_all(
                        bundle
                            .join("Contents/Frameworks")
                            .join(framework)
                            .join("Versions")
                            .join(version),
                    )
                    .unwrap();
                }
            }
            fs::create_dir_all(bundle.join("Contents")).unwrap();
            bundle
        };

        let chrome = bundle(
            "Google Chrome.app",
            &[("Google Chrome Framework.framework", &["155.0.8059.40"])],
        );
        let helium = bundle(
            "Helium.app",
            &[("Helium Framework.framework", &["156.0.8078.48"])],
        );
        let staged = bundle(
            "Brave Browser.app",
            &[(
                "Brave Browser Framework.framework",
                &["156.1.88.10", "157.1.89.2"],
            )],
        );
        let fixed = bundle(
            "Microsoft Edge.app",
            &[("Microsoft Edge Framework.framework", &["157.0.8103.15"])],
        );
        let older = bundle(
            "Chromium.app",
            &[("Chromium Framework.framework", &["154.0.7999.1"])],
        );
        let electron = bundle(
            "Slack.app",
            &[
                ("Electron Framework.framework", &["A", "Current"]),
                ("Squirrel.framework", &["155.0.0.0"]),
            ],
        );
        let safari = bundle("Safari.app", &[]);

        assert_eq!(chromium_major_versions(&chrome).collect::<Vec<_>>(), [155]);
        let mut staged_versions = chromium_major_versions(&staged).collect::<Vec<_>>();
        staged_versions.sort_unstable();
        assert_eq!(staged_versions, [156, 157]);
        for affected in [&chrome, &helium, &staged] {
            assert!(has_clipboard_race(affected), "{}", affected.display());
        }
        for unaffected in [
            &fixed,
            &older,
            &electron,
            &safari,
            &root.join("Missing.app"),
        ] {
            assert!(!has_clipboard_race(unaffected), "{}", unaffected.display());
        }
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn chromium_versions_need_four_numeric_components() {
        assert_eq!(chromium_major_version("155.0.8059.84"), Some(155));
        assert_eq!(chromium_major_version("156.1.88.10"), Some(156));
        for version in [
            "A",
            "Current",
            "155",
            "155.0.8059",
            "155.0.8059.84.1",
            "155.0.x.1",
        ] {
            assert_eq!(chromium_major_version(version), None, "{version}");
        }
    }

    #[test]
    fn one_running_process_is_scanned_once() {
        let cache = Mutex::new(None);
        let chrome = Path::new("/Applications/Google Chrome.app");
        let safari = Path::new("/Applications/Safari.app");
        let scans = &std::cell::Cell::new(0);
        let scan = |race| {
            move |_: &Path| {
                scans.set(scans.get() + 1);
                race
            }
        };

        assert!(scanned_once(&cache, Some(10), chrome, scan(true)));
        assert!(scanned_once(&cache, Some(10), chrome, scan(false)));
        assert_eq!(scans.get(), 1, "the same process reuses its scan");

        assert!(!scanned_once(&cache, Some(11), chrome, scan(false)));
        assert_eq!(scans.get(), 2, "a relaunch rescans its bundle");
        assert!(!scanned_once(&cache, Some(11), safari, scan(false)));
        assert_eq!(scans.get(), 3, "another bundle rescans");
        assert!(!scanned_once(&cache, None, safari, scan(false)));
        assert!(!scanned_once(&cache, None, safari, scan(false)));
        assert_eq!(scans.get(), 5, "an unknown pid never trusts the cache");
    }
}
