//! Paired phones (`phones.json`, owner-only beside `settings.json`).
//!
//! Each phone pairs once with a one-time code that `hex phones pair` shows
//! (QR code or typed) and gets its own token, which can only transcribe on
//! the phone listener. Only the token's SHA-256 is kept, so the file never
//! holds a usable credential; removing a phone (`hex phones revoke`)
//! refuses its next request. A pending code expires after five minutes,
//! works once, and allows five wrong tries.
//!
//! The app and the `hex phones` commands both edit the file, each under an
//! exclusive lock on `phones.lock`, rewriting it atomically.

use std::fs::{self, File, OpenOptions};
use std::path::PathBuf;

use color_eyre::eyre::{Result, WrapErr, bail};
use fs2::FileExt;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// Device tokens start with this, so they can't be mistaken for the
/// owner's local API token (`hex_`).
pub const TOKEN_PREFIX: &str = "hexp_";
const TOKEN_LEN: usize = TOKEN_PREFIX.len() + 64;
pub const MAX_DEVICES: usize = 16;
pub const PAIRING_TTL_MS: u64 = 5 * 60 * 1000;
const PAIRING_ATTEMPTS: u8 = 5;
/// Ten Crockford base-32 characters: 50 bits, against five tries.
const CODE_LEN: usize = 10;
const CODE_ALPHABET: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
const MAX_NAME_CHARS: usize = 64;
/// Last use is written at most this often per phone.
const TOUCH_INTERVAL_MS: u64 = 10 * 60 * 1000;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Registry {
    #[serde(default)]
    pub devices: Vec<Device>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pairing: Option<Pairing>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Device {
    pub id: String,
    pub name: String,
    token_sha256: String,
    pub paired_ms: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_used_ms: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Pairing {
    code_sha256: String,
    expires_ms: u64,
    attempts_left: u8,
}

/// A phone that just paired: its token is shown to it once and never stored.
pub struct Paired {
    pub id: String,
    pub name: String,
    pub token: String,
}

#[derive(Debug)]
pub enum PairError {
    /// No code is waiting, or it expired, or it ran out of tries.
    NoPairing,
    Wrong,
    TooManyDevices,
    Storage(color_eyre::Report),
}

impl PairError {
    pub fn code(&self) -> &'static str {
        match self {
            Self::NoPairing => "pairing-not-started",
            Self::Wrong => "pairing-code-wrong",
            Self::TooManyDevices => "too-many-phones",
            Self::Storage(_) => "pairing-unavailable",
        }
    }
}

impl Registry {
    /// The paired phone `token` belongs to. Every device's hash is compared
    /// in full, so the time taken doesn't reveal which one nearly matched.
    pub fn authenticate(&self, token: &str) -> Option<&Device> {
        if token.len() != TOKEN_LEN || !token.starts_with(TOKEN_PREFIX) {
            return None;
        }
        let presented = sha256_hex(token.as_bytes());
        let mut found = None;
        for device in &self.devices {
            if constant_time_eq(device.token_sha256.as_bytes(), presented.as_bytes()) {
                found = Some(device);
            }
        }
        found
    }

    pub fn pairing_open(&self, now_ms: u64) -> bool {
        self.pairing
            .as_ref()
            .is_some_and(|pairing| pairing.expires_ms > now_ms && pairing.attempts_left > 0)
    }

    fn begin_pairing(&mut self, now_ms: u64) -> Result<String> {
        let code = random_code()?;
        self.pairing = Some(Pairing {
            code_sha256: sha256_hex(normalize_code(&code).as_bytes()),
            expires_ms: now_ms + PAIRING_TTL_MS,
            attempts_left: PAIRING_ATTEMPTS,
        });
        Ok(code)
    }

    fn complete_pairing(
        &mut self,
        code: &str,
        name: &str,
        now_ms: u64,
    ) -> std::result::Result<Paired, PairError> {
        if !self.pairing_open(now_ms) {
            self.pairing = None;
            return Err(PairError::NoPairing);
        }
        let pairing = self.pairing.as_mut().expect("pairing is open");
        let presented = sha256_hex(normalize_code(code).as_bytes());
        if !constant_time_eq(pairing.code_sha256.as_bytes(), presented.as_bytes()) {
            pairing.attempts_left -= 1;
            if pairing.attempts_left == 0 {
                self.pairing = None;
            }
            return Err(PairError::Wrong);
        }
        self.pairing = None;
        if self.devices.len() >= MAX_DEVICES {
            return Err(PairError::TooManyDevices);
        }
        let token = random_token().map_err(PairError::Storage)?;
        let mut id = random_hex(4).map_err(PairError::Storage)?;
        while self.devices.iter().any(|device| device.id == id) {
            id = random_hex(4).map_err(PairError::Storage)?;
        }
        let name = clean_name(name);
        self.devices.push(Device {
            id: id.clone(),
            name: name.clone(),
            token_sha256: sha256_hex(token.as_bytes()),
            paired_ms: now_ms,
            last_used_ms: None,
        });
        Ok(Paired { id, name, token })
    }

    /// Removes `id` (or every phone, with `None`); how many were removed.
    fn revoke(&mut self, id: Option<&str>) -> usize {
        let before = self.devices.len();
        match id {
            Some(id) => self.devices.retain(|device| device.id != id),
            None => {
                self.devices.clear();
                self.pairing = None;
            }
        }
        before - self.devices.len()
    }
}

/// The registry file and its lock.
#[derive(Clone, Debug)]
pub struct Store {
    path: PathBuf,
}

impl Store {
    pub fn open() -> Result<Self> {
        Ok(Self::at(
            crate::app_paths::support_dir()?.join("phones.json"),
        ))
    }

    pub fn at(path: PathBuf) -> Self {
        Self { path }
    }

    #[cfg(test)]
    pub fn path(&self) -> &std::path::Path {
        &self.path
    }

    /// The saved registry; empty when there is no file yet. A file that
    /// isn't a registry is an error, never silently replaced.
    pub fn read(&self) -> Result<Registry> {
        match fs::read(&self.path) {
            Ok(data) => serde_json::from_slice(&data)
                .wrap_err_with(|| format!("{} is not a phone list", self.path.display())),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Registry::default()),
            Err(error) => Err(error.into()),
        }
    }

    /// The file's modification stamp, to reload only after it changes.
    pub fn stamp(&self) -> Option<(std::time::SystemTime, u64)> {
        let metadata = fs::metadata(&self.path).ok()?;
        Some((metadata.modified().ok()?, metadata.len()))
    }

    fn update<R>(&self, change: impl FnOnce(&mut Registry) -> R) -> Result<R> {
        let _lock = self.lock()?;
        let mut registry = self.read()?;
        let before = registry.clone();
        let result = change(&mut registry);
        if registry != before {
            let mut data = serde_json::to_vec_pretty(&registry)?;
            data.push(b'\n');
            crate::durable::write_private(&self.path, &data)
                .wrap_err_with(|| format!("could not save {}", self.path.display()))?;
        }
        Ok(result)
    }

    fn lock(&self) -> Result<File> {
        let Some(parent) = self.path.parent() else {
            bail!("the phone list has no folder");
        };
        crate::app_paths::create_private_dir(parent)?;
        let file = OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(self.path.with_extension("lock"))?;
        file.lock_exclusive()?;
        Ok(file)
    }

    /// Starts a pairing, replacing any code still waiting; the code to show.
    pub fn begin_pairing(&self, now_ms: u64) -> Result<String> {
        self.update(|registry| registry.begin_pairing(now_ms))?
    }

    pub fn complete_pairing(
        &self,
        code: &str,
        name: &str,
        now_ms: u64,
    ) -> std::result::Result<Paired, PairError> {
        self.update(|registry| registry.complete_pairing(code, name, now_ms))
            .map_err(PairError::Storage)?
    }

    pub fn revoke(&self, id: Option<&str>) -> Result<usize> {
        self.update(|registry| registry.revoke(id))
    }

    /// Records that `id` was just used, at most every ten minutes.
    pub fn touch(&self, id: &str, last_used_ms: Option<u64>, now_ms: u64) {
        if last_used_ms.is_some_and(|last| now_ms.saturating_sub(last) < TOUCH_INTERVAL_MS) {
            return;
        }
        let touched = self.update(|registry| {
            if let Some(device) = registry.devices.iter_mut().find(|device| device.id == id) {
                device.last_used_ms = Some(now_ms);
            }
        });
        if let Err(error) = touched {
            tracing::debug!(error = %format!("{error:#}"), "could not record a phone's last use");
        }
    }
}

