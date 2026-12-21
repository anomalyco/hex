//! The sidebar's channel switch, which names its version on a second line
//! (#4234). Kept beside the main table so it stays under the source cap.
//!
//! Not yet reviewed by native speakers, like their neighbouring tables.

/// Columns: Polish, Chinese (Simplified), Japanese, German, Spanish, Ukrainian.
#[rustfmt::skip]
pub(super) const TRANSLATIONS: &[(&str, [&str; 6])] = &[
    ("Switch to {channel}", ["Przełącz na {channel}", "切换到{channel}", "{channel} に切り替え", "Zu {channel} wechseln", "Cambiar a {channel}", "Перейти на {channel}"]),
];

pub(super) const FRENCH: &[(&str, &str)] = &[("Switch to {channel}", "Passer à {channel}")];

pub(super) const PORTUGUESE: &[(&str, &str)] = &[("Switch to {channel}", "Mudar para {channel}")];

pub(super) const RUSSIAN: &[(&str, &str)] = &[("Switch to {channel}", "Перейти на {channel}")];

pub(super) const HUNGARIAN: &[(&str, &str)] = &[("Switch to {channel}", "Váltás erre: {channel}")];

pub(super) const TURKISH: &[(&str, &str)] = &[("Switch to {channel}", "Şuna geç: {channel}")];
