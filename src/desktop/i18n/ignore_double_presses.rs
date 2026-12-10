//! Labs › Ignore double presses: its Labs card.
//!
//! Not yet reviewed by native speakers, like their neighbouring tables.

/// Columns: Polish, Chinese (Simplified), Japanese, German, Spanish, Ukrainian.
#[rustfmt::skip]
pub(super) const TRANSLATIONS: &[(&str, [&str; 6])] = &[
    ("Ignore double presses", ["Ignoruj podwójne naciśnięcia", "忽略重复按下", "二重押しを無視", "Doppelte Tastendrücke ignorieren", "Ignorar pulsaciones dobles", "Ігнорувати подвійні натискання"]),
    ("In Toggle mode, a second press of the dictation shortcut within a quarter second does nothing, for mice and keys that sometimes click twice", ["W trybie przełączania drugie naciśnięcie skrótu dyktowania w ciągu ćwierć sekundy nic nie robi, dla myszy i klawiszy, które czasem klikają dwa razy", "在切换模式下，四分之一秒内再次按下听写快捷键不会有任何作用，适用于有时会连击两次的鼠标和按键", "切り替えモードでは、4分の1秒以内に音声入力のショートカットをもう一度押しても何も起きません。ときどき二重にクリックされるマウスやキー向けです", "Im Umschaltmodus bewirkt ein zweiter Druck auf das Diktierkürzel innerhalb einer Viertelsekunde nichts, für Mäuse und Tasten, die manchmal doppelt klicken", "En el modo alternar, una segunda pulsación del atajo de dictado en menos de un cuarto de segundo no hace nada, para ratones y teclas que a veces hacen doble clic", "У режимі перемикання друге натискання ярлика диктування протягом чверті секунди нічого не робить, для мишей і клавіш, які іноді клацають двічі"]),
];

pub(super) const FRENCH: &[(&str, &str)] = &[
    ("Ignore double presses", "Ignorer les doubles appuis"),
    (
        "In Toggle mode, a second press of the dictation shortcut within a quarter second does nothing, for mice and keys that sometimes click twice",
        "En mode bascule, un second appui sur le raccourci de dictée en moins d'un quart de seconde ne fait rien, pour les souris et touches qui cliquent parfois deux fois",
    ),
];

pub(super) const PORTUGUESE: &[(&str, &str)] = &[
    ("Ignore double presses", "Ignorar toques duplos"),
    (
        "In Toggle mode, a second press of the dictation shortcut within a quarter second does nothing, for mice and keys that sometimes click twice",
        "No modo alternar, um segundo toque no atalho de ditado em menos de um quarto de segundo não faz nada, para ratos e teclas que às vezes clicam duas vezes",
    ),
];

pub(super) const RUSSIAN: &[(&str, &str)] = &[
    ("Ignore double presses", "Игнорировать двойные нажатия"),
    (
        "In Toggle mode, a second press of the dictation shortcut within a quarter second does nothing, for mice and keys that sometimes click twice",
        "В режиме переключения второе нажатие сочетания для диктовки в течение четверти секунды ничего не делает — для мышей и клавиш, которые иногда щёлкают дважды",
    ),
];

pub(super) const HUNGARIAN: &[(&str, &str)] = &[
    (
        "Ignore double presses",
        "Dupla lenyomások figyelmen kívül hagyása",
    ),
    (
        "In Toggle mode, a second press of the dictation shortcut within a quarter second does nothing, for mice and keys that sometimes click twice",
        "Váltó módban a diktálási billentyűparancs negyed másodpercen belüli második lenyomása nem csinál semmit, olyan egerekhez és billentyűkhöz, amelyek néha kétszer kattintanak",
    ),
];

pub(super) const TURKISH: &[(&str, &str)] = &[
    ("Ignore double presses", "Çift basmaları yok say"),
    (
        "In Toggle mode, a second press of the dictation shortcut within a quarter second does nothing, for mice and keys that sometimes click twice",
        "Aç/kapat modunda dikte kısayoluna çeyrek saniye içinde ikinci kez basmak hiçbir şey yapmaz; bazen iki kez tıklayan fareler ve tuşlar için",
    ),
];
