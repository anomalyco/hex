//! Labs › Meeting notes in English: its Labs card.
//!
//! Not yet reviewed by native speakers, like their neighbouring tables.

/// Columns: Polish, Chinese (Simplified), Japanese, German, Spanish, Ukrainian.
#[rustfmt::skip]
pub(super) const TRANSLATIONS: &[(&str, [&str; 6])] = &[
    ("Meeting notes in English", ["Notatki ze spotkań po angielsku", "英文会议笔记", "会議メモを英語で", "Meeting-Notizen auf Englisch", "Notas de reuniones en inglés", "Нотатки зустрічей англійською"]),
    ("Write meeting titles, summaries, and chapters in English, whatever language was spoken. Transcripts stay as spoken", ["Twórz tytuły, podsumowania i rozdziały spotkań po angielsku, niezależnie od języka rozmowy. Transkrypcje pozostają w języku wypowiedzi", "无论会议使用哪种语言，都用英文撰写会议标题、摘要和章节。转写内容保持原语言", "話された言語に関係なく、会議のタイトル、要約、チャプターを英語で書きます。文字起こしは話された言語のままです", "Schreibt Titel, Zusammenfassungen und Kapitel von Meetings auf Englisch, egal welche Sprache gesprochen wurde. Transkripte bleiben in der gesprochenen Sprache", "Escribe los títulos, resúmenes y capítulos de las reuniones en inglés, sea cual sea el idioma hablado. Las transcripciones se quedan en el idioma hablado", "Пише назви, підсумки й розділи зустрічей англійською, якою б мовою не говорили. Транскрипти лишаються мовою розмови"]),
];

#[rustfmt::skip]
pub(super) const FRENCH: &[(&str, &str)] = &[
    ("Meeting notes in English", "Notes de réunion en anglais"),
    ("Write meeting titles, summaries, and chapters in English, whatever language was spoken. Transcripts stay as spoken", "Rédige les titres, résumés et chapitres des réunions en anglais, quelle que soit la langue parlée. Les transcriptions restent dans la langue parlée"),
];

#[rustfmt::skip]
pub(super) const PORTUGUESE: &[(&str, &str)] = &[
    ("Meeting notes in English", "Notas de reuniões em inglês"),
    ("Write meeting titles, summaries, and chapters in English, whatever language was spoken. Transcripts stay as spoken", "Escreve títulos, resumos e capítulos das reuniões em inglês, seja qual for o idioma falado. As transcrições ficam no idioma falado"),
];

#[rustfmt::skip]
pub(super) const RUSSIAN: &[(&str, &str)] = &[
    ("Meeting notes in English", "Заметки встреч на английском"),
    ("Write meeting titles, summaries, and chapters in English, whatever language was spoken. Transcripts stay as spoken", "Пишет названия, сводки и главы встреч на английском, на каком бы языке ни говорили. Расшифровки остаются на языке разговора"),
];

#[rustfmt::skip]
pub(super) const HUNGARIAN: &[(&str, &str)] = &[
    ("Meeting notes in English", "Megbeszélés-jegyzetek angolul"),
    ("Write meeting titles, summaries, and chapters in English, whatever language was spoken. Transcripts stay as spoken", "A megbeszélések címét, összefoglalóját és fejezeteit angolul írja, bármilyen nyelven beszéltetek. Az átiratok a beszélt nyelven maradnak"),
];

#[rustfmt::skip]
pub(super) const TURKISH: &[(&str, &str)] = &[
    ("Meeting notes in English", "İngilizce toplantı notları"),
    ("Write meeting titles, summaries, and chapters in English, whatever language was spoken. Transcripts stay as spoken", "Hangi dil konuşulursa konuşulsun toplantı başlıklarını, özetlerini ve bölümlerini İngilizce yazar. Dökümler konuşulan dilde kalır"),
];

#[rustfmt::skip]
pub(super) const ITALIAN: &[(&str, &str)] = &[
    ("Meeting notes in English", "Note delle riunioni in inglese"),
    ("Write meeting titles, summaries, and chapters in English, whatever language was spoken. Transcripts stay as spoken", "Scrive titoli, riepiloghi e capitoli delle riunioni in inglese, qualunque sia la lingua parlata. Le trascrizioni restano nella lingua parlata"),
];

#[rustfmt::skip]
pub(super) const DUTCH: &[(&str, &str)] = &[
    ("Meeting notes in English", "Vergadernotities in het Engels"),
    ("Write meeting titles, summaries, and chapters in English, whatever language was spoken. Transcripts stay as spoken", "Schrijft titels, samenvattingen en hoofdstukken van vergaderingen in het Engels, welke taal er ook werd gesproken. Transcripties blijven in de gesproken taal"),
];
