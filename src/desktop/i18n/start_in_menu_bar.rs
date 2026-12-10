//! Labs › Start in the menu bar: its Labs card.
//!
//! Not yet reviewed by native speakers, like their neighbouring tables.

/// Columns: Polish, Chinese (Simplified), Japanese, German, Spanish, Ukrainian.
#[rustfmt::skip]
pub(super) const TRANSLATIONS: &[(&str, [&str; 6])] = &[
    ("Start in the menu bar", ["Start w pasku menu", "在菜单栏启动", "メニューバーで起動", "In der Menüleiste starten", "Iniciar en la barra de menús", "Запуск у рядку меню"]),
    ("Hex starts with its window closed and opens it only from the menu bar icon, even with the Dock icon shown", ["Hex uruchamia się z zamkniętym oknem i otwiera je tylko z ikony w pasku menu, nawet gdy ikona w Docku jest widoczna", "Hex 启动时窗口保持关闭，只有从菜单栏图标中选择时才打开，即使程序坞图标已显示", "Hex はウィンドウを閉じたまま起動し、メニューバーのアイコンからだけ開きます（Dock のアイコンが表示されていても）", "Hex startet mit geschlossenem Fenster und öffnet es nur über das Menüleisten-Symbol, auch wenn das Dock-Symbol eingeblendet ist", "Hex se inicia con la ventana cerrada y solo la abre desde el icono de la barra de menús, incluso con el icono del Dock visible", "Hex запускається із закритим вікном і відкриває його лише зі значка в рядку меню, навіть якщо значок у Dock показано"]),
];

pub(super) const FRENCH: &[(&str, &str)] = &[
    ("Start in the menu bar", "Démarrer dans la barre des menus"),
    (
        "Hex starts with its window closed and opens it only from the menu bar icon, even with the Dock icon shown",
        "Hex démarre avec sa fenêtre fermée et ne l'ouvre que depuis l'icône de la barre des menus, même avec l'icône du Dock affichée",
    ),
];

pub(super) const PORTUGUESE: &[(&str, &str)] = &[
    ("Start in the menu bar", "Iniciar na barra de menus"),
    (
        "Hex starts with its window closed and opens it only from the menu bar icon, even with the Dock icon shown",
        "O Hex inicia com a janela fechada e só a abre a partir do ícone da barra de menus, mesmo com o ícone do Dock visível",
    ),
];

pub(super) const RUSSIAN: &[(&str, &str)] = &[
    ("Start in the menu bar", "Запуск в строке меню"),
    (
        "Hex starts with its window closed and opens it only from the menu bar icon, even with the Dock icon shown",
        "Hex запускается с закрытым окном и открывает его только из строки меню, даже если значок в Dock показан",
    ),
];

pub(super) const HUNGARIAN: &[(&str, &str)] = &[
    ("Start in the menu bar", "Indítás a menüsorban"),
    (
        "Hex starts with its window closed and opens it only from the menu bar icon, even with the Dock icon shown",
        "A Hex zárt ablakkal indul, és csak a menüsor ikonjából nyitja meg, akkor is, ha a Dock ikon látszik",
    ),
];

pub(super) const TURKISH: &[(&str, &str)] = &[
    ("Start in the menu bar", "Menü çubuğunda başlat"),
    (
        "Hex starts with its window closed and opens it only from the menu bar icon, even with the Dock icon shown",
        "Hex penceresi kapalı olarak başlar ve pencereyi yalnızca menü çubuğu simgesinden açar, Dock simgesi görünse bile",
    ),
];
