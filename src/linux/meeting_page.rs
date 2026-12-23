//! The page a Linux browser holding the microphone shows, for meeting
//! detection. Every window of the browser's processes is read through AT-SPI
//! (`atspi::application_windows`), found by process rather than by focus:
//! GNOME and KDE name no focused window, and a call often runs behind
//! another app. The pages then go through the same choice as macOS and
//! Windows (`detection::call_page`), so a known call site gets its own name
//! and the Always record setting. Firefox exposes its pages whenever the
//! accessibility bus runs; Chromium browsers only with
//! `--force-renderer-accessibility` or a running screen reader. Without
//! pages, a window title can still name a Google Meet call ("Meet -
//! abc-defg-hij"); a browser with neither keeps the "Browser call" offer.
//!
//! Windows are matched by the process of the browser's accessibility-bus
//! connection. A Flatpak or Snap browser's connection may belong to its
//! sandbox's bus proxy instead, so its windows may not be found and its calls
//! keep the "Browser call" offer.

use crate::dictation::browser_page::BrowserPages;
use crate::dictation::context::ContextSnapshot;
use crate::linux::atspi::WindowPages;
use crate::meeting::window_title;

pub(crate) fn capture_for_meeting(
    canonical_bundle_id: &str,
) -> color_eyre::Result<ContextSnapshot> {
    let Some(application) =
        crate::microphone_activity::canonical_application_name(canonical_bundle_id)
    else {
        return Ok(ContextSnapshot::default());
    };
    let windows =
        crate::linux::atspi::application_windows(|pid| process_is(pid, canonical_bundle_id));
    Ok(snapshot(application, windows))
}

fn snapshot(application: &str, windows: Vec<WindowPages>) -> ContextSnapshot {
    let (browser_url, window_title) = crate::meeting::detection::call_page(&pages(windows));
    ContextSnapshot {
        application: Some(application.into()),
        browser_url,
        window_title,
        ..Default::default()
    }
}

/// The windows' pages and titles, in the windows' order. A page's own title
/// (its HTML title) comes before its window's: Chromium's accessible window
/// title adds the browser's name and, during a call, a media note
/// ("Microphone recording", localized), so it is only a fallback, with the
/// browser's name and Chromium's English media notes removed.
fn pages(windows: Vec<WindowPages>) -> BrowserPages {
    let mut pages = BrowserPages::default();
    for window in windows {
        if let Some((url, title)) = window.page {
            pages.push_url(Some(url.into()));
            pages.push_title(title);
        }
        pages.push_title(
            window
                .title
                .map(|title| without_media_notes(&window_title::normalize_window_title(&title))),
        );
    }
    pages
}

/// The notes Chromium appends to a tab's accessible label, and so to its
/// window's accessible title, while the tab uses media or capture. They are
/// localized; only the English ones are known here, so a title in another
/// language keeps its note.
const CHROMIUM_TAB_NOTES: &[&str] = &[
    "Camera and microphone recording",
    "Microphone recording",
    "Camera recording",
    "Sharing your screen",
    "Sharing screen",
    "Sharing a tab",
    "Sharing a window",
    "Audio playing",
    "Audio muted",
    "Bluetooth device connected",
    "Connected to a USB device",
    "Connected to a serial port",
    "Connected to a HID device",
];

/// A window title without Chromium's trailing media notes: "Meet -
/// abc-defg-hij - Microphone recording" names the call "Meet -
/// abc-defg-hij", whose code then keys it however the note changes.
fn without_media_notes(title: &str) -> String {
    let mut title = title.trim();
    while let Some(page) = CHROMIUM_TAB_NOTES.iter().find_map(|note| {
        title
            .strip_suffix(note)
            .and_then(|page| page.strip_suffix(" - "))
            .filter(|page| !page.trim().is_empty())
    }) {
        title = page.trim_end();
    }
    title.to_string()
}

/// Whether the running process `pid` is `canonical_bundle_id`'s, by its
/// executable's file name or, failing that, its command name. The browser's
/// windows belong to its main process, not the audio process holding the
/// microphone, so the browser is matched by executable rather than by pid.
fn process_is(pid: u32, canonical_bundle_id: &str) -> bool {
    let executable = std::fs::read_link(format!("/proc/{pid}/exe"))
        .ok()
        .map(|path| path.to_string_lossy().into_owned())
        .and_then(|path| {
            // Linux names a running binary that was removed or replaced
            // "… (deleted)", as after a package update.
            let path = path.strip_suffix(" (deleted)").unwrap_or(&path);
            std::path::Path::new(path)
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
        });
    let command = std::fs::read_to_string(format!("/proc/{pid}/comm"))
        .ok()
        .map(|command| command.trim().to_string());
    [executable, command]
        .into_iter()
        .flatten()
        .any(|name| names_application(&name, canonical_bundle_id))
}

