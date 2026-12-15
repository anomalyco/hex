//! Copy for the desktop settings groups and previews.
//!
//! Columns: Polish, Simplified Chinese, Japanese, German, Spanish, Ukrainian.

#[rustfmt::skip]
pub(super) const TRANSLATIONS: &[(&str, [&str; 6])] = &[
    ("Audio", ["Dźwięk", "音频", "オーディオ", "Audio", "Audio", "Аудіо"]),
    ("Pasting", ["Wklejanie", "粘贴", "貼り付け", "Einfügen", "Pegado", "Вставлення"]),
    ("Preview", ["Podgląd", "预览", "プレビュー", "Vorschau", "Vista previa", "Перегляд"]),
    ("The preview only applies word replacements and built-in steps", ["Podgląd uwzględnia tylko zamianę słów i wbudowane kroki", "预览只应用词语替换和内置步骤", "プレビューには単語の置換と組み込みの処理のみが反映されます", "Die Vorschau berücksichtigt nur Wortersetzungen und integrierte Schritte", "La vista previa solo aplica sustituciones de palabras y pasos integrados", "Попередній перегляд враховує лише заміни слів і вбудовані кроки"]),
    ("Shortening this period immediately removes older dictations", ["Skrócenie tego okresu od razu usuwa starsze dyktowania", "缩短保留期限会立即删除超出期限的听写记录", "保存期間を短くすると、期間を過ぎた音声入力の履歴はすぐに削除されます", "Wenn du den Zeitraum verkürzt, werden ältere Diktate sofort gelöscht", "Al acortar este plazo se eliminan de inmediato los dictados anteriores al nuevo límite", "Якщо скоротити цей термін, давніші диктування буде видалено відразу"]),
    ("Audio moves to the Trash with its meeting after {}", ["Dźwięk trafi do Kosza wraz ze spotkaniem po upływie {}", "{}后，音频会随会议一起移到废纸篓", "{}後に音声も会議と一緒にゴミ箱に移動します", "Nach {} wird das Audio mit dem Meeting in den Papierkorb verschoben", "El audio se mueve a la papelera junto con la reunión después de {}", "Через {} аудіо разом із зустріччю буде переміщено до Смітника"]),
    ("The mic stays open for {} after each dictation", ["Mikrofon pozostaje włączony przez {} po każdym dyktowaniu", "每次听写结束后，麦克风会继续开启{}", "音声入力が終わるたびに、マイクはさらに{}間オンのままになります", "Das Mikrofon bleibt nach jedem Diktat noch {} eingeschaltet", "El micrófono sigue activo {} después de cada dictado", "Після кожного диктування мікрофон залишається ввімкненим ще {}"]),
    ("This shortcut is already in use. Choose another to turn on Annotate.", ["Ten skrót jest zajęty. Wybierz inny, aby włączyć adnotacje.", "此快捷键已被使用。请另选一个以开启标注。", "このショートカットは使用中です。注釈をオンにするには別のものを選んでください。", "Dieses Kürzel ist belegt. Wähle ein anderes, um Anmerkungen zu aktivieren.", "Este atajo ya está en uso. Elige otro para activar las anotaciones.", "Це скорочення вже використовується. Виберіть інше, щоб увімкнути анотації."]),
];

#[rustfmt::skip]
pub(super) const FRENCH: &[(&str, &str)] = &[
    ("Audio", "Audio"),
    ("Pasting", "Collage"),
    ("Preview", "Aperçu"),
    ("The preview only applies word replacements and built-in steps", "L’aperçu applique uniquement les remplacements de mots et les étapes intégrées"),
    ("Shortening this period immediately removes older dictations", "Réduire cette durée supprime immédiatement les dictées plus anciennes"),
    ("Audio moves to the Trash with its meeting after {}", "L’audio est placé dans la corbeille avec la réunion au bout de {}"),
    ("The mic stays open for {} after each dictation", "Le micro reste ouvert pendant {} après chaque dictée"),
    ("This shortcut is already in use. Choose another to turn on Annotate.", "Ce raccourci est déjà utilisé. Choisissez-en un autre pour activer les annotations."),
];

#[rustfmt::skip]
pub(super) const PORTUGUESE: &[(&str, &str)] = &[
    ("Audio", "Áudio"),
    ("Pasting", "Colagem"),
    ("Preview", "Prévia"),
    ("The preview only applies word replacements and built-in steps", "A prévia só aplica substituições de palavras e etapas integradas"),
    ("Shortening this period immediately removes older dictations", "Reduzir esse período remove imediatamente os ditados mais antigos"),
    ("Audio moves to the Trash with its meeting after {}", "O áudio vai para o Lixo com a reunião após {}"),
    ("The mic stays open for {} after each dictation", "O microfone fica ligado por {} após cada ditado"),
    ("This shortcut is already in use. Choose another to turn on Annotate.", "Este atalho já está em uso. Escolha outro para ativar as anotações."),
];

#[rustfmt::skip]
pub(super) const RUSSIAN: &[(&str, &str)] = &[
    ("Audio", "Звук"),
    ("Pasting", "Вставка"),
    ("Preview", "Предпросмотр"),
    ("The preview only applies word replacements and built-in steps", "Предпросмотр учитывает только замены слов и встроенные шаги"),
    ("Shortening this period immediately removes older dictations", "При сокращении срока более старые диктовки сразу удаляются"),
    ("Audio moves to the Trash with its meeting after {}", "Через {} аудиозапись попадёт в Корзину вместе со встречей"),
    ("The mic stays open for {} after each dictation", "После каждой диктовки микрофон остаётся включённым ещё {}"),
    ("This shortcut is already in use. Choose another to turn on Annotate.", "Это сочетание клавиш уже используется. Выберите другое, чтобы включить аннотации."),
];

#[rustfmt::skip]
pub(super) const HUNGARIAN: &[(&str, &str)] = &[
    ("Audio", "Hang"),
    ("Pasting", "Beillesztés"),
    ("Preview", "Előnézet"),
    ("The preview only applies word replacements and built-in steps", "Az előnézet csak a szócseréket és a beépített lépéseket alkalmazza"),
    ("Shortening this period immediately removes older dictations", "Az időtartam lerövidítése azonnal törli a régebbi diktálásokat"),
    ("Audio moves to the Trash with its meeting after {}", "A hangfelvétel a megbeszéléssel együtt a Kukába kerül {} elteltével"),
    ("The mic stays open for {} after each dictation", "A mikrofon minden diktálás után még ennyi ideig bekapcsolva marad: {}"),
    ("This shortcut is already in use. Choose another to turn on Annotate.", "Ez a billentyűparancs foglalt. A megjegyzések bekapcsolásához válasszon másikat."),
];

#[rustfmt::skip]
pub(super) const TURKISH: &[(&str, &str)] = &[
    ("Audio", "Ses"),
    ("Pasting", "Yapıştırma"),
    ("Preview", "Önizleme"),
    ("The preview only applies word replacements and built-in steps", "Önizlemede yalnızca sözcük değişiklikleri ve yerleşik adımlar uygulanır"),
    ("Shortening this period immediately removes older dictations", "Bu süreyi kısalttığınızda daha eski dikteler hemen silinir"),
    ("Audio moves to the Trash with its meeting after {}", "{} sonra ses kaydı toplantıyla birlikte Çöp Sepeti’ne taşınır"),
    ("The mic stays open for {} after each dictation", "Her dikteden sonra mikrofon {} daha açık kalır"),
    ("This shortcut is already in use. Choose another to turn on Annotate.", "Bu kısayol kullanımda. Açıklama eklemeyi açmak için başka bir kısayol seçin."),
];
