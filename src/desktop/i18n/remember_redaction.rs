//! Labs › Remember redaction style: its Labs card.
//!
//! Not yet reviewed by native speakers, like their neighbouring tables.

/// Columns: Polish, Chinese (Simplified), Japanese, German, Spanish, Ukrainian.
#[rustfmt::skip]
pub(super) const TRANSLATIONS: &[(&str, [&str; 6])] = &[
    ("Remember redaction style", ["Zapamiętaj styl zaczerniania", "记住遮盖样式", "黒塗りスタイルを記憶", "Schwärzungsstil merken", "Recordar el estilo de censura", "Запам’ятовувати стиль зачорнення"]),
    ("With Capture on, Redact in the screenshot editor starts with the style and intensity you last chose", ["Gdy Nagrywanie jest włączone, zaczernianie w edytorze zrzutów zaczyna od ostatnio wybranego stylu i intensywności", "开启“采集”后，截图编辑器中的遮盖工具会沿用你上次选择的样式和强度", "「キャプチャ」がオンのとき、スクリーンショットエディタの黒塗りは前回選んだスタイルと強さで始まります", "Ist „Aufnahme“ eingeschaltet, beginnt das Schwärzen im Screenshot-Editor mit dem zuletzt gewählten Stil und der zuletzt gewählten Intensität", "Con Captura activado, Censurar en el editor de capturas empieza con el último estilo e intensidad que elegiste", "Коли ввімкнено «Запис», зачорнення в редакторі знімків починається з останнього вибраного стилю та інтенсивності"]),
];

#[rustfmt::skip]
pub(super) const FRENCH: &[(&str, &str)] = &[
    ("Remember redaction style", "Mémoriser le style de caviardage"),
    ("With Capture on, Redact in the screenshot editor starts with the style and intensity you last chose", "Quand Capture est activé, Caviarder dans l’éditeur de captures reprend le dernier style et la dernière intensité choisis"),
];

#[rustfmt::skip]
pub(super) const PORTUGUESE: &[(&str, &str)] = &[
    ("Remember redaction style", "Lembrar o estilo de ocultação"),
    ("With Capture on, Redact in the screenshot editor starts with the style and intensity you last chose", "Com Captura ativada, a ocultação no editor de capturas começa com o último estilo e intensidade que você escolheu"),
];

#[rustfmt::skip]
pub(super) const RUSSIAN: &[(&str, &str)] = &[
    ("Remember redaction style", "Запоминать стиль скрытия"),
    ("With Capture on, Redact in the screenshot editor starts with the style and intensity you last chose", "Когда включён «Захват», скрытие в редакторе снимков начинается с последнего выбранного стиля и интенсивности"),
];

#[rustfmt::skip]
pub(super) const HUNGARIAN: &[(&str, &str)] = &[
    ("Remember redaction style", "Kitakarási stílus megjegyzése"),
    ("With Capture on, Redact in the screenshot editor starts with the style and intensity you last chose", "Ha a Rögzítés be van kapcsolva, a képernyőkép-szerkesztőben a kitakarás a legutóbb választott stílussal és erősséggel indul"),
];

#[rustfmt::skip]
pub(super) const TURKISH: &[(&str, &str)] = &[
    ("Remember redaction style", "Karartma stilini hatırla"),
    ("With Capture on, Redact in the screenshot editor starts with the style and intensity you last chose", "Yakalama açıkken, ekran görüntüsü düzenleyicisindeki karartma son seçtiğiniz stil ve yoğunlukla başlar"),
];

#[rustfmt::skip]
pub(super) const ITALIAN: &[(&str, &str)] = &[
    ("Remember redaction style", "Ricorda lo stile di oscuramento"),
    ("With Capture on, Redact in the screenshot editor starts with the style and intensity you last chose", "Con Cattura attivo, Oscura nell’editor degli screenshot parte dall’ultimo stile e intensità che hai scelto"),
];

#[rustfmt::skip]
pub(super) const DUTCH: &[(&str, &str)] = &[
    ("Remember redaction style", "Stijl van onzichtbaar maken onthouden"),
    ("With Capture on, Redact in the screenshot editor starts with the style and intensity you last chose", "Met Opname aan begint onzichtbaar maken in de schermafbeeldingseditor met de stijl en intensiteit die je het laatst koos"),
];
