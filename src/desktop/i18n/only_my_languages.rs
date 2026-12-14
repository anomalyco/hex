//! Labs › Only my languages: its Labs card, and General › Language's row
//! of the languages Auto picks among.
//!
//! Not yet reviewed by native speakers, like their neighbouring tables.

/// Columns: Polish, Chinese (Simplified), Japanese, German, Spanish, Ukrainian.
#[rustfmt::skip]
pub(super) const TRANSLATIONS: &[(&str, [&str; 6])] = &[
    ("Only my languages", ["Tylko moje języki", "仅限我的语言", "自分の言語だけ", "Nur meine Sprachen", "Solo mis idiomas", "Лише мої мови"]),
    ("On Auto, transcribe only in the languages you choose, so a short clip never comes out in a language you don't speak", ["W trybie Auto transkrybuj tylko w wybranych językach, aby krótkie nagranie nigdy nie wyszło w języku, którym nie mówisz", "在“自动”模式下只用你选择的语言转写，短片段不会再变成你不说的语言", "自動のとき、選んだ言語だけで書き起こすので、短い録音が話さない言語になることはありません", "Bei Automatisch nur in den Sprachen transkribieren, die du auswählst, damit ein kurzer Clip nie in einer Sprache herauskommt, die du nicht sprichst", "En Automático, transcribe solo en los idiomas que elijas, para que un clip corto nunca salga en un idioma que no hablas", "В режимі «Авто» транскрибувати лише вибраними мовами, щоб короткий запис ніколи не виходив мовою, якою ви не розмовляєте"]),
    ("Your languages", ["Twoje języki", "你的语言", "あなたの言語", "Deine Sprachen", "Tus idiomas", "Ваші мови"]),
    ("Auto only picks from these", ["Auto wybiera tylko spośród nich", "“自动”只从这些中选择", "自動はこの中からだけ選びます", "Automatisch wählt nur aus diesen", "Automático solo elige entre estos", "«Авто» обирає лише з-поміж них"]),
    ("Blocks alphabets these languages don't use", ["Blokuje alfabety, których te języki nie używają", "屏蔽这些语言不使用的文字", "これらの言語が使わない文字をブロックします", "Blockiert Alphabete, die diese Sprachen nicht nutzen", "Bloquea los alfabetos que estos idiomas no usan", "Блокує абетки, яких ці мови не використовують"]),
    ("Any language", ["Dowolny język", "任意语言", "すべての言語", "Jede Sprache", "Cualquier idioma", "Будь-яка мова"]),
];

#[rustfmt::skip]
pub(super) const FRENCH: &[(&str, &str)] = &[
    ("Only my languages", "Seulement mes langues"),
    ("On Auto, transcribe only in the languages you choose, so a short clip never comes out in a language you don't speak", "En mode Auto, transcrire uniquement dans les langues que vous choisissez, pour qu'un court extrait ne sorte jamais dans une langue que vous ne parlez pas"),
    ("Your languages", "Vos langues"),
    ("Auto only picks from these", "Auto ne choisit que parmi celles-ci"),
    ("Blocks alphabets these languages don't use", "Bloque les alphabets que ces langues n'utilisent pas"),
    ("Any language", "N'importe quelle langue"),
];

#[rustfmt::skip]
pub(super) const PORTUGUESE: &[(&str, &str)] = &[
    ("Only my languages", "Só meus idiomas"),
    ("On Auto, transcribe only in the languages you choose, so a short clip never comes out in a language you don't speak", "No Automático, transcreva apenas nos idiomas que você escolher, para que um trecho curto nunca saia em um idioma que você não fala"),
    ("Your languages", "Seus idiomas"),
    ("Auto only picks from these", "O Automático só escolhe entre estes"),
    ("Blocks alphabets these languages don't use", "Bloqueia os alfabetos que esses idiomas não usam"),
    ("Any language", "Qualquer idioma"),
];

#[rustfmt::skip]
pub(super) const RUSSIAN: &[(&str, &str)] = &[
    ("Only my languages", "Только мои языки"),
    ("On Auto, transcribe only in the languages you choose, so a short clip never comes out in a language you don't speak", "В режиме «Авто» распознавать только на выбранных языках, чтобы короткая запись никогда не выходила на языке, на котором вы не говорите"),
    ("Your languages", "Ваши языки"),
    ("Auto only picks from these", "«Авто» выбирает только из них"),
    ("Blocks alphabets these languages don't use", "Блокирует алфавиты, которые эти языки не используют"),
    ("Any language", "Любой язык"),
];

#[rustfmt::skip]
pub(super) const HUNGARIAN: &[(&str, &str)] = &[
    ("Only my languages", "Csak az én nyelveim"),
    ("On Auto, transcribe only in the languages you choose, so a short clip never comes out in a language you don't speak", "Automatikus módban csak a kiválasztott nyelveken írja át, így egy rövid felvétel sosem lesz olyan nyelven, amelyet nem beszélsz"),
    ("Your languages", "Az Ön nyelvei"),
    ("Auto only picks from these", "Az automatikus mód csak ezek közül választ"),
    ("Blocks alphabets these languages don't use", "Letiltja azokat az ábécéket, amelyeket ezek a nyelvek nem használnak"),
    ("Any language", "Bármely nyelv"),
];

#[rustfmt::skip]
pub(super) const TURKISH: &[(&str, &str)] = &[
    ("Only my languages", "Yalnızca dillerim"),
    ("On Auto, transcribe only in the languages you choose, so a short clip never comes out in a language you don't speak", "Otomatik'te yalnızca seçtiğiniz dillerde yazıya dök, böylece kısa bir kayıt asla konuşmadığınız bir dilde çıkmaz"),
    ("Your languages", "Dilleriniz"),
    ("Auto only picks from these", "Otomatik yalnızca bunlar arasından seçer"),
    ("Blocks alphabets these languages don't use", "Bu dillerin kullanmadığı alfabeleri engeller"),
    ("Any language", "Herhangi bir dil"),
];
