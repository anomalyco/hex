//! Labs › Read text from screen: the Labs card title and summary.
//!
//! Not yet reviewed by native speakers, like their neighbouring tables.

/// Columns: Polish, Chinese (Simplified), Japanese, German, Spanish, Ukrainian.
#[rustfmt::skip]
pub(super) const TRANSLATIONS: &[(&str, [&str; 6])] = &[
    ("Read text from screen", ["Czytaj tekst z ekranu", "从屏幕读取文字", "画面からテキストを読み取る", "Text vom Bildschirm lesen", "Leer texto de la pantalla", "Читати текст з екрана"]),
    ("Read text from the focused window screenshot with local OCR and add it as dictation context without sending the screenshot to Console", ["Czytaj tekst ze zrzutu aktywnego okna za pomocą lokalnego OCR i dodawaj go jako kontekst dyktowania bez wysyłania zrzutu do Console", "使用本地 OCR 从焦点窗口截图读取文字，并将其作为听写上下文添加，而不会将截图发送到 Console", "ローカル OCR でフォーカス中のウインドウのスクリーンショットからテキストを読み取り、スクリーンショットを Console に送信せずに音声入力のコンテキストとして追加します", "Liest mit lokalem OCR Text aus dem Screenshot des aktiven Fensters und fügt ihn als Diktatkontext hinzu, ohne den Screenshot an Console zu senden", "Lee texto de la captura de la ventana enfocada con OCR local y lo añade como contexto de dictado sin enviar la captura a Console", "Читає текст зі знімка активного вікна локальним OCR і додає його як контекст диктування, не надсилаючи знімок до Console"]),
];

pub(super) const FRENCH: &[(&str, &str)] = &[
    ("Read text from screen", "Lire le texte de l’écran"),
    (
        "Read text from the focused window screenshot with local OCR and add it as dictation context without sending the screenshot to Console",
        "Lire le texte de la capture de la fenêtre active avec l’OCR local et l’ajouter comme contexte de dictée sans envoyer la capture à Console",
    ),
];

pub(super) const PORTUGUESE: &[(&str, &str)] = &[
    ("Read text from screen", "Ler texto da tela"),
    (
        "Read text from the focused window screenshot with local OCR and add it as dictation context without sending the screenshot to Console",
        "Lê o texto da captura da janela em foco com OCR local e o adiciona como contexto do ditado sem enviar a captura ao Console",
    ),
];

pub(super) const RUSSIAN: &[(&str, &str)] = &[
    ("Read text from screen", "Читать текст с экрана"),
    (
        "Read text from the focused window screenshot with local OCR and add it as dictation context without sending the screenshot to Console",
        "Читает текст со снимка активного окна локальным OCR и добавляет его как контекст диктовки, не отправляя снимок в Console",
    ),
];

pub(super) const HUNGARIAN: &[(&str, &str)] = &[
    ("Read text from screen", "Szöveg olvasása a képernyőről"),
    (
        "Read text from the focused window screenshot with local OCR and add it as dictation context without sending the screenshot to Console",
        "Helyi OCR-rel olvassa ki a fókuszban lévő ablak képernyőképéről a szöveget, és diktálási kontextusként adja hozzá anélkül, hogy elküldené a képernyőképet a Console-nak",
    ),
];

pub(super) const TURKISH: &[(&str, &str)] = &[
    ("Read text from screen", "Ekrandan metin oku"),
    (
        "Read text from the focused window screenshot with local OCR and add it as dictation context without sending the screenshot to Console",
        "Odaklanan pencerenin ekran görüntüsündeki metni yerel OCR ile okuyup ekran görüntüsünü Console'a göndermeden dikte bağlamı olarak ekler",
    ),
];
