//! Labs › Read text from screen: the Labs card title and summary.
//!
//! Not yet reviewed by native speakers, like their neighbouring tables.

/// Columns: Polish, Chinese (Simplified), Japanese, German, Spanish, Ukrainian.
#[rustfmt::skip]
pub(super) const TRANSLATIONS: &[(&str, [&str; 6])] = &[
    ("Read text from screen", ["Czytaj tekst z ekranu", "从屏幕读取文字", "画面からテキストを読み取る", "Text vom Bildschirm lesen", "Leer texto de la pantalla", "Читати текст з екрана"]),
    ("Read text from the focused window screenshot with local OCR and add it as dictation context", ["Czytaj tekst ze zrzutu aktywnego okna za pomocą lokalnego OCR i dodawaj go jako kontekst dyktowania", "使用本地 OCR 从焦点窗口截图读取文字，并将其作为听写上下文添加", "ローカル OCR でフォーカス中のウインドウのスクリーンショットからテキストを読み取り、音声入力のコンテキストとして追加します", "Liest mit lokalem OCR Text aus dem Screenshot des aktiven Fensters und fügt ihn als Diktatkontext hinzu", "Lee texto de la captura de la ventana enfocada con OCR local y lo añade como contexto de dictado", "Читає текст зі знімка активного вікна локальним OCR і додає його як контекст диктування"]),
];

pub(super) const FRENCH: &[(&str, &str)] = &[
    ("Read text from screen", "Lire le texte de l’écran"),
    ("OCR prompt", "Prompt OCR"),
    (
        "Read text from the focused window screenshot with local OCR and add it as dictation context",
        "Lire le texte de la capture de la fenêtre active avec l’OCR local et l’ajouter comme contexte de dictée",
    ),
];

pub(super) const PORTUGUESE: &[(&str, &str)] = &[
    ("Read text from screen", "Ler texto da tela"),
    ("OCR prompt", "Prompt de OCR"),
    (
        "Read text from the focused window screenshot with local OCR and add it as dictation context",
        "Lê o texto da captura da janela em foco com OCR local e o adiciona como contexto do ditado",
    ),
];

pub(super) const RUSSIAN: &[(&str, &str)] = &[
    ("Read text from screen", "Читать текст с экрана"),
    ("OCR prompt", "Промпт OCR"),
    (
        "Read text from the focused window screenshot with local OCR and add it as dictation context",
        "Читает текст со снимка активного окна локальным OCR и добавляет его как контекст диктовки",
    ),
];

pub(super) const HUNGARIAN: &[(&str, &str)] = &[
    ("Read text from screen", "Szöveg olvasása a képernyőről"),
    ("OCR prompt", "OCR-prompt"),
    (
        "Read text from the focused window screenshot with local OCR and add it as dictation context",
        "Helyi OCR-rel olvassa ki a fókuszban lévő ablak képernyőképéről a szöveget, és diktálási kontextusként adja hozzá",
    ),
];

pub(super) const TURKISH: &[(&str, &str)] = &[
    ("Read text from screen", "Ekrandan metin oku"),
    ("OCR prompt", "OCR istemi"),
    (
        "Read text from the focused window screenshot with local OCR and add it as dictation context",
        "Odaklanan pencerenin ekran görüntüsündeki metni yerel OCR ile okuyup dikte bağlamı olarak ekler",
    ),
];
