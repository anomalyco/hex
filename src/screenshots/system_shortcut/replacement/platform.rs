//! Real macOS implementation: user-scoped symbolichotkeys preferences and
//! `activateSettings` (never admin, never killall/system restarts).

use std::collections::BTreeMap;
use std::os::unix::fs::PermissionsExt;
use std::process::{Child, Stdio};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow, bail};
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2_core_foundation::{
    CFPreferencesCopyValue, CFPreferencesSetValue, CFPreferencesSynchronize, CFPropertyList,
    CFString, CFType, kCFPreferencesAnyHost, kCFPreferencesCurrentUser,
};
use objc2_foundation::{
    NSData, NSDictionary, NSJSONReadingOptions, NSJSONSerialization, NSJSONWritingOptions,
    NSMutableDictionary, NSString,
};
use serde_json::Value;

use super::Platform;

const DOMAIN: &str = "com.apple.symbolichotkeys";
const HOTKEYS_KEY: &str = "AppleSymbolicHotKeys";
const ACTIVATE_PATHS: [&str; 2] = [
    "/System/Library/PrivateFrameworks/SystemAdministration.framework/Resources/activateSettings",
    "/System/Library/PrivateFrameworks/SystemAdministration.framework/Versions/A/Resources/activateSettings",
];
const ACTIVATE_TIMEOUT: Duration = Duration::from_secs(5);

pub(super) struct MacPlatform;

impl Platform for MacPlatform {
    fn preflight(&mut self) -> Result<()> {
        preflight_activation()
    }

    fn read_entries(&mut self, ids: &[u32]) -> Result<BTreeMap<u32, Option<Value>>> {
        let value = read_hotkeys_value();
        let keys = match value.as_ref() {
            Some(value) => {
                let object = as_any_object(value);
                let dictionary = object
                    .downcast_ref::<NSDictionary>()
                    .ok_or_else(|| anyhow!("{HOTKEYS_KEY} is not a dictionary"))?;
                // SAFETY: property-list dictionary keys are strings.
                Some(unsafe { dictionary.cast_unchecked::<NSString, AnyObject>() })
            }
            None => None,
        };
        let mut entries = BTreeMap::new();
        for &id in ids {
            let key = NSString::from_str(&id.to_string());
            let raw = keys.and_then(|keys| keys.objectForKey(&*key));
            let value = match raw {
                None => None,
                Some(object) => Some(object_to_json(&object)?),
            };
            entries.insert(id, value);
        }
        Ok(entries)
    }

    fn write_entries(&mut self, changes: &BTreeMap<u32, Option<Value>>) -> Result<()> {
        let existing = read_hotkeys_value();
        let keys: Retained<NSMutableDictionary<NSString, AnyObject>> = match existing.as_ref() {
            Some(value) => {
                let object = as_any_object(value);
                let dictionary = object
                    .downcast_ref::<NSDictionary>()
                    .ok_or_else(|| anyhow!("{HOTKEYS_KEY} is not a dictionary"))?;
                // SAFETY: property-list dictionary keys are strings.
                let dictionary = unsafe { dictionary.cast_unchecked::<NSString, AnyObject>() };
                NSMutableDictionary::dictionaryWithDictionary(dictionary)
            }
            None => NSMutableDictionary::new(),
        };
        for (&id, value) in changes {
            let key = NSString::from_str(&id.to_string());
            match value {
                None => keys.removeObjectForKey(&*key),
                Some(value) => {
                    let bytes = serde_json::to_vec(value)?;
                    let data = NSData::with_bytes(&bytes);
                    let object = NSJSONSerialization::JSONObjectWithData_options_error(
                        &data,
                        NSJSONReadingOptions(0),
                    )
                    .map_err(|error| {
                        anyhow!(
                            "could not encode symbolic hotkey {id}: {}",
                            error.localizedDescription()
                        )
                    })?;
                    keys.insert(&*key, &*object);
                }
            }
        }
        let key = CFString::from_str(HOTKEYS_KEY);
        let domain = CFString::from_str(DOMAIN);
        let (user, host) = preferences_user_and_host();
        if keys.count() == 0 {
            // SAFETY: key and domain are valid CFStrings for this
            // user-scoped domain; a null value removes the key.
            unsafe {
                CFPreferencesSetValue(&key, None, &domain, user, host);
            }
        } else {
            let object: &AnyObject = &keys;
            let value = as_property_list(object);
            // SAFETY: key, domain and value are valid CoreFoundation
            // property-list objects for this user-scoped domain.
            unsafe {
                CFPreferencesSetValue(&key, Some(value), &domain, user, host);
            }
        }
        if !CFPreferencesSynchronize(&domain, user, host) {
            bail!("could not synchronize macOS symbolic hotkey preferences");
        }
        Ok(())
    }

