//! Labs › Refined navigation: its Labs card, view switching, filters,
//! settings drill-ins, and empty states.
//!
//! Not yet reviewed by native speakers, like their neighbouring tables.

/// Columns: Polish, Chinese (Simplified), Japanese, German, Spanish, Ukrainian.
#[rustfmt::skip]
pub(super) const TRANSLATIONS: &[(&str, [&str; 6])] = &[
    ("Refined navigation", ["Udoskonalona nawigacja", "精细导航", "洗練されたナビゲーション", "Verfeinerte Navigation", "Navegación refinada", "Вдосконалена навігація"]),
    ("Underline rail in Labs, drill-in Settings, and anchored split dividers", ["Podkreślony pasek w Labs, ustawienia z wejściem w głąb i zakotwiczone separatory", "Labs 中带下划线的标签栏、深入式设置以及固定式分栏分隔线", "Labs の下線付きタブレール、階層式の設定、固定された分割線", "Unterstrichene Leiste in Labs, verschachtelte Einstellungen und verankerte Trennlinien", "Barra subrayada en Labs, Ajustes con navegación interna y divisores anclados", "Підкреслена панель у Labs, налаштування із заглибленням і закріплені роздільники"]),
    ("Category", ["Kategoria", "类别", "カテゴリ", "Kategorie", "Categoría", "Категорія"]),
    ("View", ["Widok", "视图", "表示", "Ansicht", "Vista", "Вигляд"]),
    ("Show enabled", ["Pokaż włączone", "显示已启用", "有効なものを表示", "Aktivierte anzeigen", "Mostrar activados", "Показати увімкнені"]),
    ("Clear filters", ["Wyczyść filtry", "清除筛选", "フィルターをクリア", "Filter zurücksetzen", "Borrar filtros", "Очистити фільтри"]),
    ("No labs match these filters.", ["Brak eksperymentów pasujących do tych filtrów.", "没有符合这些筛选的实验功能。", "これらのフィルターに一致するラボはありません。", "Keine Labs passen zu diesen Filtern.", "Ningún lab coincide con estos filtros.", "Немає експериментів, що відповідають цим фільтрам."]),
    ("No enabled labs match this search.", ["Brak włączonych eksperymentów pasujących do tego wyszukiwania.", "没有已启用的实验功能符合此搜索。", "この検索に一致する有効なラボはありません。", "Keine aktivierten Labs passen zu dieser Suche.", "Ningún lab activado coincide con esta búsqueda.", "Немає увімкнених експериментів, що відповідають цьому пошуку."]),
    ("No labs are enabled yet.", ["Brak jeszcze włączonych eksperymentów.", "尚未启用任何实验功能。", "有効なラボはまだありません。", "Noch keine Labs aktiviert.", "Aún no hay labs activados.", "Ще не увімкнено жодного експерименту."]),
    ("No labs in this category.", ["Brak eksperymentów w tej kategorii.", "此类别中没有实验功能。", "このカテゴリにラボはありません。", "Keine Labs in dieser Kategorie.", "No hay labs en esta categoría.", "Немає експериментів у цій категорії."]),
    ("No labs match this search.", ["Brak eksperymentów pasujących do tego wyszukiwania.", "没有符合此搜索的实验功能。", "この検索に一致するラボはありません。", "Keine Labs passen zu dieser Suche.", "Ningún lab coincide con esta búsqueda.", "Немає експериментів, що відповідають цьому пошуку."]),
    ("Meeting settings", ["Ustawienia spotkań", "会议设置", "会議の設定", "Einstellungen für Besprechungen", "Ajustes de reuniones", "Налаштування зустрічей"]),
    ("Back to Meetings", ["Wróć do Spotkań", "返回会议", "会議に戻る", "Zurück zu Besprechungen", "Volver a Reuniones", "Назад до Зустрічей"]),
    ("Recordings and annotations appear in History.", ["Nagrania i adnotacje pojawiają się w Historii.", "录音和标注显示在历史记录中。", "録音と注釈は履歴に表示されます。", "Aufnahmen und Annotationen erscheinen im Verlauf.", "Las grabaciones y anotaciones aparecen en Historial.", "Записи й анотації з'являються в Історії."]),
];

