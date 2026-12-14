//! Output › Cleanup's notes when Clean up what I say can't run: a model on
//! Auto that doesn't report the language it heard, or a language other than
//! English.
//!
//! Not yet reviewed by native speakers, like their neighbouring tables.

/// Columns: Polish, Chinese (Simplified), Japanese, German, Spanish, Ukrainian.
#[rustfmt::skip]
pub(super) const TRANSLATIONS: &[(&str, [&str; 6])] = &[
    ("Your model doesn't say which language it heard. Set Language to English to use it", ["Twój model nie podaje, jaki język usłyszał. Ustaw Język na angielski, aby z tego korzystać", "你的模型不会说明它听到的是哪种语言。将语言设为英语即可使用", "このモデルは聞き取った言語を伝えません。使うには言語を英語に設定してください", "Dein Modell sagt nicht, welche Sprache es gehört hat. Stelle die Sprache auf Englisch, um es zu nutzen", "Tu modelo no indica qué idioma oyó. Pon el idioma en inglés para usarlo", "Ваша модель не повідомляє, яку мову почула. Щоб користуватися, виберіть англійську мову"]),
    ("Only works in English. Your language is {}", ["Działa tylko po angielsku. Twój język to {}", "仅适用于英语。你的语言是{}", "英語でのみ動作します。現在の言語は{}です", "Funktioniert nur auf Englisch. Deine Sprache ist {}", "Solo funciona en inglés. Tu idioma es {}", "Працює лише англійською. Ваша мова — {}"]),
];

#[rustfmt::skip]
pub(super) const FRENCH: &[(&str, &str)] = &[
    ("Your model doesn't say which language it heard. Set Language to English to use it", "Votre modèle n'indique pas quelle langue il a entendue. Choisissez l'anglais comme langue pour l'utiliser"),
    ("Only works in English. Your language is {}", "Fonctionne uniquement en anglais. Votre langue est {}"),
];

#[rustfmt::skip]
pub(super) const PORTUGUESE: &[(&str, &str)] = &[
    ("Your model doesn't say which language it heard. Set Language to English to use it", "Seu modelo não informa qual idioma ouviu. Defina o idioma como inglês para usar"),
    ("Only works in English. Your language is {}", "Só funciona em inglês. Seu idioma é {}"),
];

#[rustfmt::skip]
pub(super) const RUSSIAN: &[(&str, &str)] = &[
    ("Your model doesn't say which language it heard. Set Language to English to use it", "Ваша модель не сообщает, какой язык она услышала. Чтобы пользоваться, выберите английский язык"),
    ("Only works in English. Your language is {}", "Работает только на английском. Ваш язык — {}"),
];

#[rustfmt::skip]
pub(super) const HUNGARIAN: &[(&str, &str)] = &[
    ("Your model doesn't say which language it heard. Set Language to English to use it", "A modellje nem jelzi, milyen nyelvet hallott. A használatához állítsa a nyelvet angolra"),
    ("Only works in English. Your language is {}", "Csak angolul működik. Az Ön nyelve: {}"),
];

#[rustfmt::skip]
pub(super) const TURKISH: &[(&str, &str)] = &[
    ("Your model doesn't say which language it heard. Set Language to English to use it", "Modeliniz hangi dili duyduğunu söylemiyor. Kullanmak için dili İngilizce yapın"),
    ("Only works in English. Your language is {}", "Yalnızca İngilizcede çalışır. Diliniz: {}"),
];
