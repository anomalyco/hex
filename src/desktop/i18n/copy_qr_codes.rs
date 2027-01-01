//! Labs › Copy QR codes: its Labs card.
//!
//! Not yet reviewed by native speakers, like their neighbouring tables.

/// Columns: Polish, Chinese (Simplified), Japanese, German, Spanish, Ukrainian.
#[rustfmt::skip]
pub(super) const TRANSLATIONS: &[(&str, [&str; 6])] = &[
    ("Copy QR codes", ["Kopiowanie kodów QR", "复制二维码", "QR コードをコピー", "QR-Codes kopieren", "Copiar códigos QR", "Копіювання QR-кодів"]),
    ("When Copy text finds QR codes in the selected area, copy what they contain instead of the text. Needs Capture.", ["Gdy Kopiuj tekst znajdzie kody QR w zaznaczonym obszarze, skopiuj ich zawartość zamiast tekstu. Wymaga funkcji Nagrywanie.", "当“复制文本”在所选区域中找到二维码时，复制其内容而不是文本。需要开启“采集”。", "「テキストをコピー」が選択範囲内に QR コードを見つけたら、テキストの代わりにその内容をコピーします。「キャプチャ」が必要です。", "Wenn „Text kopieren“ im ausgewählten Bereich QR-Codes findet, wird deren Inhalt statt des Texts kopiert. Benötigt Aufnahme.", "Cuando Copiar texto encuentra códigos QR en el área seleccionada, copia su contenido en lugar del texto. Requiere Captura.", "Коли «Копіювати текст» знаходить QR-коди у вибраній області, копіювати їхній вміст замість тексту. Потрібна функція «Запис»."]),
];

#[rustfmt::skip]
pub(super) const FRENCH: &[(&str, &str)] = &[
    ("Copy QR codes", "Copier les codes QR"),
    ("When Copy text finds QR codes in the selected area, copy what they contain instead of the text. Needs Capture.", "Quand Copier le texte trouve des codes QR dans la zone sélectionnée, copier leur contenu au lieu du texte. Nécessite Capture."),
];

#[rustfmt::skip]
pub(super) const PORTUGUESE: &[(&str, &str)] = &[
    ("Copy QR codes", "Copiar códigos QR"),
    ("When Copy text finds QR codes in the selected area, copy what they contain instead of the text. Needs Capture.", "Quando Copiar texto encontrar códigos QR na área selecionada, copiar o conteúdo deles em vez do texto. Requer Captura."),
];

#[rustfmt::skip]
pub(super) const RUSSIAN: &[(&str, &str)] = &[
    ("Copy QR codes", "Копирование QR-кодов"),
    ("When Copy text finds QR codes in the selected area, copy what they contain instead of the text. Needs Capture.", "Если «Скопировать текст» находит QR-коды в выбранной области, копировать их содержимое вместо текста. Нужна функция «Захват»."),
];

#[rustfmt::skip]
pub(super) const HUNGARIAN: &[(&str, &str)] = &[
    ("Copy QR codes", "QR-kódok másolása"),
    ("When Copy text finds QR codes in the selected area, copy what they contain instead of the text. Needs Capture.", "Ha a Szöveg másolása QR-kódokat talál a kijelölt területen, a szöveg helyett azok tartalmát másolja. Ehhez kell: Rögzítés."),
];

#[rustfmt::skip]
pub(super) const TURKISH: &[(&str, &str)] = &[
    ("Copy QR codes", "QR kodlarını kopyala"),
    ("When Copy text finds QR codes in the selected area, copy what they contain instead of the text. Needs Capture.", "Metni kopyala, seçilen alanda QR kodları bulursa metin yerine içeriklerini kopyalar. Yakalama gerekir."),
];

#[rustfmt::skip]
pub(super) const ITALIAN: &[(&str, &str)] = &[
    ("Copy QR codes", "Copia codici QR"),
    ("When Copy text finds QR codes in the selected area, copy what they contain instead of the text. Needs Capture.", "Quando Copia testo trova codici QR nell’area selezionata, copia il loro contenuto invece del testo. Richiede Cattura."),
];

#[rustfmt::skip]
pub(super) const DUTCH: &[(&str, &str)] = &[
    ("Copy QR codes", "QR-codes kopiëren"),
    ("When Copy text finds QR codes in the selected area, copy what they contain instead of the text. Needs Capture.", "Als Tekst kopiëren QR-codes vindt in het geselecteerde gebied, kopieer dan hun inhoud in plaats van de tekst. Vereist Opname."),
];
