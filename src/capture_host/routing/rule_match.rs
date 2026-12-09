//! Rule scoping for the post-send `Always…` configurator and the Auto-send
//! rules sheet: deciding what a capture can match (a website subpath or whole
//! site, a terminal's working folder, or an app). A rule the user chooses is
//! always theirs to make: shared hosts still default to a subpath, and a
//! terminal still offers its folder first, but any app remains ruleable.

use std::path::Path;

use scrawl_capture::RuleKind;
use scrawl_capture::routing::{self, policy};

/// Why an automatic send is going out (shown beside "Sending to …").
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum AutoSendBy {
    /// A saved site, terminal, or app rule matched.
    #[default]
    Rule,
    /// Jev was confident enough to auto-send.
    Jev,
    /// The last capture of the same site, terminal folder or app was sent
    /// there by hand minutes ago (Labs › Repeat the last send).
    LastPick,
}

impl AutoSendBy {
    pub fn label(self) -> &'static str {
        match self {
            Self::Rule => "Rule",
            Self::Jev => "Jev",
            Self::LastPick => "Same as last",
        }
    }
}

/// What a rule saved from a capture can match ("When I annotate").
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum RuleMatch {
    /// A browser page: optional subpath (e.g. `demo.example.com/docs/` or
    /// `github.com/org/repo`) and whole-site host (`demo.example.com`).
    Site {
        /// Rule key and display text for the subpath when the URL has one.
        subpath: Option<String>,
        /// Rule key and display text for the whole site (host, plus port when
        /// non-default; a `*.localhost` dev site keeps its bare hostname so the rule
        /// survives its proxy's port changes, while a plain loopback site such as
        /// `127.0.0.1:5295` keeps the exact port since it hosts one project).
        host: String,
        /// Whether the subpath option is selected by default (true on shared
        /// hosts like `github.com` and whenever a subpath exists).
        default_subpath: bool,
    },
    /// A terminal working in `folder` (never home or `/`; the terminal app
    /// itself is offered instead when there's no folder to key on).
    Terminal {
        /// Full path saved to `routing.terminals`.
        folder: String,
        /// Short display form (`~/code/acme-web`).
        display: String,
    },
    /// An application (e.g. Hex, Xcode, Figma), including a browser, terminal
    /// or OpenCode when the capture has no URL or working folder to key on.
    App {
        /// Bundle ID saved to `routing.apps`.
        bundle_id: String,
        /// Human-readable app name.
        name: String,
    },
}

impl RuleMatch {
    /// The `(RuleKind, key)` saved when `use_subpath` chooses subpath vs whole
    /// site for websites.
    pub fn rule_key(&self, use_subpath: bool) -> (RuleKind, String) {
        match self {
            Self::Site {
                subpath: Some(subpath),
                ..
            } if use_subpath => (RuleKind::Site, subpath.clone()),
            Self::Site { host, .. } => (RuleKind::Site, host.clone()),
            Self::Terminal { folder, .. } => (RuleKind::Terminal, folder.clone()),
            Self::App { bundle_id, .. } => (RuleKind::App, bundle_id.clone()),
        }
    }
}

/// Shared code-hosting forges where the first two path segments identify one
/// repository (`github.com/org/repo`).
const TWO_SEGMENT_SHARED_HOSTS: &[&str] = &[
    "github.com",
    "gitlab.com",
    "bitbucket.org",
    "codeberg.org",
    "sr.ht",
];

/// Other multi-tenant web apps where a bare host would hijack unrelated work.
const ONE_SEGMENT_SHARED_HOSTS: &[&str] = &[
    "linear.app",
    "notion.so",
    "notion.site",
    "figma.com",
    "docs.google.com",
    "drive.google.com",
    "app.slack.com",
    "discord.com",
    "vercel.com",
    "dash.cloudflare.com",
    "x.com",
    "twitter.com",
    "reddit.com",
];

