//! Who may send on their own (`routing.autoSend`), which apps get a rule offered automatically,
//! and the rules Scrawl offers once picks agree (`router/learned.json`).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::jev::{Band, Record};
use super::smart::{Basis, Candidate, Decision, Judgement, Scored, Source};

// MARK: Auto-send

/// What may send without asking (`"routing": {"autoSend": …}`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AutoSend {
    /// Only deterministic sources ([`obeyed`]); Jev's pick and smart weighing suggest.
    #[default]
    Rules,
    /// Jev's send band too, and smart routing's weighed sends, after the undo countdown.
    Confident,
    /// Nothing but an address: rules only order the list.
    Never,
}

impl AutoSend {
    pub fn parse(text: &str) -> Option<Self> {
        match text.trim().to_ascii_lowercase().as_str() {
            "rules" => Some(Self::Rules),
            "confident" => Some(Self::Confident),
            "never" => Some(Self::Never),
            _ => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Rules => "rules",
            Self::Confident => "confident",
            Self::Never => "never",
        }
    }

    /// The host's setting ([`RouterConfig::auto_send`](crate::RouterConfig)).
    pub fn configured() -> Self {
        crate::env::get().config.auto_send
    }

    /// Whether a send to `to` may go on its own.
    fn sends(self, to: &Scored) -> bool {
        match self {
            Self::Confident => true,
            Self::Rules => obeyed(to),
            Self::Never => addressed(to),
        }
    }
}

/// Whether a send rests on a source that's obeyed rather than guessed: an address (a choice, a
/// recorded destination), a session named at the start, a `routing.sites`, `routing.apps` or
/// `routing.terminals` rule, a signed page or its publisher, the localhost port, or a dev build's
/// checkout.
pub fn obeyed(to: &Scored) -> bool {
    matches!(
        to.lead().map(|r| r.basis),
        Some(
            Basis::Chosen
                | Basis::Recorded
                | Basis::Clue(
                    Source::Named
                        | Source::Signed
                        | Source::Rule
                        | Source::AppRule
                        | Source::TerminalRule
                        | Source::Page
                        | Source::Port
                        | Source::Publisher
                        | Source::DevBuild
                )
        )
    )
}

/// Whether a send rests on something set down ahead of time: a page that names its session, or
/// a `routing.sites`, `routing.apps` or `routing.terminals` rule the person saved (an "Always
/// send … here" among them). Hex sends only these without asking.
pub fn explicit(to: &Scored) -> bool {
    matches!(
        to.lead().map(|r| r.basis),
        Some(Basis::Clue(
            Source::Signed | Source::Rule | Source::AppRule | Source::TerminalRule
        ))
    )
}

fn addressed(to: &Scored) -> bool {
    matches!(
        to.lead().map(|r| r.basis),
        Some(Basis::Chosen | Basis::Recorded)
    )
}

/// The most sessions a suggestion lists.
const LISTED: usize = super::jev::CHIPS;

/// `judgement` under `mode`: a send that may not go on its own becomes an offer with what it
/// would have sent first (pre-selected), then its runners-up, the rest of the ranking and HOME.
/// Returns whether it was turned into a suggestion.
pub fn apply(mode: AutoSend, judgement: Judgement, home: Option<&Candidate>) -> (Judgement, bool) {
    let Decision::Send { to, instead } = &judgement.decision else {
        return (judgement, false);
    };
    if mode.sends(to) {
        return (judgement, false);
    }
    let mut choices: Vec<Scored> = Vec::new();
    let fresh = |choices: &[Scored], id: &str| !choices.iter().any(|s| s.candidate.id == id);
    for s in std::iter::once(to).chain(instead).chain(
        judgement
            .ranking
            .iter()
            .filter(|s| s.clues() > 0 || s.score > 0),
    ) {
        if choices.len() < LISTED && fresh(&choices, &s.candidate.id) {
            choices.push(s.clone());
        }
    }
    if let Some(home) = home.filter(|h| fresh(&choices, &h.id)) {
        if choices.len() == LISTED {
            choices.pop();
        }
        choices.push(Scored {
            candidate: home.clone(),
            score: 0,
            reasons: vec![super::smart::Reason {
                basis: Basis::JevHome,
                points: 0,
                why: "HOME".into(),
                directory: None,
            }],
        });
    }
    (
        Judgement {
            decision: Decision::Offer { choices },
            ranking: judgement.ranking,
        },
        true,
    )
}

/// [`apply`] to a decision Jev or smart routing made, noting a suggestion in `record`: its
/// band becomes `ask`, `would` keeps the band it had (`send` or `fallback`) and `suggested`
/// is set, so the eval can count what would have been sent.
pub fn suggest(
    mode: AutoSend,
    judgement: Judgement,
    record: &mut Record,
    candidates: &[Candidate],
) -> Judgement {
    let home = super::jev::home_session(candidates);
    let (judgement, suggested) = apply(mode, judgement, home.as_ref());
    if suggested {
        record.suggested = true;
        record.would = Some(record.band);
        record.band = Band::Ask;
        record.chips = super::jev::chips_of(&judgement.decision);
        record.reason = format!(
            "{} · suggested, autoSend is {}",
            record.reason,
            mode.label()
        );
    }
    judgement
}

// MARK: General-purpose apps

