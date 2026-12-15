//! Settings search: the sidebar field (Labs › Inline settings search in sidebar), its
//! results, and its Labs card. Not yet reviewed by native speakers, like
//! their neighbouring tables.

/// Columns: Polish, Chinese (Simplified), Japanese, German, Spanish, Ukrainian.
#[rustfmt::skip]
pub(super) const TRANSLATIONS: &[(&str, [&str; 6])] = &[
    ("Inline settings search in sidebar", ["Wyszukiwanie ustawień w pasku bocznym", "边栏内设置搜索", "サイドバー内の設定検索", "Einstellungssuche direkt in der Seitenleiste", "Búsqueda de ajustes en la barra lateral", "Пошук налаштувань у бічній панелі"]),
    ("Type in the sidebar to search every setting. Results replace the sidebar until you clear them", ["Pisz w pasku bocznym, aby przeszukać wszystkie ustawienia. Wyniki zastępują pasek boczny, dopóki ich nie wyczyścisz", "在边栏中输入即可搜索所有设置。结果会替换边栏，直到你清除搜索内容", "サイドバーに入力すると、すべての設定を検索できます。結果はクリアするまでサイドバーに表示されます", "Tippe in der Seitenleiste, um alle Einstellungen zu durchsuchen. Die Ergebnisse ersetzen die Seitenleiste, bis du sie leerst", "Escribe en la barra lateral para buscar en todos los ajustes. Los resultados sustituyen a la barra lateral hasta que los borres", "Пишіть у бічній панелі, щоб шукати серед усіх налаштувань. Результати замінюють бічну панель, доки ви їх не очистите"]),
    ("Meetings is off", ["Spotkania są wyłączone", "会议已关闭", "会議はオフです", "Besprechungen sind aus", "Las reuniones están desactivadas", "Зустрічі вимкнено"]),
    ("Annotate is off", ["Adnotacje są wyłączone", "Annotate 已关闭", "Annotate はオフです", "Annotate ist aus", "Annotate está desactivado", "Annotate вимкнено"]),
    ("Hex is still saving what you typed. Try again in a moment.", ["Hex wciąż zapisuje to, co wpisano. Spróbuj ponownie za chwilę.", "Hex 仍在保存你输入的内容。请稍后再试。", "Hex はまだ入力内容を保存しています。しばらくしてからもう一度お試しください。", "Hex speichert deine Eingabe noch. Versuche es gleich noch einmal.", "Hex aún está guardando lo que escribiste. Inténtalo de nuevo en un momento.", "Hex ще зберігає введене. Спробуйте ще раз за мить."]),
    ("1 result", ["1 wynik", "1 个结果", "1 件の結果", "1 Ergebnis", "1 resultado", "1 результат"]),
    ("{} results", ["Wyniki: {}", "{} 个结果", "{} 件の結果", "{} Ergebnisse", "{} resultados", "Результатів: {}"]),
    ("Show all {} labs", ["Pokaż wszystkie laboratoria ({})", "显示全部 {} 个实验功能", "ラボをすべて表示（{} 件）", "Alle {} Labs anzeigen", "Mostrar los {} labs", "Показати всі лабораторії ({})"]),
];

pub(super) const FRENCH: &[(&str, &str)] = &[
    (
        "Inline settings search in sidebar",
        "Recherche de réglages dans la barre latérale",
    ),
    (
        "Type in the sidebar to search every setting. Results replace the sidebar until you clear them",
        "Tapez dans la barre latérale pour rechercher dans tous les réglages. Les résultats remplacent la barre latérale jusqu'à ce que vous les effaciez",
    ),
    ("Meetings is off", "Les réunions sont désactivées"),
    ("Annotate is off", "Annotate est désactivé"),
    (
        "Hex is still saving what you typed. Try again in a moment.",
        "Hex enregistre encore ce que vous avez saisi. Réessayez dans un instant.",
    ),
    ("1 result", "1 résultat"),
    ("{} results", "{} résultats"),
    ("Show all {} labs", "Afficher les {} Labs"),
];

pub(super) const PORTUGUESE: &[(&str, &str)] = &[
    (
        "Inline settings search in sidebar",
        "Pesquisa de ajustes na barra lateral",
    ),
    (
        "Type in the sidebar to search every setting. Results replace the sidebar until you clear them",
        "Digite na barra lateral para pesquisar em todos os ajustes. Os resultados substituem a barra lateral até você limpá-los",
    ),
    ("Meetings is off", "As reuniões estão desativadas"),
    ("Annotate is off", "O Annotate está desativado"),
    (
        "Hex is still saving what you typed. Try again in a moment.",
        "O Hex ainda está salvando o que você digitou. Tente de novo em instantes.",
    ),
    ("1 result", "1 resultado"),
    ("{} results", "{} resultados"),
    ("Show all {} labs", "Mostrar todos os {} Labs"),
];

pub(super) const RUSSIAN: &[(&str, &str)] = &[
    (
        "Inline settings search in sidebar",
        "Поиск настроек на боковой панели",
    ),
    (
        "Type in the sidebar to search every setting. Results replace the sidebar until you clear them",
        "Введите запрос на боковой панели, чтобы искать по всем настройкам. Результаты заменяют боковую панель, пока вы их не очистите",
    ),
    ("Meetings is off", "Встречи выключены"),
    ("Annotate is off", "Annotate выключен"),
    (
        "Hex is still saving what you typed. Try again in a moment.",
        "Hex всё ещё сохраняет введённое. Повторите попытку через мгновение.",
    ),
    ("1 result", "1 результат"),
    ("{} results", "Результатов: {}"),
    ("Show all {} labs", "Показать все лаборатории ({})"),
];

pub(super) const HUNGARIAN: &[(&str, &str)] = &[
    (
        "Inline settings search in sidebar",
        "Beállítások keresése az oldalsávban",
    ),
    (
        "Type in the sidebar to search every setting. Results replace the sidebar until you clear them",
        "Gépeljen az oldalsávba, hogy minden beállításban keressen. A találatok felváltják az oldalsávot, amíg ki nem törli őket",
    ),
    ("Meetings is off", "A megbeszélések ki vannak kapcsolva"),
    ("Annotate is off", "Az Annotálás ki van kapcsolva"),
    (
        "Hex is still saving what you typed. Try again in a moment.",
        "A Hex még menti a beírt szöveget. Próbálja újra egy pillanat múlva.",
    ),
    ("1 result", "1 találat"),
    ("{} results", "{} találat"),
    ("Show all {} labs", "Összes {} Labor megjelenítése"),
];

pub(super) const TURKISH: &[(&str, &str)] = &[
    (
        "Inline settings search in sidebar",
        "Kenar çubuğunda ayar arama",
    ),
    (
        "Type in the sidebar to search every setting. Results replace the sidebar until you clear them",
        "Tüm ayarlarda aramak için kenar çubuğuna yazın. Sonuçlar, siz temizleyene kadar kenar çubuğunun yerini alır",
    ),
    ("Meetings is off", "Toplantılar kapalı"),
    ("Annotate is off", "Annotate kapalı"),
    (
        "Hex is still saving what you typed. Try again in a moment.",
        "Hex yazdıklarınızı hâlâ kaydediyor. Birazdan tekrar deneyin.",
    ),
    ("1 result", "1 sonuç"),
    ("{} results", "{} sonuç"),
    ("Show all {} labs", "Tüm {} labı göster"),
];
