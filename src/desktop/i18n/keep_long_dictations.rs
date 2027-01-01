//! Labs › Keep long dictations whole: its Labs card.
//!
//! Not yet reviewed by native speakers, like their neighbouring tables.

/// Columns: Polish, Chinese (Simplified), Japanese, German, Spanish, Ukrainian.
#[rustfmt::skip]
pub(super) const TRANSLATIONS: &[(&str, [&str; 6])] = &[
    ("Keep long dictations whole", ["Zachowuj długie dyktowania w całości", "保留完整的长听写", "長い音声入力を丸ごと残す", "Lange Diktate vollständig behalten", "Conservar enteros los dictados largos", "Зберігати довгі диктування повністю"]),
    ("If the OpenCode rewrite drops most of a long dictation, paste your words without it. Modes with their own prompt are skipped.", ["Jeśli przepisywanie przez OpenCode usunie większość długiego dyktowania, wkleja Twoje słowa bez niego. Pomija tryby z własnym promptem.", "如果 OpenCode 改写丢掉了长听写的大部分内容，则粘贴未改写的原话。使用自定义提示词的模式除外。", "OpenCode の書き直しで長い音声入力の大部分が失われた場合、書き直さずに貼り付けます。独自のプロンプトを使うモードは対象外です。", "Wenn das Umschreiben mit OpenCode den Großteil eines langen Diktats weglässt, werden deine Worte unverändert eingefügt. Modi mit eigenem Prompt sind ausgenommen.", "Si la reescritura de OpenCode elimina la mayor parte de un dictado largo, pega tus palabras sin ella. Se omiten los modos con su propio prompt.", "Якщо переписування OpenCode відкидає більшу частину довгого диктування, вставляє ваші слова без нього. Режими з власним промптом пропускаються."]),
];

#[rustfmt::skip]
pub(super) const FRENCH: &[(&str, &str)] = &[
    ("Keep long dictations whole", "Garder les longues dictées entières"),
    ("If the OpenCode rewrite drops most of a long dictation, paste your words without it. Modes with their own prompt are skipped.", "Si la réécriture OpenCode supprime l’essentiel d’une longue dictée, colle vos mots sans elle. Les modes avec leur propre prompt sont ignorés."),
];

#[rustfmt::skip]
pub(super) const PORTUGUESE: &[(&str, &str)] = &[
    ("Keep long dictations whole", "Manter ditados longos inteiros"),
    ("If the OpenCode rewrite drops most of a long dictation, paste your words without it. Modes with their own prompt are skipped.", "Se a reescrita do OpenCode eliminar a maior parte de um ditado longo, cola suas palavras sem ela. Modos com prompt próprio são ignorados."),
];

#[rustfmt::skip]
pub(super) const RUSSIAN: &[(&str, &str)] = &[
    ("Keep long dictations whole", "Сохранять длинные диктовки целиком"),
    ("If the OpenCode rewrite drops most of a long dictation, paste your words without it. Modes with their own prompt are skipped.", "Если переписывание OpenCode отбрасывает большую часть длинной диктовки, вставляет ваши слова без него. Режимы с собственным промптом пропускаются."),
];

#[rustfmt::skip]
pub(super) const HUNGARIAN: &[(&str, &str)] = &[
    ("Keep long dictations whole", "Hosszú diktálások megőrzése egészben"),
    ("If the OpenCode rewrite drops most of a long dictation, paste your words without it. Modes with their own prompt are skipped.", "Ha az OpenCode-átírás elhagyja egy hosszú diktálás nagy részét, átírás nélkül illeszti be a szavaidat. A saját prompttal rendelkező módok kimaradnak."),
];

#[rustfmt::skip]
pub(super) const TURKISH: &[(&str, &str)] = &[
    ("Keep long dictations whole", "Uzun dikteleri eksiksiz tut"),
    ("If the OpenCode rewrite drops most of a long dictation, paste your words without it. Modes with their own prompt are skipped.", "OpenCode yeniden yazımı uzun bir diktenin çoğunu atarsa sözlerinizi yeniden yazmadan yapıştırır. Kendi istemi olan modlar atlanır."),
];

#[rustfmt::skip]
pub(super) const ITALIAN: &[(&str, &str)] = &[
    ("Keep long dictations whole", "Mantieni intere le dettature lunghe"),
    ("If the OpenCode rewrite drops most of a long dictation, paste your words without it. Modes with their own prompt are skipped.", "Se la riscrittura di OpenCode elimina gran parte di una dettatura lunga, incolla le tue parole senza riscriverle. Le modalità con un proprio prompt sono escluse."),
];

#[rustfmt::skip]
pub(super) const DUTCH: &[(&str, &str)] = &[
    ("Keep long dictations whole", "Lange dictaties volledig behouden"),
    ("If the OpenCode rewrite drops most of a long dictation, paste your words without it. Modes with their own prompt are skipped.", "Als de OpenCode-herschrijving het grootste deel van een lange dictatie weglaat, worden je woorden zonder herschrijving geplakt. Modi met een eigen prompt worden overgeslagen."),
];