/// Whether an executable's file name is `canonical_bundle_id`'s. Nix wrappers
/// rename the wrapped binary `.<name>-wrapped` (`.firefox-wrapped`), possibly
/// more than once, and a removed binary's name ends in " (deleted)".
fn names_application(executable: &str, canonical_bundle_id: &str) -> bool {
    let mut name = executable.strip_suffix(" (deleted)").unwrap_or(executable);
    while let Some(inner) = name
        .strip_prefix('.')
        .and_then(|name| name.strip_suffix("-wrapped"))
    {
        name = inner;
    }
    crate::microphone_activity::canonical_bundle_id_for(name, None) == Some(canonical_bundle_id)
}

#[cfg(test)]
mod tests {
    use url::Url;

    use super::*;

    fn window(title: &str, url: &str, page: &str) -> WindowPages {
        WindowPages {
            title: Some(title.into()),
            page: Url::parse(url).ok().map(|url| (url, Some(page.into()))),
        }
    }

    #[test]
    fn a_background_meet_window_names_the_call() {
        let pages = pages(vec![
            window(
                "Inbox - Google Chrome",
                "https://mail.example.com/",
                "Inbox",
            ),
            window(
                "Meet - abc-defg-hij - Google Chrome",
                "https://meet.google.com/abc-defg-hij",
                "Meet - abc-defg-hij",
            ),
        ]);
        let (url, _) = crate::meeting::detection::call_page(&pages);
        assert_eq!(
            url.as_ref().and_then(Url::host_str),
            Some("meet.google.com")
        );
    }

    #[test]
    fn the_page_title_outranks_the_annotated_window_title() {
        let pages = pages(vec![window(
            "Meet - abc-defg-hij - Microphone recording - Chromium",
            "https://meet.google.com/abc-defg-hij",
            "Meet - abc-defg-hij",
        )]);
        let (_, title) = crate::meeting::detection::call_page(&pages);
        assert_eq!(title.as_deref(), Some("Meet - abc-defg-hij"));
    }

    #[test]
    fn an_annotated_meet_window_title_names_the_call_without_its_note() {
        for title in [
            "Meet - abc-defg-hij - Microphone recording - Google Chrome",
            "Meet - abc-defg-hij - Camera and microphone recording - Chromium",
            "Meet - abc-defg-hij - Sharing your screen - Audio playing - Google Chrome",
        ] {
            let snapshot = snapshot(
                "Google Chrome",
                vec![WindowPages {
                    title: Some(title.into()),
                    page: None,
                }],
            );
            assert_eq!(
                snapshot.window_title.as_deref(),
                Some("Meet - abc-defg-hij")
            );
            let candidate = crate::meeting::detection::candidate_from_context(&snapshot)
                .expect("a Meet window title names a call");
            assert_eq!(candidate.call.as_deref(), Some("abc-defg-hij"), "{title}");
            assert!(!candidate.title.contains("recording"), "{title}");
            assert!(!candidate.title.contains("abc-defg-hij -"), "{title}");
        }
    }

    #[test]
    fn a_page_named_like_a_note_keeps_its_name() {
        assert_eq!(without_media_notes("Audio playing"), "Audio playing");
        assert_eq!(
            without_media_notes("Design sync - Audio playing"),
            "Design sync"
        );
    }

    #[test]
    fn executables_name_their_browser() {
        assert!(names_application("chrome", "com.google.Chrome"));
        assert!(names_application("firefox", "org.mozilla.firefox"));
        assert!(names_application(".firefox-wrapped", "org.mozilla.firefox"));
        assert!(names_application("chrome (deleted)", "com.google.Chrome"));
        assert!(!names_application("firefox", "com.google.Chrome"));
        assert!(!names_application("bash", "com.google.Chrome"));
        assert!(!names_application(".firefox-wrappe", "org.mozilla.firefox"));
    }

    #[test]
    fn wrapped_chromium_names_chromium() {
        let chromium = crate::microphone_activity::canonical_bundle_id_for("chromium", None)
            .expect("chromium is a known browser");
        assert!(names_application(".chromium-wrapped", chromium));
        assert!(names_application("..chromium-wrapped-wrapped", chromium));
    }
}
