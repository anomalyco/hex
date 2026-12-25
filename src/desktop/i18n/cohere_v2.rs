//! Cohere Transcribe 2, 2 Nano, and KoASR Nano picker blurbs, kept beside
//! [`super::TRANSLATIONS`] so the main tables stay under the source cap.
//!
//! Columns: Polish, Chinese (Simplified), Japanese, German, Spanish, Ukrainian.

#[rustfmt::skip]
pub(super) const TRANSLATIONS: &[(&str, [&str; 6])] = &[
    ("Cohere 2.0 in 14 languages, with auto-detect and word timing", ["Cohere 2.0 w 14 językach, z wykrywaniem języka i czasem słów", "Cohere 2.0，支持 14 种语言，含自动检测与词级时间戳", "14 言語対応の Cohere 2.0。自動検出と単語タイミング付き", "Cohere 2.0 in 14 Sprachen, mit Spracherkennung und Wortzeiten", "Cohere 2.0 en 14 idiomas, con detección automática y tiempos por palabra", "Cohere 2.0 для 14 мов, з автовизначенням і таймінгом слів"]),
    ("Smaller, faster Cohere 2.0 in 14 languages", ["Mniejszy, szybszy Cohere 2.0 w 14 językach", "更小、更快的 Cohere 2.0，支持 14 种语言", "より小さく高速な 14 言語対応 Cohere 2.0", "Kleineres, schnelleres Cohere 2.0 in 14 Sprachen", "Cohere 2.0 más pequeño y rápido en 14 idiomas", "Менша й швидша Cohere 2.0 для 14 мов"]),
    ("Cohere 2.0 Nano, tuned for Korean mixed with English", ["Cohere 2.0 Nano dostrojony do koreańskiego z wtrąceniami angielskiego", "针对韩语及韩英混说调优的 Cohere 2.0 Nano", "韓国語と英語交じりの韓国語向けに調整した Cohere 2.0 Nano", "Cohere 2.0 Nano, auf Koreanisch mit englischen Einschüben abgestimmt", "Cohere 2.0 Nano, ajustado para coreano mezclado con inglés", "Cohere 2.0 Nano, налаштована для корейської з англійськими вставками"]),
];

pub(super) const FRENCH: &[(&str, &str)] = &[
    (
        "Cohere 2.0 in 14 languages, with auto-detect and word timing",
        "Cohere 2.0 en 14 langues, avec détection auto et horodatage par mot",
    ),
    (
        "Smaller, faster Cohere 2.0 in 14 languages",
        "Cohere 2.0 plus petit et plus rapide en 14 langues",
    ),
    (
        "Cohere 2.0 Nano, tuned for Korean mixed with English",
        "Cohere 2.0 Nano, ajusté pour le coréen mêlé d'anglais",
    ),
];

pub(super) const PORTUGUESE: &[(&str, &str)] = &[
    (
        "Cohere 2.0 in 14 languages, with auto-detect and word timing",
        "Cohere 2.0 em 14 idiomas, com detecção automática e tempo por palavra",
    ),
    (
        "Smaller, faster Cohere 2.0 in 14 languages",
        "Cohere 2.0 menor e mais rápido em 14 idiomas",
    ),
    (
        "Cohere 2.0 Nano, tuned for Korean mixed with English",
        "Cohere 2.0 Nano, ajustado para coreano misturado com inglês",
    ),
];

pub(super) const RUSSIAN: &[(&str, &str)] = &[
    (
        "Cohere 2.0 in 14 languages, with auto-detect and word timing",
        "Cohere 2.0 на 14 языках, с автоопределением и таймингом слов",
    ),
    (
        "Smaller, faster Cohere 2.0 in 14 languages",
        "Более компактная и быстрая Cohere 2.0 на 14 языках",
    ),
    (
        "Cohere 2.0 Nano, tuned for Korean mixed with English",
        "Cohere 2.0 Nano, настроенная для корейского с английскими вставками",
    ),
];

pub(super) const HUNGARIAN: &[(&str, &str)] = &[
    (
        "Cohere 2.0 in 14 languages, with auto-detect and word timing",
        "Cohere 2.0 14 nyelven, automatikus felismeréssel és szóidőzítéssel",
    ),
    (
        "Smaller, faster Cohere 2.0 in 14 languages",
        "Kisebb, gyorsabb Cohere 2.0 14 nyelven",
    ),
    (
        "Cohere 2.0 Nano, tuned for Korean mixed with English",
        "Cohere 2.0 Nano, koreaira hangolva, angol betétekkel",
    ),
];

pub(super) const TURKISH: &[(&str, &str)] = &[
    (
        "Cohere 2.0 in 14 languages, with auto-detect and word timing",
        "14 dilde Cohere 2.0, otomatik dil algılama ve kelime zamanlamasıyla",
    ),
    (
        "Smaller, faster Cohere 2.0 in 14 languages",
        "14 dilde daha küçük ve daha hızlı Cohere 2.0",
    ),
    (
        "Cohere 2.0 Nano, tuned for Korean mixed with English",
        "İngilizce karışık Korece için ayarlanmış Cohere 2.0 Nano",
    ),
];
