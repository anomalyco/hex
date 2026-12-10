//! Labs › Sound-alike vocabulary strings: the Labs card title and summary.
//!
//! Not yet reviewed by native speakers, like their neighbouring tables.

/// Columns: Polish, Chinese (Simplified), Japanese, German, Spanish, Ukrainian.
#[rustfmt::skip]
pub(super) const TRANSLATIONS: &[(&str, [&str; 6])] = &[
    ("Sound-alike vocabulary", ["Słownictwo po brzmieniu", "按读音匹配词汇表", "音の似た語彙", "Ähnlich klingendes Vokabular", "Vocabulario por sonido", "Словник за звучанням"]),
    ("Spell names and split words from your Vocabulary your way when a transcript writes them another way that sounds the same", ["Pisz imiona i rozdzielone słowa ze słownictwa po swojemu, gdy transkrypcja zapisze je inaczej, ale tak samo brzmiące", "当转写把词汇表中的名字或被拆开的词写成读音相同的其他形式时，按你的写法拼写", "書き起こしが語彙の名前や分かれた語を同じ音の別の表記で書いたとき、あなたの表記に直します", "Schreibe Namen und getrennte Wörter aus deinem Vokabular auf deine Art, wenn ein Transkript sie anders, aber gleich klingend schreibt", "Escribe a tu manera los nombres y palabras separadas de tu vocabulario cuando una transcripción los escriba de otra forma que suena igual", "Пишіть імена й розділені слова зі словника по-своєму, коли транскрипт записує їх інакше, але так само на слух"]),
];

pub(super) const FRENCH: &[(&str, &str)] = &[
    ("Sound-alike vocabulary", "Vocabulaire par le son"),
    (
        "Spell names and split words from your Vocabulary your way when a transcript writes them another way that sounds the same",
        "Écrire à votre façon les noms et mots coupés de votre vocabulaire quand une transcription les écrit autrement, avec le même son",
    ),
];

pub(super) const PORTUGUESE: &[(&str, &str)] = &[
    ("Sound-alike vocabulary", "Vocabulário pelo som"),
    (
        "Spell names and split words from your Vocabulary your way when a transcript writes them another way that sounds the same",
        "Escreva do seu jeito os nomes e palavras separadas do seu vocabulário quando uma transcrição os escrever de outra forma com o mesmo som",
    ),
];

pub(super) const RUSSIAN: &[(&str, &str)] = &[
    ("Sound-alike vocabulary", "Словарь по звучанию"),
    (
        "Spell names and split words from your Vocabulary your way when a transcript writes them another way that sounds the same",
        "Пишите имена и разделённые слова из словаря по-своему, когда транскрипт записывает их иначе, но так же на слух",
    ),
];

pub(super) const HUNGARIAN: &[(&str, &str)] = &[
    ("Sound-alike vocabulary", "Hangzás szerinti szókincs"),
    (
        "Spell names and split words from your Vocabulary your way when a transcript writes them another way that sounds the same",
        "A szókincsed neveit és szétválasztott szavait a te írásmódoddal írja, ha az átirat másképp, de ugyanúgy hangzóan írja őket",
    ),
];

pub(super) const TURKISH: &[(&str, &str)] = &[
    ("Sound-alike vocabulary", "Sese göre sözlük"),
    (
        "Spell names and split words from your Vocabulary your way when a transcript writes them another way that sounds the same",
        "Bir döküm sözlüğündeki adları ve ayrılmış kelimeleri aynı sesle ama başka biçimde yazdığında onları senin yazdığın gibi yaz",
    ),
];
