//! Labs › Space after dictation strings: the Labs card title and summary.
//!
//! Not yet reviewed by native speakers, like their neighbouring tables.

/// Columns: Polish, Chinese (Simplified), Japanese, German, Spanish, Ukrainian.
#[rustfmt::skip]
pub(super) const TRANSLATIONS: &[(&str, [&str; 6])] = &[
    ("Space after dictation", ["Spacja po dyktowaniu", "听写后加空格", "音声入力の後にスペース", "Leerzeichen nach dem Diktat", "Espacio después del dictado", "Пробіл після диктування"]),
    ("Add a space after each pasted dictation, so whatever comes next starts apart from it", ["Dodaje spację po każdym wklejonym dyktowaniu, aby oddzielić dalszy tekst", "在每次粘贴的听写后添加空格，与后面的内容隔开", "貼り付けた音声入力の後に毎回スペースを入れ、続く文字と区切ります", "Fügt nach jedem eingefügten Diktat ein Leerzeichen ein, damit der folgende Text abgesetzt ist", "Añade un espacio después de cada dictado pegado, para separar lo que venga a continuación", "Додає пробіл після кожного вставленого диктування, щоб відокремити наступний текст"]),
];

pub(super) const FRENCH: &[(&str, &str)] = &[
    ("Space after dictation", "Espace après la dictée"),
    (
        "Add a space after each pasted dictation, so whatever comes next starts apart from it",
        "Ajoute une espace après chaque dictée collée, pour que la suite en soit séparée",
    ),
];

pub(super) const PORTUGUESE: &[(&str, &str)] = &[
    ("Space after dictation", "Espaço depois do ditado"),
    (
        "Add a space after each pasted dictation, so whatever comes next starts apart from it",
        "Adiciona um espaço depois de cada ditado colado, para separar o que vier em seguida",
    ),
];

pub(super) const RUSSIAN: &[(&str, &str)] = &[
    ("Space after dictation", "Пробел после диктовки"),
    (
        "Add a space after each pasted dictation, so whatever comes next starts apart from it",
        "Добавляет пробел после каждой вставленной диктовки, чтобы отделить следующий текст",
    ),
];

pub(super) const HUNGARIAN: &[(&str, &str)] = &[
    ("Space after dictation", "Szóköz a diktálás után"),
    (
        "Add a space after each pasted dictation, so whatever comes next starts apart from it",
        "Szóközt tesz minden beillesztett diktálás után, hogy a folytatás külön álljon",
    ),
];

pub(super) const TURKISH: &[(&str, &str)] = &[
    ("Space after dictation", "Dikteden sonra boşluk"),
    (
        "Add a space after each pasted dictation, so whatever comes next starts apart from it",
        "Yapıştırılan her dikteden sonra boşluk ekler, böylece sonraki metin ayrı başlar",
    ),
];