#[rustfmt::skip]
pub(super) const FRENCH: &[(&str, &str)] = &[
    ("Refined navigation", "Navigation affinée"),
    ("Underline rail in Labs, drill-in Settings, and anchored split dividers", "Barre soulignée dans Labs, Réglages imbriqués et séparateurs ancrés"),
    ("Category", "Catégorie"),
    ("View", "Vue"),
    ("Show enabled", "Afficher les activés"),
    ("Clear filters", "Effacer les filtres"),
    ("No labs match these filters.", "Aucun lab ne correspond à ces filtres."),
    ("No enabled labs match this search.", "Aucun lab activé ne correspond à cette recherche."),
    ("No labs are enabled yet.", "Aucun lab n’est encore activé."),
    ("No labs in this category.", "Aucun lab dans cette catégorie."),
    ("No labs match this search.", "Aucun lab ne correspond à cette recherche."),
    ("Meeting settings", "Réglages des réunions"),
    ("Back to Meetings", "Retour aux Réunions"),
    ("Recordings and annotations appear in History.", "Les enregistrements et les annotations apparaissent dans l’historique."),
];

#[rustfmt::skip]
pub(super) const PORTUGUESE: &[(&str, &str)] = &[
    ("Refined navigation", "Navegação refinada"),
    ("Underline rail in Labs, drill-in Settings, and anchored split dividers", "Barra sublinhada no Labs, Ajustes com navegação interna e divisores ancorados"),
    ("Category", "Categoria"),
    ("View", "Visualização"),
    ("Show enabled", "Mostrar ativados"),
    ("Clear filters", "Limpar filtros"),
    ("No labs match these filters.", "Nenhum lab corresponde a esses filtros."),
    ("No enabled labs match this search.", "Nenhum lab ativado corresponde a esta busca."),
    ("No labs are enabled yet.", "Nenhum lab ativado ainda."),
    ("No labs in this category.", "Nenhum lab nesta categoria."),
    ("No labs match this search.", "Nenhum lab corresponde a esta busca."),
    ("Meeting settings", "Ajustes de reuniões"),
    ("Back to Meetings", "Voltar para Reuniões"),
    ("Recordings and annotations appear in History.", "Gravações e anotações aparecem no histórico."),
];

#[rustfmt::skip]
pub(super) const RUSSIAN: &[(&str, &str)] = &[
    ("Refined navigation", "Улучшенная навигация"),
    ("Underline rail in Labs, drill-in Settings, and anchored split dividers", "Подчёркнутая панель в Labs, вложенные настройки и закреплённые разделители"),
    ("Category", "Категория"),
    ("View", "Вид"),
    ("Show enabled", "Показать включённые"),
    ("Clear filters", "Очистить фильтры"),
    ("No labs match these filters.", "Нет экспериментов, подходящих под эти фильтры."),
    ("No enabled labs match this search.", "Нет включённых экспериментов, подходящих под этот поиск."),
    ("No labs are enabled yet.", "Пока не включено ни одного эксперимента."),
    ("No labs in this category.", "В этой категории нет экспериментов."),
    ("No labs match this search.", "Нет экспериментов, подходящих под этот поиск."),
    ("Meeting settings", "Настройки встреч"),
    ("Back to Meetings", "Назад к Встречам"),
    ("Recordings and annotations appear in History.", "Записи и аннотации отображаются в Истории."),
];

#[rustfmt::skip]
pub(super) const HUNGARIAN: &[(&str, &str)] = &[
    ("Refined navigation", "Finomított navigáció"),
    ("Underline rail in Labs, drill-in Settings, and anchored split dividers", "Aláhúzott sáv a Labsben, beágyazott Beállítások és rögzített elválasztók"),
    ("Category", "Kategória"),
    ("View", "Nézet"),
    ("Show enabled", "Engedélyezettek megjelenítése"),
    ("Clear filters", "Szűrők törlése"),
    ("No labs match these filters.", "Nincs olyan Labor-funkció, amely megfelel ezeknek a szűrőknek."),
    ("No enabled labs match this search.", "Nincs a keresésnek megfelelő engedélyezett Labor-funkció."),
    ("No labs are enabled yet.", "Még nincs engedélyezett Labor-funkció."),
    ("No labs in this category.", "Ebben a kategóriában nincsenek Labor-funkciók."),
    ("No labs match this search.", "Nincs a keresésnek megfelelő Labor-funkció."),
    ("Meeting settings", "Megbeszélés-beállítások"),
    ("Back to Meetings", "Vissza a Megbeszélésekhez"),
    ("Recordings and annotations appear in History.", "A felvételek és jegyzetek az Előzményekben jelennek meg."),
];

