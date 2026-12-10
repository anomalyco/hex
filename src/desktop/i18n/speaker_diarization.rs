//! Labs › Speaker diarization strings: the Labs card and localized anonymous
//! voice cluster labels (`Speaker 1`, `Speaker 2`, …) in Meeting Detail.
//!
//! Not yet reviewed by native speakers, like their neighbouring tables.

/// Columns: Polish, Chinese (Simplified), Japanese, German, Spanish, Ukrainian.
#[rustfmt::skip]
pub(super) const TRANSLATIONS: &[(&str, [&str; 6])] = &[
    ("Speaker diarization", ["Rozróżnianie rozmówców", "发言人分离", "話者の識別", "Sprechertrennung", "Separación de interlocutores", "Розрізнення мовців"]),
    ("Tell remote speakers apart by voice in meeting transcripts as Speaker 1, Speaker 2, and so on, matched on this device", ["Rozróżnia zdalnych rozmówców po głosie w transkrypcjach spotkań jako Rozmówca 1, Rozmówca 2 itd., lokalnie na tym urządzeniu", "在本设备上按声音区分会议转写中的远端发言人，标为发言人 1、发言人 2 等", "会議の文字起こしでリモートの話者を声で区別し、このデバイス上で話者 1、話者 2 のように表示します", "Entfernte Sprecher in Meeting-Transkripten auf diesem Gerät anhand ihrer Stimme als Sprecher 1, Sprecher 2 usw. unterscheiden", "Distingue por la voz a los interlocutores remotos en las transcripciones de reuniones como Interlocutor 1, Interlocutor 2, etc., en este dispositivo", "Розрізняє віддалених мовців за голосом у транскриптах зустрічей як Мовець 1, Мовець 2 тощо на цьому пристрої"]),
    ("Speaker {}", ["Rozmówca {}", "发言人 {}", "話者 {}", "Sprecher {}", "Interlocutor {}", "Мовець {}"]),
];

pub(super) const FRENCH: &[(&str, &str)] = &[
    ("Speaker diarization", "Séparation des intervenants"),
    (
        "Tell remote speakers apart by voice in meeting transcripts as Speaker 1, Speaker 2, and so on, matched on this device",
        "Distingue par la voix les intervenants distants dans les transcriptions de réunion sous la forme Intervenant 1, Intervenant 2, etc., sur cet appareil",
    ),
    ("Speaker {}", "Intervenant {}"),
];

pub(super) const PORTUGUESE: &[(&str, &str)] = &[
    ("Speaker diarization", "Separação de quem fala"),
    (
        "Tell remote speakers apart by voice in meeting transcripts as Speaker 1, Speaker 2, and so on, matched on this device",
        "Diferencia pela voz os participantes remotos nas transcrições de reunião como Participante 1, Participante 2 e assim por diante, neste dispositivo",
    ),
    ("Speaker {}", "Participante {}"),
];

pub(super) const RUSSIAN: &[(&str, &str)] = &[
    ("Speaker diarization", "Разделение говорящих"),
    (
        "Tell remote speakers apart by voice in meeting transcripts as Speaker 1, Speaker 2, and so on, matched on this device",
        "Различает удалённых собеседников по голосу в расшифровках встреч как Говорящий 1, Говорящий 2 и так далее на этом устройстве",
    ),
    ("Speaker {}", "Говорящий {}"),
];

pub(super) const HUNGARIAN: &[(&str, &str)] = &[
    ("Speaker diarization", "Beszélők szétválasztása"),
    (
        "Tell remote speakers apart by voice in meeting transcripts as Speaker 1, Speaker 2, and so on, matched on this device",
        "Hang alapján megkülönbözteti a távoli beszélőket a megbeszélések átirataiban mint 1. beszélő, 2. beszélő és így tovább, ezen az eszközön",
    ),
    ("Speaker {}", "{}. beszélő"),
];

pub(super) const TURKISH: &[(&str, &str)] = &[
    ("Speaker diarization", "Konuşmacı ayrıştırma"),
    (
        "Tell remote speakers apart by voice in meeting transcripts as Speaker 1, Speaker 2, and so on, matched on this device",
        "Toplantı dökümlerinde uzaktaki konuşmacıları bu cihazda seslerine göre Konuşmacı 1, Konuşmacı 2 şeklinde ayırt eder",
    ),
    ("Speaker {}", "Konuşmacı {}"),
];