/// Strips a leading `http://` or `https://` for display in rules UI.
pub fn display_site(prefix: &str) -> String {
    let trimmed = prefix.trim();
    trimmed
        .strip_prefix("https://")
        .or_else(|| trimmed.strip_prefix("http://"))
        .unwrap_or(trimmed)
        .to_owned()
}

/// Whether a site rule key targets a subpath rather than a whole host.
pub fn site_is_subpath(prefix: &str) -> bool {
    let bare = display_site(prefix);
    let bare = bare.split(['?', '#']).next().unwrap_or(&bare);
    bare.split_once('/')
        .is_some_and(|(_, rest)| !rest.trim_matches('/').is_empty())
}

/// Derives what an `Always…` rule can match from a capture's observed URL,
/// terminal folder, and app identity.
#[cfg(test)]
pub fn rule_match(
    url: Option<&str>,
    terminal: Option<&Path>,
    bundle_id: Option<&str>,
    app_name: Option<&str>,
) -> Option<RuleMatch> {
    rule_match_with_dev_build(url, terminal, bundle_id, None, app_name)
}

/// [`rule_match`] with the checkout an unbundled dev build runs from: with no URL, terminal or
/// bundle ID to key on, its folder is offered as a terminal folder rule (`routing.terminals`),
/// which the next capture of that build matches (`look::Live::rule_folder`).
pub fn rule_match_with_dev_build(
    url: Option<&str>,
    terminal: Option<&Path>,
    bundle_id: Option<&str>,
    dev_build: Option<&Path>,
    app_name: Option<&str>,
) -> Option<RuleMatch> {
    if let Some(url) = url
        && let Some(parsed) = routing::parse_url(url)
    {
        // A dev proxy (`portless`, Nexus) serves every app on one port and rotates the
        // apps' own ports, so a `*.localhost` rule is its bare hostname. Plain `localhost`,
        // IP hosts, and other loopback names run any project on a fixed port, so the user's
        // explicit rule keeps that port (`127.0.0.1:5295`, `localhost:4325`, `[::1]:8080`):
        // it is theirs to make, and it only ever comes from `Always…` or a saved
        // `routing.sites` rule — 2-pick learning still never keys a plain loopback host.
        if let Some(host) = routing::localhost_rule_key(&parsed.host) {
            return Some(RuleMatch::Site {
                subpath: None,
                host,
                default_subpath: false,
            });
        }
        return Some(site_scope(url, &parsed));
    }
    if let Some(folder) = terminal.filter(|folder| policy::is_terminal_folder(folder)) {
        let full = folder.display().to_string();
        return Some(RuleMatch::Terminal {
            display: shorten_home(folder),
            folder: full,
        });
    }
    if let Some(id) = bundle_id.map(str::trim).filter(|id| !id.is_empty()) {
        let name = app_name
            .map(str::trim)
            .filter(|name| !name.is_empty())
            .unwrap_or(id)
            .to_owned();
        return Some(RuleMatch::App {
            bundle_id: id.to_owned(),
            name,
        });
    }
    // An unbundled dev build keys on the checkout it runs from, like a terminal's folder.
    let folder = dev_build.filter(|folder| policy::is_terminal_folder(folder))?;
    Some(RuleMatch::Terminal {
        display: shorten_home(folder),
        folder: folder.display().to_string(),
    })
}

