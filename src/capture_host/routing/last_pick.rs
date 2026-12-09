//! Labs › Suggest the last session: where the last capture of the same site,
//! terminal folder or app was sent by hand, kept in
//! `<support>/annotation-router/last-picks.json` and read back as a weighed
//! clue for the next capture of it. A suggestion only: it never sends on its
//! own, and a saved rule or any obeyed source still decides first.
//!
//! Labs › Repeat the last send reads the same store: a pick in
//! the last five minutes is worth a send, which goes after the Undo countdown
//! and keeps the run going. Undo forgets the pick, which ends the run.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use scrawl_capture::model::Destination;
use scrawl_capture::routing::{self, policy, smart};
use serde::{Deserialize, Serialize};

use super::{AutoSendBy, RouteAnswer, Routed, now_ms};

const MINUTE_MS: u64 = 60_000;
/// A pick this recent is worth the source's full points.
const FRESH_MS: u64 = 60 * MINUTE_MS;
/// An older pick is worth less, and after this long nothing.
const KEPT_MS: u64 = 24 * 60 * MINUTE_MS;
const OLDER_POINTS: u32 = 60;
/// With Repeat the last send on, a pick this recent sends the next capture.
const RUN_MS: u64 = 5 * MINUTE_MS;
/// The most keys remembered; the oldest go first.
const MAX_KEYS: usize = 200;

