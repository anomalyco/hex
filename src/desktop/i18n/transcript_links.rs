//! Labs › Links in meeting transcripts: the Labs card.
//!
//! Not yet reviewed by native speakers, like their neighbouring tables.

/// Columns: Polish, Chinese (Simplified), Japanese, German, Spanish, Ukrainian.
#[rustfmt::skip]
pub(super) const TRANSLATIONS: &[(&str, [&str; 6])] = &[
    ("Links in meeting transcripts", ["Linki w transkrypcjach spotkań", "会议转录中的链接", "会議の書き起こし内のリンク", "Links in Meeting-Transkripten", "Enlaces en las transcripciones de reuniones", "Посилання в транскрипціях зустрічей"]),
    ("Show Markdown links in a meeting's transcript and summary as links you can click", ["Pokazuj linki Markdown w transkrypcji i podsumowaniu spotkania jako klikalne linki", "将会议转录和摘要中的 Markdown 链接显示为可点击的链接", "会議の書き起こしと要約にある Markdown のリンクを、クリックできるリンクとして表示します", "Zeige Markdown-Links im Transkript und in der Zusammenfassung eines Meetings als anklickbare Links", "Muestra los enlaces Markdown de la transcripción y el resumen de una reunión como enlaces en los que puedes hacer clic", "Показуйте посилання Markdown у транскрипції та підсумку зустрічі як посилання, на які можна натиснути"]),
];

pub(super) const FRENCH: &[(&str, &str)] = &[
    (
        "Links in meeting transcripts",
        "Liens dans les transcriptions de réunion",
    ),
    (
        "Show Markdown links in a meeting's transcript and summary as links you can click",
        "Affichez les liens Markdown de la transcription et du résumé d'une réunion comme des liens cliquables",
    ),
];

pub(super) const PORTUGUESE: &[(&str, &str)] = &[
    (
        "Links in meeting transcripts",
        "Links nas transcrições de reuniões",
    ),
    (
        "Show Markdown links in a meeting's transcript and summary as links you can click",
        "Mostre os links Markdown da transcrição e do resumo de uma reunião como links clicáveis",
    ),
];

pub(super) const RUSSIAN: &[(&str, &str)] = &[
    (
        "Links in meeting transcripts",
        "Ссылки в расшифровках встреч",
    ),
    (
        "Show Markdown links in a meeting's transcript and summary as links you can click",
        "Показывать ссылки Markdown в расшифровке и сводке встречи как ссылки, по которым можно нажать",
    ),
];

pub(super) const HUNGARIAN: &[(&str, &str)] = &[
    (
        "Links in meeting transcripts",
        "Hivatkozások a megbeszélések átirataiban",
    ),
    (
        "Show Markdown links in a meeting's transcript and summary as links you can click",
        "A megbeszélés átiratában és összefoglalójában lévő Markdown-hivatkozások kattintható hivatkozásként jelennek meg",
    ),
];

pub(super) const TURKISH: &[(&str, &str)] = &[
    (
        "Links in meeting transcripts",
        "Toplantı dökümlerindeki bağlantılar",
    ),
    (
        "Show Markdown links in a meeting's transcript and summary as links you can click",
        "Bir toplantının dökümündeki ve özetindeki Markdown bağlantılarını tıklanabilir bağlantılar olarak gösterin",
    ),
];
