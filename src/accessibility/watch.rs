//! One app's windows, read again and again: what the meeting speaker
//! reader looks at while a call records.
//!
//! The app is found by its bundle id and found again when it quits and
//! comes back. Each read is one bounded [`tree::snapshot`] of every window
//! the app lists, in front or not. When configured with a tile predicate,
//! resolved call-tile `AXUIElement` handles are polled directly between
//! periodic full sweeps, cutting IPC volume by an order of magnitude at
//! 100 ms cadence while falling back immediately to a full sweep whenever a
//! tile unmounts, a window minimizes, or two seconds pass.
//!
//! It only reads: it never clicks, focuses, raises or types. A snapshot
//! holds other people's names and on-screen text, so nothing here logs one.

use std::time::{Duration, Instant};

use super::tree::{self, Budgets, Cut, Node, Snapshot};
use super::{CfObject, foreign_application, live};

/// Budgets for polling cached call-tile subtrees between full window sweeps.
const LEAF_BUDGETS: Budgets = Budgets {
    max_nodes: 512,
    max_depth: 16,
    deadline: Duration::from_millis(120),
};

/// Maximum time between full window sweeps so newly joined tiles, second
/// call windows, and window hides are observed promptly.
const FULL_SWEEP_EVERY: Duration = Duration::from_secs(2);

/// Upper bound on cached tiles; larger grids fall back to full sweeps.
const MAX_CACHED_TILES: usize = 32;

/// The windows of the app with one bundle id.
pub(crate) struct AppWindows {
    bundle_id: String,
    budgets: Budgets,
    tile_predicate: Option<fn(&Node) -> bool>,
    app: Option<App>,
    cache: Option<TileCache>,
}

/// The running app, once found.
struct App {
    pid: i32,
    element: CfObject,
    attributes: live::Attributes,
    /// Whether the app has yet to take the request for its web tree.
    web_tree_owed: bool,
}

struct TileCache {
    window: live::ElementId,
    tiles: Vec<live::ElementId>,
    swept_at: Instant,
}

impl AppWindows {
    /// The windows of a Chromium or Electron app, which is asked for its web
    /// accessibility tree. Each read stops at `budgets`.
    pub(crate) fn of_web_app(bundle_id: &str, budgets: Budgets) -> Self {
        Self {
            bundle_id: bundle_id.to_owned(),
            budgets,
            tile_predicate: None,
            app: None,
            cache: None,
        }
    }

    /// Caches top-level tile handles matching `predicate` from single-call
    /// full sweeps so intervening 100 ms reads query only those tile subtrees.
    pub(crate) fn caching_tiles(mut self, predicate: Option<fn(&Node) -> bool>) -> Self {
        self.tile_predicate = predicate;
        self
    }

    /// The app's windows now. Nothing at all while Hex may not use
    /// Accessibility or the app is not running.
    pub(crate) fn snapshot(&mut self) -> Snapshot {
        if !live::trusted() {
            self.app = None;
            self.cache = None;
            return Snapshot::default();
        }
        if self.app.as_ref().is_some_and(|app| !running(app.pid)) {
            self.app = None;
            self.cache = None;
        }
        if self.app.is_none() {
            self.app = self.find();
            self.cache = None;
        }
        let Some(app) = &mut self.app else {
            return Snapshot::default();
        };
        if app.web_tree_owed {
            app.web_tree_owed = !live::request_web_accessibility(&app.element);
        }

        if let (Some(is_tile), Some(cache)) = (self.tile_predicate, self.cache.as_ref())
            && cache.swept_at.elapsed() < FULL_SWEEP_EVERY
            && !live::window_unavailable(&cache.window)
        {
            let started = Instant::now();
            let sub = tree::snapshot(live::elements(&cache.tiles, &app.attributes), LEAF_BUDGETS);
            if started.elapsed() < LEAF_BUDGETS.deadline
                && sub.cut_short.is_empty()
                && sub.unreadable == 0
                && sub.windows.len() == cache.tiles.len()
                && sub.windows.iter().all(is_tile)
            {
                return Snapshot {
                    windows: vec![Node {
                        role: Some("AXWindow".into()),
                        children: sub.windows,
                        ..Default::default()
                    }],
                    nodes: sub.nodes,
                    unreadable: 0,
                    cut_short: Vec::new(),
                };
            }
        }
        self.cache = None;

        let started = Instant::now();
        let (mut snapshot, collected) = tree::snapshot_collecting(
            live::windows(&app.element, &app.attributes),
            self.budgets,
            self.tile_predicate,
        );
        if started.elapsed() >= self.budgets.deadline {
            snapshot.cut(Cut::Deadline);
        }
        if self.tile_predicate.is_some()
            && snapshot.cut_short.is_empty()
            && !collected.matched_by_window.is_empty()
            && collected.matched_by_window.len() <= MAX_CACHED_TILES
        {
            let first_win = collected.matched_by_window[0].0;
            let single_window = collected
                .matched_by_window
                .iter()
                .all(|(win, _)| *win == first_win);
            if single_window && let Some(window) = collected.root_ids.get(first_win).cloned() {
                let tiles = collected
                    .matched_by_window
                    .into_iter()
                    .map(|(_, id)| id)
                    .collect();
                self.cache = Some(TileCache {
                    window,
                    tiles,
                    swept_at: Instant::now(),
                });
            }
        }
        snapshot
    }

    fn find(&self) -> Option<App> {
        // AppKit returns the lookup autoreleased, and this runs on a plain
        // thread with no pool of its own to drain it.
        let (pid, _) = objc2::rc::autoreleasepool(|_| {
            crate::microphone_activity::running_application_by_bundle_id(&self.bundle_id)
        })?;
        Some(App {
            pid,
            element: foreign_application(pid)?,
            attributes: live::Attributes::new()?,
            web_tree_owed: true,
        })
    }
}

/// Whether a process with this id is still there.
fn running(pid: i32) -> bool {
    // SAFETY: signal 0 sends nothing; it only asks whether the process is there.
    let answered = unsafe { libc::kill(pid, 0) } == 0;
    answered || std::io::Error::last_os_error().raw_os_error() != Some(libc::ESRCH)
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    /// Before anything is asked of another app: an app that is not running
    /// reads as no windows, whether or not this test process may use
    /// Accessibility, and is looked for again at the next read.
    #[test]
    fn an_app_that_is_not_running_reads_as_no_windows() {
        let budgets = Budgets {
            max_nodes: 10,
            max_depth: 2,
            deadline: Duration::from_millis(50),
        };
        let mut windows = AppWindows::of_web_app("invalid.hex.no-such-call-app", budgets)
            .caching_tiles(Some(|_| true));
        for _ in 0..2 {
            assert_eq!(windows.snapshot(), Snapshot::default());
            assert!(windows.app.is_none());
            assert!(windows.cache.is_none());
        }
    }

    #[test]
    fn a_process_that_has_gone_is_no_longer_running() {
        let mut child = std::process::Command::new("/bin/sleep")
            .arg("30")
            .spawn()
            .unwrap();
        let pid = child.id() as i32;
        assert!(running(pid));
        child.kill().unwrap();
        child.wait().unwrap();
        assert!(!running(pid));
    }
}
