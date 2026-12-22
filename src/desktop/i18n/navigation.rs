//! Labs › Refined navigation: its Labs card and the Category and View labels.
//!
//! Not yet reviewed by native speakers, like their neighbouring tables.

/// Columns: Polish, Chinese (Simplified), Japanese, German, Spanish, Ukrainian.
#[rustfmt::skip]
pub(super) const TRANSLATIONS: &[(&str, [&str; 6])] = &[
    ("Refined navigation", ["Udoskonalona nawigacja", "精细导航", "洗練されたナビゲーション", "Verfeinerte Navigation", "Navegación refinada", "Вдосконалена навігація"]),
    ("Underline rail in Labs, drill-in Settings, and anchored split dividers", ["Podkreślony pasek w Labs, ustawienia z wejściem w głąb i zakotwiczone separatory", "Labs 中带下划线的标签栏、深入式设置以及固定式分栏分隔线", "Labs の下線付きタブレール、階層式の設定、固定された分割線", "Unterstrichene Leiste in Labs, verschachtelte Einstellungen und verankerte Trennlinien", "Barra subrayada en Labs, Ajustes con navegación interna y divisores anclados", "Підкреслена панель у Labs, налаштування із заглибленням і закріплені роздільники"]),
    ("Category", ["Kategoria", "类别", "カテゴリ", "Kategorie", "Categoría", "Категорія"]),
    ("View", ["Widok", "视图", "表示", "Ansicht", "Vista", "Вигляд"]),
];

#[rustfmt::skip]
pub(super) const FRENCH: &[(&str, &str)] = &[
    ("Refined navigation", "Navigation affinée"),
    ("Underline rail in Labs, drill-in Settings, and anchored split dividers", "Barre soulignée dans Labs, Réglages imbriqués et séparateurs ancrés"),
    ("Category", "Catégorie"),
    ("View", "Vue"),
];

#[rustfmt::skip]
pub(super) const PORTUGUESE: &[(&str, &str)] = &[
    ("Refined navigation", "Navegação refinada"),
    ("Underline rail in Labs, drill-in Settings, and anchored split dividers", "Barra sublinhada no Labs, Ajustes com navegação interna e divisores ancorados"),
    ("Category", "Categoria"),
    ("View", "Visualização"),
];

#[rustfmt::skip]
pub(super) const RUSSIAN: &[(&str, &str)] = &[
    ("Refined navigation", "Улучшенная навигация"),
    ("Underline rail in Labs, drill-in Settings, and anchored split dividers", "Подчёркнутая панель в Labs, вложенные настройки и закреплённые разделители"),
    ("Category", "Категория"),
    ("View", "Вид"),
];

#[rustfmt::skip]
pub(super) const HUNGARIAN: &[(&str, &str)] = &[
    ("Refined navigation", "Finomított navigáció"),
    ("Underline rail in Labs, drill-in Settings, and anchored split dividers", "Aláhúzott sáv a Labsben, beágyazott Beállítások és rögzített elválasztók"),
    ("Category", "Kategória"),
    ("View", "Nézet"),
];

#[rustfmt::skip]
pub(super) const TURKISH: &[(&str, &str)] = &[
    ("Refined navigation", "İyileştirilmiş gezinme"),
    ("Underline rail in Labs, drill-in Settings, and anchored split dividers", "Labs'te altı çizili şerit, iç içe Ayarlar ve sabitlenmiş bölmeler"),
    ("Category", "Kategori"),
    ("View", "Görünüm"),
];

#[rustfmt::skip]
pub(super) const ITALIAN: &[(&str, &str)] = &[
    ("Refined navigation", "Navigazione migliorata"),
    ("Underline rail in Labs, drill-in Settings, and anchored split dividers", "Barra sottolineata in Labs, Impostazioni a più livelli e divisori ancorati"),
    ("Category", "Categoria"),
    ("View", "Vista"),
];
