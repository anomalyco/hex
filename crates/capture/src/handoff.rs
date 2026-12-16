use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
use anyhow::bail;
use anyhow::{Context, Result, ensure};
use serde::Deserialize;

use crate::model::ScrawlBundle;

pub use scrawl_router::bundle::plain_path;
pub use scrawl_router::opencode::*;

/// Where captures go: `SCRAWL_CAPTURES_DIR`, else `"capturesDir"` in `EngineConfig`,
/// else `builtin_captures_dir`. Tests never see the config file.
pub fn default_captures_dir() -> PathBuf {
    if cfg!(test) {
        if let Some(dir) = std::env::var_os("SCRAWL_CAPTURES_DIR") {
            return PathBuf::from(dir);
        }
        return builtin_captures_dir();
    }
    config().resolved_captures_dir()
}

fn usable_captures_dir(dir: &Path) -> bool {
    let usable = fs::create_dir_all(dir).is_ok()
        && fs::metadata(dir).is_ok_and(|meta| meta.is_dir() && !meta.permissions().readonly());
    if !usable {
        log_config_once(format!(
            "config.json: \"capturesDir\" {} can't be used (missing or not writable); captures go to {}",
            dir.display(),
            builtin_captures_dir().display()
        ));
    }
    usable
}

pub fn configured_captures_dir(value: &str) -> Option<PathBuf> {
    let value = value.trim();
    if value.is_empty() {
        return None;
    }
    let path = match value.strip_prefix('~') {
        Some(rest) if rest.is_empty() || rest.starts_with(['/', '\\']) => {
            scrawl_router::user_dirs::home_dir()?.join(rest.trim_start_matches(['/', '\\']))
        }
        _ => PathBuf::from(value),
    };
    if path.is_absolute() {
        Some(path)
    } else {
        log_config_once(format!(
            "config.json: ignoring \"capturesDir\": {value} is not an absolute path"
        ));
        None
    }
}

pub fn builtin_captures_dir() -> PathBuf {
    if cfg!(any(target_os = "windows", target_os = "linux")) {
        scrawl_router::user_dirs::data_local_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("scrawl")
            .join("captures")
    } else {
        scrawl_router::user_dirs::home_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("Library/Application Support/scrawl/captures")
    }
}

/// Opens a file, folder or URL with its default app (Finder, Explorer, the browser).
pub fn open_path(target: &Path) -> Result<()> {
    #[cfg(target_os = "windows")]
    {
        crate::win::shell::open(target)
    }
    #[cfg(not(target_os = "windows"))]
    {
        let opener = if cfg!(target_os = "linux") {
            "xdg-open"
        } else {
            "/usr/bin/open"
        };
        let status = Command::new(opener).arg(target).status()?;
        ensure!(status.success(), "open {} failed", target.display());
        Ok(())
    }
}

pub fn resolve_bundle_dir(path_or_id: &Path) -> Result<PathBuf> {
    if path_or_id.is_absolute() {
        return scrawl_router::bundle::resolve_bundle_dir_in(None, path_or_id);
    }
    scrawl_router::bundle::resolve_bundle_dir_in(Some(&default_captures_dir()), path_or_id)
}

pub fn load_bundle(bundle_dir: &Path) -> Result<(PathBuf, ScrawlBundle)> {
    if bundle_dir.is_absolute() {
        return scrawl_router::bundle::load_bundle_in(None, bundle_dir);
    }
    scrawl_router::bundle::load_bundle_in(Some(&default_captures_dir()), bundle_dir)
}

pub fn newest_bundle(root: &Path) -> Result<PathBuf> {
    scrawl_router::bundle::newest_bundle(root)
}

pub trait Clipboard: Send + Sync {
    fn copy_bundle(&self, bundle_dir: &Path, bundle: &crate::model::ScrawlBundle) -> Result<()>;
    fn copy_text(&self, text: &str) -> Result<()>;
    fn paste_bundle(
        &self,
        bundle_dir: &Path,
        bundle: &crate::model::ScrawlBundle,
        terminal: bool,
    ) -> Result<()>;
}

#[derive(Clone, Copy, Debug, Default)]
pub struct SystemClipboard;

impl Clipboard for SystemClipboard {
    fn copy_bundle(&self, bundle_dir: &Path, bundle: &crate::model::ScrawlBundle) -> Result<()> {
        copy_loaded_bundle_to_clipboard(bundle_dir, bundle)
    }

    fn copy_text(&self, text: &str) -> Result<()> {
        copy_string_to_clipboard(text)
    }

    fn paste_bundle(
        &self,
        bundle_dir: &Path,
        bundle: &crate::model::ScrawlBundle,
        terminal: bool,
    ) -> Result<()> {
        paste_loaded_bundle_image_and_text(bundle_dir, bundle, terminal, &post_paste)
    }
}