/// Apps whose captures are about anything: no `routing.apps` rule may name them, and Scrawl
/// never offers one. An entry covers its own identifier and any below it (`ai.opencode.desktop`
/// covers `ai.opencode.desktop.beta`). macOS entries are bundle IDs; Windows ones are
/// executable file names.
pub const GENERAL_APPS: &[&str] = &[
    // Browsers
    "com.apple.safari",
    "com.apple.safaritechnologypreview",
    "com.google.chrome",
    "com.brave.browser",
    "company.thebrowser.browser",
    "com.microsoft.edgemac",
    "com.vivaldi.vivaldi",
    "org.chromium.chromium",
    "org.mozilla.firefox",
    "com.operasoftware.opera",
    "app.zen-browser.zen",
    // Terminals
    "com.apple.terminal",
    "com.mitchellh.ghostty",
    "com.googlecode.iterm2",
    "dev.warp.warp-stable",
    "net.kovidgoyal.kitty",
    "org.alacritty",
    "com.github.wez.wezterm",
    // OpenCode (Desktop and Rune), and the Mac's own
    "ai.opencode.desktop",
    "anomaly.opencode-rune",
    "com.kitlangton.opencode-rune",
    "com.kitlangton.opencode-rune-desktop",
    "com.apple.finder",
    "com.apple.mobilesms",
    "com.apple.mail",
    "com.tinyspeck.slackmacgap",
    // The same apps on Windows, which names an app by its executable's file
    // name, lowercased (`crates/capture/src/win/mod.rs`'s `app_identity`),
    // where macOS uses a bundle ID.
    // Browsers
    "chrome.exe",
    "brave.exe",
    "msedge.exe",
    "firefox.exe",
    "vivaldi.exe",
    "helium.exe",
    "opera.exe",
    "zen.exe",
    // Terminals
    "windowsterminal.exe",
    "openconsole.exe",
    "conhost.exe",
    "cmd.exe",
    "powershell.exe",
    "pwsh.exe",
    "mintty.exe",
    "alacritty.exe",
    "wezterm-gui.exe",
    "ghostty.exe",
    // Slack
    "slack.exe",
    // OpenCode's desktop builds, and Windows' own shell
    "opencode.exe",
    "opencode-desktop.exe",
    "rune-opencode.exe",
    "explorer.exe",
];

/// Whether `bundle_id` is, falls under or covers a general-purpose app (a rule for `com.apple`
/// would cover Finder).
pub fn is_general_app(bundle_id: &str) -> bool {
    let id = bundle_id.trim().to_ascii_lowercase();
    if id.is_empty() {
        return false;
    }
    GENERAL_APPS.iter().any(|g| {
        id == *g
            || id.strip_prefix(g).is_some_and(|rest| rest.starts_with('.'))
            || g.strip_prefix(id.as_str())
                .is_some_and(|rest| rest.starts_with('.'))
    })
}

/// Whether `bundle_id` is one of OpenCode's apps: OpenCode Desktop, or OpenCode (Rune) on macOS
/// (by bundle ID) and Windows (by executable file name, lowercased). The captured app then says
/// nothing about the project, and an OpenCode capture is about a session or OpenCode itself.
/// The one place to add a new OpenCode build: rules, clues and window logs all read it here.
pub fn is_opencode_app(bundle_id: &str) -> bool {
    const BUNDLES: [&str; 4] = [
        "ai.opencode.desktop",
        "anomaly.opencode-rune",
        "com.kitlangton.opencode-rune",
        "com.kitlangton.opencode-rune-desktop",
    ];
    let id = bundle_id.trim().to_ascii_lowercase();
    if id.is_empty() {
        return false;
    }
    let bundle = BUNDLES
        .iter()
        .any(|b| id == *b || id.strip_prefix(b).is_some_and(|rest| rest.starts_with('.')));
    // Windows names an app by its executable's file name (`opencode.exe`,
    // `rune-opencode.exe`, `opencode-desktop.exe`).
    let exe = match id.strip_suffix(".exe") {
        Some(stem) => stem == "rune-opencode" || stem.starts_with("opencode"),
        None => false,
    };
    bundle || exe
}

/// The `routing.apps` rule covering `bundle_id`, the longest key first: its key and target.
/// Every saved key is an explicit rule, so a general-purpose app matches one too; only automatic
/// offers ([`rule_key`], [`learn`]) skip such apps. An empty `bundle_id` matches nothing.
pub fn app_rule(bundle_id: &str, apps: &[(String, PathBuf)]) -> Option<(String, PathBuf)> {
    let id = bundle_id.trim().to_ascii_lowercase();
    if id.is_empty() {
        return None;
    }
    apps.iter()
        .filter(|(key, _)| {
            let key = key.trim().to_ascii_lowercase();
            !key.is_empty()
                && (id == key || id.strip_prefix(&key).is_some_and(|r| r.starts_with('.')))
        })
        .max_by_key(|(key, _)| key.len())
        .cloned()
}

// MARK: Dev builds

/// How many folders above an executable are checked for `.git`.
const DEV_BUILD_DEPTH: usize = 12;

/// The git working tree an app's executable sits in (`~/code/scrawl/target/release/scrawl` →
/// `~/code/scrawl`), found by checking parents for `.git` (no processes). Never the home folder
/// or `/`.
pub fn dev_build_root(executable: &Path) -> Option<PathBuf> {
    let mut current = executable.parent();
    for _ in 0..DEV_BUILD_DEPTH {
        let dir = current?;
        if super::smart::is_home_or_root(dir) {
            return None;
        }
        if dir.join(".git").exists() {
            return Some(dir.to_path_buf());
        }
        current = dir.parent();
    }
    None
}

/// The executable of a running process.
pub fn executable_of(pid: i32) -> Option<PathBuf> {
    if pid <= 0 {
        return None;
    }
    crate::util::process_executable(pid)
}

// MARK: Rule offers

/// What a rule would cover: a site (a URL's origin), an app (a bundle ID), or a terminal working
/// in a folder (its project's folder).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RuleKind {
    Site,
    App,
    Terminal,
}

impl RuleKind {
    fn config_key(self) -> &'static str {
        match self {
            Self::Site => "sites",
            Self::App => "apps",
            Self::Terminal => "terminals",
        }
    }
}

