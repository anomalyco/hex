//! Labs › Unified capture strings: the Labs card, the capture bar label, the
//! Shift-to-annotate cue, and the bar's recording Options.
//!
//! Not yet reviewed by native speakers, like their neighbouring tables.

/// Columns: Polish, Chinese (Simplified), Japanese, German, Spanish, Ukrainian.
#[rustfmt::skip]
pub(super) const TRANSLATIONS: &[(&str, [&str; 6])] = &[
    ("Use unified capture for screenshots and recordings. Auto-close screenshot cards after five seconds if you like.", ["Zunifikowane przechwytywanie obsługuje zrzuty i nagrania. Możesz automatycznie zamykać karty zrzutów ekranu po pięciu sekundach.", "使用统一捕获来截屏和录屏。可选择在五秒后自动关闭截图卡片。", "統合キャプチャでスクリーンショットと画面収録を行えます。スクリーンショットのカードは5秒後に自動で閉じるように設定できます。", "Einheitliche Aufnahme für Screenshots und Aufzeichnungen. Auf Wunsch schließen sich die Screenshot-Karten nach fünf Sekunden.", "Usa la captura unificada para capturas de pantalla y grabaciones. Puedes cerrar automáticamente las tarjetas tras cinco segundos.", "Об’єднане захоплення для знімків і записів екрана. За бажанням картки знімків автоматично закриватимуться через п’ять секунд."]),
    ("Unified capture", ["Zunifikowane przechwytywanie", "统一捕获", "統合キャプチャ", "Einheitliche Aufnahme", "Captura unificada", "Єдине захоплення"]),
    ("One capture bar for screenshots and recordings, a finer crosshair, Shift to annotate, and a Trash target for cards", ["Jeden pasek przechwytywania dla zrzutów i nagrań, precyzyjniejszy celownik, Shift do adnotacji i cel Kosza dla kart", "用于截图和录屏的统一捕获栏、更精细的十字准星、按住 Shift 标注以及卡片的废纸篓目标", "スクリーンショットと録画をまとめたキャプチャバー、細いクロスヘア、Shift で注釈、カードのゴミ箱ターゲット", "Eine Aufnahmeleiste für Bildschirmfotos und Aufnahmen, ein feineres Fadenkreuz, Umschalttaste zum Kommentieren und ein Papierkorbziel für Karten", "Una barra de captura para capturas y grabaciones, una mira más fina, Mayús para anotar y un destino de Papelera para las tarjetas", "Єдина панель захоплення для знімків і записів, тонший приціл, Shift для коментування та Кошик для карток"]),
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
        "Use unified capture for screenshots and recordings. Auto-close screenshot cards after five seconds if you like.",
        "Utilisez la capture unifiée pour les captures et les enregistrements d’écran. Vous pouvez fermer automatiquement les vignettes après cinq secondes.",
    ),
    ("Unified capture", "Capture unifiée"),
    (
        "One capture bar for screenshots and recordings, a finer crosshair, Shift to annotate, and a Trash target for cards",
        "Une seule barre pour les captures et enregistrements, un réticule plus fin, Maj pour annoter et une corbeille pour les vignettes",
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
        "Use unified capture for screenshots and recordings. Auto-close screenshot cards after five seconds if you like.",
        "Use a captura unificada para capturas e gravações de tela. Se quiser, feche os cartões de captura automaticamente após cinco segundos.",
    ),
    ("Unified capture", "Captura unificada"),
    (
        "One capture bar for screenshots and recordings, a finer crosshair, Shift to annotate, and a Trash target for cards",
        "Uma barra para capturas e gravações, mira mais fina, Shift para anotar e um destino de Lixo para os cartões",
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
        "Use unified capture for screenshots and recordings. Auto-close screenshot cards after five seconds if you like.",
        "Единый захват для снимков и записей экрана. Карточки снимков можно автоматически закрывать через пять секунд.",
    ),
    ("Unified capture", "Единый захват"),
    (
        "One capture bar for screenshots and recordings, a finer crosshair, Shift to annotate, and a Trash target for cards",
        "Единая панель для снимков и записей, более тонкое перекрестие, Shift для аннотации и Корзина для карточек",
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
        "Use unified capture for screenshots and recordings. Auto-close screenshot cards after five seconds if you like.",
        "Egységes rögzítés képernyőképekhez és felvételekhez. A képernyőképek kártyái igény szerint öt másodperc után automatikusan bezáródnak.",
    ),
    ("Unified capture", "Egységes rögzítés"),
    (
        "One capture bar for screenshots and recordings, a finer crosshair, Shift to annotate, and a Trash target for cards",
        "Egy rögzítési sáv képernyőképekhez és felvételekhez, finomabb szálkereszt, Shift a jegyzeteléshez és Kuka cél a kártyákhoz",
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
        "Use unified capture for screenshots and recordings. Auto-close screenshot cards after five seconds if you like.",
        "Ekran görüntüleri ve kayıtları için birleşik yakalamayı kullanın. İsterseniz ekran görüntüsü kartlarını beş saniye sonra otomatik olarak kapatın.",
    ),
    ("Unified capture", "Birleşik yakalama"),
    (
        "One capture bar for screenshots and recordings, a finer crosshair, Shift to annotate, and a Trash target for cards",
        "Ekran görüntüleri ve kayıtlar için tek yakalama çubuğu, daha ince artı imleç, not eklemek için Shift ve kartlar için Çöp Kutusu hedefi",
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
