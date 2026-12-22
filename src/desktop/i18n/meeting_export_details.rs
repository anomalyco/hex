//! Labs › Meeting details in Markdown: its Labs card.
//!
//! Not yet reviewed by native speakers, like their neighbouring tables.

/// Columns: Polish, Chinese (Simplified), Japanese, German, Spanish, Ukrainian.
#[rustfmt::skip]
pub(super) const TRANSLATIONS: &[(&str, [&str; 6])] = &[
    ("Meeting details in Markdown", ["Szczegóły spotkania w Markdownie", "Markdown 中的会议详情", "Markdown に会議の詳細", "Meeting-Details im Markdown", "Detalles de la reunión en Markdown", "Деталі зустрічі в Markdown"]),
    ("Add each meeting's id, start, length, and who was in it to the exported Markdown, so other tools can find meetings without reading every transcript", ["Dodaje do eksportowanego Markdownu identyfikator, początek, długość i uczestników każdego spotkania, aby inne narzędzia znajdowały spotkania bez czytania każdej transkrypcji", "在导出的 Markdown 中加入每场会议的 ID、开始时间、时长和参与者，让其他工具无需逐个阅读文字记录就能找到会议", "書き出した Markdown に各会議の ID、開始時刻、長さ、参加者を加え、ほかのツールがすべての文字起こしを読まずに会議を見つけられるようにします", "Schreibt ID, Beginn, Dauer und Teilnehmende jedes Meetings ins exportierte Markdown, damit andere Tools Meetings finden, ohne jedes Transkript zu lesen", "Añade al Markdown exportado el id, el inicio, la duración y los participantes de cada reunión, para que otras herramientas encuentren reuniones sin leer cada transcripción", "Додає до експортованого Markdown ідентифікатор, початок, тривалість і учасників кожної зустрічі, щоб інші інструменти знаходили зустрічі без читання кожної стенограми"]),
];

pub(super) const FRENCH: &[(&str, &str)] = &[
    (
        "Meeting details in Markdown",
        "Détails de la réunion dans le Markdown",
    ),
    (
        "Add each meeting's id, start, length, and who was in it to the exported Markdown, so other tools can find meetings without reading every transcript",
        "Ajoute au Markdown exporté l'identifiant, le début, la durée et les participants de chaque réunion, pour que d'autres outils trouvent les réunions sans lire chaque transcription",
    ),
];

pub(super) const PORTUGUESE: &[(&str, &str)] = &[
    (
        "Meeting details in Markdown",
        "Detalhes da reunião no Markdown",
    ),
    (
        "Add each meeting's id, start, length, and who was in it to the exported Markdown, so other tools can find meetings without reading every transcript",
        "Adiciona ao Markdown exportado o id, o início, a duração e os participantes de cada reunião, para que outras ferramentas encontrem reuniões sem ler cada transcrição",
    ),
];

pub(super) const RUSSIAN: &[(&str, &str)] = &[
    (
        "Meeting details in Markdown",
        "Сведения о встрече в Markdown",
    ),
    (
        "Add each meeting's id, start, length, and who was in it to the exported Markdown, so other tools can find meetings without reading every transcript",
        "Добавляет в экспортированный Markdown идентификатор, начало, длительность и участников каждой встречи, чтобы другие инструменты находили встречи, не читая каждую расшифровку",
    ),
];

pub(super) const HUNGARIAN: &[(&str, &str)] = &[
    (
        "Meeting details in Markdown",
        "Megbeszélés adatai a Markdownban",
    ),
    (
        "Add each meeting's id, start, length, and who was in it to the exported Markdown, so other tools can find meetings without reading every transcript",
        "Az exportált Markdownba beírja minden megbeszélés azonosítóját, kezdetét, hosszát és résztvevőit, így más eszközök minden átirat elolvasása nélkül megtalálják a megbeszéléseket",
    ),
];

pub(super) const TURKISH: &[(&str, &str)] = &[
    (
        "Meeting details in Markdown",
        "Markdown'da toplantı ayrıntıları",
    ),
    (
        "Add each meeting's id, start, length, and who was in it to the exported Markdown, so other tools can find meetings without reading every transcript",
        "Dışa aktarılan Markdown'a her toplantının kimliğini, başlangıcını, süresini ve katılımcılarını ekler; böylece diğer araçlar her dökümü okumadan toplantıları bulabilir",
    ),
];