/// Whether a terminal rule may key on `folder`: an absolute folder other than the home folder
/// or `/`, where a terminal opens before it's about anything.
pub fn is_terminal_folder(folder: &Path) -> bool {
    folder.is_absolute() && !super::smart::is_home_or_root(folder)
}

/// The `routing.terminals` rule covering a terminal working in `folder`, the longest key first:
/// its key and target.
pub fn terminal_rule(folder: &Path, terminals: &[(String, PathBuf)]) -> Option<(String, PathBuf)> {
    if !is_terminal_folder(folder) {
        return None;
    }
    terminals
        .iter()
        .filter(|(key, _)| {
            let key = Path::new(key.trim());
            is_terminal_folder(key) && folder.starts_with(key)
        })
        .max_by_key(|(key, _)| key.trim().len())
        .cloned()
}

/// A rule Scrawl offers once two picks agree: the route result's `offer_rule`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OfferRule {
    pub kind: RuleKind,
    pub key: String,
    /// The session the picks agreed on.
    #[serde(alias = "folder")]
    pub target: String,
}

/// The rule key a pick teaches: the tab's origin (never a loopback IP), or a `*.localhost`
/// page's bare hostname (its dev proxy rotates ports), else the captured terminal's folder
/// (never the home folder or `/`), else the app's bundle ID (never a general-purpose app's).
///
/// A plain `localhost`, `127.0.0.1`, `[::1]` or `0.0.0.0` page teaches nothing: 2-pick
/// learning never keys one behind the user's back. Only their explicit `Always…` pick, a saved
/// `routing.sites` rule, or `rule add` makes a `host:port` rule (the capsule's
/// `RuleMatch::Site`), which `site_rule` then enforces like any other.
pub fn rule_key(
    url: Option<&str>,
    terminal: Option<&Path>,
    bundle_id: Option<&str>,
) -> Option<(RuleKind, String)> {
    rule_key_with_dev_build(url, terminal, bundle_id, None)
}

/// [`rule_key`] with the git checkout an unbundled dev build runs from as a last resort: such an
/// app saves its rule as the folder a terminal rule keys on (`routing.terminals`), so the next
/// capture of that build matches it.
pub fn rule_key_with_dev_build(
    url: Option<&str>,
    terminal: Option<&Path>,
    bundle_id: Option<&str>,
    dev_build: Option<&Path>,
) -> Option<(RuleKind, String)> {
    if let Some(parsed) = url.and_then(super::parse_url) {
        if let Some(host) = super::localhost_rule_key(&parsed.host) {
            return Some((RuleKind::Site, host));
        }
        // A direct dev server's port already says where it goes, and the next one gets another.
        return (!parsed.is_loopback()).then(|| (RuleKind::Site, parsed.origin()));
    }
    if let Some(folder) = terminal.filter(|folder| is_terminal_folder(folder)) {
        return Some((RuleKind::Terminal, folder.display().to_string()));
    }
    if let Some(id) = bundle_id.map(str::trim).filter(|id| !id.is_empty()) {
        return (!is_general_app(id)).then(|| (RuleKind::App, id.to_owned()));
    }
    // An unbundled dev build has no bundle ID to key on; its checkout is the folder rule.
    let folder = dev_build.filter(|folder| is_terminal_folder(folder))?;
    Some((RuleKind::Terminal, folder.display().to_string()))
}

/// Picks counted per key, in `learned.json`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
struct Learned {
    #[serde(default)]
    picks: BTreeMap<String, Picks>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Picks {
    #[serde(alias = "folder")]
    target: String,
    count: u32,
}

/// Picks that must agree before a rule is offered.
const AGREEING: u32 = 2;

/// A pick [`learn`] counted (`learned.json`'s key and session), so an undo can take it back.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Counted {
    pub key: String,
    #[serde(alias = "folder")]
    pub target: String,
}

/// Counts a pick of `session` for `key` in `file` and returns the rule to offer once
/// [`AGREEING`] picks in a row agree. Picks count per session, never per repository: a
/// worktree's session and its main checkout's are different picks. Nothing is offered for a key that already has a rule
/// (`ruled`) or that Kit refused (`refused`).
#[cfg(test)]
pub fn learn(
    file: &Path,
    kind: RuleKind,
    key: &str,
    session: &str,
    refused: &[String],
    ruled: bool,
) -> Result<Option<OfferRule>> {
    Ok(learn_counted(file, kind, key, session, refused, ruled)?.1)
}

/// [`learn`], also saying what it counted.
pub fn learn_counted(
    file: &Path,
    kind: RuleKind,
    key: &str,
    session: &str,
    refused: &[String],
    ruled: bool,
) -> Result<(Option<Counted>, Option<OfferRule>)> {
    if ruled || refused.iter().any(|r| same_rule_key(kind, r, key)) {
        return Ok((None, None));
    }
    if kind == RuleKind::App && is_general_app(key) {
        return Ok((None, None));
    }
    let mut learned: Learned = std::fs::read(file)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default();
    let target = session.trim().to_owned();
    let counted = Counted {
        key: format!("{}:{key}", config_kind(kind)),
        target: target.clone(),
    };
    let entry = learned
        .picks
        .entry(counted.key.clone())
        .or_insert_with(|| Picks {
            target: target.clone(),
            count: 0,
        });
    if entry.target == target {
        entry.count += 1;
    } else {
        *entry = Picks {
            target: target.clone(),
            count: 1,
        };
    }
    let count = entry.count;
    write_learned(file, &learned)?;
    let offer = (count >= AGREEING).then(|| OfferRule {
        kind,
        key: key.to_owned(),
        target,
    });
    Ok((Some(counted), offer))
}

fn write_learned(file: &Path, learned: &Learned) -> Result<()> {
    if let Some(parent) = file.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let tmp = file.with_extension("json.tmp");
    std::fs::write(&tmp, serde_json::to_vec_pretty(learned)?)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600))?;
    }
    std::fs::rename(&tmp, file)?;
    Ok(())
}

