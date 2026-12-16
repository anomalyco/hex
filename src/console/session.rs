//! The owner-only Console token pair and coordinated access-token refresh.

use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::auth::{RefreshError, TokenResponse, classify_refresh_response};
use super::http;

const REFRESH_SKEW: Duration = Duration::from_secs(60);
const REFRESH_TIMEOUT: Duration = Duration::from_secs(30);
const TOKEN_RESPONSE_BYTES: usize = 64 * 1024;

/// A saved, local Console login. Tokens and their details stay inside the
/// session store; callers only need to know whether one exists.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SessionInfo;

#[derive(Clone)]
pub(crate) struct Authorization {
    pub(crate) access_token: String,
    pub(crate) org_id: Option<String>,
    /// The device-login family this token belongs to. A 401 may be replayed
    /// only after a refresh inside this same family, never across accounts.
    pub(crate) family: u64,
}

/// A session file outside AppSettings. Its JSON is never exposed through the
/// settings registry or CLI, and this type deliberately has no Debug output.
#[derive(Clone, Serialize, Deserialize)]
struct SavedSession {
    access_token: String,
    refresh_token: String,
    expires_at_ms: u64,
    #[serde(default)]
    org_id: Option<String>,
}

impl SavedSession {
    fn authorization(&self, family: u64) -> Authorization {
        Authorization {
            access_token: self.access_token.clone(),
            org_id: self.org_id.clone(),
            family,
        }
    }
}

pub struct SessionStore {
    path: PathBuf,
}

impl SessionStore {
    pub fn new() -> Result<Self, String> {
        Ok(Self {
            path: crate::app_paths::support_dir()
                .map_err(|error| format!("Console session directory is unavailable: {error}"))?
                .join("console-session.json"),
        })
    }

    #[cfg(test)]
    pub(crate) fn at(path: PathBuf) -> Self {
        Self { path }
    }

    fn load(&self) -> Result<Option<SavedSession>, String> {
        self.refuse_symlink()?;
        let bytes = match fs::read(&self.path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(format!("could not read the Console session: {error}")),
        };
        tighten_private(&self.path)?;
        match serde_json::from_slice(&bytes) {
            Ok(session) => Ok(Some(session)),
            Err(error) => {
                // A malformed file must not lock Sign in out of this process.
                // Its exact bytes are kept beside it and this launch starts
                // signed out; read, symlink, and permission failures above
                // still fail the load.
                self.preserve_unreadable(&bytes)?;
                tracing::warn!(
                    %error,
                    "the Console session is invalid; it was preserved and ignored"
                );
                Ok(None)
            }
        }
    }

