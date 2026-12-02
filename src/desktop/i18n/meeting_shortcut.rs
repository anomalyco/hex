//! Labs › Meeting shortcut strings: the Labs card and the Shortcut row in
//! Meetings › Settings.
//!
//! Not yet reviewed by native speakers, like their neighbouring tables.

/// Columns: Polish, Chinese (Simplified), Japanese, German, Spanish, Ukrainian.
#[rustfmt::skip]
pub(super) const TRANSLATIONS: &[(&str, [&str; 6])] = &[
    ("Meeting shortcut", ["Skrót spotkania", "会议快捷键", "会議のショートカット", "Meeting-Kürzel", "Atajo de reunión", "Скорочення зустрічі"]),
    ("Start or stop recording a meeting with a keyboard shortcut", ["Rozpocznij lub zatrzymaj nagrywanie spotkania skrótem klawiszowym", "使用键盘快捷键开始或停止录制会议", "キーボードショートカットで会議の録音を開始または停止します", "Starte oder beende die Aufnahme eines Meetings per Tastenkürzel", "Inicia o detén la grabación de una reunión con un atajo de teclado", "Починайте або зупиняйте запис зустрічі комбінацією клавіш"]),
    ("Start or stop recording a meeting", ["Rozpocznij lub zatrzymaj nagrywanie spotkania", "开始或停止录制会议", "会議の録音を開始または停止", "Aufnahme eines Meetings starten oder beenden", "Inicia o detén la grabación de una reunión", "Почати або зупинити запис зустрічі"]),
];

pub(super) const FRENCH: &[(&str, &str)] = &[
    ("Meeting shortcut", "Raccourci de réunion"),
    (
        "Start or stop recording a meeting with a keyboard shortcut",
        "Démarre ou arrête l'enregistrement d'une réunion avec un raccourci clavier",
    ),
    (
        "Start or stop recording a meeting",
        "Démarre ou arrête l'enregistrement d'une réunion",
    ),
];

pub(super) const PORTUGUESE: &[(&str, &str)] = &[
    ("Meeting shortcut", "Atalho de reunião"),
    (
        "Start or stop recording a meeting with a keyboard shortcut",
        "Inicia ou para a gravação de uma reunião com um atalho de teclado",
    ),
    (
        "Start or stop recording a meeting",
        "Inicia ou para a gravação de uma reunião",
    ),
];

pub(super) const RUSSIAN: &[(&str, &str)] = &[
    ("Meeting shortcut", "Сочетание для встречи"),
    (
        "Start or stop recording a meeting with a keyboard shortcut",
        "Начинает или останавливает запись встречи сочетанием клавиш",
    ),
    (
        "Start or stop recording a meeting",
        "Начать или остановить запись встречи",
    ),
];

pub(super) const HUNGARIAN: &[(&str, &str)] = &[
    ("Meeting shortcut", "Megbeszélés billentyűparancsa"),
    (
        "Start or stop recording a meeting with a keyboard shortcut",
        "Megbeszélés rögzítésének indítása vagy leállítása billentyűparanccsal",
    ),
    (
        "Start or stop recording a meeting",
        "Megbeszélés rögzítésének indítása vagy leállítása",
    ),
];

pub(super) const TURKISH: &[(&str, &str)] = &[
    ("Meeting shortcut", "Toplantı kısayolu"),
    (
        "Start or stop recording a meeting with a keyboard shortcut",
        "Bir toplantı kaydını klavye kısayoluyla başlatır veya durdurur",
    ),
    (
        "Start or stop recording a meeting",
        "Toplantı kaydını başlatır veya durdurur",
    ),
];
