//! Owner-only secrets for Remote Dictation's Custom API and Remote OpenCode backends.
//!
//! The API key, custom headers, and remote password live beside the Console session, in
//! `support_dir()/remote-secrets.json`, never in AppSettings. Like the Console
//! session, this file is atomic, owner-only, refuses a final symbolic link,
//! and preserves malformed bytes instead of locking the client out.

use std::collections::BTreeMap;
use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// Custom API credentials plus the Remote OpenCode password. No Debug
/// implementation: header values and keys must not accidentally enter logs.
#[derive(Clone, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct CustomSecrets {
    pub api_key: String,
    pub headers: BTreeMap<String, String>,
    /// Password for a user-supplied remote OpenCode server.
    pub opencode_remote_password: String,
    /// Per-provider API keys keyed by non-secret provider ID ("custom"/"" uses api_key).
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    provider_api_keys: BTreeMap<String, String>,
    /// Per-provider custom headers keyed by non-secret provider ID.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    provider_headers: BTreeMap<String, BTreeMap<String, String>>,
    /// Unknown fields from newer builds, preserved verbatim across saves.
    #[serde(flatten)]
    extra: BTreeMap<String, serde_json::Value>,
}

impl CustomSecrets {
    /// Resolves the secret pair for `provider_id`. Manual slots ("" and
    /// "custom") use the legacy `api_key`/`headers` pair; a named provider uses
    /// only its own stored slot so keys never leak between providers.
    pub fn for_provider(&self, provider_id: &str) -> CustomSecrets {
        let (api_key, headers) = if provider_id.is_empty() || provider_id == "custom" {
            (self.api_key.clone(), self.headers.clone())
        } else {
            (
                self.provider_api_keys
                    .get(provider_id)
                    .cloned()
                    .unwrap_or_default(),
                self.provider_headers
                    .get(provider_id)
                    .cloned()
                    .unwrap_or_default(),
            )
        };
        CustomSecrets {
            api_key,
            headers,
            ..CustomSecrets::default()
        }
    }

    pub fn set_provider(
        &mut self,
        provider_id: &str,
        api_key: String,
        headers: BTreeMap<String, String>,
    ) {
        if provider_id.is_empty() || provider_id == "custom" {
            self.api_key = api_key;
            self.headers = headers;
            return;
        }
        if api_key.is_empty() {
            self.provider_api_keys.remove(provider_id);
        } else {
            self.provider_api_keys
                .insert(provider_id.to_owned(), api_key);
        }
        if headers.is_empty() {
            self.provider_headers.remove(provider_id);
        } else {
            self.provider_headers
                .insert(provider_id.to_owned(), headers);
        }
    }
}

static SECRETS_UPDATE: Mutex<()> = Mutex::new(());

#[derive(Clone)]
struct CustomSecretStore {
    path: PathBuf,
}

impl CustomSecretStore {
    fn new() -> Result<Self, String> {
        Ok(Self {
            path: crate::app_paths::support_dir()
                .map_err(|error| format!("Custom API secrets directory is unavailable: {error}"))?
                .join("remote-secrets.json"),
        })
    }

    #[cfg(test)]
    fn with_path(path: PathBuf) -> Self {
        Self { path }
    }

