//! What the host tells the router: its settings ([`RouterConfig`]) and where it keeps its files
//! ([`RouterDirs`]). The router never reads a config file or picks a folder of its own.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::routing::policy::{self, AutoSend, RuleKind};

/// How a prompt enters a busy session: `steer` joins its current turn, `queue` waits for it
/// to end.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DeliveryMode {
    #[default]
    Steer,
    Queue,
}

impl DeliveryMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::Steer => "steer",
            Self::Queue => "queue",
        }
    }
}

/// The router's settings. Scrawl keeps them in `~/.config/scrawl/config.json`
/// ([`parse_scrawl_config`] reads that file's text); a host may keep them anywhere.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct RouterConfig {
    /// What may send without asking (`routing.autoSend`).
    pub auto_send: AutoSend,
    /// How long after a send an undo still takes it back, in seconds (`routing.undoWindowSec`,
    /// default 600).
    pub undo_window_sec: Option<u64>,
    /// URL prefix → folder (`~` allowed) or `ses_` ID: where a site's captures always go
    /// (`routing.sites`).
    pub sites: BTreeMap<String, String>,
    /// Bundle ID (or a prefix of one) → folder or `ses_` ID (`routing.apps`). Every entry is an
    /// explicit rule: it is kept and enforced even for a general-purpose app.
    pub apps: BTreeMap<String, String>,
    /// Folder → folder or `ses_` ID (`routing.terminals`): where captures of a terminal working
    /// in that folder (or below it) go. The home folder and `/` are ignored.
    pub terminals: BTreeMap<String, String>,
    /// URL prefix → the folder a file server serves (`routing.servers`).
    pub servers: BTreeMap<String, String>,
    /// Spoken name → the title or folder it means (`routing.aliases`).
    pub aliases: BTreeMap<String, String>,
    /// Sites and bundle IDs never offered a rule again (`routing.refusedRules`).
    pub refused_rules: Vec<String>,
    /// `delivery`.
    pub delivery: DeliveryMode,
    /// Weigh the evidence of a capture (`Policy::Weigh`) rather than follow a dev site's port
    /// alone (`Policy::Ladder`). On by default: the ladder drops `LastPick`, terminal, and
    /// window-title clues, so the `Labs › Suggest the last session` and `Repeat the last send`
    /// switches did nothing. Hex still never auto-sends a weighed clue (its auto-send clamp),
    /// so this only improves what the capsule suggests.
    pub smart_routing: bool,
    /// The `jevRouting` experiment: ask Jev (with `smart_routing`).
    pub jev_routing: bool,
    /// Jev's thresholds and options (`jevRouting` when it's an object).
    pub jev: Option<Value>,
    /// The OpenCode key Jev is called with; absent uses `$OPENCODE_API_KEY` or OpenCode's own
    /// credential (`jevApiKey`).
    pub jev_api_key: Option<String>,
    /// The SSH host whose OpenCode server holds the sessions, when it isn't this computer
    /// (`agentHost` / `capture.routing.agent_host`).
    #[serde(alias = "agent_host")]
    pub agent_host: Option<String>,
    /// The `opencode` command on the agent host (`agentOpencode` / `capture.routing.agent_opencode`,
    /// default `opencode`).
    #[serde(alias = "agent_opencode")]
    pub agent_opencode: Option<String>,
    /// Whether a capture of a dev site goes straight to its session (top-level `autoSend`,
    /// default on).
    pub send_captures: bool,
}

impl Default for RouterConfig {
    fn default() -> Self {
        Self {
            auto_send: AutoSend::default(),
            undo_window_sec: None,
            sites: BTreeMap::new(),
            apps: BTreeMap::new(),
            terminals: BTreeMap::new(),
            servers: BTreeMap::new(),
            aliases: BTreeMap::new(),
            refused_rules: Vec::new(),
            delivery: DeliveryMode::default(),
            smart_routing: true,
            jev_routing: false,
            jev: None,
            jev_api_key: None,
            agent_host: None,
            agent_opencode: None,
            send_captures: true,
        }
    }
}

