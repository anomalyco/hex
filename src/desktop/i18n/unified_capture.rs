//! Labs › Unified capture strings: the Labs card, the capture bar label, the
//! Shift-to-annotate cue, and the bar's recording Options.
//!
//! Not yet reviewed by native speakers, like their neighbouring tables.

/// Columns: Polish, Chinese (Simplified), Japanese, German, Spanish, Ukrainian.
#[rustfmt::skip]
pub(super) const TRANSLATIONS: &[(&str, [&str; 6])] = &[
    ("Use unified capture to take screenshots, record your screen or copy text", ["Rób zrzuty ekranu, nagrywaj ekran lub kopiuj tekst jednym narzędziem", "使用统一捕获来截屏、录屏或复制文本", "統合キャプチャでスクリーンショット撮影、画面収録、テキストのコピーができます", "Mit der einheitlichen Aufnahme Screenshots erstellen, den Bildschirm aufnehmen oder Text kopieren", "Usa la captura unificada para hacer capturas, grabar la pantalla o copiar texto", "Використовуйте єдине захоплення, щоб робити знімки, записувати екран або копіювати текст"]),
    ("Unified capture", ["Zunifikowane przechwytywanie", "统一捕获", "統合キャプチャ", "Einheitliche Aufnahme", "Captura unificada", "Єдине захоплення"]),
    ("One capture bar for screenshots and recordings, a finer crosshair, and Shift to annotate", ["Jeden pasek przechwytywania dla zrzutów i nagrań, precyzyjniejszy celownik i Shift do adnotacji", "用于截图和录屏的统一捕获栏、更精细的十字准星以及按住 Shift 标注", "スクリーンショットと録画をまとめたキャプチャバー、細いクロスヘア、Shift で注釈", "Eine Aufnahmeleiste für Bildschirmfotos und Aufnahmen, ein feineres Fadenkreuz und die Umschalttaste zum Kommentieren", "Una barra de captura para capturas y grabaciones, una mira más fina y Mayús para anotar", "Єдина панель захоплення для знімків і записів, тонший приціл і Shift для коментування"]),
    ("Hold Shift to annotate", ["Przytrzymaj Shift, aby dodać adnotację", "按住 Shift 进行标注", "Shift キーを押したまま注釈を開始", "Umschalttaste zum Kommentieren gedrückt halten", "Mantén pulsado Mayús para anotar", "Утримуйте Shift для коментування"]),
    ("Capture bar", ["Pasek przechwytywania", "捕获栏", "キャプチャバー", "Aufnahmeleiste", "Barra de captura", "Панель захоплення"]),
    ("Resolution", ["Rozdzielczość", "分辨率", "解像度", "Auflösung", "Resolución", "Роздільність"]),
    ("Retina 2×", ["Retina 2×", "Retina 2×", "Retina 2×", "Retina 2×", "Retina 2×", "Retina 2×"]),
    ("1× (half size)", ["1× (połowa rozmiaru)", "1×（一半尺寸）", "1×（半分のサイズ）", "1× (halbe Größe)", "1× (mitad de tamaño)", "1× (половина розміру)"]),
    ("Codec", ["Kodek", "编码格式", "コーデック", "Codec", "Códec", "Кодек"]),
    ("Most compatible", ["Najbardziej zgodny", "兼容性最佳", "互換性が最も高い", "Am kompatibelsten", "Más compatible", "Найсумісніший"]),
    ("Smaller, up to 5K", ["Mniejszy, do 5K", "更小，最高 5K", "より小さく、最大 5K", "Kleiner, bis 5K", "Más pequeño, hasta 5K", "Менший, до 5K"]),
];

pub(super) const FRENCH: &[(&str, &str)] = &[
    (
        "Use unified capture to take screenshots, record your screen or copy text",
        "Utilisez la capture unifiée pour capturer ou enregistrer l’écran ou copier du texte",
    ),
    ("Unified capture", "Capture unifiée"),
    (
        "One capture bar for screenshots and recordings, a finer crosshair, and Shift to annotate",
        "Une seule barre pour les captures et enregistrements, un réticule plus fin et Maj pour annoter",
    ),
    ("Hold Shift to annotate", "Maintenez Maj pour annoter"),
    ("Capture bar", "Barre de capture"),
    ("Resolution", "Résolution"),
    ("Retina 2×", "Retina 2×"),
    ("1× (half size)", "1× (demi-taille)"),
    ("Codec", "Codec"),
    ("Most compatible", "Le plus compatible"),
    ("Smaller, up to 5K", "Plus léger, jusqu’à 5K"),
];

