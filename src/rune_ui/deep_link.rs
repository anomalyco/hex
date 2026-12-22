//! Links that open the window on a page: `hex://labs`,
//! `hex://labs/<feature>` (`hex labs link <feature>` prints it), and
//! `hex://settings/<pane>` (`hex-test://` in a test build). A Labs link
//! opens the store, on Enabled with `?tab=on`, on a chip with
//! `?category=<id>`, searching with `?search=<words>`, and on a lab's group
//! chip when it names one; it never turns a lab on.

use rune::Tx;

use super::labs::LabsLink;
use super::{Pane, Ui};

/// Longer links are ignored: they come from outside Hex.
const MAX_LINK: usize = 2048;

/// The scheme this build registers: a test build's never opens the real Hex.
pub(crate) fn scheme() -> &'static str {
    if crate::app_paths::is_macos_test_build() {
        "hex-test"
    } else {
        "hex"
    }
}

fn percent_decode(segment: &str) -> Option<String> {
    let bytes = segment.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let hex = |b: u8| (b as char).to_digit(16);
        if bytes[i] == b'%'
            && let (Some(&high), Some(&low)) = (bytes.get(i + 1), bytes.get(i + 2))
            && let (Some(high), Some(low)) = (hex(high), hex(low))
        {
            out.push((high * 16 + low) as u8);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

/// Where a link opens the window.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Target {
    /// The Labs store. Names are checked when the link opens, so an
    /// unknown lab or category still opens Labs.
    Labs(LabsLink),
    /// A main pane, by its link name.
    Settings(String),
}

impl LabsLink {
    fn read(name: String, url: &url::Url) -> Self {
        let mut link = Self {
            lab: (!name.is_empty()).then_some(name),
            ..Self::default()
        };
        for (key, value) in url.query_pairs() {
            match &*key {
                "tab" => link.turned_on = value.eq_ignore_ascii_case("on"),
                "category" if !value.is_empty() => {
                    link.category = Some(value.to_ascii_lowercase());
                }
                "search" if !value.trim().is_empty() => link.search = Some(value.into_owned()),
                _ => {}
            }
        }
        link
    }
}

/// The main panes a `hex://settings/<pane>` link names.
const PANES: &[(&str, Pane)] = &[
    ("general", Pane::General),
    ("output", Pane::Output),
    // Only while Labs › Modes editor shows it; otherwise `open` logs and
    // leaves the window where it was.
    ("modes", Pane::Modes),
    ("history", Pane::History),
    ("meetings", Pane::Meetings),
    #[cfg(hex_capture)]
    ("capture", Pane::Capture),
    #[cfg(hex_capture)]
    ("annotate", Pane::Capture),
    #[cfg(all(target_os = "macos", hex_capture))]
    ("screenshots", Pane::Capture),
    ("voice-filter", Pane::VoiceFilter),
];

/// Reads `scheme://labs[/<feature>][?…]` and `scheme://settings/<pane>`. `None`
/// means it is not one of these (a story link, or not ours), for the caller
/// to read another way.
pub(crate) fn parse(link: &str, scheme: &str) -> Option<Result<Target, String>> {
    if link.len() > MAX_LINK {
        return None;
    }
    let url = url::Url::parse(link).ok()?;
    if url.scheme() != scheme {
        return None;
    }
    let host = url.host_str()?;
    if host != "labs" && host != "settings" {
        return None;
    }
    let segments: Option<Vec<String>> = url
        .path_segments()
        .into_iter()
        .flatten()
        .filter(|segment| !segment.is_empty())
        .map(percent_decode)
        .collect();
    let Some(segments) = segments else {
        return Some(Err("the link isn't valid UTF-8".into()));
    };
    let name = segments.join("/").to_ascii_lowercase();
    Some(match (host, name.is_empty()) {
        ("labs", _) => Ok(Target::Labs(LabsLink::read(name, &url))),
        (_, true) => Err("the link names no settings pane".into()),
        (_, false) => Ok(Target::Settings(name)),
    })
}

/// The link that opens Labs on `feature`'s group.
pub(crate) fn labs_link(scheme: &str, feature: crate::labs::Feature) -> String {
    format!("{scheme}://labs/{}", feature.name())
}

/// Opens the window's page for `target`; the caller brings the window forward.
pub(crate) fn open(ui: &mut Ui, target: Target, tx: &mut Tx) {
    match target {
        Target::Labs(link) if link.lab.as_deref() == Some("meetings") => {
            open(ui, Target::Settings("meetings".into()), tx);
        }
        Target::Labs(link) => super::labs::reveal(ui, &link, tx),
        Target::Settings(name) => {
            let pane = PANES
                .iter()
                .find(|(known, _)| *known == name)
                .map(|(_, p)| *p);
            match pane {
                Some(pane) if pane.shown(ui) => {
                    super::show(ui, super::Destination::Settings, tx);
                    ui.select_pane(pane, tx);
                    #[cfg(hex_capture)]
                    if pane == Pane::Capture {
                        super::capture::select_view(ui, super::scrawl::View::Settings, tx);
                    }
                }
                _ => {
                    tracing::warn!(pane = %name, "a settings link named no pane this Hex shows");
                    super::show(ui, super::Destination::Settings, tx);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::labs::Feature;

    fn read(link: &str) -> Option<Result<Target, String>> {
        parse(link, "hex")
    }

    fn lab(id: &str) -> Target {
        Target::Labs(LabsLink {
            lab: Some(id.into()),
            ..LabsLink::default()
        })
    }

    #[test]
    fn reads_labs_links() {
        let store = Target::Labs(LabsLink::default());
        assert_eq!(read("hex://labs"), Some(Ok(store.clone())));
        assert_eq!(read("hex://labs/"), Some(Ok(store)));
        assert_eq!(read("hex://labs/live-text"), Some(Ok(lab("live-text"))));
        assert_eq!(read("hex://labs/Live-Text/"), Some(Ok(lab("live-text"))));
        assert_eq!(
            parse("hex-test://labs/meetings", "hex-test"),
            Some(Ok(lab("meetings")))
        );
    }

    #[test]
    fn reads_the_labs_stores_tab_chip_and_search() {
        let labs = |link: LabsLink| Some(Ok(Target::Labs(link)));
        assert_eq!(
            read("hex://labs?tab=on"),
            labs(LabsLink {
                turned_on: true,
                ..LabsLink::default()
            })
        );
        assert_eq!(read("hex://labs?tab=discover"), labs(LabsLink::default()));
        assert_eq!(
            read("hex://labs?category=Meetings"),
            labs(LabsLink {
                category: Some("meetings".into()),
                ..LabsLink::default()
            })
        );
        assert_eq!(
            read("hex://labs?search=paste%20last&tab=on"),
            labs(LabsLink {
                turned_on: true,
                search: Some("paste last".into()),
                ..LabsLink::default()
            })
        );
        assert_eq!(
            read("hex://labs/live-text?category=dictation&search=live+text"),
            labs(LabsLink {
                lab: Some("live-text".into()),
                category: Some("dictation".into()),
                search: Some("live text".into()),
                ..LabsLink::default()
            })
        );
        assert_eq!(
            read("hex://labs?search=&category=&other=1"),
            labs(LabsLink::default())
        );
    }

    #[test]
    fn reads_settings_links() {
        assert_eq!(
            read("hex://settings/history"),
            Some(Ok(Target::Settings("history".into())))
        );
        assert!(matches!(read("hex://settings"), Some(Err(_))));
        assert!(matches!(read("hex://labs/%FF"), Some(Err(_))));
    }

    #[test]
    fn leaves_other_links_alone() {
        for other in [
            "hex://story/hud/processing",
            "hex-test://labs/live-text",
            "https://labs/live-text",
            "hex://elsewhere",
            "not a link",
            "",
        ] {
            assert_eq!(read(other), None, "{other}");
        }
        let long = format!("hex://labs/{}", "a".repeat(MAX_LINK));
        assert_eq!(read(&long), None);
    }

    #[test]
    fn every_feature_has_a_link_that_reads_back() {
        for feature in Feature::ALL {
            let link = labs_link("hex", feature);
            assert_eq!(read(&link), Some(Ok(lab(feature.name()))), "{link}");
        }
    }

    #[cfg(hex_capture)]
    #[test]
    fn capture_settings_links_open_capture_settings_not_the_list() {
        use crate::rune_ui::accessibility_tests::runtime;
        use crate::rune_ui::platform::ScrawlView;
        use crate::rune_ui::scrawl::View;

        for name in ["capture", "annotate", "screenshots"] {
            let mut rt = runtime("mac-labs");
            rt.update(|ui, _| {
                ui.platform.scrawl = Some(ScrawlView::preview());
                ui.captures.view = View::Annotations;
            });
            rt.update(|ui, tx| open(ui, Target::Settings(name.into()), tx));
            assert_eq!(rt.state.pane, Pane::Capture, "{name}");
            assert_eq!(rt.state.captures.view, View::Settings, "{name}");
        }
    }

    #[test]
    fn every_pane_name_is_distinct() {
        let mut names: Vec<_> = PANES.iter().map(|(name, _)| *name).collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), PANES.len());
    }
}