    fn load(&self) -> Result<CustomSecrets, String> {
        self.refuse_symlink()?;
        let bytes = match fs::read(&self.path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Ok(CustomSecrets::default());
            }
            Err(error) => return Err(format!("could not read the Custom API secrets: {error}")),
        };
        tighten_private(&self.path)?;
        match serde_json::from_slice(&bytes) {
            Ok(secrets) => Ok(secrets),
            Err(error) => {
                // A malformed file must not break dictation or the settings UI.
                // Its exact bytes are kept beside it and this launch starts with
                // empty secrets; read, symlink, and permission failures above
                // still fail the load.
                self.preserve_unreadable(&bytes)?;
                tracing::warn!(
                    %error,
                    "the Custom API secrets are invalid; they were preserved and ignored"
                );
                Ok(CustomSecrets::default())
            }
        }
    }

    fn save(&self, secrets: &CustomSecrets) -> Result<(), String> {
        self.refuse_symlink()?;
        let parent = self
            .path
            .parent()
            .ok_or_else(|| "Custom API secrets path has no parent".to_string())?;
        crate::app_paths::create_private_dir(parent).map_err(|error| {
            format!("could not create the Custom API secrets directory: {error}")
        })?;
        let mut bytes = serde_json::to_vec(secrets)
            .map_err(|error| format!("could not encode the Custom API secrets: {error}"))?;
        bytes.push(10);
        crate::durable::write_private(&self.path, &bytes)
            .map_err(|error| format!("could not save the Custom API secrets: {error}"))?;
        tighten_private(&self.path)?;
        Ok(())
    }

    /// Serialized load-modify-save under a process-wide lock so two tabs or
    /// workers never overwrite each other's secret fields.
    fn update(&self, update: impl FnOnce(&mut CustomSecrets)) -> Result<CustomSecrets, String> {
        let _guard = SECRETS_UPDATE
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let mut secrets = self.load()?;
        update(&mut secrets);
        self.save(&secrets)?;
        Ok(secrets)
    }

    /// Custom API secrets never follow a final symbolic link: saving must not
    /// replace its target with credentials.
    fn refuse_symlink(&self) -> Result<(), String> {
        match fs::symlink_metadata(&self.path) {
            Ok(metadata) if metadata.file_type().is_symlink() => {
                Err("the Custom API secrets must not be a symbolic link".into())
            }
            Ok(_) => Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(format!("could not inspect the Custom API secrets: {error}")),
        }
    }

    fn preserve_unreadable(&self, bytes: &[u8]) -> Result<(), String> {
        let backup = unreadable_path(&self.path, bytes);
        match fs::symlink_metadata(&backup) {
            Ok(metadata) if metadata.file_type().is_symlink() => {
                return Err("the preserved Custom API secrets must not be a symbolic link".into());
            }
            Ok(metadata) => {
                if !metadata.is_file() || fs::read(&backup).ok().as_deref() != Some(bytes) {
                    return Err(format!(
                        "the preserved Custom API secrets already hold other bytes: {}",
                        backup.display()
                    ));
                }
                return tighten_private(&backup);
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => {
                return Err(format!(
                    "could not inspect the preserved Custom API secrets: {error}"
                ));
            }
        }
        let mut options = fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options.open(&backup).map_err(|error| {
            format!("could not preserve the unreadable Custom API secrets: {error}")
        })?;
        file.write_all(bytes)
            .and_then(|()| file.sync_all())
            .map_err(|error| {
                format!("could not preserve the unreadable Custom API secrets: {error}")
            })?;
        tighten_private(&backup)?;
        crate::durable::sync_directory(self.path.parent().unwrap_or(Path::new("."))).map_err(
            |error| {
                format!("could not finish preserving the unreadable Custom API secrets: {error}")
            },
        )?;
        Ok(())
    }
}

fn unreadable_path(path: &Path, data: &[u8]) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    let digest: String = Sha256::digest(data)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    name.push(format!(".unreadable-{digest}"));
    path.with_file_name(name)
}

#[cfg(unix)]
fn tighten_private(path: &Path) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path, fs::Permissions::from_mode(0o600))
        .map_err(|error| format!("could not make the Custom API secrets owner-only: {error}"))
}

#[cfg(not(unix))]
fn tighten_private(_path: &Path) -> Result<(), String> {
    // Windows inherits the per-user Application Support ACL, as Hex's other
    // private stores do.
    Ok(())
}

/// Loads the shared Custom API secrets from the default support directory.
pub fn shared_secrets() -> Result<CustomSecrets, String> {
    CustomSecretStore::new()?.load()
}