    /// Keeps a session this build cannot parse. The copy is content-addressed
    /// and owner-only, and is never written through a symbolic link; the
    /// original stays in place until a device login replaces it.
    fn preserve_unreadable(&self, bytes: &[u8]) -> Result<(), String> {
        let backup = unreadable_path(&self.path, bytes);
        match fs::symlink_metadata(&backup) {
            Ok(metadata) if metadata.file_type().is_symlink() => {
                return Err("the preserved Console session must not be a symbolic link".into());
            }
            Ok(metadata) => {
                if !metadata.is_file() || fs::read(&backup).ok().as_deref() != Some(bytes) {
                    return Err(format!(
                        "the preserved Console session already holds other bytes: {}",
                        backup.display()
                    ));
                }
                return tighten_private(&backup);
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => {
                return Err(format!(
                    "could not inspect the preserved Console session: {error}"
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
            format!("could not preserve the unreadable Console session: {error}")
        })?;
        file.write_all(bytes)
            .and_then(|()| file.sync_all())
            .map_err(|error| {
                format!("could not preserve the unreadable Console session: {error}")
            })?;
        tighten_private(&backup)?;
        crate::durable::sync_directory(self.path.parent().unwrap_or(Path::new("."))).map_err(
            |error| format!("could not finish preserving the unreadable Console session: {error}"),
        )?;
        Ok(())
    }

    fn save(&self, session: &SavedSession) -> Result<(), String> {
        self.refuse_symlink()?;
        let parent = self
            .path
            .parent()
            .ok_or_else(|| "Console session path has no parent".to_string())?;
        crate::app_paths::create_private_dir(parent)
            .map_err(|error| format!("could not create the Console session directory: {error}"))?;
        let mut bytes = serde_json::to_vec(session)
            .map_err(|error| format!("could not encode the Console session: {error}"))?;
        bytes.push(10);
        crate::durable::write_private(&self.path, &bytes)
            .map_err(|error| format!("could not save the Console session: {error}"))?;
        tighten_private(&self.path)?;
        Ok(())
    }

    /// Console sessions never follow a final symlink: saving must not replace
    /// its target with tokens. Removal deliberately unlinks only the session
    /// path; it never resolves or deletes a pre-existing link's target.
    fn refuse_symlink(&self) -> Result<(), String> {
        match fs::symlink_metadata(&self.path) {
            Ok(metadata) if metadata.file_type().is_symlink() => {
                Err("the Console session must not be a symbolic link".into())
            }
            Ok(_) => Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(format!("could not inspect the Console session: {error}")),
        }
    }

    fn remove(&self) -> Result<(), String> {
        match fs::remove_file(&self.path) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(error) => return Err(format!("could not remove the Console session: {error}")),
        }
        if let Some(parent) = self.path.parent() {
            crate::durable::sync_directory(parent).map_err(|error| {
                format!("could not finish removing the Console session: {error}")
            })?;
        }
        Ok(())
    }
}

fn unreadable_path(path: &Path, data: &[u8]) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    // Content-addressing deduplicates a retry after a crash and keeps every
    // distinct malformed file.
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
        .map_err(|error| format!("could not make the Console session owner-only: {error}"))
}

#[cfg(not(unix))]
fn tighten_private(_path: &Path) -> Result<(), String> {
    // Windows inherits the per-user Application Support ACL, as Hex's local
    // API discovery file does.
    Ok(())
}

#[derive(Default)]
struct State {
    session: Option<SavedSession>,
    /// Token-pair changes, used to join one refresh flight.
    generation: u64,
    /// Device-login replacements, logout, and authorization invalidation.
    family: u64,
}

enum Preparation {
    Fresh(Authorization),
    Refresh(u64, String),
}

pub(crate) struct Sessions {
    store: SessionStore,
    token_url: String,
    state: Mutex<State>,
    refresh_flight: Mutex<()>,
}

impl Sessions {
    pub(crate) fn new(store: SessionStore, console_base: &str) -> Result<Arc<Self>, String> {
        let session = store.load()?;
        Ok(Arc::new(Self {
            store,
            token_url: format!("{console_base}/auth/device/token"),
            state: Mutex::new(State {
                session,
                ..State::default()
            }),
            refresh_flight: Mutex::new(()),
        }))
    }

    pub(crate) fn info(&self) -> Option<SessionInfo> {
        self.lock().session.as_ref().map(|_| SessionInfo)
    }

    pub(crate) fn authorization(&self) -> Result<Authorization, String> {
        self.authorize(None, None, false)
    }

    pub(crate) fn after_unauthorized(
        &self,
        expected: &Authorization,
    ) -> Result<Authorization, String> {
        let refreshed =
            self.authorize(Some(&expected.access_token), Some(expected.family), true)?;
        if refreshed.family != expected.family {
            return Err(session_changed().into());
        }
        Ok(refreshed)
    }

    pub(crate) fn refresh(&self) -> Result<Authorization, String> {
        self.authorize(None, None, true)
    }

    pub(crate) fn install(&self, token: TokenResponse) -> Result<SessionInfo, String> {
        let expires_at_ms = expiry(token.expires_in)?;
        let session = SavedSession {
            access_token: token.access_token,
            refresh_token: token.refresh_token,
            expires_at_ms,
            org_id: token.org_id,
        };
        let mut state = self.lock();
        self.store.save(&session)?;
        state.generation = state.generation.wrapping_add(1);
        state.family = state.family.wrapping_add(1);
        state.session = Some(session);
        Ok(SessionInfo)
    }

