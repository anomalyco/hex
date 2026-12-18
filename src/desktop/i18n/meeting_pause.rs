//! Labs › Pause meeting recordings: its Labs card, the recording capsule's
//! Pause and Resume rows, and the notice the capsule shows while paused.
//!
//! Not yet reviewed by native speakers, like their neighbouring tables.

/// Columns: Polish, Chinese (Simplified), Japanese, German, Spanish, Ukrainian.
#[rustfmt::skip]
pub(super) const TRANSLATIONS: &[(&str, [&str; 6])] = &[
    ("Pause meeting recordings", ["Wstrzymuj nagrania spotkań", "暂停会议录音", "会議の録音を一時停止", "Meeting-Aufnahmen pausieren", "Pausar grabaciones de reuniones", "Призупиняти записи зустрічей"]),
    ("Adds Pause to the recording capsule. While paused, Hex leaves out your microphone and the call's audio, and Resume carries on in the same meeting.", ["Dodaje przycisk Wstrzymaj do kapsuły nagrywania. Podczas wstrzymania Hex pomija twój mikrofon i dźwięk rozmowy, a Wznów kontynuuje to samo spotkanie.", "在录音胶囊中添加暂停按钮。暂停期间，Hex 不录入你的麦克风和通话的声音，继续后仍是同一场会议。", "録音カプセルに一時停止を追加します。一時停止中、Hex はあなたのマイクと通話の音声を含めず、再開すると同じ会議として続きます。", "Fügt der Aufnahmekapsel „Pausieren“ hinzu. Während der Pause lässt Hex dein Mikrofon und den Ton des Anrufs weg, und „Fortsetzen“ macht im selben Meeting weiter.", "Añade Pausar a la cápsula de grabación. Mientras está en pausa, Hex deja fuera tu micrófono y el audio de la llamada, y Reanudar continúa en la misma reunión.", "Додає кнопку паузи до капсули запису. Під час паузи Hex не додає ваш мікрофон і звук дзвінка, а після відновлення запис продовжується в тій самій зустрічі."]),
    ("Pause recording", ["Wstrzymaj nagrywanie", "暂停录音", "録音を一時停止", "Aufnahme pausieren", "Pausar grabación", "Призупинити запис"]),
    ("Resume recording", ["Wznów nagrywanie", "继续录音", "録音を再開", "Aufnahme fortsetzen", "Reanudar grabación", "Відновити запис"]),
    ("Recording paused", ["Nagrywanie wstrzymane", "录音已暂停", "録音を一時停止中", "Aufnahme pausiert", "Grabación en pausa", "Запис призупинено"]),
];

pub(super) const FRENCH: &[(&str, &str)] = &[
    (
        "Pause meeting recordings",
        "Mettre en pause les enregistrements de réunion",
    ),
    (
        "Adds Pause to the recording capsule. While paused, Hex leaves out your microphone and the call's audio, and Resume carries on in the same meeting.",
        "Ajoute Pause à la capsule d’enregistrement. Pendant la pause, Hex laisse de côté votre micro et le son de l’appel, et Reprendre continue la même réunion.",
    ),
    ("Pause recording", "Mettre l’enregistrement en pause"),
    ("Resume recording", "Reprendre l’enregistrement"),
    ("Recording paused", "Enregistrement en pause"),
];

pub(super) const PORTUGUESE: &[(&str, &str)] = &[
    ("Pause meeting recordings", "Pausar gravações de reunião"),
    (
        "Adds Pause to the recording capsule. While paused, Hex leaves out your microphone and the call's audio, and Resume carries on in the same meeting.",
        "Adiciona Pausar à cápsula de gravação. Durante a pausa, o Hex deixa de fora seu microfone e o áudio da chamada, e Retomar continua na mesma reunião.",
    ),
    ("Pause recording", "Pausar gravação"),
    ("Resume recording", "Retomar gravação"),
    ("Recording paused", "Gravação pausada"),
];

pub(super) const RUSSIAN: &[(&str, &str)] = &[
    ("Pause meeting recordings", "Приостанавливать записи встреч"),
    (
        "Adds Pause to the recording capsule. While paused, Hex leaves out your microphone and the call's audio, and Resume carries on in the same meeting.",
        "Добавляет паузу в капсулу записи. Во время паузы Hex не включает ваш микрофон и звук звонка, а после возобновления запись продолжается в той же встрече.",
    ),
    ("Pause recording", "Приостановить запись"),
    ("Resume recording", "Возобновить запись"),
    ("Recording paused", "Запись приостановлена"),
];

pub(super) const HUNGARIAN: &[(&str, &str)] = &[
    (
        "Pause meeting recordings",
        "Megbeszélés-felvételek szüneteltetése",
    ),
    (
        "Adds Pause to the recording capsule. While paused, Hex leaves out your microphone and the call's audio, and Resume carries on in the same meeting.",
        "Szünet gombot ad a felvételi kapszulához. Szünet alatt a Hex kihagyja a mikrofonodat és a hívás hangját, a Folytatás pedig ugyanabban a megbeszélésben folytatja.",
    ),
    ("Pause recording", "Felvétel szüneteltetése"),
    ("Resume recording", "Felvétel folytatása"),
    ("Recording paused", "Felvétel szüneteltetve"),
];

pub(super) const TURKISH: &[(&str, &str)] = &[
    ("Pause meeting recordings", "Toplantı kayıtlarını duraklat"),
    (
        "Adds Pause to the recording capsule. While paused, Hex leaves out your microphone and the call's audio, and Resume carries on in the same meeting.",
        "Kayıt kapsülüne Duraklat ekler. Duraklatıldığında Hex mikrofonunuzu ve aramanın sesini dahil etmez, Devam et ise aynı toplantıda sürer.",
    ),
    ("Pause recording", "Kaydı duraklat"),
    ("Resume recording", "Kayda devam et"),
    ("Recording paused", "Kayıt duraklatıldı"),
];
