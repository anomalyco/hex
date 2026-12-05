//! Annotate's capture settings and their live values (`cfg(hex_capture)`).

use super::*;

/// Annotate: Scrawl's captures inside Hex, on macOS, Linux, and Windows
/// (`capture_host`). On by default; off means no capture work at all.
#[cfg(hex_capture)]
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct CaptureSettings {
    pub enabled: bool,
    /// Annotate's one key: tap to start and stop, hold while recording to
    /// draw.
    pub hotkey: HotkeyBinding,
    /// Optional shortcut for Labs › Annotate last 15 seconds (macOS 27+): press
    /// to export the last 15 s, or hold to narrate over it.
    pub replay_hotkey: Option<HotkeyBinding>,
    pub transcriber: CaptureTranscriber,
    /// Where new captures go; `None` is Hex's own annotations folder.
    pub folder: Option<PathBuf>,
    /// Days a capture keeps its video, audio, and full-size frames; `None`
    /// keeps them.
    pub media_days: Option<u32>,
    /// Days a capture is kept at all; `None` keeps it.
    pub bundle_days: Option<u32>,
    /// Where a written capture is sent among OpenCode sessions.
    pub routing: CaptureRouting,
    /// Lets screen recordings, Hex's own captures included, show Hex's
    /// overlays: the capture capsule, picker, and ink, the dictation HUD,
    /// and the meeting capsules. Off keeps them out (`capture_host`).
    pub show_overlays_in_recordings: bool,
}

#[cfg(hex_capture)]
impl Default for CaptureSettings {
    fn default() -> Self {
        let week = scrawl_capture::retention::Preset::Week.policy();
        Self {
            enabled: true,
            hotkey: HotkeyBinding::capture_default(),
            replay_hotkey: None,
            transcriber: CaptureTranscriber::default(),
            folder: None,
            media_days: week.media_days,
            bundle_days: week.bundle_days,
            routing: CaptureRouting::default(),
            show_overlays_in_recordings: false,
        }
    }
}

/// Scrawl's router settings (`scrawl_capture::RouterConfig`, its
/// camelCase JSON). Never holds a Jev key: Jev is called with
/// `$OPENCODE_API_KEY` or OpenCode's own credential, so `hex settings`
/// never shows one.
#[cfg(hex_capture)]
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(
    from = "scrawl_capture::RouterConfig",
    into = "scrawl_capture::RouterConfig"
)]
pub struct CaptureRouting(scrawl_capture::RouterConfig);

// The config's only non-`Eq` field is a JSON value, which compares totally.
#[cfg(hex_capture)]
impl Eq for CaptureRouting {}

#[cfg(hex_capture)]
impl From<scrawl_capture::RouterConfig> for CaptureRouting {
    fn from(mut config: scrawl_capture::RouterConfig) -> Self {
        config.jev_api_key = None;
        Self(config)
    }
}

#[cfg(hex_capture)]
impl From<CaptureRouting> for scrawl_capture::RouterConfig {
    fn from(routing: CaptureRouting) -> Self {
        routing.0
    }
}

#[cfg(hex_capture)]
impl CaptureRouting {
    pub fn config(&self) -> &scrawl_capture::RouterConfig {
        &self.0
    }

    /// Runtime router configuration: `HEX_AGENT_HOST` / `HEX_AGENT_OPENCODE`
    /// override everything, falling back silently to `SCRAWL_AGENT_HOST` /
    /// `SCRAWL_AGENT_OPENCODE`, then Hex's own `capture.routing` settings, and
    /// finally legacy `~/.config/scrawl/config.json` only when Hex's own
    /// `agent_host` isn't set.
    pub fn effective_config(&self) -> scrawl_capture::RouterConfig {
        if cfg!(test) {
            return self.0.clone();
        }
        let legacy = (!crate::app_paths::is_macos_test_build()
            && std::env::var_os("HEX_APPLICATION_SUPPORT_DIR").is_none())
        .then(scrawl_capture::handoff::default_config_path);
        self.effective_config_with(legacy.as_deref(), |name| std::env::var(name).ok())
    }