    /// Takes the local login away before the caller asks Console to revoke
    /// it. A network failure during revocation therefore cannot resurrect it.
    pub(crate) fn take(&self) -> (Option<String>, Result<(), String>) {
        let mut state = self.lock();
        state.generation = state.generation.wrapping_add(1);
        state.family = state.family.wrapping_add(1);
        let refresh_token = state.session.take().map(|session| session.refresh_token);
        let removed = self.store.remove();
        (refresh_token, removed)
    }

    /// A replay that is still unauthorized retires only the token it used.
    /// A concurrent successful refresh or new login must not be cleared.
    pub(crate) fn invalidate_after_unauthorized(&self, expected: &Authorization) {
        let retired = {
            let mut state = self.lock();
            if state.family == expected.family
                && state
                    .session
                    .as_ref()
                    .is_some_and(|session| session.access_token == expected.access_token)
            {
                state.generation = state.generation.wrapping_add(1);
                state.family = state.family.wrapping_add(1);
                state.session = None;
                true
            } else {
                false
            }
        };
        if retired {
            let state = self.lock();
            if state.session.is_none()
                && let Err(error) = self.store.remove()
            {
                tracing::warn!(%error, "could not remove the rejected Console session");
            }
        }
    }

    fn authorize(
        &self,
        expected_access: Option<&str>,
        expected_family: Option<u64>,
        force_refresh: bool,
    ) -> Result<Authorization, String> {
        let family = self.lock().family;
        let generation =
            match self.refresh_preparation(expected_access, expected_family, force_refresh)? {
                Preparation::Fresh(authorization) => {
                    return self.in_family(family, authorization);
                }
                Preparation::Refresh(generation, _) => generation,
            };
        let _flight = self
            .refresh_flight
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        // Another caller may have completed this exact refresh while we
        // waited. This generation check also covers a forced refresh, where
        // freshness alone would not reveal that the pair was already rotated.
        if let Some(authorization) = self.refreshed_by_flight(generation)? {
            return self.in_family(family, authorization);
        }
        let (generation, refresh_token) =
            match self.refresh_preparation(expected_access, expected_family, force_refresh)? {
                Preparation::Fresh(authorization) => {
                    return self.in_family(family, authorization);
                }
                Preparation::Refresh(generation, refresh_token) => (generation, refresh_token),
            };
        let result = self.refresh_request(&refresh_token);
        let authorization = match result {
            Ok(token) => self.complete_refresh(generation, token),
            Err(RefreshError::InvalidGrant) => {
                self.retire_generation(generation);
                Err(signed_out().into())
            }
            Err(RefreshError::Transient(error)) => Err(error),
        }?;
        self.in_family(family, authorization)
    }

    fn in_family(
        &self,
        family: u64,
        authorization: Authorization,
    ) -> Result<Authorization, String> {
        if self.lock().family == family {
            Ok(authorization)
        } else {
            Err(session_changed().into())
        }
    }

    fn refresh_preparation(
        &self,
        expected_access: Option<&str>,
        expected_family: Option<u64>,
        force_refresh: bool,
    ) -> Result<Preparation, String> {
        let state = self.lock();
        if expected_family.is_some_and(|family| state.family != family) {
            return Err(session_changed().into());
        }
        let Some(session) = &state.session else {
            return Err(signed_out().into());
        };
        if expected_access.is_some_and(|expected| session.access_token != expected)
            || (!force_refresh && fresh(session))
        {
            return Ok(Preparation::Fresh(session.authorization(state.family)));
        }
        Ok(Preparation::Refresh(
            state.generation,
            session.refresh_token.clone(),
        ))
    }

    fn refresh_request(&self, refresh_token: &str) -> Result<TokenResponse, RefreshError> {
        let body = serde_json::to_vec(&serde_json::json!({
            "grant_type": "refresh_token",
            "refresh_token": refresh_token,
            "client_id": super::CLIENT_ID,
        }))
        .map_err(|_| RefreshError::Transient("could not encode the token refresh".into()))?;
        let response = http::post_json(
            &self.token_url,
            &body,
            &[],
            REFRESH_TIMEOUT,
            TOKEN_RESPONSE_BYTES,
        )
        .map_err(RefreshError::Transient)?;
        classify_refresh_response(response.status, &response.body)
    }

