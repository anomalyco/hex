//! The call service web app (PWA) a Chromium browser on Linux was started
//! as, to name a browser call after it (#3872).
//!
//! PipeWire names a web app's microphone stream after its browser
//! (`chrome`), and Linux has no page to read, so a call in the Teams web app
//! looked like any other browser page. Chrome, Brave, Edge, and Chromium
//! start an installed web app with `--app-id=<id>` on the browser process
//! when the app is what launched the browser; the stream belongs to that
//! process's audio service, a child of it. The app's own `.desktop` entry
//! (`chrome-<id>-<profile>.desktop`) names it. Only `/proc` and that entry are
//! read: no window, title, or page.
//!
//! The name is a hint, never the call's identity. Every browser window
//! opened later joins the same process, whose command line keeps the flag
//! after the web app's window closes, and every page's microphone goes
//! through its one audio service. Nothing in `/proc` tells the web app's call
//! from a Meet tab or a dictation field in another window, so a browser call
//! named this way stays the browser's: its answer, its 20 s wait, and no
//! Always record. A web app opened while its browser already runs joins that
//! browser's process, which carries no `--app-id`, and is not named at all.

use std::collections::HashMap;
use std::path::Path;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

/// The call services a web app may be, by the start of its name (lowercase,
/// a whole word), and the name Hex shows for each: a desktop entry's own
/// name may carry a suffix such as "(PWA)".
const CALL_WEB_APPS: &[(&str, &str)] = &[
    ("microsoft teams", "Microsoft Teams"),
    ("teams", "Microsoft Teams"),
    ("slack", "Slack"),
    ("discord", "Discord"),
    ("whatsapp", "WhatsApp"),
    ("zoom", "Zoom"),
];

/// How many processes above the stream's are looked at: the audio service's
/// parent is the browser process.
const ANCESTORS: usize = 4;

/// How long a process's answer is reused: detection asks on every poll, and
/// a reused pid gets a fresh answer within this.
const REMEMBER_FOR: Duration = Duration::from_secs(30);

/// Each process's answer, and when it was read.
type Answers = HashMap<i32, (Instant, Option<String>)>;

/// The name of the call service whose web app the browser process running
/// `pid` was started as, if any.
pub(crate) fn call_web_app_name(pid: i32) -> Option<String> {
    static ANSWERS: OnceLock<Mutex<Answers>> = OnceLock::new();
    let answers = ANSWERS.get_or_init(Mutex::default);
    let now = Instant::now();
    {
        let mut answers = answers.lock().unwrap_or_else(|error| error.into_inner());
        answers.retain(|_, (at, _)| now.saturating_duration_since(*at) < REMEMBER_FOR);
        if let Some((_, name)) = answers.get(&pid) {
            return name.clone();
        }
    }
    // Read without the lock held: `/proc` and the applications folder.
    let name = look_up(pid);
    answers
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .insert(pid, (now, name.clone()));
    name
}

fn look_up(pid: i32) -> Option<String> {
    let app_id = app_id_of(pid, read_cmdline, super::os::parent_pid)?;
    let applications = crate::app_paths::data_dir()?.join("applications");
    desktop_entry_name(&applications, &app_id).and_then(|name| call_service(&name))
}

fn read_cmdline(pid: i32) -> Option<Vec<u8>> {
    std::fs::read(format!("/proc/{pid}/cmdline")).ok()
}

/// The `--app-id` of the nearest browser process at or above `pid`, at most
/// [`ANCESTORS`] levels up. The walk stops at the first browser process (one
/// without `--type=`), so a browser launched from another browser's web app
/// never takes that app's name.
fn app_id_of(
    pid: i32,
    cmdline_of: impl Fn(i32) -> Option<Vec<u8>>,
    parent_of: impl Fn(i32) -> Option<i32>,
) -> Option<String> {
    let mut current = pid;
    for _ in 0..=ANCESTORS {
        if current <= 1 {
            return None;
        }
        let arguments = arguments(&cmdline_of(current)?);
        if let Some(id) = arguments
            .iter()
            .find_map(|argument| argument.strip_prefix("--app-id="))
        {
            return valid_app_id(id).then(|| id.to_owned());
        }
        if !arguments
            .iter()
            .any(|argument| argument.starts_with("--type="))
        {
            return None;
        }
        current = parent_of(current)?;
    }
    None
}

/// A command line's arguments. Chrome rewrites its own command line into one
/// space-separated string, so spaces separate arguments as NULs do.
fn arguments(cmdline: &[u8]) -> Vec<String> {
    String::from_utf8_lossy(cmdline)
        .split(|character: char| character == '\0' || character.is_ascii_whitespace())
        .filter(|argument| !argument.is_empty())
        .map(str::to_owned)
        .collect()
}

/// Chromium app IDs are exactly 32 letters from `a` to `p`; anything else
/// never reaches a file name.
fn valid_app_id(id: &str) -> bool {
    id.len() == 32 && id.bytes().all(|byte| (b'a'..=b'p').contains(&byte))
}

/// The `Name=` of the web app's desktop entry in `applications`
/// (`<browser>-<id>-<profile>.desktop`).
fn desktop_entry_name(applications: &Path, app_id: &str) -> Option<String> {
    let infix = format!("-{app_id}-");
    std::fs::read_dir(applications)
        .ok()?
        .flatten()
        .filter(|entry| {
            let file = entry.file_name();
            let file = file.to_string_lossy();
            file.ends_with(".desktop") && file.contains(&infix)
        })
        .find_map(|entry| entry_name(&std::fs::read_to_string(entry.path()).ok()?))
}