impl RouterConfig {
    /// `sites`, `~` expanded.
    pub fn site_rules(&self) -> Vec<(String, PathBuf)> {
        expand(&self.sites)
    }

    /// `apps`, `~` expanded: every saved rule, including ones for general-purpose apps the
    /// user chose to rule explicitly.
    pub fn app_rules(&self) -> Vec<(String, PathBuf)> {
        expand(&self.apps)
    }

    /// `terminals`, `~` expanded in keys and targets, without the home folder or `/`.
    pub fn terminal_rules(&self) -> Vec<(String, PathBuf)> {
        let home = crate::user_dirs::home_dir().unwrap_or_default();
        let mut terminals = expand(&self.terminals);
        for (folder, _) in &mut terminals {
            if let Some(rest) = folder.strip_prefix("~/") {
                *folder = home.join(rest).display().to_string();
            }
        }
        terminals.retain(|(folder, _)| policy::is_terminal_folder(Path::new(folder)));
        terminals
    }

    /// `servers`, `~` expanded.
    pub fn server_folders(&self) -> Vec<(String, PathBuf)> {
        expand(&self.servers)
    }

    pub fn alias_list(&self) -> Vec<(String, String)> {
        self.aliases
            .iter()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect()
    }

    /// `agent_host` when it's safe to pass to `ssh`.
    pub fn agent_host(&self) -> Option<&str> {
        self.agent_host
            .as_deref()
            .filter(|h| safe_word(h) && !h.starts_with('-'))
    }

    /// Configured `agent_opencode` when it's safe to run on the agent host.
    pub fn configured_agent_opencode(&self) -> Option<&str> {
        self.agent_opencode
            .as_deref()
            .filter(|c| safe_word(c) && !c.starts_with('-'))
    }

    /// The `opencode` command on the agent host.
    pub fn agent_opencode(&self) -> &str {
        self.configured_agent_opencode().unwrap_or("opencode")
    }

    /// Applies `HEX_AGENT_HOST` and `HEX_AGENT_OPENCODE` with highest precedence,
    /// falling back silently to `SCRAWL_AGENT_HOST` and `SCRAWL_AGENT_OPENCODE`.
    pub fn apply_agent_env(&mut self) {
        self.apply_agent_env_with(|name| std::env::var(name).ok());
    }

    /// Testable variant of [`RouterConfig::apply_agent_env`].
    pub fn apply_agent_env_with(&mut self, get: impl Fn(&str) -> Option<String>) {
        if let Some(host) = first_nonempty(&get, &[HEX_AGENT_HOST_ENV, SCRAWL_AGENT_HOST_ENV]) {
            self.agent_host = Some(host);
        }
        if let Some(opencode) =
            first_nonempty(&get, &[HEX_AGENT_OPENCODE_ENV, SCRAWL_AGENT_OPENCODE_ENV])
        {
            self.agent_opencode = Some(opencode);
        }
    }

    /// Whether Jev is asked: both experiments on.
    pub fn jev_enabled(&self) -> bool {
        self.smart_routing && self.jev_routing
    }

    /// Whether `Auto-send with Jev` is on: Jev enabled, and its confident picks may send on
    /// their own. The hosted lookup runs only while it is on.
    pub fn jev_auto_send(&self) -> bool {
        self.auto_send == AutoSend::Confident && self.jev_enabled()
    }

