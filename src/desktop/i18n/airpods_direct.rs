//! Labs › AirPods direct microphone strings: the Labs card title and summary.
//!
//! Not yet reviewed by native speakers, like their neighbouring tables.

/// Columns: Polish, Chinese (Simplified), Japanese, German, Spanish, Ukrainian.
#[rustfmt::skip]
pub(super) const TRANSLATIONS: &[(&str, [&str; 6])] = &[
    ("AirPods direct microphone", ["Bezpośredni mikrofon AirPods", "AirPods 直连麦克风", "AirPods ダイレクトマイク", "AirPods-Direktmikrofon", "Micrófono directo de AirPods", "Прямий мікрофон AirPods"]),
    ("Use your AirPods microphone directly over Bluetooth without switching headphones into call-quality audio.", ["Używa mikrofonu AirPods bezpośrednio przez Bluetooth bez przełączania słuchawek na dźwięk w jakości rozmowy.", "直接通过蓝牙使用 AirPods 麦克风，避免将耳机切换为通话音质。", "ヘッドセットを通話音質に切り替えずに、Bluetooth 経由で AirPods のマイクを直接使用します。", "Nutzt das Mikrofon deiner AirPods direkt über Bluetooth, ohne den Kopfhörerklang auf Anrufqualität umzuschalten.", "Usa el micrófono de tus AirPods directamente por Bluetooth sin cambiar los auriculares a calidad de llamada.", "Використовує мікрофон AirPods напряму через Bluetooth без перемикання навушників на телефонну якість звуку."]),
];

pub(super) const FRENCH: &[(&str, &str)] = &[
    ("AirPods direct microphone", "Micro direct AirPods"),
    (
        "Use your AirPods microphone directly over Bluetooth without switching headphones into call-quality audio.",
        "Utilise le micro de vos AirPods directement en Bluetooth sans basculer le son des écouteurs en qualité d'appel.",
    ),
];

pub(super) const PORTUGUESE: &[(&str, &str)] = &[
    ("AirPods direct microphone", "Microfone direto dos AirPods"),
    (
        "Use your AirPods microphone directly over Bluetooth without switching headphones into call-quality audio.",
        "Usa o microfone dos AirPods diretamente via Bluetooth sem mudar o áudio dos fones para qualidade de chamada.",
    ),
];

pub(super) const RUSSIAN: &[(&str, &str)] = &[
    ("AirPods direct microphone", "Прямой микрофон AirPods"),
    (
        "Use your AirPods microphone directly over Bluetooth without switching headphones into call-quality audio.",
        "Использует микрофон AirPods напрямую по Bluetooth без переключения наушников на телефонное качество звука.",
    ),
];

pub(super) const HUNGARIAN: &[(&str, &str)] = &[
    ("AirPods direct microphone", "AirPods közvetlen mikrofon"),
    (
        "Use your AirPods microphone directly over Bluetooth without switching headphones into call-quality audio.",
        "Közvetlenül Bluetoothon keresztül használja az AirPods mikrofonját, anélkül hogy a fülhallgató hangját hívásminőségre váltaná.",
    ),
];

pub(super) const TURKISH: &[(&str, &str)] = &[
    ("AirPods direct microphone", "AirPods doğrudan mikrofon"),
    (
        "Use your AirPods microphone directly over Bluetooth without switching headphones into call-quality audio.",
        "Kulaklık sesini arama kalitesine düşürmeden AirPods mikrofonunu Bluetooth üzerinden doğrudan kullanır.",
    ),
];