/// Computes the host and optional subpath rule keys for a URL that isn't a bare
/// `*.localhost` dev-proxy route (a loopback site keeps its port here).
fn site_scope(url: &str, parsed: &routing::WebUrl) -> RuleMatch {
    let default_port = if parsed.scheme == "https" { 443 } else { 80 };
    let host_only = if parsed.host.contains(':') {
        format!("[{}]", parsed.host)
    } else {
        parsed.host.clone()
    };
    let host = if parsed.port == default_port {
        host_only
    } else {
        format!("{host_only}:{}", parsed.port)
    };
    let rest = url.trim().split_once("://").map_or(url.trim(), |(_, r)| r);
    let rest = rest.split(['?', '#']).next().unwrap_or_default();
    let path = rest.find('/').map_or("", |at| &rest[at..]);
    let segments: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();
    let host_lower = parsed.host.to_ascii_lowercase();
    let subpath = if segments.is_empty() {
        None
    } else if TWO_SEGMENT_SHARED_HOSTS.contains(&host_lower.as_str()) {
        if segments.len() >= 2 {
            Some(format!("{host}/{}/{}", segments[0], segments[1]))
        } else {
            Some(format!("{host}/{}/", segments[0]))
        }
    } else if ONE_SEGMENT_SHARED_HOSTS.contains(&host_lower.as_str()) {
        if segments.len() >= 2
            && matches!(
                segments[0],
                "design" | "file" | "board" | "document" | "d" | "channels"
            )
        {
            Some(format!("{host}/{}/{}", segments[0], segments[1]))
        } else {
            Some(format!("{host}/{}/", segments[0]))
        }
    } else {
        Some(format!("{host}/{}/", segments[0]))
    };
    let default_subpath = subpath.is_some();
    RuleMatch::Site {
        subpath,
        host,
        default_subpath,
    }
}

