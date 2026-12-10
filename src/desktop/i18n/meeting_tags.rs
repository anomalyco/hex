//! Labs › Meeting tags strings: the Labs card, a recording's tags and their
//! editor, and the Recordings list's tag filter.
//!
//! Not yet reviewed by native speakers, like their neighbouring tables.

/// Columns: Polish, Chinese (Simplified), Japanese, German, Spanish, Ukrainian.
#[rustfmt::skip]
pub(super) const TRANSLATIONS: &[(&str, [&str; 6])] = &[
    ("Meeting tags", ["Tagi spotkań", "会议标签", "会議のタグ", "Meeting-Tags", "Etiquetas de reuniones", "Теги зустрічей"]),
    ("Tag recordings with your own labels, filter the list by tag, and keep tags in the exported Markdown", ["Oznaczaj nagrania własnymi tagami, filtruj listę według tagu i zachowuj tagi w eksportowanym Markdownie", "用你自己的标签标记录音，按标签筛选列表，并在导出的 Markdown 中保留标签", "録音に自分のタグを付け、タグで一覧を絞り込み、書き出した Markdown にタグを残します", "Versieh Aufnahmen mit eigenen Tags, filtere die Liste nach Tag und behalte Tags im exportierten Markdown", "Etiqueta las grabaciones con tus propias etiquetas, filtra la lista por etiqueta y conserva las etiquetas en el Markdown exportado", "Позначайте записи власними тегами, фільтруйте список за тегом і зберігайте теги в експортованому Markdown"]),
    ("Tags", ["Tagi", "标签", "タグ", "Tags", "Etiquetas", "Теги"]),
    ("Add tag", ["Dodaj tag", "添加标签", "タグを追加", "Tag hinzufügen", "Añadir etiqueta", "Додати тег"]),
    ("Edit tags", ["Edytuj tagi", "编辑标签", "タグを編集", "Tags bearbeiten", "Editar etiquetas", "Редагувати теги"]),
    ("Remove {}", ["Usuń {}", "移除 {}", "{} を削除", "{} entfernen", "Quitar {}", "Вилучити {}"]),
    ("Add “{}”", ["Dodaj „{}”", "添加“{}”", "「{}」を追加", "„{}“ hinzufügen", "Añadir «{}»", "Додати «{}»"]),
    ("Show recordings with this tag", ["Pokaż nagrania z tym tagiem", "显示带有此标签的录音", "このタグの録音を表示", "Aufnahmen mit diesem Tag anzeigen", "Mostrar grabaciones con esta etiqueta", "Показати записи з цим тегом"]),
    ("All recordings", ["Wszystkie nagrania", "所有录音", "すべての録音", "Alle Aufnahmen", "Todas las grabaciones", "Усі записи"]),
    ("Filter by tag", ["Filtruj według tagu", "按标签筛选", "タグで絞り込む", "Nach Tag filtern", "Filtrar por etiqueta", "Фільтрувати за тегом"]),
];

pub(super) const FRENCH: &[(&str, &str)] = &[
    ("Meeting tags", "Étiquettes de réunion"),
    (
        "Tag recordings with your own labels, filter the list by tag, and keep tags in the exported Markdown",
        "Étiquetez les enregistrements avec vos propres libellés, filtrez la liste par étiquette et gardez les étiquettes dans le Markdown exporté",
    ),
    ("Tags", "Étiquettes"),
    ("Add tag", "Ajouter une étiquette"),
    ("Edit tags", "Modifier les étiquettes"),
    ("Remove {}", "Retirer {}"),
    ("Add “{}”", "Ajouter « {} »"),
    (
        "Show recordings with this tag",
        "Afficher les enregistrements avec cette étiquette",
    ),
    ("All recordings", "Tous les enregistrements"),
    ("Filter by tag", "Filtrer par étiquette"),
];

pub(super) const PORTUGUESE: &[(&str, &str)] = &[
    ("Meeting tags", "Tags de reunião"),
    (
        "Tag recordings with your own labels, filter the list by tag, and keep tags in the exported Markdown",
        "Marque gravações com suas próprias tags, filtre a lista por tag e mantenha as tags no Markdown exportado",
    ),
    ("Tags", "Tags"),
    ("Add tag", "Adicionar tag"),
    ("Edit tags", "Editar tags"),
    ("Remove {}", "Remover {}"),
    ("Add “{}”", "Adicionar “{}”"),
    (
        "Show recordings with this tag",
        "Mostrar gravações com esta tag",
    ),
    ("All recordings", "Todas as gravações"),
    ("Filter by tag", "Filtrar por tag"),
];

pub(super) const RUSSIAN: &[(&str, &str)] = &[
    ("Meeting tags", "Теги встреч"),
    (
        "Tag recordings with your own labels, filter the list by tag, and keep tags in the exported Markdown",
        "Отмечайте записи своими тегами, фильтруйте список по тегу и сохраняйте теги в экспортированном Markdown",
    ),
    ("Tags", "Теги"),
    ("Add tag", "Добавить тег"),
    ("Edit tags", "Изменить теги"),
    ("Remove {}", "Убрать {}"),
    ("Add “{}”", "Добавить «{}»"),
    (
        "Show recordings with this tag",
        "Показать записи с этим тегом",
    ),
    ("All recordings", "Все записи"),
    ("Filter by tag", "Фильтр по тегу"),
];

pub(super) const HUNGARIAN: &[(&str, &str)] = &[
    ("Meeting tags", "Megbeszélés-címkék"),
    (
        "Tag recordings with your own labels, filter the list by tag, and keep tags in the exported Markdown",
        "Lássa el a felvételeket saját címkékkel, szűrje a listát címke szerint, és őrizze meg a címkéket az exportált Markdownban",
    ),
    ("Tags", "Címkék"),
    ("Add tag", "Címke hozzáadása"),
    ("Edit tags", "Címkék szerkesztése"),
    ("Remove {}", "{} eltávolítása"),
    ("Add “{}”", "„{}” hozzáadása"),
    (
        "Show recordings with this tag",
        "Az ezzel a címkével ellátott felvételek",
    ),
    ("All recordings", "Minden felvétel"),
    ("Filter by tag", "Szűrés címke szerint"),
];

pub(super) const TURKISH: &[(&str, &str)] = &[
    ("Meeting tags", "Toplantı etiketleri"),
    (
        "Tag recordings with your own labels, filter the list by tag, and keep tags in the exported Markdown",
        "Kayıtları kendi etiketlerinizle etiketleyin, listeyi etikete göre filtreleyin ve etiketleri dışa aktarılan Markdown'da tutun",
    ),
    ("Tags", "Etiketler"),
    ("Add tag", "Etiket ekle"),
    ("Edit tags", "Etiketleri düzenle"),
    ("Remove {}", "{} kaldır"),
    ("Add “{}”", "“{}” ekle"),
    (
        "Show recordings with this tag",
        "Bu etiketli kayıtları göster",
    ),
    ("All recordings", "Tüm kayıtlar"),
    ("Filter by tag", "Etikete göre filtrele"),
];
