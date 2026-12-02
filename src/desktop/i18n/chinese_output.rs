//! Chinese output settings and Qwen3-ASR 1.7B strings, kept beside
//! [`super::TRANSLATIONS`] so the main tables stay under the source cap.
//!
//! Columns: Polish, Chinese (Simplified), Japanese, German, Spanish, Ukrainian.

#[rustfmt::skip]
pub(super) const TRANSLATIONS: &[(&str, [&str; 6])] = &[
    ("More accurate in Chinese and 29 more, and it reads your vocabulary", ["Dokładniejszy w chińskim i 29 innych, i czyta twoje słownictwo", "在中文及另外 29 种语言中更准确，并读取你的词汇表", "中国語ほか 29 言語でより高精度で、語彙も読み取ります", "Genauer auf Chinesisch und 29 weiteren, und es liest dein Vokabular", "Más preciso en chino y 29 más, y lee tu vocabulario", "Точніша для китайської та ще 29, і читає ваш словник"]),
    ("Chinese script", ["Pismo chińskie", "中文字形", "中国語の字体", "Chinesische Schrift", "Escritura china", "Китайське письмо"]),
    ("Simplified", ["Uproszczone", "简体", "簡体字", "Vereinfacht", "Simplificado", "Спрощене"]),
    ("Traditional (Taiwan)", ["Tradycyjne (Tajwan)", "繁体（台湾）", "繁体字（台湾）", "Traditionell (Taiwan)", "Tradicional (Taiwán)", "Традиційне (Тайвань)"]),
    ("Traditional (Hong Kong)", ["Tradycyjne (Hongkong)", "繁体（香港）", "繁体字（香港）", "Traditionell (Hongkong)", "Tradicional (Hong Kong)", "Традиційне (Гонконг)"]),
    ("Space between Chinese and English", ["Odstęp między chińskim a angielskim", "中英文之间留空格", "中国語と英語の間にスペースを入れる", "Leerzeichen zwischen Chinesisch und Englisch", "Espacio entre chino e inglés", "Пробіл між китайською та англійською"]),
    ("Adds a space between Chinese characters and English words or numbers", ["Dodaje spację między znakami chińskimi a angielskimi słowami lub liczbami", "在汉字与英文单词或数字之间自动添加空格", "漢字と英単語や数字の間に自動でスペースを入れます", "Fügt zwischen chinesischen Zeichen und englischen Wörtern oder Zahlen ein Leerzeichen ein", "Añade un espacio entre caracteres chinos y palabras en inglés o números", "Додає пробіл між китайськими ієрогліфами та англійськими словами чи числами"]),
    ("Simplified or Traditional characters for Chinese dictation", ["Znaki uproszczone lub tradycyjne w chińskim dyktowaniu", "中文听写输出的简体或繁体字形", "中国語の音声入力で使う簡体字・繁体字", "Vereinfachte oder traditionelle Zeichen für chinesische Diktate", "Caracteres simplificados o tradicionales al dictar en chino", "Спрощені або традиційні ієрогліфи для китайського диктування"]),
];

pub(super) const FRENCH: &[(&str, &str)] = &[
    (
        "More accurate in Chinese and 29 more, and it reads your vocabulary",
        "Plus précis en chinois et 29 autres, et il lit votre vocabulaire",
    ),
    ("Chinese script", "Écriture chinoise"),
    ("Simplified", "Simplifié"),
    ("Traditional (Taiwan)", "Traditionnel (Taïwan)"),
    ("Traditional (Hong Kong)", "Traditionnel (Hong Kong)"),
    (
        "Space between Chinese and English",
        "Espace entre le chinois et l’anglais",
    ),
    (
        "Adds a space between Chinese characters and English words or numbers",
        "Ajoute une espace entre les caractères chinois et les mots anglais ou les nombres",
    ),
    (
        "Simplified or Traditional characters for Chinese dictation",
        "Caractères simplifiés ou traditionnels pour la dictée en chinois",
    ),
];

pub(super) const PORTUGUESE: &[(&str, &str)] = &[
    (
        "More accurate in Chinese and 29 more, and it reads your vocabulary",
        "Mais preciso em chinês e mais 29, e lê seu vocabulário",
    ),
    ("Chinese script", "Escrita chinesa"),
    ("Simplified", "Simplificado"),
    ("Traditional (Taiwan)", "Tradicional (Taiwan)"),
    ("Traditional (Hong Kong)", "Tradicional (Hong Kong)"),
    (
        "Space between Chinese and English",
        "Espaço entre chinês e inglês",
    ),
    (
        "Adds a space between Chinese characters and English words or numbers",
        "Adiciona um espaço entre caracteres chineses e palavras em inglês ou números",
    ),
    (
        "Simplified or Traditional characters for Chinese dictation",
        "Caracteres simplificados ou tradicionais no ditado em chinês",
    ),
];

pub(super) const RUSSIAN: &[(&str, &str)] = &[
    (
        "More accurate in Chinese and 29 more, and it reads your vocabulary",
        "Точнее на китайском и ещё 29, и читает ваш словарь",
    ),
    ("Chinese script", "Китайское письмо"),
    ("Simplified", "Упрощённое"),
    ("Traditional (Taiwan)", "Традиционное (Тайвань)"),
    ("Traditional (Hong Kong)", "Традиционное (Гонконг)"),
    (
        "Space between Chinese and English",
        "Пробел между китайским и английским",
    ),
    (
        "Adds a space between Chinese characters and English words or numbers",
        "Добавляет пробел между китайскими иероглифами и английскими словами или числами",
    ),
    (
        "Simplified or Traditional characters for Chinese dictation",
        "Упрощённые или традиционные иероглифы при диктовке на китайском",
    ),
];

pub(super) const HUNGARIAN: &[(&str, &str)] = &[
    (
        "More accurate in Chinese and 29 more, and it reads your vocabulary",
        "Pontosabb kínaiul és még 29 nyelven, és olvassa a szókincsét",
    ),
    ("Chinese script", "Kínai írás"),
    ("Simplified", "Egyszerűsített"),
    ("Traditional (Taiwan)", "Hagyományos (Tajvan)"),
    ("Traditional (Hong Kong)", "Hagyományos (Hongkong)"),
    (
        "Space between Chinese and English",
        "Szóköz a kínai és az angol között",
    ),
    (
        "Adds a space between Chinese characters and English words or numbers",
        "Szóközt tesz a kínai írásjegyek és az angol szavak vagy számok közé",
    ),
    (
        "Simplified or Traditional characters for Chinese dictation",
        "Egyszerűsített vagy hagyományos írásjegyek kínai diktáláshoz",
    ),
];

pub(super) const TURKISH: &[(&str, &str)] = &[
    (
        "More accurate in Chinese and 29 more, and it reads your vocabulary",
        "Çincede ve 29 dilde daha isabetli; kelime listenizi de okur",
    ),
    ("Chinese script", "Çince yazı"),
    ("Simplified", "Basitleştirilmiş"),
    ("Traditional (Taiwan)", "Geleneksel (Tayvan)"),
    ("Traditional (Hong Kong)", "Geleneksel (Hong Kong)"),
    (
        "Space between Chinese and English",
        "Çince ile İngilizce arasında boşluk",
    ),
    (
        "Adds a space between Chinese characters and English words or numbers",
        "Çince karakterler ile İngilizce kelimeler veya sayılar arasına boşluk ekler",
    ),
    (
        "Simplified or Traditional characters for Chinese dictation",
        "Çince diktede basitleştirilmiş veya geleneksel karakterler",
    ),
];