/// Takes back a pick an undone send counted: one fewer for its key, while the key still
/// points at the same session. Whether it changed anything.
pub fn unlearn(file: &Path, counted: &Counted) -> Result<bool> {
    let Some(mut learned) = std::fs::read(file)
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Learned>(&bytes).ok())
    else {
        return Ok(false);
    };
    let Some(entry) = learned.picks.get_mut(&counted.key) else {
        return Ok(false);
    };
    if entry.target != counted.target || entry.count == 0 {
        return Ok(false);
    }
    entry.count -= 1;
    if entry.count == 0 {
        learned.picks.remove(&counted.key);
    }
    write_learned(file, &learned)?;
    Ok(true)
}

/// [`unlearn`] in the learned file; errors are logged.
pub fn unlearn_pick(counted: &Counted) {
    let Some(file) = learned_file() else { return };
    if let Err(err) = unlearn(&file, counted) {
        crate::env::log(format!("routing: couldn't take back a pick: {err:#}"));
    }
}

fn config_kind(kind: RuleKind) -> &'static str {
    match kind {
        RuleKind::Site => "site",
        RuleKind::App => "app",
        RuleKind::Terminal => "terminal",
    }
}

/// The host's learned-picks file ([`RouterDirs::learned`](crate::RouterDirs)).
pub fn learned_file() -> Option<PathBuf> {
    crate::env::get().dirs.learned.clone()
}

/// Whether two rule keys name the same rule. Site keys ignore a scheme and a host's case, so
/// a legacy `https://host:port` and `host:port` are one site.
pub fn same_rule_key(kind: RuleKind, a: &str, b: &str) -> bool {
    match kind {
        RuleKind::Site => super::site_key(a) == super::site_key(b),
        RuleKind::App | RuleKind::Terminal => a.trim() == b.trim(),
    }
}

/// Whether config already has a rule for `key` (for a terminal, one covering its folder).
pub fn has_rule(kind: RuleKind, key: &str) -> bool {
    let config = &crate::env::get().config;
    let rules = match kind {
        RuleKind::Site => config.site_rules(),
        RuleKind::App => config.app_rules(),
        RuleKind::Terminal => {
            return terminal_rule(Path::new(key.trim()), &config.terminal_rules()).is_some();
        }
    };
    rules
        .iter()
        .any(|(k, _)| same_rule_key(kind, k, key) || k.trim().eq_ignore_ascii_case(key.trim()))
}

/// Counts a pick of `session` for `url`, the `terminal`'s folder or `bundle_id` in the learned
/// file, with config's refusals and rules: what it counted, and the rule to offer, when there is
/// one. Errors are logged.
pub fn learn_pick(
    url: Option<&str>,
    terminal: Option<&Path>,
    bundle_id: Option<&str>,
    session: &str,
) -> (Option<Counted>, Option<OfferRule>) {
    let Some((kind, key)) = rule_key(url, terminal, bundle_id) else {
        return (None, None);
    };
    let Some(file) = learned_file() else {
        return (None, None);
    };
    let refused = crate::env::get().config.refused_rules.clone();
    match learn_counted(&file, kind, &key, session, &refused, has_rule(kind, &key)) {
        Ok((counted, offer)) => {
            if let Some(offer) = &offer {
                crate::env::log(format!(
                    "routing: picks agree, offering a {} rule",
                    config_kind(offer.kind)
                ));
            }
            (counted, offer)
        }
        Err(err) => {
            crate::env::log(format!("routing: couldn't count a pick: {err:#}"));
            (None, None)
        }
    }
}

// MARK: Writing rules

/// A rule's key and target, checked: an app rule needs a bundle ID (no slash or space), a
/// terminal rule an absolute folder that isn't the home folder or `/`, and a folder target
/// (other than `~/…`) is made absolute against the working directory and must exist. A `ses_`
/// ID stays as it is. An app rule for a general-purpose app is allowed: the user chose it.
pub fn rule_target(kind: RuleKind, key: &str, target: &str) -> Result<(String, String)> {
    let key = key.trim();
    let target = target.trim();
    ensure!(!key.is_empty(), "the rule needs a key");
    ensure!(!target.is_empty(), "the rule needs a folder or session");
    if kind == RuleKind::App {
        ensure!(
            !key.contains('/') && !key.contains(' '),
            "{key:?} isn't a bundle ID"
        );
    }
    if kind == RuleKind::Terminal {
        let folder = match key.strip_prefix("~/") {
            Some(rest) => crate::user_dirs::home_dir().unwrap_or_default().join(rest),
            None => PathBuf::from(key),
        };
        ensure!(folder.is_absolute(), "{key:?} isn't a folder");
        if !is_terminal_folder(&folder) {
            bail!("a terminal opens in {key} before it's about anything, so no rule")
        }
    }
    let target = if target.starts_with("ses_") || target.starts_with('~') {
        target.to_owned()
    } else {
        let path = PathBuf::from(target);
        let path = if path.is_absolute() {
            path
        } else {
            std::env::current_dir()?.join(path)
        };
        path.canonicalize()
            .with_context(|| format!("{} doesn't exist", path.display()))?
            .display()
            .to_string()
    };
    Ok((key.to_owned(), target))
}