    fn complete_refresh(
        &self,
        generation: u64,
        token: TokenResponse,
    ) -> Result<Authorization, String> {
        let expires_at_ms = expiry(token.expires_in)?;
        let mut state = self.lock();
        if state.generation != generation {
            return state
                .session
                .as_ref()
                .map(|session| session.authorization(state.family))
                .ok_or_else(|| signed_out().to_string());
        }
        let org_id = token.org_id.or_else(|| {
            state
                .session
                .as_ref()
                .and_then(|session| session.org_id.clone())
        });
        let session = SavedSession {
            access_token: token.access_token,
            refresh_token: token.refresh_token,
            expires_at_ms,
            org_id,
        };
        // Update the in-memory pair even if the disk write fails. The server
        // has already rotated it; retaining only the old pair would lose the
        // new grant immediately. The caller still sees the persistence error.
        state.session = Some(session);
        state.generation = state.generation.wrapping_add(1);
        self.store
            .save(state.session.as_ref().expect("session was refreshed"))?;
        Ok(state
            .session
            .as_ref()
            .expect("session was refreshed")
            .authorization(state.family))
    }

    fn retire_generation(&self, generation: u64) {
        let retired = {
            let mut state = self.lock();
            if state.generation != generation {
                false
            } else {
                state.generation = state.generation.wrapping_add(1);
                state.family = state.family.wrapping_add(1);
                state.session = None;
                true
            }
        };
        if retired {
            let state = self.lock();
            if state.session.is_none()
                && let Err(error) = self.store.remove()
            {
                tracing::warn!(%error, "could not remove the expired Console session");
            }
        }
    }

    fn refreshed_by_flight(&self, generation: u64) -> Result<Option<Authorization>, String> {
        let state = self.lock();
        if state.generation == generation {
            return Ok(None);
        }
        state
            .session
            .as_ref()
            .map(|session| Some(session.authorization(state.family)))
            .ok_or_else(|| signed_out().to_string())
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|error| error.into_inner())
    }
}

fn fresh(session: &SavedSession) -> bool {
    session.expires_at_ms > now_ms().saturating_add(REFRESH_SKEW.as_millis() as u64)
}

fn expiry(expires_in: u64) -> Result<u64, String> {
    let lifetime = expires_in
        .checked_mul(1000)
        .ok_or_else(|| "Console sent an invalid token lifetime".to_string())?;
    now_ms()
        .checked_add(lifetime)
        .ok_or_else(|| "Console sent an invalid token lifetime".to_string())
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

fn signed_out() -> &'static str {
    "OpenCode Console is signed out; sign in again"
}

fn session_changed() -> &'static str {
    "OpenCode Console session changed; retry the request"
}

#[cfg(test)]
mod tests {
    use super::*;