/// Upper case without separators, with Crockford's look-alikes read as the
/// digits they stand for, so `abcde-fghjk` and `ABCDEFGHJK` match.
fn normalize_code(code: &str) -> String {
    code.chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .map(|c| match c.to_ascii_uppercase() {
            'O' => '0',
            'I' | 'L' => '1',
            c => c,
        })
        .collect()
}

/// `ABCDE-FGHJK`, as `hex phones pair` shows it.
pub fn display_code(code: &str) -> String {
    let code = normalize_code(code);
    match code.len() {
        CODE_LEN => format!("{}-{}", &code[..5], &code[5..]),
        _ => code,
    }
}

fn clean_name(name: &str) -> String {
    let name: String = name
        .chars()
        .filter(|c| !c.is_control())
        .take(MAX_NAME_CHARS)
        .collect();
    match name.trim() {
        "" => "Phone".to_owned(),
        name => name.to_owned(),
    }
}

fn random_code() -> Result<String> {
    let mut random = [0_u8; CODE_LEN];
    getrandom::fill(&mut random)
        .map_err(|error| color_eyre::eyre::eyre!("could not make a pairing code: {error}"))?;
    Ok(random
        .iter()
        .map(|byte| char::from(CODE_ALPHABET[usize::from(byte & 31)]))
        .collect())
}

