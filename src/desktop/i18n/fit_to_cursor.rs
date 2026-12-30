//! Labs › Fit dictation to the cursor: its Labs card.
//!
//! Not yet reviewed by native speakers, like their neighbouring tables.

/// Columns: Polish, Chinese (Simplified), Japanese, German, Spanish, Ukrainian.
#[rustfmt::skip]
pub(super) const TRANSLATIONS: &[(&str, [&str; 6])] = &[
    ("Fit dictation to the cursor", ["Dopasuj dyktowanie do kursora", "让听写适配光标位置", "ディクテーションをカーソル位置に合わせる", "Diktat an den Cursor anpassen", "Ajustar el dictado al cursor", "Підлаштовувати диктування під курсор"]),
    ("Match capitals and the final period to the text around the cursor, and leave the period off a single word", ["Dopasuj wielkie litery i kropkę na końcu do tekstu wokół kursora i pomijaj kropkę po pojedynczym słowie", "根据光标周围的文字调整大小写和句末句号，单个词不加句号", "カーソル周りの文字に合わせて大文字と文末のピリオドを調整し、1語だけのときはピリオドを付けません", "Großschreibung und Schlusspunkt an den Text um den Cursor anpassen und bei einem einzelnen Wort den Punkt weglassen", "Ajusta las mayúsculas y el punto final al texto alrededor del cursor, y omite el punto en una sola palabra", "Узгоджує великі літери й крапку в кінці з текстом навколо курсора та не ставить крапку після одного слова"]),
];

pub(super) const FRENCH: &[(&str, &str)] = &[
    (
        "Fit dictation to the cursor",
        "Adapter la dictée au curseur",
    ),
    (
        "Match capitals and the final period to the text around the cursor, and leave the period off a single word",
        "Adapte les majuscules et le point final au texte autour du curseur, et omet le point après un mot seul",
    ),
];

pub(super) const PORTUGUESE: &[(&str, &str)] = &[
    ("Fit dictation to the cursor", "Ajustar o ditado ao cursor"),
    (
        "Match capitals and the final period to the text around the cursor, and leave the period off a single word",
        "Ajusta as maiúsculas e o ponto final ao texto ao redor do cursor e omite o ponto em uma palavra só",
    ),
];

pub(super) const RUSSIAN: &[(&str, &str)] = &[
    (
        "Fit dictation to the cursor",
        "Подстраивать диктовку под курсор",
    ),
    (
        "Match capitals and the final period to the text around the cursor, and leave the period off a single word",
        "Согласует заглавные буквы и точку в конце с текстом вокруг курсора и не ставит точку после одного слова",
    ),
];

pub(super) const HUNGARIAN: &[(&str, &str)] = &[
    (
        "Fit dictation to the cursor",
        "Diktálás igazítása a kurzorhoz",
    ),
    (
        "Match capitals and the final period to the text around the cursor, and leave the period off a single word",
        "A nagybetűket és a záró pontot a kurzor körüli szöveghez igazítja, egyetlen szó után pedig elhagyja a pontot",
    ),
];

pub(super) const TURKISH: &[(&str, &str)] = &[
    ("Fit dictation to the cursor", "Dikteyi imlece uydur"),
    (
        "Match capitals and the final period to the text around the cursor, and leave the period off a single word",
        "Büyük harfleri ve sondaki noktayı imlecin çevresindeki metne uydurur, tek kelimede noktayı koymaz",
    ),
];
