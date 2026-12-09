//! Labs › Pick the microphone from the CLI strings: the Labs card title and
//! summary.
//!
//! Not yet reviewed by native speakers, like their neighbouring tables.

/// Columns: Polish, Chinese (Simplified), Japanese, German, Spanish, Ukrainian.
#[rustfmt::skip]
pub(super) const TRANSLATIONS: &[(&str, [&str; 6])] = &[
    ("Pick the microphone from the CLI", ["Wybór mikrofonu z wiersza poleceń", "从命令行选择麦克风", "CLI からマイクを選ぶ", "Mikrofon über die Befehlszeile wählen", "Elegir el micrófono desde la línea de comandos", "Вибір мікрофона з командного рядка"]),
    ("`hex dictation start --mic <name>` records that dictation from the microphone named. Your saved microphone stays.", ["`hex dictation start --mic <name>` nagrywa to dyktowanie z podanego mikrofonu. Zapisany mikrofon się nie zmienia.", "`hex dictation start --mic <name>` 会用指定的麦克风录制这次听写。已保存的麦克风保持不变。", "`hex dictation start --mic <name>` は、その音声入力を指定したマイクで録音します。保存したマイクは変わりません", "`hex dictation start --mic <name>` nimmt dieses Diktat mit dem genannten Mikrofon auf. Dein gespeichertes Mikrofon bleibt.", "`hex dictation start --mic <name>` graba ese dictado con el micrófono indicado. Tu micrófono guardado no cambia.", "`hex dictation start --mic <name>` записує це диктування з указаного мікрофона. Збережений мікрофон не змінюється."]),
];

pub(super) const FRENCH: &[(&str, &str)] = &[
    (
        "Pick the microphone from the CLI",
        "Choisir le micro depuis la ligne de commande",
    ),
    (
        "`hex dictation start --mic <name>` records that dictation from the microphone named. Your saved microphone stays.",
        "`hex dictation start --mic <name>` enregistre cette dictée avec le micro indiqué. Votre micro enregistré reste le même.",
    ),
];

pub(super) const PORTUGUESE: &[(&str, &str)] = &[
    (
        "Pick the microphone from the CLI",
        "Escolher o microfone pela linha de comando",
    ),
    (
        "`hex dictation start --mic <name>` records that dictation from the microphone named. Your saved microphone stays.",
        "`hex dictation start --mic <name>` grava esse ditado com o microfone indicado. O microfone salvo continua o mesmo.",
    ),
];

pub(super) const RUSSIAN: &[(&str, &str)] = &[
    (
        "Pick the microphone from the CLI",
        "Выбор микрофона из командной строки",
    ),
    (
        "`hex dictation start --mic <name>` records that dictation from the microphone named. Your saved microphone stays.",
        "`hex dictation start --mic <name>` записывает эту диктовку с указанного микрофона. Сохранённый микрофон не меняется.",
    ),
];

pub(super) const HUNGARIAN: &[(&str, &str)] = &[
    (
        "Pick the microphone from the CLI",
        "Mikrofon választása a parancssorból",
    ),
    (
        "`hex dictation start --mic <name>` records that dictation from the microphone named. Your saved microphone stays.",
        "A `hex dictation start --mic <name>` a megnevezett mikrofonról rögzíti azt a diktálást. A mentett mikrofon nem változik.",
    ),
];

pub(super) const TURKISH: &[(&str, &str)] = &[
    (
        "Pick the microphone from the CLI",
        "Mikrofonu komut satırından seç",
    ),
    (
        "`hex dictation start --mic <name>` records that dictation from the microphone named. Your saved microphone stays.",
        "`hex dictation start --mic <name>` o dikteyi adı verilen mikrofondan kaydeder. Kayıtlı mikrofonunuz değişmez.",
    ),
];