/// Serialized load-modify-save on the shared `remote-secrets.json` so two
/// callers changing one slot (such as Remote OpenCode's password or one
/// provider's key) never overwrite each other's secret fields.
pub fn update_shared_secrets(
    update: impl FnOnce(&mut CustomSecrets),
) -> Result<CustomSecrets, String> {
    CustomSecretStore::new()?.update(update)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn assert_secrets_eq(left: &CustomSecrets, right: &CustomSecrets) {
        assert_eq!(left.api_key, right.api_key);
        assert_eq!(left.headers, right.headers);
        assert_eq!(
            left.opencode_remote_password,
            right.opencode_remote_password
        );
        assert_eq!(left.provider_api_keys, right.provider_api_keys);
        assert_eq!(left.provider_headers, right.provider_headers);
        assert_eq!(left.extra, right.extra);
    }

    fn temp_dir(tag: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!(
            "hex-remote-secrets-{tag}-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&root).unwrap();
        root
    }

    #[test]
    fn roundtrip_preserves_key_and_headers() {
        let root = temp_dir("roundtrip");
        let store = CustomSecretStore::with_path(root.join("remote-secrets.json"));
        let secrets = CustomSecrets {
            api_key: "sk-custom".into(),
            headers: BTreeMap::from([("x-team".into(), "one".into())]),
            opencode_remote_password: "oc-remote-secret".into(),
            ..Default::default()
        };
        store.save(&secrets).unwrap();
        assert_secrets_eq(&store.load().unwrap(), &secrets);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(root.join("remote-secrets.json"))
                .unwrap()
                .permissions()
                .mode()
                & 0o777;
            assert_eq!(mode, 0o600);
        }
        fs::remove_dir_all(root).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn symlink_is_refused() {
        let root = temp_dir("symlink");
        let target = root.join("target.json");
        fs::write(&target, b"{\"api_key\":\"keep\"}").unwrap();
        let link = root.join("remote-secrets.json");
        std::os::unix::fs::symlink(&target, &link).unwrap();
        let store = CustomSecretStore::with_path(link);
        assert!(store.load().is_err());
        assert!(store.save(&CustomSecrets::default()).is_err());
        assert_eq!(fs::read(&target).unwrap(), b"{\"api_key\":\"keep\"}");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn invalid_json_is_backed_up_then_defaulted() {
        let root = temp_dir("invalid");
        let path = root.join("remote-secrets.json");
        fs::write(&path, b"{not json").unwrap();
        let store = CustomSecretStore::with_path(path.clone());
        assert_secrets_eq(&store.load().unwrap(), &CustomSecrets::default());
        let backup = unreadable_path(&path, b"{not json");
        assert_eq!(fs::read(&backup).unwrap(), b"{not json");
        assert!(path.exists());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn per_provider_isolation_and_manual_fallback() {
        let mut secrets = CustomSecrets {
            api_key: "manual-key".into(),
            headers: BTreeMap::from([("x-manual".into(), "one".into())]),
            ..Default::default()
        };
        secrets.set_provider(
            "openai",
            "sk-openai".into(),
            BTreeMap::from([("x-openai".into(), "two".into())]),
        );
        secrets.set_provider("groq", "gsk-groq".into(), BTreeMap::new());

        let openai = secrets.for_provider("openai");
        assert_eq!(openai.api_key, "sk-openai");
        assert_eq!(
            openai.headers.get("x-openai").map(String::as_str),
            Some("two")
        );
        assert!(!openai.headers.contains_key("x-manual"));

        let groq = secrets.for_provider("groq");
        assert_eq!(groq.api_key, "gsk-groq");
        assert!(groq.headers.is_empty(), "manual headers never leak to groq");

        // Named provider without a saved slot never falls back to legacy key.
        let missing = secrets.for_provider("mistral");
        assert!(missing.api_key.is_empty());
        assert!(missing.headers.is_empty());

        for manual in ["", "custom"] {
            let resolved = secrets.for_provider(manual);
            assert_eq!(resolved.api_key, "manual-key");
            assert_eq!(
                resolved.headers.get("x-manual").map(String::as_str),
                Some("one")
            );
        }

        // Empty entries prune maps so JSON stays tidy.
        secrets.set_provider("groq", String::new(), BTreeMap::new());
        assert!(!secrets.provider_api_keys.contains_key("groq"));
        assert!(!secrets.provider_headers.contains_key("groq"));
        assert!(secrets.provider_api_keys.contains_key("openai"));

        // Manual set_provider writes the legacy slot without touching map.
        secrets.set_provider("custom", "manual-2".into(), BTreeMap::new());
        assert_eq!(secrets.api_key, "manual-2");
        assert!(!secrets.provider_api_keys.contains_key("custom"));
    }

    #[test]
    fn serialized_update_preserves_unknown_keys_and_sibling_slots() {
        let root = temp_dir("update-merge");
        let store = CustomSecretStore::with_path(root.join("remote-secrets.json"));
        fs::write(
            root.join("remote-secrets.json"),
            br#"{"api_key":"legacy-key","opencode_remote_password":"old-pw","future_map":{"a":1},"future_bool":true}"#,
        )
        .unwrap();

        let second_handle = CustomSecretStore::with_path(root.join("remote-secrets.json"));
        store
            .update(|s| s.set_provider("openai", "sk-oai".into(), BTreeMap::new()))
            .unwrap();
        second_handle
            .update(|s| s.opencode_remote_password = "new-pw".into())
            .unwrap();
        let updated = store
            .update(|s| s.set_provider("groq", "gsk-groq".into(), BTreeMap::new()))
            .unwrap();

        assert_secrets_eq(&updated, &store.load().unwrap());
        assert_eq!(updated.api_key, "legacy-key");
        assert_eq!(updated.opencode_remote_password, "new-pw");
        assert_eq!(
            updated.provider_api_keys.get("openai").map(String::as_str),
            Some("sk-oai")
        );
        assert_eq!(
            updated.provider_api_keys.get("groq").map(String::as_str),
            Some("gsk-groq")
        );
        assert_eq!(
            updated.extra.get("future_bool"),
            Some(&serde_json::Value::Bool(true))
        );

        let on_disk: serde_json::Value =
            serde_json::from_slice(&fs::read(root.join("remote-secrets.json")).unwrap()).unwrap();
        assert_eq!(on_disk["future_map"]["a"], serde_json::json!(1));
        assert_eq!(on_disk["future_bool"], serde_json::Value::Bool(true));
        assert_eq!(on_disk["api_key"], serde_json::json!("legacy-key"));
        fs::remove_dir_all(root).unwrap();
    }
}
