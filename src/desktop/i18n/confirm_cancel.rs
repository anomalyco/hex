//! Confirm long cancels' strings: the notice beside the HUD while a cancel
//! waits for its second press, and the Labs card of Cancel long dictations
//! at once, which skips it. Kept beside the main table so it stays under
//! the source cap.
//!
//! Not yet reviewed by native speakers, like their neighbouring tables.

/// Columns: Polish, Chinese (Simplified), Japanese, German, Spanish, Ukrainian.
#[rustfmt::skip]
pub(super) const TRANSLATIONS: &[(&str, [&str; 6])] = &[
    ("Press again to discard this dictation", ["Naciśnij ponownie, aby odrzucić to dyktowanie", "再按一次以丢弃这段听写", "もう一度押すとこの音声入力を破棄します", "Erneut drücken, um dieses Diktat zu verwerfen", "Pulsa de nuevo para descartar este dictado", "Натисніть ще раз, щоб відкинути це диктування"]),
    ("Press again to cancel (words stay in History)", ["Naciśnij ponownie, aby anulować (słowa zostają w Historii)", "再按一次以取消（文字会保留在历史记录中）", "もう一度押すとキャンセルします（言葉は履歴に残ります）", "Erneut drücken zum Abbrechen (Wörter bleiben im Verlauf)", "Pulsa de nuevo para cancelar (las palabras se quedan en el historial)", "Натисніть ще раз, щоб скасувати (слова залишаться в Історії)"]),
    ("Cancel long dictations at once", ["Anuluj długie dyktowania od razu", "长时间听写也一按即取消", "長い音声入力もすぐにキャンセル", "Lange Diktate sofort abbrechen", "Cancelar dictados largos al instante", "Скасовувати довгі диктування одразу"]),
    ("The Cancel shortcut discards a dictation on the first press, even after 5 seconds, without asking you to press again.", ["Skrót Anuluj odrzuca dyktowanie przy pierwszym naciśnięciu, także po 5 sekundach, bez proszenia o ponowne naciśnięcie.", "“取消”快捷键第一次按下就会丢弃听写，即使已超过 5 秒，也不会要求你再按一次。", "キャンセルのショートカットは、5 秒を過ぎていても、もう一度押すよう求めずに最初の 1 回で音声入力を破棄します。", "Das Abbrechen-Kürzel verwirft ein Diktat beim ersten Drücken, auch nach 5 Sekunden, ohne dass du erneut drücken musst.", "El atajo Cancelar descarta un dictado con la primera pulsación, incluso después de 5 segundos, sin pedirte que pulses de nuevo.", "Комбінація «Скасувати» відкидає диктування з першого натискання, навіть після 5 секунд, не просячи натиснути ще раз."]),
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
    (
        "Cancel long dictations at once",
        "Annuler les longues dictées d’un coup",
    ),
    (
        "The Cancel shortcut discards a dictation on the first press, even after 5 seconds, without asking you to press again.",
        "Le raccourci Annuler supprime une dictée dès le premier appui, même après 5 secondes, sans vous demander d’appuyer à nouveau.",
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
    (
        "Cancel long dictations at once",
        "Cancelar ditados longos de uma vez",
    ),
    (
        "The Cancel shortcut discards a dictation on the first press, even after 5 seconds, without asking you to press again.",
        "O atalho Cancelar descarta um ditado no primeiro toque, mesmo após 5 segundos, sem pedir que você pressione de novo.",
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
    (
        "Cancel long dictations at once",
        "Отменять длинные диктовки сразу",
    ),
    (
        "The Cancel shortcut discards a dictation on the first press, even after 5 seconds, without asking you to press again.",
        "Сочетание «Отмена» удаляет диктовку с первого нажатия, даже после 5 секунд, не прося нажать ещё раз.",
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
    (
        "Cancel long dictations at once",
        "Hosszú diktálások azonnali megszakítása",
    ),
    (
        "The Cancel shortcut discards a dictation on the first press, even after 5 seconds, without asking you to press again.",
        "A Mégse billentyűparancs az első lenyomásra elveti a diktálást, 5 másodperc után is, anélkül hogy újbóli lenyomást kérne.",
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
    (
        "Cancel long dictations at once",
        "Uzun dikteleri hemen iptal et",
    ),
    (
        "The Cancel shortcut discards a dictation on the first press, even after 5 seconds, without asking you to press again.",
        "İptal kısayolu, 5 saniyeden sonra bile, tekrar basmanızı istemeden dikteyi ilk basışta siler.",
    ),
];
