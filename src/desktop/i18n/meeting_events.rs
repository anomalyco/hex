//! Labs › Meeting events for other apps strings: the Labs card title and
//! summary.
//!
//! Not yet reviewed by native speakers, like their neighbouring tables.

/// Columns: Polish, Chinese (Simplified), Japanese, German, Spanish, Ukrainian.
#[rustfmt::skip]
pub(super) const TRANSLATIONS: &[(&str, [&str; 6])] = &[
    ("Meeting events for other apps", ["Zdarzenia spotkań dla innych aplikacji", "供其他应用使用的会议事件", "他のアプリ向けの会議イベント", "Meeting-Ereignisse für andere Apps", "Eventos de reuniones para otras apps", "Події зустрічей для інших застосунків"]),
    ("Let apps on this computer see which meeting Hex is recording and when it starts, stops, or fails", ["Pozwól aplikacjom na tym komputerze widzieć, które spotkanie nagrywa Hex oraz kiedy się zaczyna, kończy lub nie udaje", "让此电脑上的应用查看 Hex 正在录制哪个会议，以及它何时开始、停止或失败", "このコンピュータ上のアプリが、Hex が録音中の会議と、その開始・停止・失敗のタイミングを確認できるようにします", "Lässt Apps auf diesem Computer sehen, welches Meeting Hex aufnimmt und wann es startet, stoppt oder fehlschlägt", "Permite que las apps de este equipo vean qué reunión graba Hex y cuándo empieza, se detiene o falla", "Дозволяє застосункам на цьому комп'ютері бачити, яку зустріч записує Hex і коли вона починається, зупиняється або завершується з помилкою"]),
];

pub(super) const FRENCH: &[(&str, &str)] = &[
    (
        "Meeting events for other apps",
        "Événements de réunion pour d'autres apps",
    ),
    (
        "Let apps on this computer see which meeting Hex is recording and when it starts, stops, or fails",
        "Permettez aux apps de cet ordinateur de voir quelle réunion Hex enregistre, et quand elle démarre, s'arrête ou échoue",
    ),
];

pub(super) const PORTUGUESE: &[(&str, &str)] = &[
    (
        "Meeting events for other apps",
        "Eventos de reunião para outros apps",
    ),
    (
        "Let apps on this computer see which meeting Hex is recording and when it starts, stops, or fails",
        "Permite que apps neste computador vejam qual reunião o Hex está gravando e quando ela começa, para ou falha",
    ),
];

pub(super) const RUSSIAN: &[(&str, &str)] = &[
    (
        "Meeting events for other apps",
        "События встреч для других приложений",
    ),
    (
        "Let apps on this computer see which meeting Hex is recording and when it starts, stops, or fails",
        "Позволяет приложениям на этом компьютере видеть, какую встречу записывает Hex и когда она начинается, останавливается или завершается ошибкой",
    ),
];

pub(super) const HUNGARIAN: &[(&str, &str)] = &[
    (
        "Meeting events for other apps",
        "Megbeszélés-események más alkalmazásoknak",
    ),
    (
        "Let apps on this computer see which meeting Hex is recording and when it starts, stops, or fails",
        "A számítógép alkalmazásai láthatják, melyik megbeszélést rögzíti a Hex, és mikor indul, áll le vagy hiúsul meg",
    ),
];

pub(super) const TURKISH: &[(&str, &str)] = &[
    (
        "Meeting events for other apps",
        "Diğer uygulamalar için toplantı olayları",
    ),
    (
        "Let apps on this computer see which meeting Hex is recording and when it starts, stops, or fails",
        "Bu bilgisayardaki uygulamaların Hex'in hangi toplantıyı kaydettiğini ve ne zaman başladığını, durduğunu veya başarısız olduğunu görmesini sağlayın",
    ),
];
