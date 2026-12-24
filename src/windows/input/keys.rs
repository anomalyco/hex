//! Shortcut-key names and virtual keys on the active Windows keyboard layout.

use color_eyre::eyre::{Result, eyre};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    MAPVK_VK_TO_CHAR, MapVirtualKeyW, VK_ESCAPE, VK_RETURN, VkKeyScanW,
};

use crate::app_settings::HotkeyKey;

use super::{CAPTURE_NAMED_KEYS, MOUSE_KEYS, NUMPAD_ENTER, VK_CAPITAL};

/// The keycap for a saved key label: a punctuation key shows the character
/// it types on the active layout now (`;`, `ù`), else its name (`Oem 3`).
pub(crate) fn keycap_label(label: &str) -> String {
    let name = label.to_ascii_lowercase();
    CAPTURE_NAMED_KEYS
        .into_iter()
        .find(|&(_, named)| named == name && named.starts_with("oem "))
        .and_then(|(vk, _)| {
            // SAFETY: a pure lookup in this thread's keyboard layout.
            let mapped = unsafe { MapVirtualKeyW(u32::from(vk), MAPVK_VK_TO_CHAR) };
            char::from_u32(mapped & 0xFFFF)
                .filter(|character| !character.is_control() && !character.is_whitespace())
        })
        .map_or_else(
            || label.to_string(),
            |character| character.to_uppercase().collect(),
        )
}

/// The punctuation key that types `character` on the active layout, for a
/// shortcut written with the character (`ctrl+;`).
fn punctuation_key(character: char) -> Option<u32> {
    let mut units = [0u16; 2];
    let [unit] = character.encode_utf16(&mut units) else {
        return None;
    };
    // SAFETY: a pure lookup in this thread's keyboard layout.
    let scanned = unsafe { VkKeyScanW(*unit) };
    let vk = scanned as u16 & 0xFF;
    (scanned != -1
        && CAPTURE_NAMED_KEYS
            .iter()
            .any(|&(named, name)| named == vk && name.starts_with("oem ")))
    .then_some(u32::from(vk))
}

pub(crate) fn virtual_key(key: &str) -> Result<u32> {
    let normalized = key.trim().to_ascii_lowercase();
    if let Some(number) = HotkeyKey::mouse_number(&normalized) {
        return MOUSE_KEYS
            .get(usize::from(number - 1))
            .map(|&(vk, _)| u32::from(vk))
            .ok_or_else(|| eyre!("Windows supports Mouse 1 through Mouse 5"));
    }
    if let Some((vk, _)) = CAPTURE_NAMED_KEYS
        .into_iter()
        .find(|&(_, name)| name == normalized)
    {
        return Ok(u32::from(vk));
    }
    let virtual_key = match normalized.as_str() {
        "return" => u32::from(VK_RETURN),
        "escape" => u32::from(VK_ESCAPE),
        "num enter" => NUMPAD_ENTER,
        name if HotkeyKey::caps_lock_name(name) => u32::from(VK_CAPITAL),
        name if HotkeyKey::special_name(name) && name != "menu" && name != "pause" => 0x91,
        "page_up" => 0x21,
        "page_down" => 0x22,
        _ => {
            if let Some(number) = normalized
                .strip_prefix('f')
                .and_then(|number| number.parse::<u32>().ok())
                .filter(|number| (1..=24).contains(number))
            {
                0x70 + number - 1
            } else if let Some(character) = single_character(&normalized) {
                if character.is_ascii_alphanumeric() {
                    u32::from(character.to_ascii_uppercase() as u8)
                } else if let Some(vk) = punctuation_key(character) {
                    vk
                } else {
                    return Err(eyre!(
                        "{key} isn't a key on the active Windows keyboard layout"
                    ));
                }
            } else {
                return Err(eyre!("unsupported Windows shortcut key: {key}"));
            }
        }
    };
    Ok(virtual_key)
}

fn single_character(name: &str) -> Option<char> {
    let mut characters = name.chars();
    characters.next().filter(|_| characters.next().is_none())
}
