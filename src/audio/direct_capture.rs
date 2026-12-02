//! Windows microphones whose stream delivered only digital silence. Some
//! virtual drivers (Parsec Virtual Audio, #3228) open cpal's stream in the
//! device's default format and then deliver nothing but zeros, while the
//! same endpoint captures normally in the engine's mix format through Hex's
//! direct WASAPI path. A silent dictation flips the device to the other path
//! for the rest of the session: one that was silent through cpal opens
//! through WASAPI next, and one that was silent through WASAPI goes back.

use std::sync::Mutex;

/// The devices, by name, that open through the direct WASAPI path first.
static DIRECT: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// A finished dictation on `device` was exactly zero: switch the path its
/// next open tries first. Returns whether that is now the direct path.
pub(crate) fn note_digital_silence(device: &str) -> bool {
    toggle(
        &mut DIRECT.lock().unwrap_or_else(|error| error.into_inner()),
        device,
    )
}

/// Whether `device` opens through the direct WASAPI path before cpal's.
pub(super) fn prefers_direct(device: &str) -> bool {
    DIRECT
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .iter()
        .any(|name| name == device)
}

fn toggle(devices: &mut Vec<String>, device: &str) -> bool {
    if let Some(index) = devices.iter().position(|name| name == device) {
        devices.remove(index);
        false
    } else {
        devices.push(device.to_owned());
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_silent_device_alternates_between_paths() {
        let mut devices = Vec::new();
        assert!(toggle(&mut devices, "Microphone (Parsec Virtual Audio)"));
        assert!(toggle(&mut devices, "Headset"));
        // Silent through the direct path too: back to cpal's, alone.
        assert!(!toggle(&mut devices, "Microphone (Parsec Virtual Audio)"));
        assert_eq!(devices, ["Headset"]);
    }
}
