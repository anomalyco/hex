//! Confirm long cancels' strings: the notice beside the HUD while a cancel
//! waits for its second press. Kept beside the main table so it stays under
//! the source cap.
//!
//! Not yet reviewed by native speakers, like their neighbouring tables.

/// Columns: Polish, Chinese (Simplified), Japanese, German, Spanish, Ukrainian.
#[rustfmt::skip]
pub(super) const TRANSLATIONS: &[(&str, [&str; 6])] = &[
    ("Press again to discard this dictation", ["Naciśnij ponownie, aby odrzucić to dyktowanie", "再按一次以丢弃这段听写", "もう一度押すとこの音声入力を破棄します", "Erneut drücken, um dieses Diktat zu verwerfen", "Pulsa de nuevo para descartar este dictado", "Натисніть ще раз, щоб відкинути це диктування"]),
];

pub(super) const FRENCH: &[(&str, &str)] = &[(
    "Press again to discard this dictation",
    "Appuyez à nouveau pour supprimer cette dictée",
)];

pub(super) const PORTUGUESE: &[(&str, &str)] = &[(
    "Press again to discard this dictation",
    "Pressione de novo para descartar este ditado",
)];

pub(super) const RUSSIAN: &[(&str, &str)] = &[(
    "Press again to discard this dictation",
    "Нажмите ещё раз, чтобы удалить эту диктовку",
)];

pub(super) const HUNGARIAN: &[(&str, &str)] = &[(
    "Press again to discard this dictation",
    "Nyomja meg újra a diktálás elvetéséhez",
)];

pub(super) const TURKISH: &[(&str, &str)] = &[(
    "Press again to discard this dictation",
    "Bu dikteyi silmek için tekrar basın",
)];