/// `scrawl router rule add`: `routing.sites` or `routing.apps` in Scrawl's `routing` object
/// gets `key` → `target` (see [`rule_target`]), other keys kept. A refusal of `key` is lifted.
/// The host saves it.
pub fn add_rule(
    routing: &mut serde_json::Map<String, Value>,
    kind: RuleKind,
    key: &str,
    target: &str,
) -> Result<()> {
    let (key, target) = rule_target(kind, key, target)?;
    let key = match kind {
        RuleKind::Site => super::site_key(&key),
        RuleKind::App | RuleKind::Terminal => key,
    };
    let rules = routing
        .entry(kind.config_key())
        .or_insert_with(|| json!({}));
    if !rules.is_object() {
        *rules = json!({});
    }
    if kind == RuleKind::Site {
        rules
            .as_object_mut()
            .expect("an object")
            .retain(|existing, _| !same_rule_key(kind, existing, &key));
    }
    rules[key.as_str()] = json!(target);
    unrefuse(routing, kind, &key);
    Ok(())
}

/// `scrawl router rule refuse`: never offer a rule for `key` again (`routing.refusedRules` in
/// Scrawl's `routing` object). The host saves it.
pub fn refuse_rule(routing: &mut serde_json::Map<String, Value>, key: &str) -> Result<()> {
    let key = key.trim();
    ensure!(
        !key.is_empty(),
        "give the site or bundle ID to stop offering"
    );
    let list = routing.entry("refusedRules").or_insert_with(|| json!([]));
    if !list.is_array() {
        *list = json!([]);
    }
    let list = list.as_array_mut().expect("an array");
    if !list.iter().any(|v| v.as_str() == Some(key)) {
        list.push(json!(key));
    }
    Ok(())
}

