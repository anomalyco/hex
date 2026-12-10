//! Labs › Backup microphone strings: the Labs card, its backup menu, and the
//! notice when the backup records a dictation.
//!
//! Not yet reviewed by native speakers, like their neighbouring tables.

/// Columns: Polish, Chinese (Simplified), Japanese, German, Spanish, Ukrainian.
#[rustfmt::skip]
pub(super) const TRANSLATIONS: &[(&str, [&str; 6])] = &[
    ("Backup microphone", ["Mikrofon zapasowy", "备用麦克风", "予備のマイク", "Ersatzmikrofon", "Micrófono de respaldo", "Резервний мікрофон"]),
    ("When your microphone is connected but silent, like a wireless receiver whose transmitter is off, the backup records that dictation. The next one tries your microphone again.", ["Gdy mikrofon jest podłączony, ale milczy, jak odbiornik bezprzewodowy z wyłączonym nadajnikiem, to dyktowanie nagrywa mikrofon zapasowy. Następne znów próbuje Twojego mikrofonu.", "当你的麦克风已连接但没有声音时（比如发射器关闭的无线接收器），这次听写会用备用麦克风录制。下一次会再试你的麦克风。", "マイクが接続されているのに無音のとき（送信機がオフのワイヤレス受信機など）、その音声入力は予備のマイクで録音します。次の音声入力では、もう一度あなたのマイクを試します。", "Wenn dein Mikrofon verbunden, aber stumm ist, etwa ein Funkempfänger mit ausgeschaltetem Sender, nimmt das Ersatzmikrofon dieses Diktat auf. Beim nächsten wird dein Mikrofon wieder versucht.", "Cuando tu micrófono está conectado pero en silencio, como un receptor inalámbrico con el transmisor apagado, el micrófono de respaldo graba ese dictado. El siguiente vuelve a probar tu micrófono.", "Коли мікрофон підключено, але він мовчить, як бездротовий приймач із вимкненим передавачем, це диктування записує резервний мікрофон. Наступне знову пробує ваш мікрофон."]),
    ("Backup", ["Zapasowy", "备用", "予備", "Ersatz", "Respaldo", "Резервний"]),
    ("{} (not connected)", ["{} (niepodłączony)", "{}（未连接）", "{}（未接続）", "{} (nicht verbunden)", "{} (no conectado)", "{} (не підключено)"]),
    ("{saved} is silent. Using {backup} for this dictation.", ["{saved} milczy. To dyktowanie nagrywa {backup}.", "{saved} 没有声音。这次听写使用 {backup}。", "{saved} が無音です。この音声入力には {backup} を使います。", "{saved} ist stumm. Dieses Diktat nimmt {backup} auf.", "{saved} está en silencio. Este dictado usa {backup}.", "{saved} мовчить. Це диктування записує {backup}."]),
];

pub(super) const FRENCH: &[(&str, &str)] = &[
    ("Backup microphone", "Micro de secours"),
    (
        "When your microphone is connected but silent, like a wireless receiver whose transmitter is off, the backup records that dictation. The next one tries your microphone again.",
        "Quand votre micro est connecté mais muet, comme un récepteur sans fil dont l'émetteur est éteint, le micro de secours enregistre cette dictée. La suivante réessaie votre micro.",
    ),
    ("Backup", "Secours"),
    ("{} (not connected)", "{} (non connecté)"),
    (
        "{saved} is silent. Using {backup} for this dictation.",
        "{saved} est muet. Cette dictée utilise {backup}.",
    ),
];

pub(super) const PORTUGUESE: &[(&str, &str)] = &[
    ("Backup microphone", "Microfone reserva"),
    (
        "When your microphone is connected but silent, like a wireless receiver whose transmitter is off, the backup records that dictation. The next one tries your microphone again.",
        "Quando seu microfone está conectado mas em silêncio, como um receptor sem fio com o transmissor desligado, o microfone reserva grava esse ditado. O próximo tenta seu microfone de novo.",
    ),
    ("Backup", "Reserva"),
    ("{} (not connected)", "{} (não conectado)"),
    (
        "{saved} is silent. Using {backup} for this dictation.",
        "{saved} está em silêncio. Este ditado usa {backup}.",
    ),
];

pub(super) const RUSSIAN: &[(&str, &str)] = &[
    ("Backup microphone", "Резервный микрофон"),
    (
        "When your microphone is connected but silent, like a wireless receiver whose transmitter is off, the backup records that dictation. The next one tries your microphone again.",
        "Когда микрофон подключён, но молчит, как беспроводной приёмник с выключенным передатчиком, эту диктовку записывает резервный микрофон. Следующая снова пробует ваш микрофон.",
    ),
    ("Backup", "Резервный"),
    ("{} (not connected)", "{} (не подключён)"),
    (
        "{saved} is silent. Using {backup} for this dictation.",
        "{saved} молчит. Эту диктовку записывает {backup}.",
    ),
];

pub(super) const HUNGARIAN: &[(&str, &str)] = &[
    ("Backup microphone", "Tartalék mikrofon"),
    (
        "When your microphone is connected but silent, like a wireless receiver whose transmitter is off, the backup records that dictation. The next one tries your microphone again.",
        "Ha a mikrofon csatlakoztatva van, de néma, például egy vezeték nélküli vevő kikapcsolt adóval, azt a diktálást a tartalék mikrofon rögzíti. A következő újra a te mikrofonodat próbálja.",
    ),
    ("Backup", "Tartalék"),
    ("{} (not connected)", "{} (nincs csatlakoztatva)"),
    (
        "{saved} is silent. Using {backup} for this dictation.",
        "{saved} néma. Ezt a diktálást {backup} rögzíti.",
    ),
];

pub(super) const TURKISH: &[(&str, &str)] = &[
    ("Backup microphone", "Yedek mikrofon"),
    (
        "When your microphone is connected but silent, like a wireless receiver whose transmitter is off, the backup records that dictation. The next one tries your microphone again.",
        "Mikrofonunuz bağlı ama sessizse, örneğin vericisi kapalı bir kablosuz alıcıysa, o dikteyi yedek mikrofon kaydeder. Bir sonraki dikte mikrofonunuzu yeniden dener.",
    ),
    ("Backup", "Yedek"),
    ("{} (not connected)", "{} (bağlı değil)"),
    (
        "{saved} is silent. Using {backup} for this dictation.",
        "{saved} sessiz. Bu dikte için {backup} kullanılıyor.",
    ),
];
