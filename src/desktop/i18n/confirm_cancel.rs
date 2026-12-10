//! Confirm long cancels' strings: the notice beside the HUD while a cancel
//! waits for its second press. Kept beside the main table so it stays under
//! the source cap.
//!
//! Not yet reviewed by native speakers, like their neighbouring tables.

/// Columns: Polish, Chinese (Simplified), Japanese, German, Spanish, Ukrainian.
#[rustfmt::skip]
pub(super) const TRANSLATIONS: &[(&str, [&str; 6])] = &[
    ("Press again to discard this dictation", ["Naciśnij ponownie, aby odrzucić to dyktowanie", "再按一次以丢弃这段听写", "もう一度押すとこの音声入力を破棄します", "Erneut drücken, um dieses Diktat zu verwerfen", "Pulsa de nuevo para descartar este dictado", "Натисніть ще раз, щоб відкинути це диктування"]),
    ("Press again to cancel (words stay in History)", ["Naciśnij ponownie, aby anulować (słowa zostają w Historii)", "再按一次以取消（文字会保留在历史记录中）", "もう一度押すとキャンセルします（言葉は履歴に残ります）", "Erneut drücken zum Abbrechen (Wörter bleiben im Verlauf)", "Pulsa de nuevo para cancelar (las palabras se quedan en el historial)", "Натисніть ще раз, щоб скасувати (слова залишаться в Історії)"]),
];

pub(super) const FRENCH: &[(&str, &str)] = &[
    (
        "Press again to discard this dictation",
        "Appuyez à nouveau pour supprimer cette dictée",
    ),
    (
        "Press again to cancel (words stay in History)",
        "Appuyez à nouveau pour annuler (les mots restent dans l’historique)",
    ),
];

pub(super) const PORTUGUESE: &[(&str, &str)] = &[
    (
        "Press again to discard this dictation",
        "Pressione de novo para descartar este ditado",
    ),
    (
        "Press again to cancel (words stay in History)",
        "Pressione de novo para cancelar (as palavras ficam no histórico)",
    ),
];

pub(super) const RUSSIAN: &[(&str, &str)] = &[
    (
        "Press again to discard this dictation",
        "Нажмите ещё раз, чтобы удалить эту диктовку",
    ),
    (
        "Press again to cancel (words stay in History)",
        "Нажмите ещё раз, чтобы отменить (слова останутся в истории)",
    ),
];

pub(super) const HUNGARIAN: &[(&str, &str)] = &[
    (
        "Press again to discard this dictation",
        "Nyomja meg újra a diktálás elvetéséhez",
    ),
    (
        "Press again to cancel (words stay in History)",
        "Nyomja meg újra a megszakításhoz (a szavak az előzményekben maradnak)",
    ),
];

pub(super) const TURKISH: &[(&str, &str)] = &[
    (
        "Press again to discard this dictation",
        "Bu dikteyi silmek için tekrar basın",
    ),
    (
        "Press again to cancel (words stay in History)",
        "İptal etmek için tekrar basın (sözcükler geçmişte kalır)",
    ),
];