fn unrefuse(routing: &mut serde_json::Map<String, Value>, kind: RuleKind, key: &str) {
    if let Some(Value::Array(list)) = routing.get_mut("refusedRules") {
        list.retain(|v| v.as_str().is_none_or(|k| !same_rule_key(kind, k, key)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::routing::smart::Reason;

    fn candidate(id: &str, dir: &str) -> Candidate {
        Candidate {
            id: id.into(),
            title: id.to_uppercase(),
            directory: Some(PathBuf::from(dir)),
            repo: None,
            updated_ms: 0,
            viewed_ms: None,
        }
    }

    fn scored(id: &str, basis: Basis, points: u32) -> Scored {
        Scored {
            candidate: candidate(id, &format!("/tmp/{id}")),
            score: points,
            reasons: vec![Reason {
                basis,
                points,
                why: String::new(),
                directory: None,
            }],
        }
    }

    fn send(to: Scored, instead: Vec<Scored>, ranking: Vec<Scored>) -> Judgement {
        Judgement {
            decision: Decision::Send { to, instead },
            ranking,
        }
    }

    fn offered(j: &Judgement) -> Vec<&str> {
        match &j.decision {
            Decision::Offer { choices } => {
                choices.iter().map(|c| c.candidate.id.as_str()).collect()
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn auto_send_reads_its_three_words() {
        assert_eq!(AutoSend::parse(" Rules"), Some(AutoSend::Rules));
        assert_eq!(AutoSend::parse("confident"), Some(AutoSend::Confident));
        assert_eq!(AutoSend::parse("never"), Some(AutoSend::Never));
        assert_eq!(AutoSend::parse("always"), None);
        assert_eq!(AutoSend::default(), AutoSend::Rules);
    }

    #[test]
    fn under_rules_a_guess_suggests_and_a_rule_sends() {
        let home = candidate("ses_home", "/tmp/home");
        let jev = send(
            scored("ses_a", Basis::Jev, 95),
            vec![scored("ses_b", Basis::Jev, 3)],
            vec![scored("ses_c", Basis::Clue(Source::Terminal), 70)],
        );
        let (j, suggested) = apply(AutoSend::Rules, jev.clone(), Some(&home));
        assert!(suggested);
        assert_eq!(offered(&j), ["ses_a", "ses_b", "ses_c", "ses_home"]);
        let (j, suggested) = apply(AutoSend::Confident, jev, Some(&home));
        assert!(!suggested);
        assert!(matches!(j.decision, Decision::Send { .. }));
        for source in [
            Source::Named,
            Source::Rule,
            Source::AppRule,
            Source::TerminalRule,
            Source::Page,
            Source::Port,
            Source::Publisher,
            Source::DevBuild,
        ] {
            let rule = send(scored("ses_r", Basis::Clue(source), 95), vec![], vec![]);
            let (j, suggested) = apply(AutoSend::Rules, rule.clone(), Some(&home));
            assert!(!suggested, "{source:?}");
            assert!(matches!(j.decision, Decision::Send { .. }));
            // Never: the rule only goes first.
            let (j, suggested) = apply(AutoSend::Never, rule, Some(&home));
            assert!(suggested, "{source:?}");
            assert_eq!(offered(&j), ["ses_r", "ses_home"]);
        }
        let weighed = send(
            scored("ses_w", Basis::Clue(Source::Terminal), 99),
            vec![],
            vec![],
        );
        assert!(apply(AutoSend::Rules, weighed, None).1);
        // An address always sends.
        let chosen = send(scored("ses_x", Basis::Chosen, u32::MAX), vec![], vec![]);
        assert!(!apply(AutoSend::Never, chosen, Some(&home)).1);
    }

    #[test]
    fn a_suggestion_lists_at_most_four_with_home_last() {
        let home = candidate("ses_home", "/tmp/home");
        let ranking: Vec<Scored> = ["a", "b", "c", "d", "e"]
            .iter()
            .map(|id| scored(&format!("ses_{id}"), Basis::Clue(Source::Title), 40))
            .collect();
        let j = send(ranking[0].clone(), vec![], ranking);
        let (j, _) = apply(AutoSend::Rules, j, Some(&home));
        assert_eq!(offered(&j), ["ses_a", "ses_b", "ses_c", "ses_home"]);
    }

    #[test]
    fn general_purpose_apps_never_get_automatic_rules() {
        for id in [
            "com.brave.Browser",
            "com.google.Chrome.canary",
            "com.mitchellh.ghostty",
            "ai.opencode.desktop.beta",
            "anomaly.opencode-rune",
            "anomaly.opencode-rune.beta",
            "com.kitlangton.opencode-rune",
            "com.kitlangton.opencode-rune-desktop",
            "com.apple.finder",
            "com.apple.MobileSMS",
            "com.apple.mail",
            "com.tinyspeck.slackmacgap",
            "com.apple",
            "ai.opencode",
        ] {
            assert!(is_general_app(id), "{id}");
        }
        // Windows names apps by executable file name.
        for id in [
            "chrome.exe",
            "msedge.exe",
            "windowsterminal.exe",
            "ghostty.exe",
            "slack.exe",
            "opencode.exe",
            "opencode-desktop.exe",
            "rune-opencode.exe",
            "explorer.exe",
        ] {
            assert!(is_general_app(id), "{id}");
        }
        assert!(!is_general_app("com.example.mytool"));
        assert!(!is_general_app("com.apple.safarix"));
        assert!(!is_general_app("code.exe"));
        let apps = vec![
            ("com.example".to_owned(), PathBuf::from("/code/example")),
            ("com.example.tool".to_owned(), PathBuf::from("/code/tool")),
            (
                "ai.opencode.desktop".to_owned(),
                PathBuf::from("/code/opencode"),
            ),
        ];
        assert_eq!(
            app_rule("com.example.tool.beta", &apps).map(|(k, _)| k),
            Some("com.example.tool".to_owned())
        );
        assert_eq!(
            app_rule("com.example.other", &apps).unwrap().0,
            "com.example"
        );
        // A saved app rule is explicit, so even a general-purpose app's matches it;
        // only rule_key/learn refuse to offer one on the user's behalf.
        assert_eq!(
            app_rule("ai.opencode.desktop", &apps).map(|(k, _)| k),
            Some("ai.opencode.desktop".to_owned())
        );
        assert_eq!(app_rule("com.examples", &apps), None);
        assert_eq!(
            rule_key(None, None, Some("ai.opencode.desktop")),
            None,
            "never auto-offered"
        );
    }

    #[test]
    fn every_opencode_build_is_recognized_by_one_helper() {
        for id in [
            "ai.opencode.desktop",
            "ai.opencode.desktop.beta",
            "Ai.OpenCode.Desktop",
            "anomaly.opencode-rune",
            "anomaly.opencode-rune.beta",
            "com.kitlangton.opencode-rune",
            "com.kitlangton.opencode-rune-desktop",
            "opencode.exe",
            "OpenCode.EXE",
            "opencode-desktop.exe",
            "rune-opencode.exe",
        ] {
            assert!(is_opencode_app(id), "{id}");
        }
        // A bundle that merely starts the same letters, and other apps, aren't OpenCode.
        for id in [
            "ai.opencode",
            "com.kitlangton.opencode",
            "anomaly.opencode",
            "anomaly.hex",
            "myopencode.exe",
            "rune.exe",
            "",
        ] {
            assert!(!is_opencode_app(id), "{id}");
        }
        // OpenCode is general-purpose wherever it's listed, so it's never offered
        // automatically — but an explicit saved rule for it is honoured.
        for id in [
            "anomaly.opencode-rune",
            "com.kitlangton.opencode-rune-desktop",
        ] {
            assert!(is_general_app(id), "{id}");
            assert_eq!(rule_key(None, None, Some(id)), None, "{id}");
            assert_eq!(
                app_rule(id, &[(id.to_owned(), PathBuf::from("/code/rune"))]),
                Some((id.to_owned(), PathBuf::from("/code/rune"))),
                "{id}"
            );
        }
    }

    #[test]
    fn an_unbundled_dev_build_saves_a_folder_rule_that_matches_it_again() {
        let base = temp("dev-rule");
        let root = base.join("anomaly-rune-ui");
        std::fs::create_dir_all(root.join("target/release")).unwrap();
        std::fs::create_dir_all(root.join(".git")).unwrap();
        let exe = root.join("target/release/rune-ui");
        std::fs::write(&exe, b"").unwrap();
        let checkout = dev_build_root(&exe).expect("a checkout");
        // No bundle ID, URL or terminal: the checkout is what the rule keys on.
        let (kind, key) = rule_key_with_dev_build(None, None, None, Some(&checkout)).unwrap();
        assert_eq!(kind, RuleKind::Terminal);
        assert_eq!(key, checkout.display().to_string());
        // Saving it writes routing.terminals, and the very next capture matches it.
        let mut routing = serde_json::Map::new();
        add_rule(&mut routing, kind, &key, "ses_rune").unwrap();
        let saved: Vec<(String, PathBuf)> = routing["terminals"]
            .as_object()
            .unwrap()
            .iter()
            .map(|(k, v)| (k.clone(), PathBuf::from(v.as_str().unwrap())))
            .collect();
        assert_eq!(
            terminal_rule(&checkout, &saved).map(|(k, _)| k),
            Some(checkout.display().to_string())
        );
        // A bundle ID still wins for a bundled app, and a general app never saves a rule.
        assert_eq!(
            rule_key_with_dev_build(None, None, Some("anomaly.hex"), Some(&checkout)),
            Some((RuleKind::App, "anomaly.hex".to_owned()))
        );
        assert_eq!(
            rule_key_with_dev_build(None, None, Some("com.mitchellh.ghostty"), Some(&checkout)),
            None
        );
        let _ = std::fs::remove_dir_all(&base);
    }

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "scrawl-policy-{name}-{}",
            crate::util::make_bundle_id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_dev_build_is_found_in_its_working_tree() {
        let base = temp("dev");
        let exe = base.join("repo/target/release/tool");
        std::fs::create_dir_all(exe.parent().unwrap()).unwrap();
        std::fs::create_dir_all(base.join("repo/.git")).unwrap();
        std::fs::write(&exe, b"").unwrap();
        assert_eq!(dev_build_root(&exe), Some(base.join("repo")));
        let clue = crate::routing::look::dev_build_clue(Some("com.example.tool"), &exe).unwrap();
        assert_eq!(clue.source, Source::DevBuild);
        // A browser or terminal built from source is still about anything.
        assert!(
            crate::routing::look::dev_build_clue(Some("com.mitchellh.ghostty"), &exe).is_none()
        );
        let elsewhere = base.join("apps/Tool.app/Contents/MacOS/tool");
        std::fs::create_dir_all(elsewhere.parent().unwrap()).unwrap();
        assert_eq!(dev_build_root(&elsewhere), None);
        assert_eq!(dev_build_root(Path::new("/tool")), None);
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn the_second_agreeing_pick_offers_a_rule() {
        let base = temp("learn");
        let file = base.join("learned.json");
        let session = "ses_board";
        let site = "https://board.example.com";
        let learn = |session: &str, refused: &[String], ruled: bool| {
            learn(&file, RuleKind::Site, site, session, refused, ruled).unwrap()
        };
        assert_eq!(learn(session, &[], false), None);
        let offer = learn(session, &[], false).unwrap();
        assert_eq!(
            serde_json::to_value(&offer).unwrap(),
            json!({"kind": "site", "key": site, "target": "ses_board"})
        );
        // A different session starts over.
        assert_eq!(learn("ses_other", &[], false), None);
        assert_eq!(learn("ses_other", &[], false).unwrap().target, "ses_other");
        // Refused or already a rule: never offered.
        assert_eq!(learn("ses_other", &[site.to_owned()], false), None);
        assert_eq!(learn("ses_other", &[], true), None);
        // General-purpose apps are never learned.
        assert_eq!(
            super::learn(
                &file,
                RuleKind::App,
                "com.apple.finder",
                session,
                &[],
                false
            )
            .unwrap(),
            None
        );
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn an_undone_send_takes_its_pick_back() {
        let base = temp("unlearn");
        let file = base.join("learned.json");
        let session = "ses_board";
        let site = "https://board.example.com";
        let (counted, offer) =
            learn_counted(&file, RuleKind::Site, site, session, &[], false).unwrap();
        assert_eq!(offer, None);
        let counted = counted.unwrap();
        assert_eq!(counted.key, format!("site:{site}"));
        assert!(unlearn(&file, &counted).unwrap());
        assert!(
            !unlearn(&file, &counted).unwrap(),
            "nothing left to take back"
        );
        // So the next pick is the first again, not the second.
        assert_eq!(
            learn(&file, RuleKind::Site, site, session, &[], false).unwrap(),
            None
        );
        // A key since pointed elsewhere is left alone.
        learn(&file, RuleKind::Site, site, "ses_other", &[], false).unwrap();
        assert!(!unlearn(&file, &counted).unwrap());
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn rule_keys_are_a_tabs_origin_a_terminals_folder_or_a_specific_app() {
        assert_eq!(
            rule_key(
                Some("https://board.example.com/x/y?z=1"),
                None,
                Some("com.brave.Browser")
            ),
            Some((RuleKind::Site, "https://board.example.com".to_owned()))
        );
        // A `*.localhost` dev site keys on its bare hostname: the proxy rotates its port.
        assert_eq!(
            rule_key(Some("http://myapp.localhost:1355/board"), None, None),
            Some((RuleKind::Site, "myapp.localhost".to_owned()))
        );
        assert_eq!(
            rule_key(Some("https://api.myapp.localhost/x"), None, None),
            Some((RuleKind::Site, "api.myapp.localhost".to_owned()))
        );
        // Plain localhost and loopback IPs run any project: no rule.
        assert_eq!(rule_key(Some("http://localhost:3000/"), None, None), None);
        assert_eq!(rule_key(Some("http://127.0.0.1:3000/"), None, None), None);
        assert_eq!(
            rule_key(None, None, Some("com.example.tool")),
            Some((RuleKind::App, "com.example.tool".to_owned()))
        );
        assert_eq!(rule_key(None, None, Some("com.mitchellh.ghostty")), None);
        // A terminal's folder makes the rule, never Ghostty as a whole.
        assert_eq!(
            rule_key(
                None,
                Some(Path::new("/code/hex")),
                Some("com.mitchellh.ghostty")
            ),
            Some((RuleKind::Terminal, "/code/hex".to_owned()))
        );
        // A terminal in the home folder or `/` says nothing yet.
        let home = crate::user_dirs::home_dir().unwrap();
        for folder in [home.as_path(), Path::new("/")] {
            assert_eq!(
                rule_key(None, Some(folder), Some("com.mitchellh.ghostty")),
                None,
                "{folder:?}"
            );
        }
    }

    #[test]
    fn an_explicit_loopback_site_rule_keeps_its_port_and_only_covers_it() {
        // The user's explicit rule (`Always…`, Settings, or `rule add`) is theirs: a plain
        // loopback site keeps the exact port, and it matches paths below it on that port only.
        for (key, url, subpath_url, other_port) in [
            (
                "127.0.0.1:5295",
                "http://127.0.0.1:5295/deep/path",
                "http://127.0.0.1:5295/hex/annotate/",
                "http://127.0.0.1:4325/",
            ),
            (
                "localhost:4325",
                "http://localhost:4325/hex/annotate/",
                "https://localhost:4325/",
                "http://localhost:5295/",
            ),
            (
                "[::1]:8080",
                "http://[::1]:8080/tasks",
                "http://[::1]:8080/",
                "http://[::1]:8081/",
            ),
        ] {
            let (key, target) = rule_target(RuleKind::Site, key, "ses_hex").unwrap();
            let mut routing = serde_json::Map::new();
            add_rule(&mut routing, RuleKind::Site, &key, &target).unwrap();
            let sites: Vec<(String, PathBuf)> = routing["sites"]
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
            assert_eq!(sites.len(), 1);
            let session = Some((
                key.clone(),
                crate::routing::SiteTarget::Session("ses_hex".into()),
            ));
            for url in [url, subpath_url] {
                assert_eq!(
                    crate::routing::site_rule(url, &sites),
                    session,
                    "{key} covers {url}"
                );
            }
            // Port-specific: another dev server on the same host is someone else's.
            assert_eq!(
                crate::routing::site_rule(other_port, &sites),
                None,
                "{key} doesn't cover {other_port}"
            );
        }
        // The subpath option `Always…` offers for a dev server covers only that path.
        let mut routing = serde_json::Map::new();
        add_rule(
            &mut routing,
            RuleKind::Site,
            "localhost:4325/hex/",
            "ses_hex",
        )
        .unwrap();
        let sites: Vec<(String, PathBuf)> = routing["sites"]
            .as_object()
            .unwrap()
            .iter()
            .map(|(key, target)| (key.clone(), PathBuf::from(target.as_str().unwrap())))
            .collect();
        assert_eq!(
            crate::routing::site_rule("http://localhost:4325/hex/annotate/", &sites)
                .map(|(key, _)| key),
            Some("localhost:4325/hex/".to_owned())
        );
        assert_eq!(
            crate::routing::site_rule("http://localhost:4325/other/", &sites),
            None
        );
    }

    #[test]
    fn a_terminal_rule_covers_its_folder_and_below() {
        let rules = vec![
            ("/code".to_owned(), PathBuf::from("ses_code")),
            ("/code/hex".to_owned(), PathBuf::from("ses_hex")),
            ("/".to_owned(), PathBuf::from("ses_root")),
        ];
        let rule = |folder: &str| terminal_rule(Path::new(folder), &rules).map(|(k, _)| k);
        assert_eq!(rule("/code/hex/src").as_deref(), Some("/code/hex"));
        assert_eq!(rule("/code/hex").as_deref(), Some("/code/hex"));
        assert_eq!(rule("/code/hexagon").as_deref(), Some("/code"));
        assert_eq!(rule("/elsewhere"), None, "never the rule for /");
        let home = crate::user_dirs::home_dir().unwrap();
        assert!(rule_target(RuleKind::Terminal, "/code/hex", "ses_hex").is_ok());
        assert!(rule_target(RuleKind::Terminal, &home.display().to_string(), "ses_hex").is_err());
        assert!(rule_target(RuleKind::Terminal, "/", "ses_hex").is_err());
        assert!(rule_target(RuleKind::Terminal, "code/hex", "ses_hex").is_err());
    }

    #[test]
    fn rules_are_written_into_config_keeping_the_rest() {
        let mut routing =
            json!({"aliases": {"scroll": "SCRAWL"}, "refusedRules": ["https://x.example"]})
                .as_object()
                .unwrap()
                .clone();
        add_rule(
            &mut routing,
            RuleKind::Site,
            "https://x.example",
            "~/code/x",
        )
        .unwrap();
        add_rule(&mut routing, RuleKind::App, "com.example.tool", "ses_abc").unwrap();
        // A general-purpose app is the user's to rule explicitly…
        add_rule(&mut routing, RuleKind::App, "com.brave.Browser", "~/code/x").unwrap();
        // …though a key with a slash still isn't a bundle ID.
        assert!(add_rule(&mut routing, RuleKind::App, "com.brave/Browser", "~/code/x").is_err());
        refuse_rule(&mut routing, "com.example.other").unwrap();
        refuse_rule(&mut routing, "com.example.other").unwrap();
        assert_eq!(routing["aliases"]["scroll"], "SCRAWL");
        assert_eq!(routing["sites"]["x.example"], "~/code/x");
        assert!(
            routing["sites"].get("https://x.example").is_none(),
            "the rule is saved without its scheme"
        );
        assert_eq!(routing["apps"]["com.example.tool"], "ses_abc");
        assert_eq!(routing["apps"]["com.brave.Browser"], "~/code/x");
        assert_eq!(routing["refusedRules"], json!(["com.example.other"]));
    }

    #[test]
    fn a_site_rule_saved_into_config_replaces_a_scheme_prefixed_duplicate() {
        let mut routing = json!({"sites": {"https://example.test:8444": "ses_old"}})
            .as_object()
            .unwrap()
            .clone();
        add_rule(&mut routing, RuleKind::Site, "example.test:8444", "ses_new").unwrap();
        assert_eq!(
            routing["sites"],
            json!({"example.test:8444": "ses_new"}),
            "one rule remains"
        );
    }

    #[test]
    fn explicit_rules_for_any_app_save_and_match() {
        for id in [
            "anomaly.opencode-rune",
            "ai.opencode.desktop",
            "com.mitchellh.ghostty",
            "com.tinyspeck.slackmacgap",
        ] {
            // The user's explicit rule saves for any app…
            let (key, target) = rule_target(RuleKind::App, id, "ses_work").unwrap();
            assert_eq!((key.as_str(), target.as_str()), (id, "ses_work"));
            // …survives the config round-trip…
            let config = crate::RouterConfig::default()
                .with_rule(RuleKind::App, &key, &target)
                .unwrap();
            assert_eq!(
                config.apps.get(id).map(String::as_str),
                Some("ses_work"),
                "{id}"
            );
            // …and the next capture of that app matches it.
            assert_eq!(
                app_rule(id, &config.app_rules()),
                Some((id.to_owned(), PathBuf::from("ses_work"))),
                "{id}"
            );
            // A key that isn't a bundle ID is still refused.
            assert!(rule_target(RuleKind::App, "not a bundle id", "ses_work").is_err());
            assert!(rule_target(RuleKind::App, "", "ses_work").is_err());
        }
    }
}
