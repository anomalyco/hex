//! Labs › Dictate from menu bar's strings: the card that turns the lab on and
//! the menu bar row it adds. Kept beside the main table so it stays under the
//! source cap, like `meeting_menu_bar_timer`.
//!
//! Not yet reviewed by native speakers, like their neighbouring tables.

/// Columns: Polish, Chinese (Simplified), Japanese, German, Spanish, Ukrainian.
#[rustfmt::skip]
pub(super) const TRANSLATIONS: &[(&str, [&str; 6])] = &[
    ("Dictate from menu bar", ["Dyktuj z paska menu", "从菜单栏听写", "メニューバーから音声入力", "Über die Menüleiste diktieren", "Dictar desde la barra de menús", "Диктувати з рядка меню"]),
    ("Add Start Dictation to the menu bar, for when the shortcut doesn't reach Hex", ["Dodaj Rozpocznij dyktowanie do paska menu, gdy skrót nie dociera do Hex", "在菜单栏中添加“开始听写”，用于快捷键无法传到 Hex 的时候", "ショートカットが Hex に届かないときのために、メニューバーに「音声入力を開始」を追加します", "Fügt der Menüleiste „Diktat starten“ hinzu, für den Fall, dass das Tastenkürzel Hex nicht erreicht", "Añade Iniciar dictado a la barra de menús, para cuando el atajo no llega a Hex", "Додає «Почати диктування» до рядка меню, коли комбінація клавіш не доходить до Hex"]),
    ("Start dictation", ["Rozpocznij dyktowanie", "开始听写", "音声入力を開始", "Diktat starten", "Iniciar dictado", "Почати диктування"]),
    ("Stop dictation", ["Zatrzymaj dyktowanie", "停止听写", "音声入力を停止", "Diktat beenden", "Detener dictado", "Зупинити диктування"]),
];

pub(super) const FRENCH: &[(&str, &str)] = &[
    ("Dictate from menu bar", "Dicter depuis la barre des menus"),
    (
        "Add Start Dictation to the menu bar, for when the shortcut doesn't reach Hex",
        "Ajoute Démarrer la dictée à la barre des menus, pour quand le raccourci n'atteint pas Hex",
    ),
    ("Start dictation", "Démarrer la dictée"),
    ("Stop dictation", "Arrêter la dictée"),
];

pub(super) const PORTUGUESE: &[(&str, &str)] = &[
    ("Dictate from menu bar", "Ditar pela barra de menus"),
    (
        "Add Start Dictation to the menu bar, for when the shortcut doesn't reach Hex",
        "Adiciona Iniciar ditado à barra de menus, para quando o atalho não chega ao Hex",
    ),
    ("Start dictation", "Iniciar ditado"),
    ("Stop dictation", "Parar ditado"),
];

pub(super) const RUSSIAN: &[(&str, &str)] = &[
    ("Dictate from menu bar", "Диктовать из строки меню"),
    (
        "Add Start Dictation to the menu bar, for when the shortcut doesn't reach Hex",
        "Добавляет «Начать диктовку» в строку меню на случай, когда сочетание клавиш не доходит до Hex",
    ),
    ("Start dictation", "Начать диктовку"),
    ("Stop dictation", "Остановить диктовку"),
];

pub(super) const HUNGARIAN: &[(&str, &str)] = &[
    ("Dictate from menu bar", "Diktálás a menüsorból"),
    (
        "Add Start Dictation to the menu bar, for when the shortcut doesn't reach Hex",
        "Diktálás indítása elem a menüsorban arra az esetre, ha a billentyűparancs nem jut el a Hexhez",
    ),
    ("Start dictation", "Diktálás indítása"),
    ("Stop dictation", "Diktálás leállítása"),
];

pub(super) const TURKISH: &[(&str, &str)] = &[
    ("Dictate from menu bar", "Menü çubuğundan dikte et"),
    (
        "Add Start Dictation to the menu bar, for when the shortcut doesn't reach Hex",
        "Kısayol Hex'e ulaşmadığında kullanmak için menü çubuğuna Dikteyi başlat ekler",
    ),
    ("Start dictation", "Dikteyi başlat"),
    ("Stop dictation", "Dikteyi durdur"),
];