    /// `rule add`: this config with `key` → `target` in `sites`, `apps` or `terminals` (a folder, `~` kept, or
    /// a `ses_` ID; a relative folder is made absolute against the working directory). A
    /// refusal of `key` is lifted. The host saves it.
    pub fn with_rule(&self, kind: RuleKind, key: &str, target: &str) -> Result<Self> {
        let (key, target) = policy::rule_target(kind, key, target)?;
        // A site is saved without its scheme, and any scheme-prefixed duplicate of it goes, so
        // `https://host:port` and `host:port` never both sit in `routing.sites`.
        let key = match kind {
            RuleKind::Site => crate::routing::site_key(&key),
            RuleKind::App | RuleKind::Terminal => key,
        };
        let mut next = self.clone();
        match kind {
            RuleKind::Site => {
                next.sites
                    .retain(|existing, _| !policy::same_rule_key(kind, existing, &key));
                next.sites.insert(key.clone(), target);
            }
            RuleKind::App => {
                next.apps.insert(key.clone(), target);
            }
            RuleKind::Terminal => {
                next.terminals.insert(key.clone(), target);
            }
        }
        next.refused_rules
            .retain(|k| !policy::same_rule_key(kind, k, &key));
        Ok(next)
    }

    /// `rule remove`: this config without `key` in `sites`, `apps` or `terminals`. A site's
    /// scheme-prefixed (or scheme-less) aliases go with it.
    pub fn without_rule(&self, kind: RuleKind, key: &str) -> Self {
        let mut next = self.clone();
        match kind {
            RuleKind::Site => next
                .sites
                .retain(|existing, _| !policy::same_rule_key(kind, existing, key)),
            RuleKind::App => {
                next.apps.remove(key.trim());
            }
            RuleKind::Terminal => {
                next.terminals.remove(key.trim());
            }
        }
        next
    }

    /// `rule refuse`: this config with `key` never offered a rule again. The host saves it.
    pub fn with_refused(&self, key: &str) -> Result<Self> {
        let key = key.trim();
        ensure!(
            !key.is_empty(),
            "give the site or bundle ID to stop offering"
        );
        let mut next = self.clone();
        if !next.refused_rules.iter().any(|k| k == key) {
            next.refused_rules.push(key.to_owned());
        }
        Ok(next)
    }
}

pub const HEX_AGENT_HOST_ENV: &str = "HEX_AGENT_HOST";
pub const SCRAWL_AGENT_HOST_ENV: &str = "SCRAWL_AGENT_HOST";
pub const HEX_AGENT_OPENCODE_ENV: &str = "HEX_AGENT_OPENCODE";
pub const SCRAWL_AGENT_OPENCODE_ENV: &str = "SCRAWL_AGENT_OPENCODE";

fn first_nonempty(get: &impl Fn(&str) -> Option<String>, names: &[&str]) -> Option<String> {
    names.iter().find_map(|name| {
        let value = get(name)?;
        let trimmed = value.trim();
        (!trimmed.is_empty()).then(|| trimmed.to_owned())
    })
}

/// `HEX_AGENT_HOST` (or silent fallback `SCRAWL_AGENT_HOST`), validated for `ssh`.
pub fn env_agent_host() -> Option<String> {
    first_nonempty(
        &|name| std::env::var(name).ok(),
        &[HEX_AGENT_HOST_ENV, SCRAWL_AGENT_HOST_ENV],
    )
    .filter(|h| safe_word(h) && !h.starts_with('-'))
}

/// `HEX_AGENT_OPENCODE` (or silent fallback `SCRAWL_AGENT_OPENCODE`), validated for remote exec.
pub fn env_agent_opencode() -> Option<String> {
    first_nonempty(
        &|name| std::env::var(name).ok(),
        &[HEX_AGENT_OPENCODE_ENV, SCRAWL_AGENT_OPENCODE_ENV],
    )
    .filter(|c| safe_word(c) && !c.starts_with('-'))
}

/// Safe to put unquoted in a remote shell command (host names, `~/bin/tool` paths).
pub fn safe_word(text: &str) -> bool {
    !text.is_empty()
        && text
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_.@/~".contains(&b))
}

fn expand(map: &BTreeMap<String, String>) -> Vec<(String, PathBuf)> {
    let home = crate::user_dirs::home_dir().unwrap_or_default();
    map.iter()
        .map(|(id, path)| {
            let path = match path.strip_prefix("~/") {
                Some(rest) => home.join(rest),
                None => PathBuf::from(path),
            };
            (id.clone(), path)
        })
        .collect()
}