    fn root() -> PathBuf {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        std::env::temp_dir().join(format!(
            "hex-console-session-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        ))
    }

    fn saved() -> SavedSession {
        SavedSession {
            access_token: "fixture-access".into(),
            refresh_token: "fixture-refresh".into(),
            expires_at_ms: now_ms() + 3_600_000,
            org_id: Some("org_fixture".into()),
        }
    }

    #[test]
    fn the_private_file_round_trips_outside_settings() {
        let root = root();
        let store = SessionStore::at(root.join("console-session.json"));
        store.save(&saved()).unwrap();
        let loaded = store.load().unwrap().unwrap();
        assert_eq!(loaded.access_token, "fixture-access");
        assert_eq!(loaded.refresh_token, "fixture-refresh");
        assert_eq!(loaded.org_id.as_deref(), Some("org_fixture"));
        store.remove().unwrap();
        assert!(store.load().unwrap().is_none());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_malformed_session_is_preserved_and_reads_as_signed_out() {
        let root = root();
        fs::create_dir_all(&root).unwrap();
        let path = root.join("console-session.json");
        let original = br#"{"access_token":"incomplete""#;
        fs::write(&path, original).unwrap();
        let store = SessionStore::at(path.clone());

        assert!(store.load().unwrap().is_none());
        assert_eq!(fs::read(&path).unwrap(), original, "the original stays");

        let preserved: Vec<PathBuf> = fs::read_dir(&root)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .filter(|path| {
                path.file_name().is_some_and(|name| {
                    name.to_string_lossy()
                        .starts_with("console-session.json.unreadable-")
                })
            })
            .collect();
        assert_eq!(preserved.len(), 1, "exactly one preserved copy");
        assert_eq!(fs::read(&preserved[0]).unwrap(), original);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&preserved[0]).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
        }

        // A later launch reuses that copy instead of failing again.
        assert!(store.load().unwrap().is_none());
        assert_eq!(
            fs::read_dir(&root)
                .unwrap()
                .filter(|entry| entry
                    .as_ref()
                    .unwrap()
                    .file_name()
                    .to_string_lossy()
                    .starts_with("console-session.json.unreadable-"))
                .count(),
            1
        );
        fs::remove_dir_all(root).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn the_session_file_is_owner_only_even_after_replacement() {
        use std::os::unix::fs::PermissionsExt;
        let root = root();
        let store = SessionStore::at(root.join("console-session.json"));
        store.save(&saved()).unwrap();
        let mut other = saved();
        other.access_token = "rotated-access".into();
        other.refresh_token = "rotated-refresh".into();
        store.save(&other).unwrap();
        let mode = fs::metadata(&store.path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn only_the_token_that_was_rejected_is_invalidated() {
        let root = root();
        let store = SessionStore::at(root.join("console-session.json"));
        store.save(&saved()).unwrap();
        let sessions = Sessions::new(store, "https://opencode.ai/console").unwrap();

        let mut older = sessions.authorization().unwrap();
        older.access_token = "an-older-access-token".into();
        sessions.invalidate_after_unauthorized(&older);
        assert!(sessions.info().is_some());
        let current = sessions.authorization().unwrap();
        sessions.invalidate_after_unauthorized(&current);
        assert!(sessions.info().is_none());

        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_new_device_login_never_authorizes_a_replay_from_the_old_family() {
        let root = root();
        let store = SessionStore::at(root.join("console-session.json"));
        store.save(&saved()).unwrap();
        let sessions = Sessions::new(store, "https://opencode.ai/console").unwrap();
        let old = sessions.authorization().unwrap();
        sessions
            .install(TokenResponse {
                access_token: "account-b-access".into(),
                refresh_token: "account-b-refresh".into(),
                expires_in: 3600,
                org_id: Some("org_b".into()),
                token_type: Some("Bearer".into()),
            })
            .unwrap();

        let error = match sessions.after_unauthorized(&old) {
            Err(error) => error,
            Ok(_) => panic!("a different login family authorized a replay"),
        };
        assert_eq!(error, session_changed());
        let current = sessions.lock().session.clone().unwrap();
        assert_eq!(current.access_token, "account-b-access");
        sessions.invalidate_after_unauthorized(&old);
        assert!(sessions.info().is_some());
        fs::remove_dir_all(root).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn a_session_symlink_is_refused_and_logout_unlinks_only_the_link() {
        let root = root();
        fs::create_dir_all(&root).unwrap();
        let target = root.join("target.json");
        let link = root.join("console-session.json");
        fs::write(
            &target,
            br#"{"access_token":"do-not-read","refresh_token":"do-not-replace","expires_at_ms":1}"#,
        )
        .unwrap();
        std::os::unix::fs::symlink("target.json", &link).unwrap();
        let store = SessionStore::at(link.clone());

        let error = match store.load() {
            Err(error) => error,
            Ok(_) => panic!("a symlinked session was accepted"),
        };
        assert!(error.contains("symbolic link"));
        assert!(store.save(&saved()).unwrap_err().contains("symbolic link"));
        assert!(
            fs::read(&target)
                .unwrap()
                .windows(b"do-not-replace".len())
                .any(|w| w == b"do-not-replace")
        );
        store.remove().unwrap();
        assert!(!link.exists());
        assert!(target.exists());
        fs::remove_dir_all(root).unwrap();
    }
}