    fn activate(&mut self) -> Result<()> {
        activate_settings()
    }
}

fn preferences_user_and_host() -> (&'static CFString, &'static CFString) {
    // SAFETY: CoreFoundation preference domain constants are immutable
    // process-wide globals.
    unsafe { (kCFPreferencesCurrentUser, kCFPreferencesAnyHost) }
}

fn read_hotkeys_value() -> Option<Retained<CFType>> {
    let key = CFString::from_str(HOTKEYS_KEY);
    let domain = CFString::from_str(DOMAIN);
    let (user, host) = preferences_user_and_host();
    CFPreferencesCopyValue(&key, &domain, user, host).map(Retained::from)
}

fn as_any_object(value: &CFType) -> &AnyObject {
    value.as_ref()
}

fn as_property_list(object: &AnyObject) -> &CFPropertyList {
    // SAFETY: objects produced by NSJSONSerialization are property-list
    // objects (dictionary, array, string, number) toll-free bridged to
    // CoreFoundation.
    unsafe { &*(object as *const AnyObject).cast::<CFPropertyList>() }
}

fn object_to_json(object: &AnyObject) -> Result<Value> {
    // SAFETY: object is a Foundation property-list value read from the
    // user-scoped preference domain; the validity check runs before
    // dataWithJSONObject, which raises on invalid objects.
    let valid = unsafe { NSJSONSerialization::isValidJSONObject(object) };
    if !valid {
        bail!("macOS symbolic hotkey is not a JSON-compatible property list");
    }
    // SAFETY: isValidJSONObject confirmed the object can be serialized.
    let data = unsafe {
        NSJSONSerialization::dataWithJSONObject_options_error(object, NSJSONWritingOptions(0))
    }
    .map_err(|error| {
        anyhow!(
            "could not decode macOS symbolic hotkey: {}",
            error.localizedDescription()
        )
    })?;
    let bytes = data.to_vec();
    serde_json::from_slice(&bytes).context("macOS symbolic hotkey is not JSON-compatible")
}

fn preflight_activation() -> Result<()> {
    if activate_settings_path().is_some() {
        Ok(())
    } else {
        bail!("activateSettings is unavailable; cannot apply macOS symbolic hotkey preferences")
    }
}

fn activate_settings_path() -> Option<&'static str> {
    ACTIVATE_PATHS.into_iter().find(|path| {
        std::fs::metadata(path)
            .is_ok_and(|metadata| metadata.is_file() && metadata.permissions().mode() & 0o111 != 0)
    })
}

fn activate_settings() -> Result<()> {
    let Some(path) = activate_settings_path() else {
        bail!("activateSettings is unavailable; cannot apply macOS symbolic hotkey preferences");
    };
    let mut child = crate::desktop::background_process::command(path)
        .arg("-u")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .with_context(|| format!("could not run {path}"))?;
    let pid = child.id();
    let deadline = Instant::now() + ACTIVATE_TIMEOUT;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                if status.success() {
                    return Ok(());
                }
                bail!("{path} -u failed with {status} (pid {pid})");
            }
            Ok(None) => {
                if Instant::now() >= deadline {
                    terminate_child(&mut child, path, pid);
                    bail!(
                        "{path} -u did not finish within {} seconds (pid {pid})",
                        ACTIVATE_TIMEOUT.as_secs()
                    );
                }
                std::thread::sleep(Duration::from_millis(25));
            }
            Err(error) => {
                terminate_child(&mut child, path, pid);
                return Err(error).with_context(|| {
                    format!("could not wait for {path} -u to finish (pid {pid})")
                });
            }
        }
    }
}

fn terminate_child(child: &mut Child, path: &str, pid: u32) {
    if let Err(error) = child.kill() {
        tracing::warn!(
            %error,
            path = path,
            pid = pid,
            "could not stop timed-out activateSettings child"
        );
    }
    if let Err(error) = child.wait() {
        tracing::warn!(
            %error,
            path = path,
            pid = pid,
            "could not reap activateSettings child"
        );
    }
}
