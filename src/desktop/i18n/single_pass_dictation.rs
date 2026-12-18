//! Labs › Transcribe in one pass: its Labs card.
//!
//! Not yet reviewed by native speakers, like their neighbouring tables.

/// Columns: Polish, Chinese (Simplified), Japanese, German, Spanish, Ukrainian.
#[rustfmt::skip]
pub(super) const TRANSLATIONS: &[(&str, [&str; 6])] = &[
    ("Transcribe in one pass", ["Transkrybuj za jednym razem", "一次性转写", "一度にまとめて文字起こし", "In einem Durchgang transkribieren", "Transcribir de una vez", "Розпізнавати за один раз"]),
    ("Turn a long dictation into text in one go after you let go, instead of piece by piece at each pause. Punctuation and capitals at pauses come out cleaner, but it finishes later", ["Zamieniaj długie dyktowanie na tekst za jednym razem po puszczeniu klawisza, a nie kawałek po kawałku przy każdej pauzie. Interpunkcja i wielkie litery przy pauzach są czystsze, ale kończy się to później", "松开按键后一次性把较长的听写转成文字，而不是在每次停顿时逐段转写。停顿处的标点和大小写更准确，但完成得更晚", "長い音声入力を、間ごとに少しずつではなく、キーを離した後にまとめて文字にします。間での句読点や大文字がきれいになりますが、完了は遅くなります", "Wandelt ein langes Diktat nach dem Loslassen in einem Stück in Text um, statt Stück für Stück bei jeder Pause. Satzzeichen und Großschreibung an Pausen werden sauberer, aber es dauert länger", "Convierte un dictado largo en texto de una vez al soltar, en lugar de trozo a trozo en cada pausa. La puntuación y las mayúsculas en las pausas salen más limpias, pero termina más tarde", "Перетворює довге диктування на текст за один раз після відпускання, а не частинами на кожній паузі. Розділові знаки й великі літери на паузах точніші, але це завершується пізніше"]),
];

pub(super) const FRENCH: &[(&str, &str)] = &[
    ("Transcribe in one pass", "Transcrire en une seule fois"),
    (
        "Turn a long dictation into text in one go after you let go, instead of piece by piece at each pause. Punctuation and capitals at pauses come out cleaner, but it finishes later",
        "Transforme une longue dictée en texte d’un seul coup quand vous relâchez, plutôt que morceau par morceau à chaque pause. La ponctuation et les majuscules aux pauses sont plus propres, mais cela finit plus tard",
    ),
];

pub(super) const PORTUGUESE: &[(&str, &str)] = &[
    ("Transcribe in one pass", "Transcrever de uma vez"),
    (
        "Turn a long dictation into text in one go after you let go, instead of piece by piece at each pause. Punctuation and capitals at pauses come out cleaner, but it finishes later",
        "Transforma um ditado longo em texto de uma só vez quando você solta, em vez de pedaço por pedaço a cada pausa. A pontuação e as maiúsculas nas pausas ficam mais limpas, mas termina mais tarde",
    ),
];

pub(super) const RUSSIAN: &[(&str, &str)] = &[
    ("Transcribe in one pass", "Распознавать за один раз"),
    (
        "Turn a long dictation into text in one go after you let go, instead of piece by piece at each pause. Punctuation and capitals at pauses come out cleaner, but it finishes later",
        "Длинная диктовка превращается в текст целиком после отпускания клавиши, а не по частям на каждой паузе. Знаки препинания и заглавные буквы на паузах получаются точнее, но результат появляется позже",
    ),
];

pub(super) const HUNGARIAN: &[(&str, &str)] = &[
    ("Transcribe in one pass", "Átírás egyetlen menetben"),
    (
        "Turn a long dictation into text in one go after you let go, instead of piece by piece at each pause. Punctuation and capitals at pauses come out cleaner, but it finishes later",
        "A hosszú diktálást a billentyű elengedése után egyben alakítja szöveggé, nem darabonként minden szünetnél. A szüneteknél az írásjelek és a nagybetűk tisztábbak, de később készül el",
    ),
];

pub(super) const TURKISH: &[(&str, &str)] = &[
    ("Transcribe in one pass", "Tek seferde yazıya dök"),
    (
        "Turn a long dictation into text in one go after you let go, instead of piece by piece at each pause. Punctuation and capitals at pauses come out cleaner, but it finishes later",
        "Uzun bir dikteyi her duraklamada parça parça değil, tuşu bıraktıktan sonra tek seferde yazıya döker. Duraklamalardaki noktalama ve büyük harfler daha temiz olur, ama daha geç biter",
    ),
];
