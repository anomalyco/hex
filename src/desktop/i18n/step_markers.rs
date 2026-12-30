//! Labs › Numbered step markers: its Labs card, tool, and first-number control.
//!
//! Not yet reviewed by native speakers, like their neighbouring tables.

/// Columns: Polish, Chinese (Simplified), Japanese, German, Spanish, Ukrainian.
#[rustfmt::skip]
pub(super) const TRANSLATIONS: &[(&str, [&str; 6])] = &[
    ("Numbered step markers", ["Numerowane znaczniki kroków", "带编号的步骤标记", "番号付きステップマーカー", "Nummerierte Schrittmarken", "Marcadores de pasos numerados", "Нумеровані позначки кроків"]),
    ("Click a screenshot in the editor to place 1, 2, 3 in filled circles. Needs Capture.", ["Klikaj zrzut ekranu w edytorze, aby umieszczać 1, 2, 3 w wypełnionych kółkach. Wymaga funkcji Nagrywanie.", "在编辑器中点击截图，即可放置实心圆圈中的 1、2、3。需要开启“采集”。", "エディタでスクリーンショットをクリックすると、塗りつぶした円に 1、2、3 を配置します。「キャプチャ」が必要です。", "Klicke im Editor auf ein Bildschirmfoto, um 1, 2, 3 in gefüllten Kreisen zu setzen. Benötigt Aufnahme.", "Haz clic en una captura en el editor para colocar 1, 2, 3 en círculos rellenos. Requiere Captura.", "Клацайте знімок екрана в редакторі, щоб ставити 1, 2, 3 у заповнених колах. Потрібна функція «Запис»."]),
    ("Step marker", ["Znacznik kroku", "步骤标记", "ステップマーカー", "Schrittmarke", "Marcador de paso", "Позначка кроку"]),
    ("First number", ["Pierwszy numer", "起始编号", "最初の番号", "Erste Nummer", "Primer número", "Перший номер"]),
    ("Lower first number", ["Zmniejsz pierwszy numer", "减小起始编号", "最初の番号を減らす", "Erste Nummer verringern", "Reducir el primer número", "Зменшити перший номер"]),
    ("Raise first number", ["Zwiększ pierwszy numer", "增大起始编号", "最初の番号を増やす", "Erste Nummer erhöhen", "Aumentar el primer número", "Збільшити перший номер"]),
];

#[rustfmt::skip]
pub(super) const FRENCH: &[(&str, &str)] = &[
    ("Numbered step markers", "Repères d’étapes numérotés"),
    ("Click a screenshot in the editor to place 1, 2, 3 in filled circles. Needs Capture.", "Cliquez sur une capture d’écran dans l’éditeur pour placer 1, 2, 3 dans des cercles pleins. Nécessite Capture."),
    ("Step marker", "Repère d’étape"),
    ("First number", "Premier numéro"),
    ("Lower first number", "Diminuer le premier numéro"),
    ("Raise first number", "Augmenter le premier numéro"),
];

#[rustfmt::skip]
pub(super) const PORTUGUESE: &[(&str, &str)] = &[
    ("Numbered step markers", "Marcadores de etapas numerados"),
    ("Click a screenshot in the editor to place 1, 2, 3 in filled circles. Needs Capture.", "Clique em uma captura de tela no editor para colocar 1, 2, 3 em círculos preenchidos. Requer Captura."),
    ("Step marker", "Marcador de etapa"),
    ("First number", "Primeiro número"),
    ("Lower first number", "Diminuir o primeiro número"),
    ("Raise first number", "Aumentar o primeiro número"),
];

#[rustfmt::skip]
pub(super) const RUSSIAN: &[(&str, &str)] = &[
    ("Numbered step markers", "Нумерованные метки шагов"),
    ("Click a screenshot in the editor to place 1, 2, 3 in filled circles. Needs Capture.", "Щёлкайте снимок экрана в редакторе, чтобы ставить 1, 2, 3 в закрашенных кругах. Нужна функция «Захват»."),
    ("Step marker", "Метка шага"),
    ("First number", "Первый номер"),
    ("Lower first number", "Уменьшить первый номер"),
    ("Raise first number", "Увеличить первый номер"),
];

#[rustfmt::skip]
pub(super) const HUNGARIAN: &[(&str, &str)] = &[
    ("Numbered step markers", "Számozott lépésjelölők"),
    ("Click a screenshot in the editor to place 1, 2, 3 in filled circles. Needs Capture.", "Kattints egy képernyőképre a szerkesztőben, hogy kitöltött körökben elhelyezd az 1, 2, 3 számokat. Ehhez kell: Rögzítés."),
    ("Step marker", "Lépésjelölő"),
    ("First number", "Első szám"),
    ("Lower first number", "Első szám csökkentése"),
    ("Raise first number", "Első szám növelése"),
];

#[rustfmt::skip]
pub(super) const TURKISH: &[(&str, &str)] = &[
    ("Numbered step markers", "Numaralı adım işaretleri"),
    ("Click a screenshot in the editor to place 1, 2, 3 in filled circles. Needs Capture.", "Düzenleyicide bir ekran görüntüsüne tıklayarak dolu daireler içine 1, 2, 3 yerleştirin. Yakalama gerekir."),
    ("Step marker", "Adım işareti"),
    ("First number", "İlk numara"),
    ("Lower first number", "İlk numarayı azalt"),
    ("Raise first number", "İlk numarayı artır"),
];

#[rustfmt::skip]
pub(super) const ITALIAN: &[(&str, &str)] = &[
    ("Numbered step markers", "Indicatori di passaggio numerati"),
    ("Click a screenshot in the editor to place 1, 2, 3 in filled circles. Needs Capture.", "Fai clic su uno screenshot nell’editor per inserire 1, 2, 3 in cerchi pieni. Richiede Cattura."),
    ("Step marker", "Indicatore di passaggio"),
    ("First number", "Primo numero"),
    ("Lower first number", "Riduci il primo numero"),
    ("Raise first number", "Aumenta il primo numero"),
];

#[rustfmt::skip]
pub(super) const DUTCH: &[(&str, &str)] = &[
    ("Numbered step markers", "Genummerde stapmarkeringen"),
    ("Click a screenshot in the editor to place 1, 2, 3 in filled circles. Needs Capture.", "Klik op een schermafbeelding in de editor om 1, 2, 3 in gevulde cirkels te plaatsen. Vereist Opname."),
    ("Step marker", "Stapmarkering"),
    ("First number", "Eerste nummer"),
    ("Lower first number", "Eerste nummer verlagen"),
    ("Raise first number", "Eerste nummer verhogen"),
];