    pub fn effective_config_with(
        &self,
        legacy_config: Option<&std::path::Path>,
        get_env: impl Fn(&str) -> Option<String>,
    ) -> scrawl_capture::RouterConfig {
        let mut config = self.0.clone();
        if config.agent_host.is_none()
            && let Some(path) = legacy_config
        {
            let (legacy_host, legacy_opencode) =
                scrawl_capture::handoff::legacy_agent_config_from(path);
            config.agent_host = legacy_host;
            if config.agent_opencode.is_none() {
                config.agent_opencode = legacy_opencode;
            }
        }
        config.apply_agent_env_with(get_env);
        config
    }

    /// Updates the router configuration in place while preserving the invariant
    /// that `capture.routing` never persists a Jev API key.
    pub fn update(&mut self, edit: impl FnOnce(&mut scrawl_capture::RouterConfig)) {
        edit(&mut self.0);
        self.0.jev_api_key = None;
    }
}

#[cfg(hex_capture)]
impl CaptureSettings {
    /// The folder new captures go to.
    pub fn captures_dir(&self) -> PathBuf {
        self.folder
            .clone()
            .unwrap_or_else(|| crate::app_paths::annotations_dir().unwrap_or_default())
    }

    /// Only discovery gets the old default as well. A custom data root (a
    /// fixture or a test build) must never enumerate the user's library.
    pub fn annotation_roots(&self) -> Vec<PathBuf> {
        let mut roots = vec![self.captures_dir()];
        if self.folder.is_none()
            && !cfg!(test)
            && !crate::app_paths::is_macos_test_build()
            && std::env::var_os("HEX_APPLICATION_SUPPORT_DIR").is_none()
        {
            roots.push(scrawl_capture::handoff::builtin_captures_dir());
        }
        roots
    }

    pub fn retention(&self) -> scrawl_capture::retention::Policy {
        scrawl_capture::retention::Policy {
            media_days: self.media_days,
            bundle_days: self.bundle_days,
        }
    }

    pub fn set_retention(&mut self, policy: scrawl_capture::retention::Policy) {
        self.media_days = policy.media_days;
        self.bundle_days = policy.bundle_days;
    }
}

/// What turns a capture's narration into words.
#[cfg(hex_capture)]
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CaptureTranscriber {
    /// The dictation model Hex already has loaded, with word times.
    #[default]
    Parakeet,
    /// Apple's speech recognizer, as Scrawl uses by default.
    Apple,
}

#[cfg(hex_capture)]
impl CaptureTranscriber {
    pub const ALL: [Self; 2] = [Self::Parakeet, Self::Apple];
}

/// The saved capture settings (`cfg(hex_capture)` builds).
#[cfg(hex_capture)]
/// Whether Annotate is currently enabled in the running app.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) fn capture_on_now() -> bool {
    super::CAPTURE_ON.load(std::sync::atomic::Ordering::Acquire)
}

pub fn capture_settings() -> CaptureSettings {
    CAPTURE_SETTINGS
        .get_or_init(Default::default)
        .read()
        .unwrap_or_else(|error| error.into_inner())
        .clone()
}

/// The capture shortcut's keycaps (`capture.hotkey`), without cloning the
/// capture settings.
#[cfg(hex_capture)]
pub fn capture_hotkey_keycaps() -> Vec<String> {
    CAPTURE_SETTINGS
        .get_or_init(Default::default)
        .read()
        .unwrap_or_else(|error| error.into_inner())
        .hotkey
        .keycaps()
}

/// Annotate is on (`capture.enabled`).
#[cfg(hex_capture)]
pub fn capture_on() -> bool {
    CAPTURE_ON.load(Ordering::Acquire)
}

/// Scrawl's own app is running, so it owns the capture shortcut and Hex
/// doesn't match it.
#[cfg(hex_capture)]
pub fn scrawl_app_running() -> bool {
    SCRAWL_APP_RUNNING.load(Ordering::Acquire)
}