pub(super) const PORTUGUESE: &[(&str, &str)] = &[
    (
        "Use unified capture to take screenshots, record your screen or copy text",
        "Use a captura unificada para capturar ou gravar a tela ou copiar texto",
    ),
    ("Unified capture", "Captura unificada"),
    (
        "One capture bar for screenshots and recordings, a finer crosshair, and Shift to annotate",
        "Uma barra para capturas e gravações, mira mais fina e Shift para anotar",
    ),
    ("Hold Shift to annotate", "Segure Shift para anotar"),
    ("Capture bar", "Barra de captura"),
    ("Resolution", "Resolução"),
    ("Retina 2×", "Retina 2×"),
    ("1× (half size)", "1× (metade do tamanho)"),
    ("Codec", "Codec"),
    ("Most compatible", "Mais compatível"),
    ("Smaller, up to 5K", "Menor, até 5K"),
];

pub(super) const RUSSIAN: &[(&str, &str)] = &[
    (
        "Use unified capture to take screenshots, record your screen or copy text",
        "Делайте снимки, записывайте экран или копируйте текст с помощью единой панели захвата",
    ),
    ("Unified capture", "Единый захват"),
    (
        "One capture bar for screenshots and recordings, a finer crosshair, and Shift to annotate",
        "Единая панель для снимков и записей, более тонкое перекрестие и Shift для аннотации",
    ),
    ("Hold Shift to annotate", "Удерживайте Shift для аннотации"),
    ("Capture bar", "Панель захвата"),
    ("Resolution", "Разрешение"),
    ("Retina 2×", "Retina 2×"),
    ("1× (half size)", "1× (половина размера)"),
    ("Codec", "Кодек"),
    ("Most compatible", "Наиболее совместимый"),
    ("Smaller, up to 5K", "Меньше, до 5K"),
];

pub(super) const HUNGARIAN: &[(&str, &str)] = &[
    (
        "Use unified capture to take screenshots, record your screen or copy text",
        "Az egységes rögzítéssel képernyőképet vagy felvételt készíthet, illetve szöveget másolhat",
    ),
    ("Unified capture", "Egységes rögzítés"),
    (
        "One capture bar for screenshots and recordings, a finer crosshair, and Shift to annotate",
        "Egy rögzítési sáv képernyőképekhez és felvételekhez, finomabb szálkereszt és Shift a jegyzeteléshez",
    ),
    (
        "Hold Shift to annotate",
        "Tartsa lenyomva a Shiftet a jegyzeteléshez",
    ),
    ("Capture bar", "Rögzítési sáv"),
    ("Resolution", "Felbontás"),
    ("Retina 2×", "Retina 2×"),
    ("1× (half size)", "1× (fele méret)"),
    ("Codec", "Kodek"),
    ("Most compatible", "Leginkább kompatibilis"),
    ("Smaller, up to 5K", "Kisebb, akár 5K"),
];

pub(super) const TURKISH: &[(&str, &str)] = &[
    (
        "Use unified capture to take screenshots, record your screen or copy text",
        "Birleşik yakalamayla ekran görüntüsü alın, ekranı kaydedin veya metin kopyalayın",
    ),
    ("Unified capture", "Birleşik yakalama"),
    (
        "One capture bar for screenshots and recordings, a finer crosshair, and Shift to annotate",
        "Ekran görüntüleri ve kayıtlar için tek yakalama çubuğu, daha ince artı imleç ve not eklemek için Shift",
    ),
    (
        "Hold Shift to annotate",
        "Not eklemek için Shift tuşunu basılı tutun",
    ),
    ("Capture bar", "Yakalama çubuğu"),
    ("Resolution", "Çözünürlük"),
    ("Retina 2×", "Retina 2×"),
    ("1× (half size)", "1× (yarı boyut)"),
    ("Codec", "Kodek"),
    ("Most compatible", "En uyumlu"),
    ("Smaller, up to 5K", "Daha küçük, 5K’ya kadar"),
];