/// The untranslated `Name=` of a desktop file's `[Desktop Entry]` group.
fn entry_name(contents: &str) -> Option<String> {
    let mut in_entry = false;
    for line in contents.lines().map(str::trim) {
        if line.starts_with('[') {
            in_entry = line == "[Desktop Entry]";
            continue;
        }
        if in_entry && let Some(name) = line.strip_prefix("Name=") {
            let name = name.trim();
            return (!name.is_empty()).then(|| name.to_owned());
        }
    }
    None
}

/// The call service a web app named `name` is, by the name Hex shows for
/// it: the web app's name starts with the service's, as a whole word.
fn call_service(name: &str) -> Option<String> {
    let lowercase = name.to_lowercase();
    CALL_WEB_APPS
        .iter()
        .find(|(prefix, _)| {
            lowercase.strip_prefix(prefix).is_some_and(|rest| {
                rest.chars()
                    .next()
                    .is_none_or(|next| !next.is_alphanumeric())
            })
        })
        .map(|(_, label)| (*label).to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: &str = "cifhbcnohmdccbgoicgdjpfamggdegmo";

    fn processes(pid: i32) -> Option<Vec<u8>> {
        match pid {
            // The audio service, its arguments separated by NULs.
            30 => Some(b"chrome\0--type=utility\0--utility-sub-type=audio\0".to_vec()),
            // The browser process, its command line rewritten with spaces.
            20 => Some(
                format!("/opt/google/chrome/chrome --profile-directory=Default --app-id={ID}")
                    .into_bytes(),
            ),
            // A browser started normally, and its audio service.
            31 => Some(b"/opt/google/chrome/chrome --type=utility".to_vec()),
            21 => Some(b"/opt/google/chrome/chrome --profile-directory=Default".to_vec()),
            // That browser was launched from a web app's browser.
            11 => Some(format!("/opt/google/chrome/chrome --app-id={ID}").into_bytes()),
            // A chain of child processes (40 to 44) under the browser 20.
            40..=44 => Some(b"chrome --type=renderer".to_vec()),
            _ => None,
        }
    }

    fn parents(pid: i32) -> Option<i32> {
        match pid {
            30 => Some(20),
            31 => Some(21),
            21 => Some(11),
            40..=43 => Some(pid + 1),
            44 => Some(20),
            _ => Some(1),
        }
    }

    #[test]
    fn the_audio_service_takes_its_browser_s_app_id() {
        assert_eq!(app_id_of(30, processes, parents).as_deref(), Some(ID));
        assert_eq!(app_id_of(20, processes, parents).as_deref(), Some(ID));
    }

    #[test]
    fn an_app_id_a_few_levels_up_is_found_but_not_beyond_the_limit() {
        // 43 is two levels below the browser, 40 is five.
        assert_eq!(app_id_of(43, processes, parents).as_deref(), Some(ID));
        assert_eq!(app_id_of(41, processes, parents).as_deref(), Some(ID));
        assert_eq!(app_id_of(40, processes, parents), None);
    }

    #[test]
    fn a_browser_started_normally_has_no_app_id_whatever_launched_it() {
        assert_eq!(app_id_of(31, processes, parents), None);
        assert_eq!(app_id_of(99, processes, parents), None);
    }

    #[test]
    fn only_a_chromium_app_id_is_taken() {
        for id in [
            "../../etc".to_owned(),
            "abc".to_owned(),
            "z".repeat(32),
            "a".repeat(33),
        ] {
            let cmdline = |_: i32| Some(format!("chrome --app-id={id}").into_bytes());
            assert_eq!(app_id_of(5, cmdline, |_| None), None, "{id}");
        }
    }

    #[test]
    fn a_desktop_entry_names_its_web_app() {
        let entry = "[Desktop Entry]\nVersion=1.0\nName=Microsoft Teams\nName[de]=Teams\n\
                     Exec=/opt/google/chrome/google-chrome --app-id=x\n\
                     [Desktop Action New]\nName=New window\n";
        assert_eq!(entry_name(entry).as_deref(), Some("Microsoft Teams"));
        assert_eq!(entry_name("[Desktop Action New]\nName=New\n"), None);
    }

    #[test]
    fn the_entry_is_found_by_its_app_id() {
        let directory = std::env::temp_dir().join(format!("hex-web-apps-{}", std::process::id()));
        std::fs::create_dir_all(&directory).unwrap();
        std::fs::write(
            directory.join(format!("chrome-{ID}-Default.desktop")),
            "[Desktop Entry]\nName=Microsoft Teams (PWA)\n",
        )
        .unwrap();
        std::fs::write(
            directory.join("chrome-abcdefghijklmnopabcdefghijklmnop-Default.desktop"),
            "[Desktop Entry]\nName=Other\n",
        )
        .unwrap();
        let found = desktop_entry_name(&directory, ID);
        let missing = desktop_entry_name(&directory, &"p".repeat(32));
        let _ = std::fs::remove_dir_all(&directory);
        assert_eq!(found.as_deref(), Some("Microsoft Teams (PWA)"));
        assert_eq!(missing, None);
    }

    #[test]
    fn only_a_call_service_s_web_app_names_a_call() {
        let service = |name| call_service(name);
        assert_eq!(
            service("Microsoft Teams (PWA)").as_deref(),
            Some("Microsoft Teams")
        );
        assert_eq!(service("Teams").as_deref(), Some("Microsoft Teams"));
        assert_eq!(service("zoom Workplace").as_deref(), Some("Zoom"));
        assert_eq!(service("Slack").as_deref(), Some("Slack"));
        assert_eq!(service("Teamscale"), None);
        assert_eq!(service("YouTube Music"), None);
    }
}
