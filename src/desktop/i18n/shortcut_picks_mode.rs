//! Labs › Each shortcut picks a mode: the Labs card and the extra
//! dictation rows' mode picker.
//!
//! Not yet reviewed by native speakers, like their neighbouring tables.

/// Columns: Polish, Chinese (Simplified), Japanese, German, Spanish, Ukrainian.
#[rustfmt::skip]
pub(super) const TRANSLATIONS: &[(&str, [&str; 6])] = &[
    ("Each shortcut picks a mode", ["Każdy skrót wybiera tryb", "每个快捷键选择一种模式", "ショートカットごとにモードを選ぶ", "Jedes Kürzel wählt einen Modus", "Cada atajo elige un modo", "Кожне скорочення обирає режим"]),
    ("Give each extra dictation shortcut its own mode, so its dictations use that mode's vocabulary, replacements, and rewrite instead of the ones matching the app in front", ["Nadaj każdemu dodatkowemu skrótowi dyktowania własny tryb, aby jego dyktowania używały słownictwa, zamian i przepisywania tego trybu zamiast tych dopasowanych do aplikacji na wierzchu", "为每个额外听写快捷键指定一种模式，让它的听写使用该模式的词汇、替换和改写，而不是匹配前台应用的那些", "追加の音声入力ショートカットごとにモードを指定すると、その音声入力は前面のアプリに合うものではなく、そのモードの用語・置換・書き換えを使います", "Gib jedem zusätzlichen Diktat-Kürzel einen eigenen Modus, damit sein Diktat das Vokabular, die Ersetzungen und das Umschreiben dieses Modus nutzt statt derer, die zur App im Vordergrund passen", "Da a cada atajo de dictado adicional su propio modo, para que sus dictados usen el vocabulario, los reemplazos y la reescritura de ese modo en lugar de los que coinciden con la app en primer plano", "Надайте кожному додатковому скороченню диктування власний режим, щоб його диктування використовували словник, заміни й переписування цього режиму, а не ті, що відповідають застосунку на передньому плані"]),
    ("Dictation mode", ["Tryb dyktowania", "听写模式", "音声入力のモード", "Diktatmodus", "Modo de dictado", "Режим диктування"]),
    ("The app's mode", ["Tryb aplikacji", "应用的模式", "アプリのモード", "Modus der App", "Modo de la app", "Режим застосунку"]),
];

pub(super) const FRENCH: &[(&str, &str)] = &[
    (
        "Each shortcut picks a mode",
        "Chaque raccourci choisit un mode",
    ),
    (
        "Give each extra dictation shortcut its own mode, so its dictations use that mode's vocabulary, replacements, and rewrite instead of the ones matching the app in front",
        "Donnez à chaque raccourci de dictée supplémentaire son propre mode, pour que ses dictées utilisent le vocabulaire, les remplacements et la réécriture de ce mode plutôt que ceux de l'app au premier plan",
    ),
    ("Dictation mode", "Mode de dictée"),
    ("The app's mode", "Mode de l'app"),
];

pub(super) const PORTUGUESE: &[(&str, &str)] = &[
    ("Each shortcut picks a mode", "Cada atalho escolhe um modo"),
    (
        "Give each extra dictation shortcut its own mode, so its dictations use that mode's vocabulary, replacements, and rewrite instead of the ones matching the app in front",
        "Dê a cada atalho de ditado extra seu próprio modo, para que seus ditados usem o vocabulário, as substituições e a reescrita desse modo em vez dos que correspondem ao app em primeiro plano",
    ),
    ("Dictation mode", "Modo de ditado"),
    ("The app's mode", "Modo do app"),
];

pub(super) const RUSSIAN: &[(&str, &str)] = &[
    (
        "Each shortcut picks a mode",
        "Каждое сокращение выбирает режим",
    ),
    (
        "Give each extra dictation shortcut its own mode, so its dictations use that mode's vocabulary, replacements, and rewrite instead of the ones matching the app in front",
        "Задайте каждому дополнительному сокращению диктовки свой режим, чтобы его диктовки использовали словарь, замены и переписывание этого режима, а не те, что соответствуют приложению на переднем плане",
    ),
    ("Dictation mode", "Режим диктовки"),
    ("The app's mode", "Режим приложения"),
];

pub(super) const HUNGARIAN: &[(&str, &str)] = &[
    (
        "Each shortcut picks a mode",
        "Minden gyorsbillentyű saját módot választ",
    ),
    (
        "Give each extra dictation shortcut its own mode, so its dictations use that mode's vocabulary, replacements, and rewrite instead of the ones matching the app in front",
        "Adjon minden további diktálási gyorsbillentyűnek saját módot, hogy a diktálásai annak a módnak a szókészletét, cseréit és átírását használják, ne az elöl lévő alkalmazáshoz illeszkedőket",
    ),
    ("Dictation mode", "Diktálási mód"),
    ("The app's mode", "Az alkalmazás módja"),
];

pub(super) const TURKISH: &[(&str, &str)] = &[
    ("Each shortcut picks a mode", "Her kısayol bir mod seçer"),
    (
        "Give each extra dictation shortcut its own mode, so its dictations use that mode's vocabulary, replacements, and rewrite instead of the ones matching the app in front",
        "Her ek dikte kısayoluna kendi modunu verin; dikte kayıtları öndeki uygulamayla eşleşenler yerine o modun sözlüğünü, değiştirmelerini ve yeniden yazımını kullansın",
    ),
    ("Dictation mode", "Dikte modu"),
    ("The app's mode", "Uygulamanın modu"),
];