#[cfg(target_os = "macos")]
pub fn copy_string_to_clipboard(content: &str) -> Result<()> {
    objc2::rc::autoreleasepool(|_| {
        use objc2_app_kit::{NSPasteboard, NSPasteboardTypeString};
        use objc2_foundation::{NSArray, NSString};

        let text = NSString::from_str(content);
        let pasteboard = NSPasteboard::generalPasteboard();
        unsafe {
            let types = NSArray::from_slice(&[NSPasteboardTypeString]);
            pasteboard.clearContents();
            pasteboard.declareTypes_owner(&types, None);
            ensure!(
                pasteboard.setString_forType(&text, NSPasteboardTypeString),
                "Could not copy text to clipboard"
            );
        }
        Ok(())
    })
}

#[cfg(target_os = "macos")]
pub fn copy_png_to_clipboard(png_bytes: &[u8]) -> Result<()> {
    objc2::rc::autoreleasepool(|_| {
        use objc2_app_kit::{NSPasteboard, NSPasteboardTypePNG};
        use objc2_foundation::{NSArray, NSData};

        let data = NSData::with_bytes(png_bytes);
        let pasteboard = NSPasteboard::generalPasteboard();
        unsafe {
            let types = NSArray::from_slice(&[NSPasteboardTypePNG]);
            pasteboard.clearContents();
            pasteboard.declareTypes_owner(&types, None);
            ensure!(
                pasteboard.setData_forType(Some(&data), NSPasteboardTypePNG),
                "Could not copy PNG image to clipboard"
            );
        }
        Ok(())
    })
}

#[cfg(target_os = "macos")]
pub fn copy_file_to_clipboard(path: &Path) -> Result<()> {
    objc2::rc::autoreleasepool(|_| {
        copy_file_to_pasteboard(&objc2_app_kit::NSPasteboard::generalPasteboard(), path)
    })
}

/// Write a file URL to the supplied pasteboard, replacing its contents.
#[cfg(target_os = "macos")]
pub fn copy_file_to_pasteboard(
    pasteboard: &objc2_app_kit::NSPasteboard,
    path: &Path,
) -> Result<()> {
    use objc2::runtime::ProtocolObject;
    use objc2_foundation::{NSArray, NSURL};

    let url = NSURL::from_file_path(path)
        .ok_or_else(|| anyhow::anyhow!("not a file path: {}", path.display()))?;
    pasteboard.clearContents();
    let objects = NSArray::from_retained_slice(&[ProtocolObject::from_retained(url)]);
    ensure!(
        pasteboard.writeObjects(&objects),
        "Could not put the file on the clipboard"
    );
    Ok(())
}

#[cfg(target_os = "windows")]
pub fn copy_string_to_clipboard(content: &str) -> Result<()> {
    crate::win::clipboard::set_text(content)
}

#[cfg(target_os = "windows")]
pub fn copy_png_to_clipboard(png_bytes: &[u8]) -> Result<()> {
    crate::win::clipboard::set_png(png_bytes)
}

#[cfg(any(target_os = "macos", target_os = "windows"))]
pub fn copy_bundle_to_clipboard(bundle_dir: &Path) -> Result<()> {
    let (directory, bundle) = load_bundle(bundle_dir)?;
    SystemClipboard.copy_bundle(&directory, &bundle)
}

#[cfg(any(target_os = "macos", target_os = "windows"))]
fn copy_loaded_bundle_to_clipboard(
    directory: &Path,
    bundle: &crate::model::ScrawlBundle,
) -> Result<()> {
    let summary = clipboard_summary(bundle, directory);
    #[cfg(target_os = "windows")]
    if experiment("clipboardImage")
        && !bundle.keyframes.is_empty()
        && let Ok(image) = crate::contact_sheet::read_png(&directory.join(&bundle.contact_sheet))
        && crate::win::clipboard::set_png_and_text(&image, Some(&summary)).is_ok()
    {
        return Ok(());
    }
    copy_string_to_clipboard(&summary)
}

#[cfg(any(target_os = "macos", target_os = "windows"))]
pub fn paste_bundle_image_and_text(bundle_dir: &Path) -> Result<()> {
    crate::capture::ensure_external_app_active();
    let (directory, bundle) = load_bundle(bundle_dir)?;
    SystemClipboard.paste_bundle(&directory, &bundle, crate::capture::is_frontmost_terminal())
}

#[cfg(any(target_os = "macos", target_os = "windows"))]
pub fn paste_bundle_with(bundle_dir: &Path, paste: &dyn Fn() -> Result<()>) -> Result<()> {
    crate::capture::ensure_external_app_active();
    let (directory, bundle) = load_bundle(bundle_dir)?;
    paste_loaded_bundle_image_and_text(
        &directory,
        &bundle,
        crate::capture::is_frontmost_terminal(),
        paste,
    )
}

#[cfg(any(target_os = "macos", target_os = "windows"))]
fn post_paste() -> Result<()> {
    crate::capture::post_synthetic_cmd_v();
    Ok(())
}

