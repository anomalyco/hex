//! Labs › Leave dictation out of meetings: its Labs card.
//!
//! Not yet reviewed by native speakers, like their neighbouring tables.

/// Columns: Polish, Chinese (Simplified), Japanese, German, Spanish, Ukrainian.
#[rustfmt::skip]
pub(super) const TRANSLATIONS: &[(&str, [&str; 6])] = &[
    ("Leave dictation out of meetings", ["Pomijaj dyktowanie w spotkaniach", "会议录音中不包含听写", "会議の録音に音声入力を含めない", "Diktat aus Meetings heraushalten", "Dejar el dictado fuera de las reuniones", "Не додавати диктування до зустрічей"]),
    ("While a meeting records, Hex leaves your microphone out of it while you dictate. The call's audio keeps recording.", ["Podczas nagrywania spotkania Hex pomija twój mikrofon, gdy dyktujesz. Dźwięk rozmowy nadal się nagrywa.", "录制会议时，你听写期间 Hex 不会录入你的麦克风。通话的声音会继续录制。", "会議の録音中、音声入力している間は Hex があなたのマイクを録音に含めません。通話の音声は録音され続けます。", "Während ein Meeting aufgenommen wird, lässt Hex dein Mikrofon weg, solange du diktierst. Der Ton des Anrufs wird weiter aufgenommen.", "Mientras se graba una reunión, Hex deja fuera tu micrófono mientras dictas. El audio de la llamada se sigue grabando.", "Під час запису зустрічі Hex не додає ваш мікрофон, поки ви диктуєте. Звук дзвінка й далі записується."]),
];

pub(super) const FRENCH: &[(&str, &str)] = &[
    (
        "Leave dictation out of meetings",
        "Exclure la dictée des réunions",
    ),
    (
        "While a meeting records, Hex leaves your microphone out of it while you dictate. The call's audio keeps recording.",
        "Pendant l’enregistrement d’une réunion, Hex laisse de côté votre micro pendant que vous dictez. Le son de l’appel continue d’être enregistré.",
    ),
];

pub(super) const PORTUGUESE: &[(&str, &str)] = &[
    (
        "Leave dictation out of meetings",
        "Deixar o ditado fora das reuniões",
    ),
    (
        "While a meeting records, Hex leaves your microphone out of it while you dictate. The call's audio keeps recording.",
        "Enquanto uma reunião é gravada, o Hex deixa seu microfone de fora enquanto você dita. O áudio da chamada continua sendo gravado.",
    ),
];

pub(super) const RUSSIAN: &[(&str, &str)] = &[
    (
        "Leave dictation out of meetings",
        "Не включать диктовку в запись встреч",
    ),
    (
        "While a meeting records, Hex leaves your microphone out of it while you dictate. The call's audio keeps recording.",
        "Во время записи встречи Hex не включает ваш микрофон в запись, пока вы диктуете. Звук звонка продолжает записываться.",
    ),
];

pub(super) const HUNGARIAN: &[(&str, &str)] = &[
    (
        "Leave dictation out of meetings",
        "Diktálás kihagyása a megbeszélésekből",
    ),
    (
        "While a meeting records, Hex leaves your microphone out of it while you dictate. The call's audio keeps recording.",
        "Megbeszélés rögzítése közben a Hex kihagyja a mikrofonodat, amíg diktálsz. A hívás hangja továbbra is rögzül.",
    ),
];

pub(super) const TURKISH: &[(&str, &str)] = &[
    (
        "Leave dictation out of meetings",
        "Dikteyi toplantılardan hariç tut",
    ),
    (
        "While a meeting records, Hex leaves your microphone out of it while you dictate. The call's audio keeps recording.",
        "Bir toplantı kaydedilirken Hex, siz dikte ederken mikrofonunuzu kayda dahil etmez. Aramanın sesi kaydedilmeye devam eder.",
    ),
];