#[cfg(hex_capture)]
pub fn set_scrawl_app_running(running: bool) {
    SCRAWL_APP_RUNNING.store(running, Ordering::Release);
}

#[cfg(all(test, hex_capture))]
#[test]
fn hex_annotation_location_respects_the_hex_data_root_and_an_explicit_folder() {
    let mut settings = CaptureSettings::default();
    let owned = crate::app_paths::annotations_dir().unwrap();
    assert_eq!(settings.captures_dir(), owned);
    assert_eq!(settings.annotation_roots(), [owned]); // no implicit legacy search in tests
    let chosen = std::env::temp_dir().join("chosen");
    settings.folder = Some(chosen.clone());
    assert_eq!(settings.captures_dir(), chosen);
    assert_eq!(settings.annotation_roots(), [chosen]);
}

#[cfg(all(test, hex_capture))]
#[test]
fn a_retired_capsule_flow_still_loads() {
    // The prototype flows were retired; an old settings file naming one
    // must load, with every other field kept.
    let settings: CaptureSettings =
        serde_json::from_str(r#"{"enabled":false,"capsule_flow":"notch"}"#).unwrap();
    assert!(!settings.enabled);
    assert_eq!(settings.hotkey, CaptureSettings::default().hotkey);
}

#[cfg(all(test, hex_capture))]
#[test]
fn effective_routing_prefers_hex_env_then_scrawl_env_then_hex_settings_then_legacy_file() {
    let dir = std::env::temp_dir().join(format!(
        "hex-legacy-agent-{}",
        scrawl_capture::pipeline::make_bundle_id()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let legacy = dir.join("config.json");
    std::fs::write(
        &legacy,
        r#"{"agentHost":"legacy-box","agentOpencode":"~/legacy/opencode"}"#,
    )
    .unwrap();

    // 1. Unset in Hex settings -> reads legacy ~/.config/scrawl/config.json silently.
    let empty = CaptureRouting::default();
    let resolved = empty.effective_config_with(Some(&legacy), |_| None);
    assert_eq!(resolved.agent_host(), Some("legacy-box"));
    assert_eq!(resolved.agent_opencode(), "~/legacy/opencode");

    // 2. Set in Hex settings -> ignores legacy ~/.config/scrawl/config.json completely.
    let mut hex_owned = CaptureRouting::default();
    hex_owned.update(|cfg| cfg.agent_host = Some("hex-settings-box".into()));
    let resolved = hex_owned.effective_config_with(Some(&legacy), |_| None);
    assert_eq!(resolved.agent_host(), Some("hex-settings-box"));
    assert_eq!(resolved.configured_agent_opencode(), None);
    assert_eq!(resolved.agent_opencode(), "opencode");

    // 3. SCRAWL_AGENT_* env vars silently override saved settings when HEX_AGENT_* are unset.
    let resolved = hex_owned.effective_config_with(Some(&legacy), |name| match name {
        "SCRAWL_AGENT_HOST" => Some("scrawl-env-box".into()),
        "SCRAWL_AGENT_OPENCODE" => Some("~/scrawl-env/opencode".into()),
        _ => None,
    });
    assert_eq!(resolved.agent_host(), Some("scrawl-env-box"));
    assert_eq!(resolved.agent_opencode(), "~/scrawl-env/opencode");

    // 4. HEX_AGENT_* env vars take highest precedence over SCRAWL_AGENT_* and saved settings.
    let resolved = hex_owned.effective_config_with(Some(&legacy), |name| match name {
        "HEX_AGENT_HOST" => Some("hex-env-box".into()),
        "SCRAWL_AGENT_HOST" => Some("scrawl-env-box".into()),
        "HEX_AGENT_OPENCODE" => Some("~/hex-env/opencode".into()),
        "SCRAWL_AGENT_OPENCODE" => Some("~/scrawl-env/opencode".into()),
        _ => None,
    });
    assert_eq!(resolved.agent_host(), Some("hex-env-box"));
    assert_eq!(resolved.agent_opencode(), "~/hex-env/opencode");

    std::fs::remove_dir_all(dir).unwrap();
}