/// The router's settings in the text of Scrawl's `config.json`. Lenient like Scrawl: a key (or a
/// `sites`/`apps` entry) that doesn't fit is dropped on its own; the rest stand. Unreadable
/// text is the defaults.
pub fn parse_scrawl_config(text: &str) -> RouterConfig {
    parse_scrawl_config_with_warnings(text).0
}

/// [`parse_scrawl_config`] and what it ignored, one line each.
pub fn parse_scrawl_config_with_warnings(text: &str) -> (RouterConfig, Vec<String>) {
    let mut warnings = Vec::new();
    let Ok(Value::Object(root)) = serde_json::from_str::<Value>(text) else {
        return (RouterConfig::default(), warnings);
    };
    (router_config_from_value(&root, &mut warnings), warnings)
}

/// [`parse_scrawl_config`] from the parsed file.
pub fn router_config_from_scrawl(
    root: &serde_json::Map<String, Value>,
    warnings: &mut Vec<String>,
) -> RouterConfig {
    router_config_from_value(root, warnings)
}

fn router_config_from_value(
    root: &serde_json::Map<String, Value>,
    warnings: &mut Vec<String>,
) -> RouterConfig {
    let mut config = RouterConfig::default();
    let experiments = experiments(root.get("experiments"), warnings);
    config.smart_routing = experiments
        .get(crate::routing::SMART_ROUTING)
        .copied()
        .unwrap_or(true);
    config.jev_routing = experiments
        .get(crate::routing::jev::JEV_ROUTING)
        .copied()
        .unwrap_or(false);
    match root.get("delivery") {
        None | Some(Value::Null) => {}
        Some(Value::String(s)) if s == "steer" => {}
        Some(Value::String(s)) if s == "queue" => config.delivery = DeliveryMode::Queue,
        Some(other) => warnings.push(format!(
            "config.json: delivery {other} isn't \"steer\" or \"queue\"; steering"
        )),
    }
    if let Some(value) = root.get("jevRouting").filter(|v| !v.is_null()) {
        config.jev = Some(value.clone());
    }
    config.jev_api_key = text(root, "jevApiKey", warnings);
    config.agent_host = text(root, "agentHost", warnings);
    config.agent_opencode = text(root, "agentOpencode", warnings);
    match root.get("autoSend") {
        None | Some(Value::Null) => {}
        Some(Value::Bool(on)) => config.send_captures = *on,
        Some(other) => warnings.push(format!(
            "config.json: ignoring \"autoSend\": {other} (expected true or false)"
        )),
    }
    match root.get("routing") {
        None | Some(Value::Null) => {}
        Some(Value::Object(routing)) => read_routing(routing, &mut config, warnings),
        Some(other) => warnings.push(format!(
            "config.json: ignoring \"routing\": {other} (expected an object)"
        )),
    }
    config
}

fn text(
    root: &serde_json::Map<String, Value>,
    key: &str,
    warnings: &mut Vec<String>,
) -> Option<String> {
    match root.get(key)? {
        Value::String(s) => Some(s.clone()),
        Value::Null => None,
        other => {
            warnings.push(format!(
                "config.json: ignoring \"{key}\": {other} (expected text)"
            ));
            None
        }
    }
}

/// `true`/`false`, `"yes"`/`"on"`/`"1"` and their opposites, or a number (non-zero is on).
fn experiments(value: Option<&Value>, warnings: &mut Vec<String>) -> BTreeMap<String, bool> {
    let mut out = BTreeMap::new();
    let map = match value {
        None | Some(Value::Null) => return out,
        Some(Value::Object(map)) => map,
        Some(other) => {
            warnings.push(format!(
                "config.json: ignoring \"experiments\": {other} (expected an object)"
            ));
            return out;
        }
    };
    for (name, value) in map {
        match experiment_value(value) {
            Some(on) => {
                out.insert(name.clone(), on);
            }
            None => warnings.push(format!(
                "config.json: ignoring experiment \"{name}\": {value} (expected true or false)"
            )),
        }
    }
    out
}