fn random_token() -> Result<String> {
    Ok(format!("{TOKEN_PREFIX}{}", random_hex(32)?))
}

fn random_hex(bytes: usize) -> Result<String> {
    let mut random = vec![0_u8; bytes];
    getrandom::fill(&mut random)
        .map_err(|error| color_eyre::eyre::eyre!("could not make a phone token: {error}"))?;
    Ok(random.iter().map(|byte| format!("{byte:02x}")).collect())
}

fn sha256_hex(data: &[u8]) -> String {
    Sha256::digest(data)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn constant_time_eq(left: &[u8], right: &[u8]) -> bool {
    left.len() == right.len()
        && left
            .iter()
            .zip(right)
            .fold(0_u8, |acc, (a, b)| acc | (a ^ b))
            == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: u64 = 1_800_000_000_000;

    fn store() -> (Store, PathBuf) {
        let folder = std::env::temp_dir().join(format!(
            "hex-phones-{}-{}",
            std::process::id(),
            random_hex(4).unwrap()
        ));
        (Store::at(folder.join("phones.json")), folder)
    }

    fn pair(store: &Store, name: &str) -> Paired {
        let code = store.begin_pairing(NOW).unwrap();
        store.complete_pairing(&code, name, NOW + 1).unwrap()
    }

    #[test]
    fn a_paired_phones_token_authenticates_and_only_its_hash_is_saved() {
        let (store, folder) = store();
        let paired = pair(&store, "Pixel 8");
        assert!(paired.token.starts_with(TOKEN_PREFIX));
        assert_eq!(paired.token.len(), TOKEN_LEN);
        let registry = store.read().unwrap();
        assert_eq!(registry.authenticate(&paired.token).unwrap().id, paired.id);
        assert_eq!(registry.devices[0].name, "Pixel 8");
        let saved = fs::read_to_string(store.path()).unwrap();
        assert!(
            !saved.contains(&paired.token),
            "the token itself is never saved"
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(store.path()).unwrap().permissions().mode();
            assert_eq!(mode & 0o077, 0, "the phone list is owner-only");
        }
        let _ = fs::remove_dir_all(folder);
    }

    #[test]
    fn other_tokens_never_authenticate() {
        let (store, folder) = store();
        let paired = pair(&store, "Pixel");
        let registry = store.read().unwrap();
        let mut wrong = paired.token.clone();
        wrong.replace_range(
            TOKEN_LEN - 1..,
            if wrong.ends_with('0') { "1" } else { "0" },
        );
        let owner = format!("hex_{}", &paired.token[TOKEN_PREFIX.len()..]);
        for token in [
            wrong.as_str(),
            owner.as_str(),
            "",
            TOKEN_PREFIX,
            &paired.token[..TOKEN_LEN - 1],
            &format!("{}0", paired.token),
            &registry.devices[0].token_sha256,
        ] {
            assert!(registry.authenticate(token).is_none(), "{token}");
        }
        let _ = fs::remove_dir_all(folder);
    }

    #[test]
    fn a_revoked_phone_is_refused_and_others_keep_working() {
        let (store, folder) = store();
        let first = pair(&store, "First");
        let second = pair(&store, "Second");
        assert_eq!(store.revoke(Some(&first.id)).unwrap(), 1);
        let registry = store.read().unwrap();
        assert!(registry.authenticate(&first.token).is_none());
        assert!(registry.authenticate(&second.token).is_some());
        assert_eq!(store.revoke(Some("nope")).unwrap(), 0);
        assert_eq!(store.revoke(None).unwrap(), 1);
        assert!(store.read().unwrap().authenticate(&second.token).is_none());
        let _ = fs::remove_dir_all(folder);
    }

    #[test]
    fn a_pairing_code_works_once_and_expires() {
        let (store, folder) = store();
        let code = store.begin_pairing(NOW).unwrap();
        assert_eq!(code.len(), CODE_LEN);
        let typed = display_code(&code).to_lowercase();
        store.complete_pairing(&typed, "Phone", NOW + 1).unwrap();
        assert!(matches!(
            store.complete_pairing(&code, "Again", NOW + 2),
            Err(PairError::NoPairing)
        ));
        let late = store.begin_pairing(NOW).unwrap();
        assert!(matches!(
            store.complete_pairing(&late, "Late", NOW + PAIRING_TTL_MS),
            Err(PairError::NoPairing)
        ));
        assert_eq!(store.read().unwrap().devices.len(), 1);
        let _ = fs::remove_dir_all(folder);
    }

    #[test]
    fn five_wrong_codes_close_the_pairing() {
        let (store, folder) = store();
        let code = store.begin_pairing(NOW).unwrap();
        let wrong = if code.starts_with('0') {
            "1111111111"
        } else {
            "0000000000"
        };
        for _ in 0..PAIRING_ATTEMPTS {
            assert!(matches!(
                store.complete_pairing(wrong, "Guess", NOW + 1),
                Err(PairError::Wrong)
            ));
        }
        assert!(!store.read().unwrap().pairing_open(NOW + 1));
        assert!(matches!(
            store.complete_pairing(&code, "Late", NOW + 1),
            Err(PairError::NoPairing)
        ));
        assert!(store.read().unwrap().devices.is_empty());
        let _ = fs::remove_dir_all(folder);
    }

    #[test]
    fn the_phone_count_is_capped() {
        let (store, folder) = store();
        for index in 0..MAX_DEVICES {
            pair(&store, &format!("Phone {index}"));
        }
        let code = store.begin_pairing(NOW).unwrap();
        assert!(matches!(
            store.complete_pairing(&code, "One more", NOW + 1),
            Err(PairError::TooManyDevices)
        ));
        let _ = fs::remove_dir_all(folder);
    }

    #[test]
    fn names_are_cleaned_and_bounded() {
        assert_eq!(clean_name("  \u{7}Pixel\n 8 "), "Pixel 8");
        assert_eq!(clean_name("   "), "Phone");
        assert_eq!(clean_name(&"x".repeat(500)).chars().count(), MAX_NAME_CHARS);
    }

    #[test]
    fn a_damaged_phone_list_is_an_error_and_is_left_alone() {
        let (store, folder) = store();
        fs::create_dir_all(&folder).unwrap();
        fs::write(store.path(), b"not json").unwrap();
        assert!(store.read().is_err());
        assert!(store.begin_pairing(NOW).is_err());
        assert_eq!(fs::read(store.path()).unwrap(), b"not json");
        let _ = fs::remove_dir_all(folder);
    }

    #[test]
    fn last_use_is_written_at_most_every_ten_minutes() {
        let (store, folder) = store();
        let paired = pair(&store, "Phone");
        store.touch(&paired.id, None, NOW + 5);
        let used = || store.read().unwrap().devices[0].last_used_ms;
        assert_eq!(used(), Some(NOW + 5));
        store.touch(&paired.id, used(), NOW + 60_000);
        assert_eq!(used(), Some(NOW + 5));
        store.touch(&paired.id, used(), NOW + 5 + TOUCH_INTERVAL_MS);
        assert_eq!(used(), Some(NOW + 5 + TOUCH_INTERVAL_MS));
        let _ = fs::remove_dir_all(folder);
    }
}