#[derive(Default, Serialize, Deserialize)]
struct Store {
    #[serde(default)]
    picks: BTreeMap<String, Pick>,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Pick {
    session: String,
    at_ms: u64,
    /// The capture that was sent, so its Undo forgets only its own pick.
    bundle: String,
}

/// What a capture's picks are remembered under: the tab's origin, else the
/// captured terminal's folder (never the home folder or `/`), else the app.
#[cfg(test)]
pub(super) fn key(
    url: Option<&str>,
    terminal: Option<&Path>,
    bundle_id: Option<&str>,
) -> Option<String> {
    key_with_dev_build(url, terminal, bundle_id, None)
}

/// [`key`] with the checkout an unbundled dev build runs from: it keys like a terminal folder, so
/// Labs › Suggest the last session and Repeat the last send work for a dev build with no bundle ID.
pub(super) fn key_with_dev_build(
    url: Option<&str>,
    terminal: Option<&Path>,
    bundle_id: Option<&str>,
    dev_build: Option<&Path>,
) -> Option<String> {
    if let Some(parsed) = url.and_then(routing::parse_url) {
        return Some(format!("site:{}", parsed.origin()));
    }
    if let Some(folder) = terminal.filter(|folder| policy::is_terminal_folder(folder)) {
        return Some(format!("terminal:{}", folder.display()));
    }
    if let Some(id) = bundle_id.map(str::trim).filter(|id| !id.is_empty()) {
        return Some(format!("app:{id}"));
    }
    let folder = dev_build.filter(|folder| policy::is_terminal_folder(folder))?;
    Some(format!("terminal:{}", folder.display()))
}

fn file() -> Option<PathBuf> {
    (crate::labs::annotate_last_session() || crate::labs::annotate_repeat_send()).then_some(())?;
    let support = crate::app_paths::support_dir().ok()?;
    Some(support.join("annotation-router").join("last-picks.json"))
}

/// Whether a send that went out counts as a pick: one made by hand, or one
/// repeated from an earlier pick.
pub(super) fn counts(by_hand: bool, via: &str) -> bool {
    by_hand || via == smart::Source::LastPick.via()
}

/// Whether `to` leads on a pick recent enough to be repeated.
pub(super) fn sends(to: &smart::Scored) -> bool {
    to.lead().is_some_and(|reason| {
        reason.basis == smart::Basis::Clue(smart::Source::LastPick)
            && reason.points >= smart::SEND_AT
    }) && crate::labs::annotate_repeat_send()
}

/// A send of `routed` went out: remembered when it counts as a pick.
pub(super) fn sent(routed: &Routed, by_hand: bool, dest: &Destination) {
    if counts(by_hand, &dest.via)
        && let (Some(key), Some(file)) = (routed.pick_key.as_deref(), file())
    {
        record_in(&file, key, &dest.session, &name(&routed.bundle), now_ms());
    }
}

/// `routed`'s send was taken back: its own pick is forgotten.
pub(super) fn taken_back(routed: Option<&Routed>) {
    if let Some(routed) = routed
        && let (Some(key), Some(file)) = (routed.pick_key.as_deref(), file())
    {
        forget_in(&file, key, &name(&routed.bundle));
    }
}

/// `routed`'s send was cancelled before it went. A repeated send's pick is
/// forgotten, whichever capture made it, which ends the run: the next capture
/// only suggests.
pub(super) fn cancelled(routed: Option<&Routed>) {
    if let Some(routed) = routed
        && matches!(
            routed.answer,
            RouteAnswer::Rule {
                by: AutoSendBy::LastPick,
                ..
            }
        )
        && let (Some(key), Some(file)) = (routed.pick_key.as_deref(), file())
    {
        let mut store = read(&file);
        if store.picks.remove(key).is_some() {
            write(&file, &store);
        }
    }
}

/// The clue the last pick for `key` gives, when its session is still open.
pub(super) fn clue(
    key: Option<&str>,
    now_ms: u64,
    candidates: &[smart::Candidate],
) -> Option<smart::Clue> {
    clue_in(
        &file()?,
        key?,
        now_ms,
        candidates,
        crate::labs::annotate_repeat_send(),
    )
}

fn name(bundle: &Path) -> String {
    bundle
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}

fn read(file: &Path) -> Store {
    std::fs::read(file)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

fn write(file: &Path, store: &Store) {
    let written = (|| -> std::io::Result<()> {
        if let Some(parent) = file.parent() {
            let mut builder = std::fs::DirBuilder::new();
            builder.recursive(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::DirBuilderExt;
                builder.mode(0o700);
            }
            builder.create(parent)?;
        }
        let mut bytes = serde_json::to_vec_pretty(store).map_err(std::io::Error::other)?;
        bytes.push(b'\n');
        crate::durable::write_private(file, &bytes)
    })();
    if let Err(error) = written {
        tracing::warn!(%error, "could not save the last capture pick");
    }
}

fn record_in(file: &Path, key: &str, session: &str, bundle: &str, now_ms: u64) {
    let mut store = read(file);
    store.picks.insert(
        key.to_owned(),
        Pick {
            session: session.to_owned(),
            at_ms: now_ms,
            bundle: bundle.to_owned(),
        },
    );
    store
        .picks
        .retain(|_, pick| now_ms.saturating_sub(pick.at_ms) <= KEPT_MS);
    while store.picks.len() > MAX_KEYS {
        let Some(oldest) = store
            .picks
            .iter()
            .min_by_key(|(_, pick)| pick.at_ms)
            .map(|(key, _)| key.clone())
        else {
            break;
        };
        store.picks.remove(&oldest);
    }
    write(file, &store);
}

fn forget_in(file: &Path, key: &str, bundle: &str) {
    let mut store = read(file);
    if store
        .picks
        .get(key)
        .is_some_and(|pick| pick.bundle == bundle)
    {
        store.picks.remove(key);
        write(file, &store);
    }
}

fn clue_in(
    file: &Path,
    key: &str,
    now_ms: u64,
    candidates: &[smart::Candidate],
    repeat: bool,
) -> Option<smart::Clue> {
    let pick = read(file).picks.remove(key)?;
    let ago = now_ms.checked_sub(pick.at_ms)?;
    if ago > KEPT_MS || !candidates.iter().any(|c| c.id == pick.session) {
        return None;
    }
    let what = match key.split_once(':') {
        Some(("site", _)) => "site",
        Some(("terminal", _)) => "terminal folder",
        _ => "app",
    };
    let clue = smart::Clue::new(
        smart::Source::LastPick,
        smart::Pointer::Session {
            id: pick.session,
            directory: None,
        },
        format!(
            "the last capture of this {what} was sent here {} ago",
            smart::ago_text(ago)
        ),
    );
    Some(if repeat && ago <= RUN_MS {
        clue.worth(smart::SEND_AT)
    } else if ago <= FRESH_MS {
        clue
    } else {
        clue.worth(OLDER_POINTS)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn candidate(id: &str, title: &str) -> smart::Candidate {
        smart::Candidate {
            id: id.into(),
            title: title.into(),
            directory: None,
            repo: None,
            updated_ms: 0,
            viewed_ms: None,
        }
    }

    /// A store of its own per test, removed when the test ends.
    struct Temp(PathBuf);

    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn store() -> (Temp, PathBuf) {
        static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let dir = std::env::temp_dir().join(format!(
            "hex-last-picks-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        ));
        let file = dir.join("router").join("last-picks.json");
        (Temp(dir), file)
    }

    #[test]
    fn a_capture_is_keyed_by_its_site_then_its_terminal_then_its_app() {
        let (repo, expected_terminal, root) = if cfg!(windows) {
            (r"C:\code\hex", r"terminal:C:\code\hex", r"C:\")
        } else {
            ("/code/hex", "terminal:/code/hex", "/")
        };
        assert_eq!(
            key(
                Some("https://nightmail.dev/tv?look=4"),
                Some(Path::new(repo)),
                Some("net.imput.helium")
            )
            .as_deref(),
            Some("site:https://nightmail.dev")
        );
        assert_eq!(
            key(None, Some(Path::new(repo)), Some("com.mitchellh.ghostty")).as_deref(),
            Some(expected_terminal)
        );
        assert_eq!(
            key(None, Some(Path::new(root)), Some("dev.rune.opencode")).as_deref(),
            Some("app:dev.rune.opencode")
        );
        assert_eq!(key(None, None, Some("  ")), None);
        // An unbundled dev build keys on its checkout, like a terminal's folder.
        let root = std::env::temp_dir().join("anomaly-rune-ui");
        assert_eq!(
            key_with_dev_build(None, None, None, Some(&root)),
            Some(format!("terminal:{}", root.display()))
        );
        assert_eq!(
            key_with_dev_build(None, None, Some("anomaly.hex"), Some(&root)).as_deref(),
            Some("app:anomaly.hex")
        );
    }

    #[test]
    fn the_last_pick_leads_the_next_capture_of_the_same_site_without_sending() {
        let (_dir, file) = store();
        let now = 1_000 * MINUTE_MS;
        record_in(&file, "site:https://nightmail.dev", "ses_home", "a", now);
        let candidates = [
            candidate("ses_home", "Nightmail homepage"),
            candidate("ses_sign", "Nightmail sign-in"),
        ];
        let clue = clue_in(
            &file,
            "site:https://nightmail.dev",
            now + 8 * MINUTE_MS,
            &candidates,
            false,
        )
        .expect("a clue");
        assert!(clue.note.contains("8 min"), "{}", clue.note);
        let evidence = smart::Evidence {
            clues: vec![clue],
            candidates: candidates.to_vec(),
            now_ms: now + 8 * MINUTE_MS,
            ..Default::default()
        };
        let judgement = smart::decide(&evidence, smart::Policy::Weigh);
        match judgement.decision {
            smart::Decision::Offer { choices } => {
                assert_eq!(choices[0].candidate.id, "ses_home");
            }
            other => panic!("a suggestion, never a send: {other:?}"),
        }
        // Another site, or a session that closed since, gets nothing.
        assert!(clue_in(&file, "site:https://x.com", now, &candidates, false).is_none());
        assert!(
            clue_in(
                &file,
                "site:https://nightmail.dev",
                now,
                &candidates[1..],
                false
            )
            .is_none()
        );
    }

    #[test]
    fn an_older_pick_is_worth_less_and_a_day_old_one_nothing() {
        let (_dir, file) = store();
        let candidates = [candidate("ses_rune", "Rune desktop")];
        record_in(&file, "app:dev.rune.opencode", "ses_rune", "a", 0);
        let fresh = clue_in(&file, "app:dev.rune.opencode", FRESH_MS, &candidates, false).unwrap();
        let older = clue_in(
            &file,
            "app:dev.rune.opencode",
            16 * FRESH_MS,
            &candidates,
            false,
        )
        .unwrap();
        assert_eq!(fresh.points, None);
        assert_eq!(older.points, Some(OLDER_POINTS));
        assert!(
            clue_in(
                &file,
                "app:dev.rune.opencode",
                KEPT_MS + 1,
                &candidates,
                false
            )
            .is_none()
        );
    }

    #[test]
    fn undo_forgets_only_its_own_captures_pick() {
        let (_dir, file) = store();
        let candidates = [candidate("ses_a", "A"), candidate("ses_b", "B")];
        record_in(&file, "app:x", "ses_a", "first", 0);
        record_in(&file, "app:x", "ses_b", "second", 1);
        forget_in(&file, "app:x", "first");
        assert!(clue_in(&file, "app:x", 2, &candidates, false).is_some());
        forget_in(&file, "app:x", "second");
        assert!(clue_in(&file, "app:x", 2, &candidates, false).is_none());
    }

    #[test]
    fn repeat_sends_a_capture_within_five_minutes_of_the_pick_and_suggests_after() {
        let (_dir, file) = store();
        let candidates = [
            candidate("ses_home", "Nightmail homepage"),
            candidate("ses_sign", "Nightmail sign-in"),
        ];
        record_in(&file, "site:https://nightmail.dev", "ses_home", "a", 0);
        let decided = |now_ms: u64, repeat: bool| {
            let clue = clue_in(
                &file,
                "site:https://nightmail.dev",
                now_ms,
                &candidates,
                repeat,
            )
            .expect("a clue");
            let evidence = smart::Evidence {
                clues: vec![clue],
                candidates: candidates.to_vec(),
                now_ms,
                ..Default::default()
            };
            smart::decide(&evidence, smart::Policy::Weigh).decision
        };
        match decided(MINUTE_MS, true) {
            smart::Decision::Send { to, .. } => {
                assert_eq!(to.candidate.id, "ses_home");
                assert_eq!(to.lead().map(|r| r.points), Some(smart::SEND_AT));
            }
            other => panic!("a send within the run: {other:?}"),
        }
        assert!(matches!(
            decided(RUN_MS + 1, true),
            smart::Decision::Offer { .. }
        ));
        assert!(matches!(
            decided(MINUTE_MS, false),
            smart::Decision::Offer { .. }
        ));
    }

    #[test]
    fn a_hand_pick_and_a_repeated_send_count_as_picks_and_nothing_else_does() {
        assert!(counts(true, "chosen"));
        assert!(counts(false, "last-pick"));
        assert!(!counts(false, "rule"));
        assert!(!counts(false, ""));
    }

    #[cfg(unix)]
    #[test]
    fn last_picks_file_is_written_owner_only() {
        use std::os::unix::fs::PermissionsExt;
        let (_dir, file) = store();
        record_in(&file, "site:https://nightmail.dev", "ses_home", "a", 100);
        let mode = std::fs::metadata(&file).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
    }
}
