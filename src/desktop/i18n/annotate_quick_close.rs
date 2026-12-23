//! Labs › Close the capsule sooner: its Labs card.
//!
//! Not yet reviewed by native speakers, like their neighbouring tables.

/// Columns: Polish, Chinese (Simplified), Japanese, German, Spanish, Ukrainian.
#[rustfmt::skip]
pub(super) const TRANSLATIONS: &[(&str, [&str; 6])] = &[
    ("Close the capsule sooner", ["Zamykaj kapsułę szybciej", "更快关闭胶囊", "カプセルを早めに閉じる", "Kapsel früher schließen", "Cerrar la cápsula antes", "Закривати капсулу швидше"]),
    ("A finished capture's capsule closes after 5 seconds instead of 25", ["Kapsuła zakończonego nagrania zamyka się po 5 sekundach zamiast 25", "录制完成后的胶囊会在 5 秒后关闭，而不是 25 秒", "終わったキャプチャのカプセルが 25 秒ではなく 5 秒で閉じます", "Die Kapsel einer fertigen Aufnahme schließt nach 5 statt nach 25 Sekunden", "La cápsula de una captura terminada se cierra a los 5 segundos en lugar de 25", "Капсула завершеного запису закривається через 5 секунд замість 25"]),
];

#[rustfmt::skip]
pub(super) const FRENCH: &[(&str, &str)] = &[
    ("Close the capsule sooner", "Fermer la capsule plus tôt"),
    ("A finished capture's capsule closes after 5 seconds instead of 25", "La capsule d’une capture terminée se ferme après 5 secondes au lieu de 25"),
];

#[rustfmt::skip]
pub(super) const PORTUGUESE: &[(&str, &str)] = &[
    ("Close the capsule sooner", "Fechar a cápsula mais cedo"),
    ("A finished capture's capsule closes after 5 seconds instead of 25", "A cápsula de uma captura concluída fecha após 5 segundos em vez de 25"),
];

#[rustfmt::skip]
pub(super) const RUSSIAN: &[(&str, &str)] = &[
    ("Close the capsule sooner", "Закрывать капсулу быстрее"),
    ("A finished capture's capsule closes after 5 seconds instead of 25", "Капсула завершённой записи закрывается через 5 секунд вместо 25"),
];

#[rustfmt::skip]
pub(super) const HUNGARIAN: &[(&str, &str)] = &[
    ("Close the capsule sooner", "A kapszula korábbi bezárása"),
    ("A finished capture's capsule closes after 5 seconds instead of 25", "Egy kész felvétel kapszulája 25 helyett 5 másodperc után bezárul"),
];

#[rustfmt::skip]
pub(super) const TURKISH: &[(&str, &str)] = &[
    ("Close the capsule sooner", "Kapsülü daha erken kapat"),
    ("A finished capture's capsule closes after 5 seconds instead of 25", "Biten bir kaydın kapsülü 25 yerine 5 saniye sonra kapanır"),
];

#[rustfmt::skip]
pub(super) const ITALIAN: &[(&str, &str)] = &[
    ("Close the capsule sooner", "Chiudi prima la capsula"),
    ("A finished capture's capsule closes after 5 seconds instead of 25", "La capsula di un’acquisizione terminata si chiude dopo 5 secondi invece di 25"),
];

#[rustfmt::skip]
pub(super) const DUTCH: &[(&str, &str)] = &[
    ("Close the capsule sooner", "Capsule eerder sluiten"),
    ("A finished capture's capsule closes after 5 seconds instead of 25", "De capsule van een voltooide opname sluit na 5 seconden in plaats van 25"),
];
