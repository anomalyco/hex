//! Labs › Import audio from the command line: its Labs card.
//!
//! Not yet reviewed by native speakers, like their neighbouring tables.

/// Columns: Polish, Chinese (Simplified), Japanese, German, Spanish, Ukrainian.
#[rustfmt::skip]
pub(super) const TRANSLATIONS: &[(&str, [&str; 6])] = &[
    ("Import audio from the command line", ["Importuj dźwięk z wiersza poleceń", "从命令行导入音频", "コマンドラインから音声を読み込む", "Audio über die Befehlszeile importieren", "Importar audio desde la línea de comandos", "Імпортувати аудіо з командного рядка"]),
    ("Adds hex meetings import, so scripts and Shortcuts can turn an audio file into a meeting, as Import audio… does.", ["Dodaje hex meetings import, dzięki czemu skrypty i Skróty mogą zamienić plik dźwiękowy w spotkanie, tak jak Importuj dźwięk…", "添加 hex meetings import，让脚本和快捷指令像“导入音频…”一样把音频文件变成会议。", "hex meetings import を追加し、スクリプトやショートカットから「音声を読み込む…」と同じように音声ファイルを会議にできます。", "Fügt hex meetings import hinzu, damit Skripte und Kurzbefehle eine Audiodatei wie mit „Audio importieren…“ in ein Meeting verwandeln können.", "Añade hex meetings import para que los scripts y Atajos conviertan un archivo de audio en una reunión, como hace Importar audio…", "Додає hex meetings import, щоб скрипти та Швидкі команди могли перетворити аудіофайл на зустріч, як це робить «Імпортувати аудіо…»."]),
];

pub(super) const FRENCH: &[(&str, &str)] = &[
    (
        "Import audio from the command line",
        "Importer un audio depuis la ligne de commande",
    ),
    (
        "Adds hex meetings import, so scripts and Shortcuts can turn an audio file into a meeting, as Import audio… does.",
        "Ajoute hex meetings import, pour que les scripts et Raccourcis transforment un fichier audio en réunion, comme Importer un audio…",
    ),
];

pub(super) const PORTUGUESE: &[(&str, &str)] = &[
    (
        "Import audio from the command line",
        "Importar áudio pela linha de comando",
    ),
    (
        "Adds hex meetings import, so scripts and Shortcuts can turn an audio file into a meeting, as Import audio… does.",
        "Adiciona hex meetings import, para que scripts e Atalhos transformem um arquivo de áudio em uma reunião, como Importar áudio… faz.",
    ),
];

pub(super) const RUSSIAN: &[(&str, &str)] = &[
    (
        "Import audio from the command line",
        "Импортировать аудио из командной строки",
    ),
    (
        "Adds hex meetings import, so scripts and Shortcuts can turn an audio file into a meeting, as Import audio… does.",
        "Добавляет hex meetings import, чтобы скрипты и Быстрые команды могли превратить аудиофайл во встречу, как «Импортировать аудио…».",
    ),
];

pub(super) const HUNGARIAN: &[(&str, &str)] = &[
    (
        "Import audio from the command line",
        "Hang importálása parancssorból",
    ),
    (
        "Adds hex meetings import, so scripts and Shortcuts can turn an audio file into a meeting, as Import audio… does.",
        "Hozzáadja a hex meetings import parancsot, így a szkriptek és a Parancsok egy hangfájlból megbeszélést készíthetnek, ahogy a Hang importálása… teszi.",
    ),
];

pub(super) const TURKISH: &[(&str, &str)] = &[
    (
        "Import audio from the command line",
        "Komut satırından ses içe aktar",
    ),
    (
        "Adds hex meetings import, so scripts and Shortcuts can turn an audio file into a meeting, as Import audio… does.",
        "hex meetings import komutunu ekler; böylece betikler ve Kestirmeler, Ses içe aktar… gibi bir ses dosyasını toplantıya dönüştürebilir.",
    ),
];
