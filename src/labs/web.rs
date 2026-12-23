//! The labs Hex's website lists: `site/src/labs.json`, from which the site
//! builds a page and a social card per lab at `/hex/labs/<id>`. Only the
//! test below reads it: it fails when the file is out of date with this
//! registry, and `HEX_UPDATE_LABS_JSON=1 scripts/check labs::web` rewrites it.

use super::{Audience, Feature, Os};

impl Feature {
    /// Whether Hex's website lists it: every public build has it. Dev
    /// features are left out, and so are the labs that only matter once
    /// Annotate is on.
    const fn on_the_web(self) -> bool {
        matches!(self.audience(), Audience::Everyone)
            && !matches!(
                self,
                Self::Screenshots
                    | Self::ScreenRecording
                    | Self::AnnotateReplay
                    | Self::AnnotatePointerScreen
                    | Self::CopyCaptureZip
                    | Self::AnnotateAgentTools
                    | Self::AnnotateAgentInstall
                    | Self::AnnotateShortcutPastes
                    | Self::AnnotateLastSession
                    | Self::AnnotateRepeatSend
                    | Self::AnnotateArrowSuggestions
                    | Self::ScreenshotAutoClose
                    | Self::ScreenshotCopyCloses
                    | Self::RecordingShiftInk
                    | Self::UnifiedCapture
            )
    }

    /// The summary the website lists. A Labs card's `summary` names the keys
    /// its own OS has (the special-keys lab's Windows build lists Insert
    /// through Page Down), so a lab whose line depends on the OS is fixed to
    /// one line here, and `site/src/labs.json` is the same file on every OS.
    const fn web_summary(self) -> &'static str {
        match self {
            Self::StandaloneSpecialKeys => {
                "Use a special key alone as a shortcut: Insert, Home, End, Page Up, or Page Down on Windows, and Menu, Pause, or Scroll Lock on Linux"
            }
            Self::HoldThroughKeys => {
                "If a shortcut is made only of Option, Command, Shift, Control, or Globe, with no letter or number key, pressing another key or clicking after the first second no longer ends the dictation. Let go to finish."
            }
            Self::StopAnyCallRecording => {
                "Also stop an offered or by-hand call recording 30 s after its call app leaves the microphone, even with Stop when the call ends off; on macOS a calendar reminder's recording stops the same way"
            }
            _ => self.summary(),
        }
    }
}

impl Os {
    const fn id(self) -> &'static str {
        match self {
            Self::Macos => "macos",
            Self::Windows => "windows",
            Self::Linux => "linux",
        }
    }
}

/// `site/src/labs.json`: the website's labs, in the registry's order.
fn catalog_json() -> String {
    let labs: Vec<_> = Feature::ALL
        .into_iter()
        .filter(|feature| feature.on_the_web())
        .map(|feature| {
            let added = feature.added();
            serde_json::json!({
                "id": feature.name(),
                "title": feature.title(),
                "summary": feature.web_summary(),
                "group": feature.group().id(),
                "groupTitle": feature.group().title(),
                "oses": feature.oses().iter().map(|os| os.id()).collect::<Vec<_>>(),
                "added": format!("{}-{:02}-{:02}", added / 10000, added / 100 % 100, added % 100),
            })
        })
        .collect();
    let mut value = serde_json::json!({ "labs": labs });
    sort_keys(&mut value);
    let mut json = serde_json::to_string_pretty(&value).expect("the catalog serializes");
    json.push('\n');
    json
}

/// Keep the catalog sorted at every level even with serde_json's
/// `preserve_order` feature enabled elsewhere in the binary.
fn sort_keys(value: &mut serde_json::Value) {
    match value {
        serde_json::Value::Object(map) => {
            let mut entries: Vec<(String, serde_json::Value)> = map
                .iter()
                .map(|(key, value)| (key.clone(), value.clone()))
                .collect();
            entries.sort_by(|left, right| left.0.cmp(&right.0));
            let mut sorted = serde_json::Map::new();
            for (key, mut value) in entries {
                sort_keys(&mut value);
                sorted.insert(key, value);
            }
            *map = sorted;
        }
        serde_json::Value::Array(values) => {
            for value in values {
                sort_keys(value);
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PATH: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/site/src/labs.json");

    /// The 1-based line two files first differ on, or `None` when one ends
    /// before the other: a stale file reports the line to look at.
    fn first_difference(saved: &str, expected: &str) -> Option<usize> {
        saved
            .lines()
            .zip(expected.lines())
            .position(|(saved, expected)| saved != expected)
            .map(|line| line + 1)
    }

    #[test]
    fn the_website_lists_every_public_lab() {
        let expected = catalog_json();
        if std::env::var_os("HEX_UPDATE_LABS_JSON").is_some() {
            std::fs::write(PATH, &expected).unwrap();
            return;
        }
        // Git checks text files out with CRLF where `core.autocrlf` is set, as
        // it is on Windows; the file Hex writes, and the repository's copy, is
        // LF. Compare lines so a checkout's line endings don't read as drift.
        let saved = std::fs::read_to_string(PATH)
            .unwrap_or_default()
            .replace("\r\n", "\n");
        if saved != expected {
            let at = first_difference(&saved, &expected).map_or_else(
                || "where one file ends".to_string(),
                |line| format!("at line {line}"),
            );
            panic!(
                "site/src/labs.json is out of date with the Labs registry {at}; \
                 run `HEX_UPDATE_LABS_JSON=1 scripts/check labs::web` and commit it"
            );
        }
    }

    #[test]
    fn the_website_leaves_out_developer_and_capture_build_labs() {
        assert!(Feature::YoloMode.on_the_web());
        for feature in [
            Feature::VoiceFilter,
            Feature::VoiceRemote,
            Feature::MeetingRadar,
            Feature::Translate,
            Feature::Screenshots,
            Feature::ScreenRecording,
            Feature::AnnotateReplay,
            Feature::AnnotatePointerScreen,
            Feature::CopyCaptureZip,
            Feature::AnnotateAgentTools,
            Feature::AnnotateAgentInstall,
            Feature::AnnotateShortcutPastes,
            Feature::AnnotateLastSession,
            Feature::AnnotateRepeatSend,
            Feature::AnnotateArrowSuggestions,
            Feature::ScreenshotAutoClose,
            Feature::ScreenshotCopyCloses,
            Feature::RecordingShiftInk,
            Feature::UnifiedCapture,
        ] {
            assert!(!feature.on_the_web(), "{}", feature.name());
        }
        for feature in Feature::ALL {
            assert!(!feature.oses().is_empty(), "{} has no OS", feature.name());
            assert!(!feature.title().is_empty() && !feature.summary().is_empty());
        }
    }
}