/// Replaces the user's home directory prefix with `~` for compact display.
pub fn shorten_home(path: &Path) -> String {
    if let Some(home) = crate::app_paths::home_dir()
        && let Ok(rest) = path.strip_prefix(&home)
    {
        if rest.as_os_str().is_empty() {
            return "~".to_owned();
        }
        return format!("~/{}", rest.display());
    }
    path.display().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn shared_host_github_defaults_to_org_repo_subpath() {
        let m = rule_match(
            Some("https://github.com/acme/web-app/pull/42?tab=files"),
            None,
            Some("com.brave.Browser"),
            Some("Brave Browser"),
        );
        assert_eq!(
            m,
            Some(RuleMatch::Site {
                subpath: Some("github.com/acme/web-app".into()),
                host: "github.com".into(),
                default_subpath: true,
            })
        );
        let m = m.unwrap();
        assert_eq!(
            m.rule_key(true),
            (RuleKind::Site, "github.com/acme/web-app".into())
        );
        assert_eq!(m.rule_key(false), (RuleKind::Site, "github.com".into()));
    }

    #[test]
    fn regular_site_offers_subpath_and_whole_site() {
        let m = rule_match(
            Some("https://demo.example.com/docs/getting-started#top"),
            None,
            Some("com.apple.Safari"),
            Some("Safari"),
        );
        assert_eq!(
            m,
            Some(RuleMatch::Site {
                subpath: Some("demo.example.com/docs/".into()),
                host: "demo.example.com".into(),
                default_subpath: true,
            })
        );
        let root = rule_match(Some("https://status.example.com/"), None, None, None);
        assert_eq!(
            root,
            Some(RuleMatch::Site {
                subpath: None,
                host: "status.example.com".into(),
                default_subpath: false,
            })
        );
    }

    #[test]
    fn a_localhost_dev_site_offers_its_bare_hostname() {
        let m = rule_match(
            Some("http://myapp.localhost:1355/board/motion#top"),
            None,
            Some("com.brave.Browser"),
            Some("Brave Browser"),
        );
        assert_eq!(
            m,
            Some(RuleMatch::Site {
                subpath: None,
                host: "myapp.localhost".into(),
                default_subpath: false,
            })
        );
        let subdomain = rule_match(Some("https://api.myapp.localhost/"), None, None, None);
        assert_eq!(
            subdomain,
            Some(RuleMatch::Site {
                subpath: None,
                host: "api.myapp.localhost".into(),
                default_subpath: false,
            })
        );
    }

    #[test]
    fn a_plain_loopback_site_offers_its_host_and_port() {
        // Plain localhost and loopback IPs run any project, so Hex never learns a rule for
        // them on its own; the user's explicit `Always…` still keys the exact port.
        let ipv4 = rule_match(
            Some("http://127.0.0.1:5295/"),
            None,
            Some("com.brave.Browser"),
            Some("Brave Browser"),
        );
        assert_eq!(
            ipv4,
            Some(RuleMatch::Site {
                subpath: None,
                host: "127.0.0.1:5295".into(),
                default_subpath: false,
            })
        );
        assert_eq!(
            ipv4.unwrap().rule_key(false),
            (RuleKind::Site, "127.0.0.1:5295".into())
        );
        // A dev server's own subpath is offered beside the whole site, like any other site.
        let localhost = rule_match(
            Some("http://localhost:4325/hex/annotate/"),
            None,
            None,
            None,
        );
        assert_eq!(
            localhost,
            Some(RuleMatch::Site {
                subpath: Some("localhost:4325/hex/".into()),
                host: "localhost:4325".into(),
                default_subpath: true,
            })
        );
        let localhost = localhost.unwrap();
        assert_eq!(
            localhost.rule_key(false),
            (RuleKind::Site, "localhost:4325".into())
        );
        assert_eq!(
            localhost.rule_key(true),
            (RuleKind::Site, "localhost:4325/hex/".into())
        );
        // IPv6 hosts keep their brackets in the key, and a non-default port stays on it.
        assert_eq!(
            rule_match(Some("http://[::1]:8080/tasks"), None, None, None),
            Some(RuleMatch::Site {
                subpath: Some("[::1]:8080/tasks/".into()),
                host: "[::1]:8080".into(),
                default_subpath: true,
            })
        );
        // The default port is left off, as for any other site.
        assert_eq!(
            rule_match(Some("http://localhost/"), None, None, None),
            Some(RuleMatch::Site {
                subpath: None,
                host: "localhost".into(),
                default_subpath: false,
            })
        );
    }

    /// A terminal's working folder: absolute, and not the home folder or a
    /// filesystem root, so a rule may key on it.
    #[cfg(windows)]
    const TERMINAL_FOLDER: &str = r"C:\acme-web";
    #[cfg(not(windows))]
    const TERMINAL_FOLDER: &str = "/tmp/acme-web";

    /// The filesystem root a terminal might open in: a drive's root on Windows.
    #[cfg(windows)]
    const ROOT_FOLDER: &str = r"C:\";
    #[cfg(not(windows))]
    const ROOT_FOLDER: &str = "/";

    /// What the host calls Ghostty: a bundle ID on macOS, and the executable's
    /// file name, lowercased, on Windows (`crates/capture/src/win/mod.rs`'s
    /// `app_identity`). Linux captures no app identity; the policy's list is
    /// shared, so its bundle IDs still apply there.
    #[cfg(windows)]
    const GHOSTTY: &str = "ghostty.exe";
    #[cfg(not(windows))]
    const GHOSTTY: &str = "com.mitchellh.ghostty";

    #[test]
    fn terminal_offers_working_folder_then_the_app_itself() {
        let dir = PathBuf::from(TERMINAL_FOLDER);
        let m = rule_match(None, Some(&dir), Some(GHOSTTY), Some("Ghostty"));
        assert_eq!(
            m,
            Some(RuleMatch::Terminal {
                folder: TERMINAL_FOLDER.into(),
                display: TERMINAL_FOLDER.into(),
            })
        );
        // Ghostty at the home folder or a filesystem root has no folder to key on,
        // so the app itself is offered: an explicit "any Ghostty window" rule is
        // the user's to make (it's still never learned on their behalf).
        let root_term = rule_match(
            None,
            Some(Path::new(ROOT_FOLDER)),
            Some(GHOSTTY),
            Some("Ghostty"),
        );
        assert_eq!(
            root_term,
            Some(RuleMatch::App {
                bundle_id: GHOSTTY.into(),
                name: "Ghostty".into(),
            })
        );
    }

    #[test]
    fn every_app_offers_an_app_rule() {
        // Kit's own apps, and the general-purpose apps a user may still choose to
        // rule explicitly: the capture has no URL or working folder, so the app is
        // the only thing left to key on.
        for (id, name) in [
            ("anomaly.hex", "Hex"),
            ("com.apple.finder", "Finder"),
            ("com.tinyspeck.slackmacgap", "Slack"),
            ("com.brave.Browser", "Brave Browser"),
            ("com.mitchellh.ghostty", "Ghostty"),
            ("ai.opencode.desktop", "OpenCode"),
            ("anomaly.opencode-rune", "OpenCode Rune"),
        ] {
            assert_eq!(
                rule_match(None, None, Some(id), Some(name)),
                Some(RuleMatch::App {
                    bundle_id: id.into(),
                    name: name.into(),
                }),
                "{id}"
            );
        }
        // The app's own name stands in when the capture didn't name it.
        assert_eq!(
            rule_match(None, None, Some("anomaly.opencode-rune"), None),
            Some(RuleMatch::App {
                bundle_id: "anomaly.opencode-rune".into(),
                name: "anomaly.opencode-rune".into(),
            })
        );
    }

    #[test]
    fn an_unbundled_dev_build_offers_its_checkout_and_the_next_capture_matches() {
        let root = std::env::temp_dir().join("anomaly-rune-ui");
        let m = rule_match_with_dev_build(None, None, None, Some(&root), Some("Rune UI"));
        assert_eq!(
            m,
            Some(RuleMatch::Terminal {
                folder: root.display().to_string(),
                display: shorten_home(&root),
            })
        );
        // Saving the rule from the card writes routing.terminals…
        let (kind, key) = m.unwrap().rule_key(true);
        let mut routing = serde_json::Map::new();
        policy::add_rule(&mut routing, kind, &key, "ses_rune").unwrap();
        let saved: Vec<(String, PathBuf)> = routing["terminals"]
            .as_object()
            .unwrap()
            .iter()
            .map(|(key, target)| {
                (
                    key.clone(),
                    PathBuf::from(target.as_str().expect("a target")),
                )
            })
            .collect();
        // …and the very next capture of that build finds it.
        assert_eq!(
            policy::terminal_rule(&root, &saved).map(|(key, target)| (key, target)),
            Some((root.display().to_string(), PathBuf::from("ses_rune")))
        );
        // A bundle ID offers an app rule, even for a general-purpose app: the
        // checkout is only the last resort when there is no app to key on.
        assert_eq!(
            rule_match_with_dev_build(None, None, Some("anomaly.hex"), Some(&root), None),
            Some(RuleMatch::App {
                bundle_id: "anomaly.hex".into(),
                name: "anomaly.hex".into(),
            })
        );
        assert_eq!(
            rule_match_with_dev_build(
                None,
                None,
                Some("com.mitchellh.ghostty"),
                Some(&root),
                Some("Ghostty")
            ),
            Some(RuleMatch::App {
                bundle_id: "com.mitchellh.ghostty".into(),
                name: "Ghostty".into(),
            })
        );
        // The home folder or `/` never becomes a rule.
        let home = crate::app_paths::home_dir().unwrap();
        assert_eq!(
            rule_match_with_dev_build(None, None, None, Some(&home), None),
            None
        );
    }

    #[test]
    fn site_display_and_subpath_detection_handle_schemes_and_paths() {
        assert_eq!(
            display_site("https://demo.example.com/docs/"),
            "demo.example.com/docs/"
        );
        assert!(site_is_subpath("https://demo.example.com/docs/"));
        assert!(site_is_subpath("github.com/acme/web"));
        assert!(!site_is_subpath("https://status.example.com"));
        assert!(!site_is_subpath("https://status.example.com/"));
    }
}
