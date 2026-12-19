//! Labs › Longer meeting retention: its Labs card and the longer windows
//! Keep meetings and Keep audio offer.
//!
//! Not yet reviewed by native speakers, like their neighbouring tables.

/// Columns: Polish, Chinese (Simplified), Japanese, German, Spanish, Ukrainian.
#[rustfmt::skip]
pub(super) const TRANSLATIONS: &[(&str, [&str; 6])] = &[
    ("Longer meeting retention", ["Dłuższe przechowywanie spotkań", "更长的会议保留时间", "会議の保存期間を延長", "Meetings länger aufbewahren", "Conservar reuniones más tiempo", "Довше зберігання зустрічей"]),
    ("Adds 90 days, 180 days, and 1 year to Keep meetings and Keep audio in Meetings settings.", ["Dodaje 90 dni, 180 dni i 1 rok do opcji Przechowuj spotkania i Przechowuj dźwięk w ustawieniach Spotkań.", "在会议设置的“会议保留时间”和“音频保留时间”中添加 90 天、180 天和 1 年。", "会議の設定の「会議の保存期間」と「音声の保存期間」に 90 日間、180 日間、1 年を追加します。", "Fügt „Meetings behalten“ und „Audio behalten“ in den Meeting-Einstellungen 90 Tage, 180 Tage und 1 Jahr hinzu.", "Añade 90 días, 180 días y 1 año a Conservar reuniones y Conservar audio en los ajustes de Reuniones.", "Додає 90 днів, 180 днів і 1 рік до параметрів «Зберігати зустрічі» та «Зберігати аудіо» в налаштуваннях зустрічей."]),
    ("90 days", ["90 dni", "90 天", "90 日間", "90 Tage", "90 días", "90 днів"]),
    ("180 days", ["180 dni", "180 天", "180 日間", "180 Tage", "180 días", "180 днів"]),
    ("1 year", ["1 rok", "1 年", "1 年", "1 Jahr", "1 año", "1 рік"]),
];

pub(super) const FRENCH: &[(&str, &str)] = &[
    (
        "Longer meeting retention",
        "Conservation prolongée des réunions",
    ),
    (
        "Adds 90 days, 180 days, and 1 year to Keep meetings and Keep audio in Meetings settings.",
        "Ajoute 90 jours, 180 jours et 1 an à Conserver les réunions et Conserver l'audio dans les réglages des réunions.",
    ),
    ("90 days", "90 jours"),
    ("180 days", "180 jours"),
    ("1 year", "1 an"),
];

pub(super) const PORTUGUESE: &[(&str, &str)] = &[
    (
        "Longer meeting retention",
        "Guardar reuniões por mais tempo",
    ),
    (
        "Adds 90 days, 180 days, and 1 year to Keep meetings and Keep audio in Meetings settings.",
        "Adiciona 90 dias, 180 dias e 1 ano a Manter reuniões e Manter áudio nos ajustes de Reuniões.",
    ),
    ("90 days", "90 dias"),
    ("180 days", "180 dias"),
    ("1 year", "1 ano"),
];

pub(super) const RUSSIAN: &[(&str, &str)] = &[
    ("Longer meeting retention", "Более долгое хранение встреч"),
    (
        "Adds 90 days, 180 days, and 1 year to Keep meetings and Keep audio in Meetings settings.",
        "Добавляет 90 дней, 180 дней и 1 год в параметры «Хранить встречи» и «Хранить аудио» в настройках встреч.",
    ),
    ("90 days", "90 дней"),
    ("180 days", "180 дней"),
    ("1 year", "1 год"),
];

pub(super) const HUNGARIAN: &[(&str, &str)] = &[
    (
        "Longer meeting retention",
        "Megbeszélések hosszabb megőrzése",
    ),
    (
        "Adds 90 days, 180 days, and 1 year to Keep meetings and Keep audio in Meetings settings.",
        "A Megbeszélések beállításaiban a Megbeszélések megtartása és a Hang megtartása kiegészül 90 nappal, 180 nappal és 1 évvel.",
    ),
    ("90 days", "90 nap"),
    ("180 days", "180 nap"),
    ("1 year", "1 év"),
];

pub(super) const TURKISH: &[(&str, &str)] = &[
    ("Longer meeting retention", "Toplantıları daha uzun sakla"),
    (
        "Adds 90 days, 180 days, and 1 year to Keep meetings and Keep audio in Meetings settings.",
        "Toplantı ayarlarındaki Toplantıları sakla ve Sesi sakla seçeneklerine 90 gün, 180 gün ve 1 yıl ekler.",
    ),
    ("90 days", "90 gün"),
    ("180 days", "180 gün"),
    ("1 year", "1 yıl"),
];
