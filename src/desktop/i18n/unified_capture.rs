//! Labs › Unified capture strings: the Labs card, the capture bar label, and
//! the Shift-to-annotate cue.
//!
//! Not yet reviewed by native speakers, like their neighbouring tables.

/// Columns: Polish, Chinese (Simplified), Japanese, German, Spanish, Ukrainian.
#[rustfmt::skip]
pub(super) const TRANSLATIONS: &[(&str, [&str; 6])] = &[
    ("Unified capture", ["Zunifikowane przechwytywanie", "统一捕获", "統合キャプチャ", "Einheitliche Aufnahme", "Captura unificada", "Єдине захоплення"]),
    ("One capture bar for screenshots and recordings, a finer crosshair, Shift to annotate, and a Trash target for cards", ["Jeden pasek przechwytywania dla zrzutów i nagrań, precyzyjniejszy celownik, Shift do adnotacji i cel Kosza dla kart", "用于截图和录屏的统一捕获栏、更精细的十字准星、按住 Shift 标注以及卡片的废纸篓目标", "スクリーンショットと録画をまとめたキャプチャバー、細いクロスヘア、Shift で注釈、カードのゴミ箱ターゲット", "Eine Aufnahmeleiste für Bildschirmfotos und Aufnahmen, ein feineres Fadenkreuz, Umschalttaste zum Kommentieren und ein Papierkorbziel für Karten", "Una barra de captura para capturas y grabaciones, una mira más fina, Mayús para anotar y un destino de Papelera para las tarjetas", "Єдина панель захоплення для знімків і записів, тонший приціл, Shift для коментування та Кошик для карток"]),
    ("Hold Shift to annotate", ["Przytrzymaj Shift, aby dodać adnotację", "按住 Shift 进行标注", "Shift キーを押したまま注釈を開始", "Umschalttaste zum Kommentieren gedrückt halten", "Mantén pulsado Mayús para anotar", "Утримуйте Shift для коментування"]),
    ("Capture bar", ["Pasek przechwytywania", "捕获栏", "キャプチャバー", "Aufnahmeleiste", "Barra de captura", "Панель захоплення"]),
];

pub(super) const FRENCH: &[(&str, &str)] = &[
    ("Unified capture", "Capture unifiée"),
    (
        "One capture bar for screenshots and recordings, a finer crosshair, Shift to annotate, and a Trash target for cards",
        "Une seule barre pour les captures et enregistrements, un réticule plus fin, Maj pour annoter et une corbeille pour les vignettes",
    ),
    ("Hold Shift to annotate", "Maintenez Maj pour annoter"),
    ("Capture bar", "Barre de capture"),
];

pub(super) const PORTUGUESE: &[(&str, &str)] = &[
    ("Unified capture", "Captura unificada"),
    (
        "One capture bar for screenshots and recordings, a finer crosshair, Shift to annotate, and a Trash target for cards",
        "Uma barra para capturas e gravações, mira mais fina, Shift para anotar e um destino de Lixo para os cartões",
    ),
    ("Hold Shift to annotate", "Segure Shift para anotar"),
    ("Capture bar", "Barra de captura"),
];

pub(super) const RUSSIAN: &[(&str, &str)] = &[
    ("Unified capture", "Единый захват"),
    (
        "One capture bar for screenshots and recordings, a finer crosshair, Shift to annotate, and a Trash target for cards",
        "Единая панель для снимков и записей, более тонкое перекрестие, Shift для аннотации и Корзина для карточек",
    ),
    ("Hold Shift to annotate", "Удерживайте Shift для аннотации"),
    ("Capture bar", "Панель захвата"),
];

pub(super) const HUNGARIAN: &[(&str, &str)] = &[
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
];

pub(super) const TURKISH: &[(&str, &str)] = &[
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
];