#[rustfmt::skip]
pub(super) const TURKISH: &[(&str, &str)] = &[
    ("Refined navigation", "İyileştirilmiş gezinme"),
    ("Underline rail in Labs, drill-in Settings, and anchored split dividers", "Labs'te altı çizili şerit, iç içe Ayarlar ve sabitlenmiş bölmeler"),
    ("Category", "Kategori"),
    ("View", "Görünüm"),
    ("Show enabled", "Etkin olanları göster"),
    ("Clear filters", "Filtreleri temizle"),
    ("No labs match these filters.", "Bu filtrelerle eşleşen lab yok."),
    ("No enabled labs match this search.", "Bu aramayla eşleşen etkin lab yok."),
    ("No labs are enabled yet.", "Henüz etkin lab yok."),
    ("No labs in this category.", "Bu kategoride lab yok."),
    ("No labs match this search.", "Bu aramayla eşleşen lab yok."),
    ("Meeting settings", "Toplantı ayarları"),
    ("Back to Meetings", "Toplantılar'a dön"),
    ("Recordings and annotations appear in History.", "Kayıtlar ve notlar Geçmiş'te görünür."),
];

#[rustfmt::skip]
pub(super) const ITALIAN: &[(&str, &str)] = &[
    ("Refined navigation", "Navigazione migliorata"),
    ("Underline rail in Labs, drill-in Settings, and anchored split dividers", "Barra sottolineata in Labs, Impostazioni a più livelli e divisori ancorati"),
    ("Category", "Categoria"),
    ("View", "Vista"),
    ("Show enabled", "Mostra attivi"),
    ("Clear filters", "Cancella filtri"),
    ("No labs match these filters.", "Nessun lab corrisponde a questi filtri."),
    ("No enabled labs match this search.", "Nessun lab attivo corrisponde a questa ricerca."),
    ("No labs are enabled yet.", "Ancora nessun lab attivo."),
    ("No labs in this category.", "Nessun lab in questa categoria."),
    ("No labs match this search.", "Nessun lab corrisponde a questa ricerca."),
    ("Meeting settings", "Impostazioni riunioni"),
    ("Back to Meetings", "Torna alle Riunioni"),
    ("Recordings and annotations appear in History.", "Registrazioni e annotazioni compaiono in Cronologia."),
];

#[rustfmt::skip]
pub(super) const DUTCH: &[(&str, &str)] = &[
    ("Refined navigation", "Verfijnde navigatie"),
    ("Underline rail in Labs, drill-in Settings, and anchored split dividers", "Onderstreepte balk in Labs, Instellingen met subniveaus en verankerde scheidingslijnen"),
    ("Category", "Categorie"),
    ("View", "Weergave"),
    ("Show enabled", "Ingeschakelde tonen"),
    ("Clear filters", "Filters wissen"),
    ("No labs match these filters.", "Geen labs komen overeen met deze filters."),
    ("No enabled labs match this search.", "Geen ingeschakelde labs komen overeen met deze zoekopdracht."),
    ("No labs are enabled yet.", "Er zijn nog geen labs ingeschakeld."),
    ("No labs in this category.", "Geen labs in deze categorie."),
    ("No labs match this search.", "Geen labs komen overeen met deze zoekopdracht."),
    ("Meeting settings", "Vergaderinstellingen"),
    ("Back to Meetings", "Terug naar Vergaderingen"),
    ("Recordings and annotations appear in History.", "Opnamen en aantekeningen verschijnen in Geschiedenis."),
];