/// An experiment's value as on or off; `None` when it's neither.
pub fn experiment_value(value: &Value) -> Option<bool> {
    match value {
        Value::Bool(b) => Some(*b),
        Value::Number(n) => n.as_f64().map(|n| n != 0.0),
        Value::String(s) => match s.trim().to_ascii_lowercase().as_str() {
            "true" | "yes" | "on" | "1" => Some(true),
            "false" | "no" | "off" | "0" | "" => Some(false),
            _ => None,
        },
        _ => None,
    }
}

fn read_routing(
    routing: &serde_json::Map<String, Value>,
    config: &mut RouterConfig,
    warnings: &mut Vec<String>,
) {
    for (key, value) in routing {
        match key.as_str() {
            "sites" => config.sites = map_of(key, value, warnings),
            "apps" => config.apps = map_of(key, value, warnings),
            "terminals" => config.terminals = map_of(key, value, warnings),
            "servers" => config.servers = map_of(key, value, warnings),
            "aliases" => config.aliases = map_of(key, value, warnings),
            "autoSend" => match value.as_str().and_then(AutoSend::parse) {
                Some(mode) => config.auto_send = mode,
                None => warnings.push(format!(
                    "config.json: ignoring routing.autoSend {value} (expected \"rules\", \"confident\" or \"never\")"
                )),
            },
            "undoWindowSec" => match value.as_u64() {
                Some(sec) => config.undo_window_sec = Some(sec),
                None => warnings.push(format!(
                    "config.json: ignoring \"routing.undoWindowSec\": {value} (expected whole seconds)"
                )),
            },
            "refusedRules" => match value {
                Value::Array(list) => {
                    config.refused_rules = list
                        .iter()
                        .filter_map(|v| v.as_str().map(str::to_owned))
                        .collect();
                }
                other => warnings.push(format!(
                    "config.json: ignoring \"routing.refusedRules\": {other} (expected a list)"
                )),
            },
            _ => {}
        }
    }
}

/// A map of text, without the entries that aren't text.
fn map_of(key: &str, value: &Value, warnings: &mut Vec<String>) -> BTreeMap<String, String> {
    let Value::Object(entries) = value else {
        warnings.push(format!(
            "config.json: ignoring \"routing.{key}\": {value} (expected an object)"
        ));
        return BTreeMap::new();
    };
    entries
        .iter()
        .filter_map(|(name, entry)| match entry {
            Value::String(s) => Some((name.clone(), s.clone())),
            other => {
                warnings.push(format!(
                    "config.json: ignoring \"routing.{key}\" entry \"{name}\": {other}"
                ));
                None
            }
        })
        .collect()
}

/// Where the router keeps its files. Each is the host's choice; `None` turns off what needs it
/// (no decisions saved means nothing to deliver or correct later).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RouterDirs {
    /// Saved decisions (`<decision_id>.json`, 0600, kept 7 days), for `deliver` and `correct`.
    pub decisions: Option<PathBuf>,
    /// Prompts waiting for a retry (`<key>/prompt.json` + `.deliver.json`).
    pub outbox: Option<PathBuf>,
    /// Sends that can be undone (`<delivery_id>.json`, 0600, kept 7 days).
    pub deliveries: Option<PathBuf>,
    /// Private retry receipts for Hex annotation packages (`<hash>.json`, 0600).
    pub retries: Option<PathBuf>,
    /// Picks counted toward a rule offer (a file, 0600).
    pub learned: Option<PathBuf>,
    /// The decision and correction log (JSON lines, 0600).
    pub log: Option<PathBuf>,
    /// Eval items (`*.jsonl`), read by `eval`.
    pub eval: Option<PathBuf>,
    /// Captures (`*.hexannotation` or `*.scrawl`): bundle IDs resolve here, and `eval` replays them.
    pub captures: Option<PathBuf>,
}

