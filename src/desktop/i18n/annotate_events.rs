//! Labs › Capture events for other apps strings: the Labs card title and
//! summary.
//!
//! Not yet reviewed by native speakers, like their neighbouring tables.

/// Columns: Polish, Chinese (Simplified), Japanese, German, Spanish, Ukrainian.
#[rustfmt::skip]
pub(super) const TRANSLATIONS: &[(&str, [&str; 6])] = &[
    ("Capture events for other apps", ["Zdarzenia nagrań dla innych aplikacji", "供其他应用使用的捕获事件", "他のアプリ向けのキャプチャイベント", "Aufnahme-Ereignisse für andere Apps", "Eventos de capturas para otras apps", "Події записів для інших застосунків"]),
    ("Let apps on this computer know when an Annotate capture is ready to read", ["Pozwól aplikacjom na tym komputerze wiedzieć, kiedy nagranie Annotate jest gotowe do odczytu", "让此电脑上的应用知道 Annotate 捕获内容何时可以读取", "Annotate のキャプチャが読み取れるようになったことを、このコンピュータ上のアプリに知らせます", "Lässt Apps auf diesem Computer wissen, wann eine Annotate-Aufnahme gelesen werden kann", "Permite que las apps de este equipo sepan cuándo una captura de Annotate está lista para leerse", "Повідомляє застосункам на цьому комп'ютері, коли запис Annotate готовий до читання"]),
];

pub(super) const FRENCH: &[(&str, &str)] = &[
    (
        "Capture events for other apps",
        "Événements de capture pour d'autres apps",
    ),
    (
        "Let apps on this computer know when an Annotate capture is ready to read",
        "Prévenez les apps de cet ordinateur lorsqu'une capture Annotate est prête à être lue",
    ),
];

pub(super) const PORTUGUESE: &[(&str, &str)] = &[
    (
        "Capture events for other apps",
        "Eventos de captura para outros apps",
    ),
    (
        "Let apps on this computer know when an Annotate capture is ready to read",
        "Avisa os apps neste computador quando uma captura do Annotate está pronta para leitura",
    ),
];

pub(super) const RUSSIAN: &[(&str, &str)] = &[
    (
        "Capture events for other apps",
        "События записей для других приложений",
    ),
    (
        "Let apps on this computer know when an Annotate capture is ready to read",
        "Сообщает приложениям на этом компьютере, когда запись Annotate готова к чтению",
    ),
];

pub(super) const HUNGARIAN: &[(&str, &str)] = &[
    (
        "Capture events for other apps",
        "Rögzítési események más alkalmazásoknak",
    ),
    (
        "Let apps on this computer know when an Annotate capture is ready to read",
        "A számítógép alkalmazásai értesülnek, amikor egy Annotate-rögzítés olvasható",
    ),
];

pub(super) const TURKISH: &[(&str, &str)] = &[
    (
        "Capture events for other apps",
        "Diğer uygulamalar için yakalama olayları",
    ),
    (
        "Let apps on this computer know when an Annotate capture is ready to read",
        "Bir Annotate yakalaması okunmaya hazır olduğunda bu bilgisayardaki uygulamalara bildirin",
    ),
];