#[cfg(any(target_os = "macos", target_os = "windows"))]
fn paste_loaded_bundle_image_and_text(
    directory: &Path,
    bundle: &crate::model::ScrawlBundle,
    terminal: bool,
    paste: &dyn Fn() -> Result<()>,
) -> Result<()> {
    let sheet_path = directory.join(&bundle.contact_sheet);
    let summary = clipboard_summary(bundle, directory);
    if bundle.keyframes.is_empty() {
        crate::capture::wait_for_modifiers_released(350);
        copy_string_to_clipboard(&summary)?;
        std::thread::sleep(std::time::Duration::from_millis(20));
        return paste();
    }
    let image = crate::contact_sheet::read_png(&sheet_path)?;

    crate::capture::wait_for_modifiers_released(350);

    if terminal {
        copy_string_to_clipboard(&sheet_path.display().to_string())?;
    } else {
        copy_png_to_clipboard(&image)?;
    }
    std::thread::sleep(std::time::Duration::from_millis(20));
    paste()?;

    std::thread::sleep(std::time::Duration::from_millis(160));
    copy_string_to_clipboard(&summary)?;
    std::thread::sleep(std::time::Duration::from_millis(20));
    paste()
}

/// The summary a copy or paste hands over. When the host's OpenCode sees the folder at
/// another path (Windows: `/mnt/<drive>/…` for a service in WSL), the header keeps this
/// machine's path and the next line names the one an agent there can open.
#[cfg(any(target_os = "macos", target_os = "windows"))]
fn clipboard_summary(bundle: &crate::model::ScrawlBundle, directory: &Path) -> String {
    let summary = crate::sketch::summary_markdown(bundle, directory);
    let seen = crate::env::get()
        .opencode
        .as_ref()
        .and_then(|opencode| opencode.directory(directory));
    with_server_folder(&summary, directory, seen.as_deref())
}

