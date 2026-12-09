//! Labs › Misheard as for every model strings: the Labs card title and
//! summary.
//!
//! Not yet reviewed by native speakers, like their neighbouring tables.

/// Columns: Polish, Chinese (Simplified), Japanese, German, Spanish, Ukrainian.
#[rustfmt::skip]
pub(super) const TRANSLATIONS: &[(&str, [&str; 6])] = &[
    ("Misheard as for every model", ["Błędnie słyszane jako dla każdego modelu", "所有模型都用“误听为”", "すべてのモデルで「聞き間違い」", "Falsch gehört als für jedes Modell", "Se oye mal como para todos los modelos", "Помилково чується як для кожної моделі"]),
    ("Models that take no vocabulary, like Cohere Transcribe 2, GigaAM and Apple Speech, write your terms in place of their Misheard as spellings", ["Modele, które nie przyjmują słownictwa, takie jak Cohere Transcribe 2, GigaAM i Apple Speech, wpisują Twoje terminy w miejsce ich wariantów z pola Błędnie słyszane jako", "不读取词汇表的模型（如 Cohere Transcribe 2、GigaAM 和 Apple Speech）会用你的术语替换其“误听为”中的拼写", "Cohere Transcribe 2、GigaAM、Apple Speech など語彙を読み込まないモデルでも、「聞き間違い」の表記をあなたの用語に置き換えます", "Modelle ohne Vokabular wie Cohere Transcribe 2, GigaAM und Apple Speech schreiben deine Begriffe anstelle ihrer Schreibweisen unter Falsch gehört als", "Los modelos que no admiten vocabulario, como Cohere Transcribe 2, GigaAM y Apple Speech, escriben tus términos en lugar de sus grafías de Se oye mal como", "Моделі, які не приймають словника, як-от Cohere Transcribe 2, GigaAM і Apple Speech, пишуть ваші терміни замість їхніх написань із поля Помилково чується як"]),
];

pub(super) const FRENCH: &[(&str, &str)] = &[
    (
        "Misheard as for every model",
        "Mal entendu comme pour tous les modèles",
    ),
    (
        "Models that take no vocabulary, like Cohere Transcribe 2, GigaAM and Apple Speech, write your terms in place of their Misheard as spellings",
        "Les modèles qui ne prennent pas de vocabulaire, comme Cohere Transcribe 2, GigaAM et Apple Speech, écrivent vos termes à la place de leurs graphies Mal entendu comme",
    ),
];

pub(super) const PORTUGUESE: &[(&str, &str)] = &[
    (
        "Misheard as for every model",
        "Ouvido errado como em todos os modelos",
    ),
    (
        "Models that take no vocabulary, like Cohere Transcribe 2, GigaAM and Apple Speech, write your terms in place of their Misheard as spellings",
        "Modelos que não recebem vocabulário, como o Cohere Transcribe 2, o GigaAM e o Apple Speech, escrevem seus termos no lugar das grafias em Ouvido errado como",
    ),
];

pub(super) const RUSSIAN: &[(&str, &str)] = &[
    (
        "Misheard as for every model",
        "«Слышится как» для всех моделей",
    ),
    (
        "Models that take no vocabulary, like Cohere Transcribe 2, GigaAM and Apple Speech, write your terms in place of their Misheard as spellings",
        "Модели, которые не принимают словарь, например Cohere Transcribe 2, GigaAM и Apple Speech, пишут ваши термины вместо их написаний из поля Слышится как",
    ),
];

pub(super) const HUNGARIAN: &[(&str, &str)] = &[
    (
        "Misheard as for every model",
        "Félrehallva minden modellnél",
    ),
    (
        "Models that take no vocabulary, like Cohere Transcribe 2, GigaAM and Apple Speech, write your terms in place of their Misheard as spellings",
        "A szókincset nem fogadó modellek, például a Cohere Transcribe 2, a GigaAM és az Apple Speech, a Félrehallva alakok helyére a kifejezéseidet írják",
    ),
];

pub(super) const TURKISH: &[(&str, &str)] = &[
    (
        "Misheard as for every model",
        "Her model için Yanlış duyulan hali",
    ),
    (
        "Models that take no vocabulary, like Cohere Transcribe 2, GigaAM and Apple Speech, write your terms in place of their Misheard as spellings",
        "Cohere Transcribe 2, GigaAM ve Apple Speech gibi sözlük almayan modeller, Yanlış duyulan hali yazımlarının yerine terimlerinizi yazar",
    ),
];
