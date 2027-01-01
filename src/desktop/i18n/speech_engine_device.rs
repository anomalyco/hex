//! Labs › Show GPU or CPU in use: its Labs card.
//!
//! Not yet reviewed by native speakers, like their neighbouring tables.

/// Columns: Polish, Chinese (Simplified), Japanese, German, Spanish, Ukrainian.
#[rustfmt::skip]
pub(super) const TRANSLATIONS: &[(&str, [&str; 6])] = &[
    ("Show GPU or CPU in use", ["Pokaż używany GPU lub CPU", "显示正在使用 GPU 还是 CPU", "使用中の GPU または CPU を表示", "Verwendete GPU oder CPU anzeigen", "Mostrar si se usa la GPU o la CPU", "Показувати, що працює: GPU чи CPU"]),
    ("With Speech engine set to Auto, show whether the loaded speech model runs on the GPU or the CPU", ["Gdy Silnik mowy jest ustawiony na Auto, pokazuje, czy załadowany model mowy działa na GPU, czy na CPU", "语音引擎设为自动时，显示已加载的语音模型在 GPU 还是 CPU 上运行", "音声エンジンが自動のとき、読み込まれた音声モデルが GPU と CPU のどちらで動いているかを表示します", "Zeigt bei Sprach-Engine auf Auto, ob das geladene Sprachmodell auf der GPU oder der CPU läuft", "Con Motor de voz en Auto, muestra si el modelo de voz cargado se ejecuta en la GPU o en la CPU", "Коли для Рушія мовлення вибрано Авто, показує, чи завантажена модель мовлення працює на GPU, чи на CPU"]),
];

#[rustfmt::skip]
pub(super) const FRENCH: &[(&str, &str)] = &[
    ("Show GPU or CPU in use", "Afficher le GPU ou le CPU utilisé"),
    ("With Speech engine set to Auto, show whether the loaded speech model runs on the GPU or the CPU", "Quand Moteur vocal est réglé sur Auto, indique si le modèle vocal chargé s’exécute sur le GPU ou le CPU"),
];

#[rustfmt::skip]
pub(super) const PORTUGUESE: &[(&str, &str)] = &[
    ("Show GPU or CPU in use", "Mostrar se usa GPU ou CPU"),
    ("With Speech engine set to Auto, show whether the loaded speech model runs on the GPU or the CPU", "Com Mecanismo de voz em Auto, mostra se o modelo de voz carregado roda na GPU ou na CPU"),
];

#[rustfmt::skip]
pub(super) const RUSSIAN: &[(&str, &str)] = &[
    ("Show GPU or CPU in use", "Показывать, что работает: GPU или CPU"),
    ("With Speech engine set to Auto, show whether the loaded speech model runs on the GPU or the CPU", "Когда для Движка речи выбрано Авто, показывает, работает ли загруженная модель речи на GPU или на CPU"),
];

#[rustfmt::skip]
pub(super) const HUNGARIAN: &[(&str, &str)] = &[
    ("Show GPU or CPU in use", "A használt GPU vagy CPU megjelenítése"),
    ("With Speech engine set to Auto, show whether the loaded speech model runs on the GPU or the CPU", "Ha a Beszédmotor beállítása Automatikus, megmutatja, hogy a betöltött beszédmodell a GPU-n vagy a CPU-n fut"),
];

#[rustfmt::skip]
pub(super) const TURKISH: &[(&str, &str)] = &[
    ("Show GPU or CPU in use", "Kullanılan GPU veya CPU'yu göster"),
    ("With Speech engine set to Auto, show whether the loaded speech model runs on the GPU or the CPU", "Konuşma motoru Otomatik olarak ayarlıyken yüklü konuşma modelinin GPU'da mı yoksa CPU'da mı çalıştığını gösterir"),
];

#[rustfmt::skip]
pub(super) const ITALIAN: &[(&str, &str)] = &[
    ("Show GPU or CPU in use", "Mostra se usa GPU o CPU"),
    ("With Speech engine set to Auto, show whether the loaded speech model runs on the GPU or the CPU", "Con Motore vocale su Auto, mostra se il modello vocale caricato funziona sulla GPU o sulla CPU"),
];

#[rustfmt::skip]
pub(super) const DUTCH: &[(&str, &str)] = &[
    ("Show GPU or CPU in use", "Tonen of GPU of CPU wordt gebruikt"),
    ("With Speech engine set to Auto, show whether the loaded speech model runs on the GPU or the CPU", "Toont met Spraakengine op Auto of het geladen spraakmodel op de GPU of de CPU draait"),
];