/// `summary` with `Open the folder at <seen>.` after its header line, unless `seen` is
/// missing or the same path.
pub fn with_server_folder(summary: &str, directory: &Path, seen: Option<&str>) -> String {
    let Some(seen) = seen.filter(|seen| *seen != directory.display().to_string()) else {
        return summary.to_owned();
    };
    let (first, rest) = summary.split_once('\n').unwrap_or((summary, ""));
    format!("{first}\nOpen the folder at {seen}.\n{rest}")
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
pub fn copy_string_to_clipboard(_content: &str) -> Result<()> {
    bail!("Image and text clipboard handoff requires macOS or Windows")
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
pub fn copy_png_to_clipboard(_png_bytes: &[u8]) -> Result<()> {
    bail!("Image and text clipboard handoff requires macOS or Windows")
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
fn copy_loaded_bundle_to_clipboard(
    _directory: &Path,
    _bundle: &crate::model::ScrawlBundle,
) -> Result<()> {
    bail!("Image and text clipboard handoff requires macOS or Windows")
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
fn paste_loaded_bundle_image_and_text(
    _directory: &Path,
    _bundle: &crate::model::ScrawlBundle,
    _terminal: bool,
    _paste: &dyn Fn() -> Result<()>,
) -> Result<()> {
    bail!("Image and text paste handoff requires macOS or Windows")
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
fn post_paste() -> Result<()> {
    bail!("Image and text paste handoff requires macOS or Windows")
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
pub fn copy_bundle_to_clipboard(_bundle_dir: &Path) -> Result<()> {
    bail!("Image and text clipboard handoff requires macOS or Windows")
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
pub fn paste_bundle_image_and_text(_bundle_dir: &Path) -> Result<()> {
    bail!("Image and text paste handoff requires macOS or Windows")
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct EngineConfig {
    #[serde(default)]
    pub ingest_token: Option<String>,
    #[serde(default, alias = "tetherApps")]
    pub usb_apps: Vec<String>,
    /// `false` turns Screen-capture auto-crop off; an object overrides its settings.
    #[serde(default)]
    pub autocrop: Option<serde_json::Value>,
    #[serde(default)]
    pub auto_send: Option<bool>,
    #[serde(default)]
    pub transcriber: Option<String>,
    #[serde(default)]
    pub hex_model: Option<String>,
    #[serde(default)]
    pub hex_language: Option<String>,
    #[serde(default)]
    pub apple_locale: Option<String>,
    #[serde(default, deserialize_with = "lenient_experiments")]
    pub experiments: std::collections::BTreeMap<String, bool>,
    #[serde(default)]
    pub captures_dir: Option<String>,
    #[serde(skip)]
    candidate_budget_bytes: Option<usize>,
}

pub type Config = EngineConfig;

impl EngineConfig {
    pub fn experiment(&self, name: &str) -> bool {
        let overridden = EXPERIMENT_OVERRIDES
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .iter()
            .any(|n| n == name);
        if overridden {
            return true;
        }
        self.experiments.get(name).copied().unwrap_or(false)
    }

    pub fn auto_send(&self) -> bool {
        self.auto_send.unwrap_or(true)
    }

    pub fn hex_model(&self) -> Option<String> {
        self.hex_model
            .as_deref()
            .map(str::trim)
            .filter(|m| !m.is_empty())
            .map(str::to_owned)
    }

    pub fn resolved_captures_dir(&self) -> PathBuf {
        if let Some(dir) = std::env::var_os("SCRAWL_CAPTURES_DIR") {
            return PathBuf::from(dir);
        }
        self.captures_dir
            .as_deref()
            .and_then(configured_captures_dir)
            .filter(|dir| usable_captures_dir(dir))
            .unwrap_or_else(builtin_captures_dir)
    }

    pub fn with_candidate_budget_bytes(mut self, bytes: usize) -> Self {
        self.candidate_budget_bytes = Some(bytes);
        self
    }

    pub fn set_candidate_budget_bytes(&mut self, bytes: Option<usize>) {
        self.candidate_budget_bytes = bytes;
    }

    pub fn candidate_budget_bytes(&self) -> usize {
        self.candidate_budget_bytes
            .unwrap_or(crate::capture::CANDIDATE_BUDGET_BYTES)
            .max(16 << 20)
    }
}

fn lenient_experiments<'de, D>(
    deserializer: D,
) -> std::result::Result<std::collections::BTreeMap<String, bool>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    use serde_json::Value;
    let value = Value::deserialize(deserializer)?;
    let mut out = std::collections::BTreeMap::new();
    let Value::Object(map) = value else {
        if !value.is_null() {
            log_config_once(format!(
                "config.json: ignoring \"experiments\": {value} (expected an object)"
            ));
        }
        return Ok(out);
    };
    for (name, value) in map {
        let on = match &value {
            Value::Bool(b) => Some(*b),
            Value::Number(n) => n.as_f64().map(|n| n != 0.0),
            Value::String(s) => match s.trim().to_ascii_lowercase().as_str() {
                "true" | "yes" | "on" | "1" => Some(true),
                "false" | "no" | "off" | "0" | "" => Some(false),
                _ => None,
            },
            _ => None,
        };
        match on {
            Some(on) => {
                out.insert(name, on);
            }
            None => log_config_once(format!(
                "config.json: ignoring experiment \"{name}\": {value} (expected true or false)"
            )),
        }
    }
    Ok(out)
}

fn log_config_once(message: String) {
    static SEEN: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());
    let mut seen = SEEN
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if !seen.contains(&message) {
        crate::log::scrawl_log(&message);
        seen.push(message);
    }
}

pub const AGENT_CONTEXT: &str = "agentContext";

static EXPERIMENT_OVERRIDES: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());
static SCRAWL_HOST_DEFAULTS: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

pub fn enable_scrawl_host_defaults() {
    SCRAWL_HOST_DEFAULTS.store(true, std::sync::atomic::Ordering::Release);
    crate::log::enable_file_log();
}

pub fn scrawl_host_defaults_enabled() -> bool {
    SCRAWL_HOST_DEFAULTS.load(std::sync::atomic::Ordering::Acquire)
}

pub fn enable_experiment(name: &str) {
    EXPERIMENT_OVERRIDES
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .push(name.to_owned());
}

pub fn experiment(name: &str) -> bool {
    let overridden = EXPERIMENT_OVERRIDES
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .iter()
        .any(|n| n == name);
    if overridden || cfg!(test) {
        return overridden;
    }
    config().experiments.get(name).copied().unwrap_or(false)
}

pub fn default_config_path() -> PathBuf {
    std::env::var_os("SCRAWL_CONFIG")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            scrawl_router::user_dirs::home_dir()
                .unwrap_or_else(|| PathBuf::from("."))
                .join(".config/scrawl/config.json")
        })
}

pub fn parse_config_from<T: for<'de> Deserialize<'de> + Default>(path: &Path) -> T {
    fs::read(path)
        .ok()
        .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok())
        .map(parse_config_value)
        .unwrap_or_default()
}

pub fn parse_scrawl_config(raw: &str) -> EngineConfig {
    serde_json::from_str::<serde_json::Value>(raw)
        .ok()
        .map(parse_config_value::<EngineConfig>)
        .unwrap_or_default()
}

pub fn engine_config_from_scrawl(raw: &str) -> EngineConfig {
    parse_scrawl_config(raw)
}

pub fn legacy_agent_config_from(path: &Path) -> (Option<String>, Option<String>) {
    let Ok(raw) = fs::read_to_string(path) else {
        return (None, None);
    };
    let parsed = scrawl_router::parse_scrawl_config(&raw);
    (parsed.agent_host, parsed.agent_opencode)
}

pub fn load_config_from(path: &Path) -> EngineConfig {
    parse_config_from(path)
}

pub fn engine_config() -> EngineConfig {
    if let Some(cfg) = scoped_engine_config() {
        return cfg;
    }
    if scrawl_host_defaults_enabled() {
        load_config_from(&default_config_path())
    } else {
        EngineConfig::default()
    }
}

fn parse_config_value<T: for<'de> Deserialize<'de> + Default>(value: serde_json::Value) -> T {
    let serde_json::Value::Object(map) = value else {
        return T::default();
    };
    if let Ok(config) = serde_json::from_value(serde_json::Value::Object(map.clone())) {
        return config;
    }
    let mut kept = serde_json::Map::new();
    for (key, value) in map {
        kept.insert(key.clone(), value.clone());
        if let Err(error) = serde_json::from_value::<T>(serde_json::Value::Object(kept.clone())) {
            kept.remove(&key);
            log_config_once(format!("config.json: ignoring \"{key}\": {error}"));
        }
    }
    serde_json::from_value(serde_json::Value::Object(kept)).unwrap_or_default()
}

thread_local! {
    static SCOPED_ENGINE_CONFIG: std::cell::RefCell<Option<EngineConfig>> =
        const { std::cell::RefCell::new(None) };
}

pub fn scoped_engine_config() -> Option<EngineConfig> {
    SCOPED_ENGINE_CONFIG.with(|slot| slot.borrow().clone())
}

pub fn with_scoped_engine_config<R>(config: &EngineConfig, f: impl FnOnce() -> R) -> R {
    struct Guard(Option<EngineConfig>);
    impl Drop for Guard {
        fn drop(&mut self) {
            SCOPED_ENGINE_CONFIG.with(|slot| *slot.borrow_mut() = self.0.take());
        }
    }
    let prev = SCOPED_ENGINE_CONFIG.with(|slot| slot.borrow_mut().replace(config.clone()));
    let _guard = Guard(prev);
    f()
}

fn config() -> EngineConfig {
    engine_config()
}

pub fn apple_locale() -> Option<String> {
    apple_locale_from(&config())
}

pub fn apple_locale_from(config: &EngineConfig) -> Option<String> {
    config
        .apple_locale
        .as_deref()
        .and_then(crate::speech_model::locale_id)
}

pub fn extract_frames_range(
    bundle_dir: &Path,
    from_ms: u64,
    to_ms: u64,
    fps: u32,
) -> Result<Vec<PathBuf>> {
    ensure!(from_ms <= to_ms, "Frame range ends before it starts");
    ensure!(fps > 0 && fps <= 240, "FPS must be between 1 and 240");
    let directory = resolve_bundle_dir(bundle_dir)?;
    let loaded = load_bundle(&directory).ok().map(|(_, bundle)| bundle);
    let offset_ms = loaded.as_ref().map_or(0, |b| b.video_offset_ms);
    let video = loaded
        .and_then(|bundle| bundle.video)
        .map_or_else(|| directory.join("recording.mp4"), |v| directory.join(v));
    if video.is_file() && from_ms < to_ms {
        let output_dir = directory
            .join("zoom")
            .join(format!("range-{from_ms}-{to_ms}"));
        if let Some(ffmpeg) = on_path("ffmpeg") {
            // Requests use the capture clock; the movie may start later.
            // A plain `-ss` drops the frame already on screen at `movie_from`, and `fps`'s
            // default rounding picks later frames. Seeking to the keyframe before keeps that
            // frame (at a negative time), and a grid starting at 0 that rounds up emits the
            // frame covering each sample time.
            let movie_from = from_ms.saturating_sub(offset_ms);
            let movie_to = to_ms.saturating_sub(offset_ms);
            if movie_to <= movie_from {
                return existing_keyframes(&directory, from_ms, to_ms, fps);
            }
            fs::create_dir_all(&output_dir)?;
            for entry in fs::read_dir(&output_dir)? {
                let entry = entry?;
                if generated_frame(&entry.path()) {
                    fs::remove_file(entry.path())?;
                }
            }
            let mut ffmpeg_cmd = Command::new(ffmpeg);
            #[cfg(windows)]
            {
                use std::os::windows::process::CommandExt;
                ffmpeg_cmd.creation_flags(0x0800_0000);
            }
            let output = ffmpeg_cmd
                .args([
                    "-hide_banner",
                    "-loglevel",
                    "error",
                    "-nostdin",
                    "-y",
                    "-noaccurate_seek",
                    "-ss",
                ])
                .arg(format!("{:.3}", movie_from as f64 / 1_000.0))
                .args(["-threads", "1", "-filter_threads", "1"])
                .arg("-i")
                .arg(&video)
                .arg("-t")
                .arg(format!("{:.3}", (movie_to - movie_from) as f64 / 1_000.0))
                .arg("-vf")
                .arg(format!("fps={fps}:start_time=0:round=up"))
                .args(["-threads", "1"])
                .arg(output_dir.join("frame-%03d.png"))
                .output()
                .context("Could not start ffmpeg")?;
            ensure!(
                output.status.success(),
                "ffmpeg extraction failed: {}",
                String::from_utf8_lossy(&output.stderr).trim()
            );
            let mut frames = Vec::new();
            for entry in fs::read_dir(&output_dir)? {
                let path = entry?.path();
                if generated_frame(&path) {
                    frames.push(path);
                }
            }
            frames.sort();
            return Ok(frames);
        }

        let step_ms = (1_000 / u64::from(fps)).max(1);
        let times: Vec<u64> = (from_ms..=to_ms).step_by(step_ms as usize).collect();
        if !times.is_empty()
            && let Ok(decoded) = crate::pipeline::movie_frames_at(&video, &times, offset_ms, 0)
            && !decoded.is_empty()
        {
            fs::create_dir_all(&output_dir)?;
            for entry in fs::read_dir(&output_dir)? {
                let entry = entry?;
                if generated_frame(&entry.path()) {
                    fs::remove_file(entry.path())?;
                }
            }
            return write_extracted_frames(&decoded, &output_dir);
        }
    }
    existing_keyframes(&directory, from_ms, to_ms, fps)
}

const MAX_BURST_ENCODE_WORKERS: usize = 8;

fn write_extracted_frames(
    decoded: &[crate::model::RgbaFrame],
    output_dir: &Path,
) -> Result<Vec<PathBuf>> {
    if decoded.is_empty() {
        return Ok(Vec::new());
    }
    let paths: Vec<PathBuf> = (0..decoded.len())
        .map(|idx| output_dir.join(format!("frame-{:03}.png", idx + 1)))
        .collect();
    if decoded.len() == 1 {
        crate::render::save_png(&decoded[0], &paths[0])?;
        return Ok(paths);
    }
    let workers = std::thread::available_parallelism()
        .map_or(4, std::num::NonZeroUsize::get)
        .clamp(1, MAX_BURST_ENCODE_WORKERS)
        .min(decoded.len());
    let next = std::sync::atomic::AtomicUsize::new(0);
    let failed = std::sync::atomic::AtomicBool::new(false);
    let errors = std::sync::Mutex::new(Vec::<(usize, anyhow::Error)>::new());
    std::thread::scope(|scope| -> Result<()> {
        let handles: Vec<_> = (0..workers)
            .map(|_| {
                scope.spawn(|| {
                    while !failed.load(std::sync::atomic::Ordering::Relaxed) {
                        let idx = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        let Some(frame) = decoded.get(idx) else {
                            break;
                        };
                        if let Err(err) = crate::render::save_png(frame, &paths[idx]) {
                            failed.store(true, std::sync::atomic::Ordering::Relaxed);
                            errors
                                .lock()
                                .unwrap_or_else(std::sync::PoisonError::into_inner)
                                .push((idx, err));
                            break;
                        }
                    }
                })
            })
            .collect();
        for handle in handles {
            handle
                .join()
                .map_err(|_| anyhow::anyhow!("PNG encoding worker panicked"))?;
        }
        Ok(())
    })?;
    let mut errs = errors
        .into_inner()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    errs.sort_by_key(|(idx, _)| *idx);
    if let Some((_, err)) = errs.into_iter().next() {
        return Err(err);
    }
    Ok(paths)
}

fn generated_frame(path: &Path) -> bool {
    path.is_file()
        && path.extension().is_some_and(|ext| ext == "png")
        && path
            .file_stem()
            .and_then(|name| name.to_str())
            .and_then(|name| name.strip_prefix("frame-"))
            .is_some_and(|digits| {
                !digits.is_empty() && digits.bytes().all(|byte| byte.is_ascii_digit())
            })
}

fn existing_keyframes(
    directory: &Path,
    from_ms: u64,
    to_ms: u64,
    fps: u32,
) -> Result<Vec<PathBuf>> {
    let (_, bundle) = load_bundle(directory)?;
    let margin = 1_000_u64.div_ceil(u64::from(fps)) / 2;
    let mut frames = Vec::new();
    for frame in bundle.keyframes {
        if frame.t < from_ms.saturating_sub(margin) || frame.t > to_ms.saturating_add(margin) {
            continue;
        }
        let relative = Path::new(&frame.file);
        ensure!(
            !relative.is_absolute()
                && relative.components().all(|part| matches!(
                    part,
                    std::path::Component::Normal(_) | std::path::Component::CurDir
                )),
            "Invalid keyframe path"
        );
        let path = directory.join(relative);
        if generated_frame(&path) {
            let canonical = plain_path(path.canonicalize()?);
            ensure!(
                canonical.starts_with(directory.join("frames")),
                "Keyframe is outside bundle frames directory"
            );
            frames.push((frame.t, canonical));
        }
    }
    frames.sort_unstable();
    frames.dedup_by(|a, b| a.1 == b.1);
    Ok(frames.into_iter().map(|(_, path)| path).collect())
}

#[cfg(test)]
mod tests {
    use scrawl_router::bundle::newest_bundle;

    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    #[test]
    fn copied_summary_names_the_folder_the_server_sees() {
        let directory = Path::new("/captures/a.hexannotation");
        let summary = "[hex-annotate 0:09 · App · /captures/a.hexannotation]\n- #1 “hi”\n";
        assert_eq!(
            with_server_folder(summary, directory, Some("/mnt/c/captures/a.hexannotation")),
            "[hex-annotate 0:09 · App · /captures/a.hexannotation]\n\
             Open the folder at /mnt/c/captures/a.hexannotation.\n- #1 “hi”\n"
        );
        assert_eq!(with_server_folder(summary, directory, None), summary);
        assert_eq!(
            with_server_folder(summary, directory, Some("/captures/a.hexannotation")),
            summary
        );
    }

    struct Fixture(PathBuf);
    impl Fixture {
        fn new() -> Self {
            static COUNTER: AtomicU64 = AtomicU64::new(0);
            let path = std::env::temp_dir().join(format!(
                "scrawl-handoff-{}-{}-{}",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_nanos(),
                COUNTER.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir_all(&path).unwrap();
            Self(path)
        }

        fn bundle(&self, name: &str, created: u64) -> PathBuf {
            let path = self.0.join(format!("{name}.scrawl"));
            fs::create_dir_all(path.join("frames")).unwrap();
            let keyframes: Vec<_> = [0, 1_900, 2_500, 4_000, 5_100, 6_000]
                .into_iter()
                .enumerate()
                .map(|(index, t)| {
                    let file = format!("frames/frame-{index:03}.png");
                    fs::write(path.join(&file), b"fixture").unwrap();
                    serde_json::json!({"index": index, "t": t, "reason": "initial", "file": file, "event": ""})
                })
                .collect();
            let bundle = serde_json::json!({
                "version": 1, "id": name, "createdAtMs": created, "durationMs": 7_000,
                "target": {"mode": "display", "displayId": 1,
                    "frame": {"x": 0.0, "y": 0.0, "width": 100.0, "height": 100.0, "scale": 1.0}},
                "transcript": {"source": "none", "text": "", "segments": []},
                "strokes": [], "marks": [], "events": [], "keyframes": keyframes,
                "contactSheet": "contact-sheet.png"
            });
            fs::write(
                path.join("scrawl.json"),
                serde_json::to_vec(&bundle).unwrap(),
            )
            .unwrap();
            path
        }
    }
    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn resolves_directory_manifest_and_newest_capture() {
        let fixture = Fixture::new();
        let older = fixture.bundle("old", 100);
        let newer = fixture.bundle("new", 200);
        assert_eq!(
            resolve_bundle_dir(&older).unwrap(),
            plain_path(older.canonicalize().unwrap())
        );
        assert_eq!(
            resolve_bundle_dir(&older.join("scrawl.json")).unwrap(),
            plain_path(older.canonicalize().unwrap())
        );
        assert_eq!(
            newest_bundle(&fixture.0).unwrap(),
            plain_path(newer.canonicalize().unwrap())
        );
        assert!(resolve_bundle_dir(&fixture.0).is_err());
        assert!(resolve_bundle_dir(&fixture.0.join("missing.scrawl")).is_err());
    }

    #[test]
    fn loads_manifest_and_reports_invalid_json() {
        let fixture = Fixture::new();
        let path = fixture.bundle("example", 123);
        let (resolved, bundle) = load_bundle(&path.join("scrawl.json")).unwrap();
        assert_eq!(resolved, plain_path(path.canonicalize().unwrap()));
        assert_eq!(bundle.id, "example");
        assert_eq!(bundle.created_at_ms, 123);
        fs::write(path.join("scrawl.json"), b"not json").unwrap();
        assert!(load_bundle(&path).is_err());
    }

    #[test]
    fn frame_fallback_uses_manifest_times_not_file_indices() {
        let fixture = Fixture::new();
        let path = fixture.bundle("example", 123);
        let frames = extract_frames_range(&path, 2_000, 5_000, 4).unwrap();
        let names: Vec<_> = frames
            .iter()
            .map(|frame| frame.file_name().unwrap().to_str().unwrap())
            .collect();
        assert_eq!(
            names,
            vec![
                "frame-001.png",
                "frame-002.png",
                "frame-003.png",
                "frame-004.png"
            ]
        );
        assert!(
            extract_frames_range(&path, 10_000, 11_000, 4)
                .unwrap()
                .is_empty()
        );
        assert!(extract_frames_range(&path, 5_000, 2_000, 4).is_err());
        assert!(extract_frames_range(&path, 0, 2_000, 0).is_err());
    }

    #[test]
    fn ffmpeg_frames_seek_from_the_movie_start() {
        if on_path("ffmpeg").is_none() {
            return;
        }
        let fixture = Fixture::new();
        let (_, mut bundle) = load_bundle(&fixture.bundle("late", 1)).unwrap();
        let dir = fixture.0.join("late.hexannotation");
        fs::create_dir(&dir).unwrap();
        let movie = include_bytes!("../../../tests/fixtures/media/rgbw.mp4");
        fs::write(dir.join("recording.mp4"), movie).unwrap();
        bundle.video = Some("recording.mp4".into());
        bundle.video_offset_ms = 500;
        bundle.duration_ms = 1_500;
        bundle.keyframes.clear();
        scrawl_router::bundle::publish(&dir, &bundle).unwrap();

        // rgbw.mp4 shows red, green, blue, white for 250 ms each.
        let colors = |from, to| {
            extract_frames_range(&dir, from, to, 4)
                .unwrap()
                .iter()
                .map(|path| {
                    let png = fs::read(path).unwrap();
                    let frame = crate::render::decode_png(std::io::Cursor::new(png)).unwrap();
                    [0usize, 1, 2].map(|channel| frame.rgba[channel] > 128)
                })
                .collect::<Vec<_>>()
        };
        let red = [true, false, false];
        let green = [false, true, false];
        let blue = [false, false, true];
        let white = [true, true, true];
        assert_eq!(colors(500, 1_000), [red, green]);
        assert_eq!(colors(1_000, 1_500), [blue, white]);
        assert_eq!(colors(250, 750), [red]);
        assert!(colors(0, 500).is_empty());
        // The frame on screen at the start of a range is kept, even mid-frame.
        assert_eq!(colors(625, 1_375), [red, green, blue]);
        assert_eq!(colors(1_300, 1_500), [white]);
    }

    #[test]
    fn parse_scrawl_config_parses_engine_settings_purely() {
        let raw = r#"{
            "transcriber": "hex",
            "hexModel": "parakeet-tdt-0.6b-v3",
            "capturesDir": "~/Captures",
            "experiments": {"agentContext": true}
        }"#;
        let engine = parse_scrawl_config(raw);
        assert_eq!(engine.transcriber.as_deref(), Some("hex"));
        assert_eq!(engine.hex_model().as_deref(), Some("parakeet-tdt-0.6b-v3"));
        assert!(engine.experiment(AGENT_CONTEXT));
    }

    #[test]
    fn one_bad_setting_never_resets_the_others() {
        let fixture = Fixture::new();
        let path = fixture.0.join("config.json");
        fs::write(
            &path,
            r#"{"agentHost": "studio", "autoSend": "maybe", "usbApps": "not-a-list", "transcriber": "hex", "unknown": {"x": 1}}"#,
        )
        .unwrap();
        let cfg = load_config_from(&path);
        assert_eq!(cfg.transcriber.as_deref(), Some("hex"));
        assert_eq!(cfg.auto_send, None);
        assert!(cfg.usb_apps.is_empty());
    }

    #[test]
    fn write_extracted_frames_matches_serial_order_and_bytes() {
        let fixture = Fixture::new();
        let out_dir = fixture.0.join("burst");
        fs::create_dir_all(&out_dir).unwrap();
        assert!(write_extracted_frames(&[], &out_dir).unwrap().is_empty());

        // Use more frames than MAX_BURST_ENCODE_WORKERS to exercise dynamic work sharing.
        let frames: Vec<_> = (0..12_u8)
            .map(|i| {
                let pixels: Vec<u8> = (0..(16 * 12 * 4))
                    .map(|p| i.wrapping_mul(19).wrapping_add((p % 251) as u8))
                    .collect();
                crate::model::RgbaFrame::new(u64::from(i) * 100, 16, 12, pixels)
            })
            .collect();
        let single = write_extracted_frames(&frames[..1], &out_dir).unwrap();
        assert_eq!(single, vec![out_dir.join("frame-001.png")]);
        assert_eq!(
            fs::read(&single[0]).unwrap(),
            crate::render::encode_png(&frames[0]).unwrap()
        );

        let written = write_extracted_frames(&frames, &out_dir).unwrap();
        assert_eq!(written.len(), frames.len());
        for (idx, (path, frame)) in written.iter().zip(&frames).enumerate() {
            assert_eq!(path, &out_dir.join(format!("frame-{:03}.png", idx + 1)));
            assert_eq!(
                fs::read(path).unwrap(),
                crate::render::encode_png(frame).unwrap()
            );
        }
    }

    #[test]
    fn write_extracted_frames_propagates_encode_errors() {
        let fixture = Fixture::new();
        let out_dir = fixture.0.join("burst-err");
        fs::create_dir_all(&out_dir).unwrap();
        let valid = crate::model::RgbaFrame::new(0, 4, 4, vec![42; 4 * 4 * 4]);
        let invalid = crate::model::RgbaFrame {
            t_ms: 100,
            width: 4,
            height: 4,
            rgba: std::sync::Arc::new(vec![1, 2, 3]),
            badge_top_right: false,
            mark_badges: Vec::new(),
        };
        let err = write_extracted_frames(&[valid.clone(), invalid, valid], &out_dir)
            .expect_err("truncated RGBA buffer must fail");
        assert!(
            err.to_string().contains("Invalid RGBA buffer length"),
            "{err:#}"
        );
    }
}