impl RouterDirs {
    /// Private router layout under `router`: `decisions/`, `outbox/`, `deliveries/`, `retries/`,
    /// `learned.json` and `eval/`, with the log and captures where the host says.
    pub fn under(router: &Path, log: Option<PathBuf>, captures: Option<PathBuf>) -> Self {
        Self {
            decisions: Some(router.join("decisions")),
            outbox: Some(router.join("outbox")),
            deliveries: Some(router.join("deliveries")),
            retries: Some(router.join("retries")),
            learned: Some(router.join("learned.json")),
            log,
            eval: Some(router.join("eval")),
            captures,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bad_key_drops_only_itself() {
        let (config, warnings) = parse_scrawl_config_with_warnings(
            r#"{"routing": {"autoSend": "never", "undoWindowSec": "15",
                "sites": {"https://a.example": "~/a", "https://b.example": 3},
                "apps": {"com.apple.Safari": "~/x", "com.example.tool": "ses_t"}},
                "delivery": 3, "agentHost": "studio",
                "experiments": {"smartRouting": "on", "jevRouting": "maybe"}}"#,
        );
        assert_eq!(config.auto_send, AutoSend::Never);
        assert_eq!(config.undo_window_sec, None);
        assert_eq!(
            config.sites.into_iter().collect::<Vec<_>>(),
            vec![("https://a.example".to_owned(), "~/a".to_owned())]
        );
        assert_eq!(
            config.apps.len(),
            2,
            "explicit app rules are kept, even for a browser"
        );
        // The browser's rule survives a load and is enforced.
        assert_eq!(
            config.apps.get("com.apple.Safari").map(String::as_str),
            Some("~/x")
        );
        assert_eq!(config.delivery, DeliveryMode::Steer);
        assert_eq!(config.agent_host.as_deref(), Some("studio"));
        assert!(config.smart_routing && !config.jev_routing);
        assert_eq!(warnings.len(), 4, "{warnings:#?}");
        let config = parse_scrawl_config(r#"{"routing": 3, "autoSend": false}"#);
        assert!(!config.send_captures);
        assert_eq!(config.auto_send, AutoSend::Rules);
        assert_eq!(parse_scrawl_config("not json"), RouterConfig::default());
    }

    #[test]
    fn weighing_is_on_by_default_but_jev_is_not() {
        let config = RouterConfig::default();
        assert!(config.smart_routing, "weighed clues, not the port ladder");
        assert!(!config.jev_routing, "Jev still needs opting in");
        assert!(!config.jev_enabled());
        // A saved Scrawl config without `experiments` keeps weighing on too.
        let imported = parse_scrawl_config("{}");
        assert!(imported.smart_routing && !imported.jev_routing);
    }

    #[test]
    fn jev_auto_send_needs_confident_and_both_experiments() {
        let mut config = RouterConfig::default();
        assert!(!config.jev_auto_send());
        config.smart_routing = true;
        config.jev_routing = true;
        assert!(!config.jev_auto_send(), "Rules never auto-sends with Jev");
        config.auto_send = AutoSend::Confident;
        assert!(config.jev_auto_send());
        config.jev_routing = false;
        assert!(!config.jev_auto_send());
    }

    #[test]
    fn terminal_rules_key_on_folders_but_never_home_or_root() {
        let config = parse_scrawl_config(
            r#"{"routing": {"terminals": {
                "/p/board": "ses_b", "~/code/hex": "~/code/hex", "~": "ses_h", "/": "ses_r"}}}"#,
        );
        assert_eq!(config.terminals.len(), 4, "kept as written");
        let home = crate::user_dirs::home_dir().unwrap();
        let mut rules = config.terminal_rules();
        rules.sort();
        let hex = home.join("code/hex");
        let mut expected = vec![
            ("/p/board".to_owned(), PathBuf::from("ses_b")),
            (hex.display().to_string(), hex),
        ];
        expected.sort();
        assert_eq!(rules, expected);
        let next = RouterConfig::default()
            .with_rule(RuleKind::Terminal, "/p/board", "ses_b")
            .unwrap();
        assert_eq!(next.terminals["/p/board"], "ses_b");
    }

    #[test]
    fn rules_are_added_and_refused_on_a_copy() {
        let config = RouterConfig {
            refused_rules: vec!["https://a.example".into()],
            ..RouterConfig::default()
        };
        let next = config
            .with_rule(RuleKind::Site, "https://a.example", "~/a")
            .unwrap();
        assert_eq!(
            next.sites["a.example"], "~/a",
            "a site is saved without its scheme"
        );
        assert!(next.refused_rules.is_empty(), "adding lifts the refusal");
        assert!(config.sites.is_empty(), "the original is untouched");
        // A general-purpose app is the user's to rule explicitly.
        let ruled = config
            .with_rule(RuleKind::App, "com.apple.Safari", "~/a")
            .unwrap();
        assert_eq!(ruled.apps["com.apple.Safari"], "~/a");
        assert!(config.apps.is_empty(), "the original is untouched");
        let next = next.with_refused("com.example.tool").unwrap();
        assert_eq!(
            next.with_refused("com.example.tool").unwrap().refused_rules,
            vec!["com.example.tool".to_owned()]
        );
    }

    #[test]
    fn a_loopback_site_rule_survives_a_save_and_reload_and_keeps_its_port() {
        // Settings › Auto-send rules (or an `Always…` pick) saves `127.0.0.1:5295`; reading
        // config.json back must neither drop nor warn about it.
        let (config, warnings) = parse_scrawl_config_with_warnings(
            r#"{"routing": {"sites": {
                "127.0.0.1:5295": "ses_hex", "localhost:4325": "~/code/hex",
                "[::1]:8080/tasks/": "ses_tasks"}}}"#,
        );
        assert!(warnings.is_empty(), "{warnings:#?}");
        assert_eq!(config.sites.len(), 3);
        let rules = config.site_rules();
        assert_eq!(config.sites["127.0.0.1:5295"], "ses_hex");
        assert_eq!(
            crate::routing::site_rule("http://127.0.0.1:5295/foo", &rules).map(|(key, _)| key),
            Some("127.0.0.1:5295".to_owned())
        );
        assert_eq!(
            crate::routing::site_rule("http://127.0.0.1:4325/", &rules),
            None,
            "the port is part of the rule"
        );
        assert_eq!(
            crate::routing::site_rule("http://[::1]:8080/tasks/1", &rules).map(|(key, _)| key),
            Some("[::1]:8080/tasks/".to_owned())
        );
        // A rule added to the in-memory config saves and reloads intact.
        let saved = RouterConfig::default()
            .with_rule(RuleKind::Site, "127.0.0.1:5295", "ses_hex")
            .unwrap();
        assert_eq!(saved.sites["127.0.0.1:5295"], "ses_hex");
        let text = serde_json::to_string(&saved).unwrap();
        assert!(text.contains(r#""127.0.0.1:5295""#), "{text}");
        let reloaded: RouterConfig = serde_json::from_str(&text).unwrap();
        assert_eq!(reloaded, saved);
        assert_eq!(
            crate::routing::site_rule("http://127.0.0.1:5295/", &reloaded.site_rules()).and_then(
                |(_, target)| match target {
                    crate::routing::SiteTarget::Session(id) => Some(id),
                    crate::routing::SiteTarget::Folder(_) => None,
                }
            ),
            Some("ses_hex".to_owned())
        );
    }

    #[test]
    fn saving_a_site_rule_replaces_a_scheme_prefixed_duplicate() {
        let config = parse_scrawl_config(
            r#"{"routing": {"sites": {"https://example.test:8444": "ses_old"}}}"#,
        );
        let next = config
            .with_rule(RuleKind::Site, "example.test:8444", "ses_new")
            .unwrap();
        assert_eq!(next.sites.len(), 1, "{:#?}", next.sites);
        assert_eq!(next.sites["example.test:8444"], "ses_new");
        assert_eq!(
            crate::routing::site_rule("https://example.test:8444/table", &next.site_rules()),
            Some((
                "example.test:8444".to_owned(),
                crate::routing::SiteTarget::Session("ses_new".into())
            ))
        );
    }

    #[test]
    fn removing_a_site_rule_also_removes_a_scheme_prefixed_alias() {
        let config = parse_scrawl_config(
            r#"{"routing": {"sites": {"https://example.test:8444": "ses_old",
                "other.test": "ses_other"}}}"#,
        );
        let next = config.without_rule(RuleKind::Site, "example.test:8444");
        assert_eq!(next.sites.len(), 1, "{:#?}", next.sites);
        assert_eq!(next.sites["other.test"], "ses_other");
        assert!(!next.sites.contains_key("https://example.test:8444"));
    }

    #[test]
    fn a_scheme_pinned_duplicate_never_shadows_the_rule_that_replaced_it() {
        // Settings saved before dedup may hold both keys; the scheme-less rule is the newer one.
        let config = parse_scrawl_config(
            r#"{"routing": {"sites": {"https://example.test:8444": "ses_old",
                "example.test:8444": "ses_new"}}}"#,
        );
        assert_eq!(
            crate::routing::site_rule("https://example.test:8444/", &config.site_rules()),
            Some((
                "example.test:8444".to_owned(),
                crate::routing::SiteTarget::Session("ses_new".into())
            ))
        );
    }

    #[test]
    fn the_config_round_trips() {
        let config = RouterConfig {
            auto_send: AutoSend::Confident,
            delivery: DeliveryMode::Queue,
            jev_routing: true,
            ..RouterConfig::default()
        };
        let text = serde_json::to_string(&config).unwrap();
        assert!(text.contains("\"autoSend\":\"confident\""), "{text}");
        assert_eq!(serde_json::from_str::<RouterConfig>(&text).unwrap(), config);
        assert_eq!(
            serde_json::from_str::<RouterConfig>("{}").unwrap(),
            RouterConfig::default()
        );
    }

    #[test]
    fn hex_agent_env_precedes_scrawl_fallback_and_config() {
        let mut config = RouterConfig {
            agent_host: Some("saved-host".into()),
            agent_opencode: Some("~/saved/opencode".into()),
            ..RouterConfig::default()
        };
        config.apply_agent_env_with(|name| match name {
            "HEX_AGENT_HOST" => Some("hex-host".into()),
            "SCRAWL_AGENT_HOST" => Some("legacy-host".into()),
            "HEX_AGENT_OPENCODE" => Some("~/hex/opencode".into()),
            "SCRAWL_AGENT_OPENCODE" => Some("~/legacy/opencode".into()),
            _ => None,
        });
        assert_eq!(config.agent_host(), Some("hex-host"));
        assert_eq!(config.agent_opencode(), "~/hex/opencode");

        let mut fallback = RouterConfig {
            agent_host: Some("saved-host".into()),
            agent_opencode: None,
            ..RouterConfig::default()
        };
        fallback.apply_agent_env_with(|name| match name {
            "HEX_AGENT_HOST" => Some("   ".into()),
            "SCRAWL_AGENT_HOST" => Some("legacy-host".into()),
            "SCRAWL_AGENT_OPENCODE" => Some("~/legacy/opencode".into()),
            _ => None,
        });
        assert_eq!(fallback.agent_host(), Some("legacy-host"));
        assert_eq!(fallback.agent_opencode(), "~/legacy/opencode");

        // Snake-case aliases deserialize cleanly while camelCase remains canonical on save.
        let parsed: RouterConfig = serde_json::from_str(
            r#"{"agent_host":"workstation","agent_opencode":"~/bin/opencode"}"#,
        )
        .unwrap();
        assert_eq!(parsed.agent_host(), Some("workstation"));
        assert_eq!(parsed.configured_agent_opencode(), Some("~/bin/opencode"));
        let saved = serde_json::to_string(&parsed).unwrap();
        assert!(saved.contains("\"agentHost\":\"workstation\""), "{saved}");
        assert!(
            saved.contains("\"agentOpencode\":\"~/bin/opencode\""),
            "{saved}"
        );
    }
}
