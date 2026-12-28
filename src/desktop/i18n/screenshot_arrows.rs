//! Screenshot editor arrow style picker (kind, start cap, end cap).
//!
//! Not yet reviewed by native speakers, like their neighbouring tables.

/// Columns: Polish, Chinese (Simplified), Japanese, German, Spanish, Ukrainian.
#[rustfmt::skip]
pub(super) const TRANSLATIONS: &[(&str, [&str; 6])] = &[
    ("Arrow style", ["Styl strzałki", "箭头样式", "矢印のスタイル", "Pfeilstil", "Estilo de flecha", "Стиль стрілки"]),
    ("Straight", ["Prosta", "直线", "直線", "Gerade", "Recta", "Пряма"]),
    ("Curved", ["Zakrzywiona", "曲线", "曲線", "Gebogen", "Curva", "Вигнута"]),
    ("Elbow", ["Łamana", "折线", "折れ線", "Winkel", "En ángulo", "Ламана"]),
    ("Start cap", ["Początek", "起点", "始点", "Anfang", "Inicio", "Початок"]),
    ("End cap", ["Koniec", "终点", "終点", "Ende", "Final", "Кінець"]),
    ("Chevron", ["Szewron", "人字形", "シェブロン", "Winkelspitze", "Chevrón", "Шеврон"]),
    ("Triangle", ["Trójkąt", "三角形", "三角形", "Dreieck", "Triángulo", "Трикутник"]),
    ("Dot", ["Kropka", "圆点", "ドット", "Punkt", "Punto", "Крапка"]),
];

#[rustfmt::skip]
pub(super) const FRENCH: &[(&str, &str)] = &[
    ("Arrow style", "Style de flèche"),
    ("Straight", "Droite"),
    ("Curved", "Courbe"),
    ("Elbow", "Coudée"),
    ("Start cap", "Début"),
    ("End cap", "Fin"),
    ("Chevron", "Chevron"),
    ("Triangle", "Triangle"),
    ("Dot", "Point"),
];

#[rustfmt::skip]
pub(super) const PORTUGUESE: &[(&str, &str)] = &[
    ("Arrow style", "Estilo da seta"),
    ("Straight", "Reta"),
    ("Curved", "Curva"),
    ("Elbow", "Em ângulo"),
    ("Start cap", "Início"),
    ("End cap", "Fim"),
    ("Chevron", "Divisa"),
    ("Triangle", "Triângulo"),
    ("Dot", "Ponto"),
];

#[rustfmt::skip]
pub(super) const RUSSIAN: &[(&str, &str)] = &[
    ("Arrow style", "Стиль стрелки"),
    ("Straight", "Прямая"),
    ("Curved", "Изогнутая"),
    ("Elbow", "Ломаная"),
    ("Start cap", "Начало"),
    ("End cap", "Конец"),
    ("Chevron", "Шеврон"),
    ("Triangle", "Треугольник"),
    ("Dot", "Точка"),
];

#[rustfmt::skip]
pub(super) const HUNGARIAN: &[(&str, &str)] = &[
    ("Arrow style", "Nyíl stílusa"),
    ("Straight", "Egyenes"),
    ("Curved", "Ívelt"),
    ("Elbow", "Derékszögű"),
    ("Start cap", "Kezdet"),
    ("End cap", "Vég"),
    ("Chevron", "Nyitott nyíl"),
    ("Triangle", "Háromszög"),
    ("Dot", "Pont"),
];

#[rustfmt::skip]
pub(super) const TURKISH: &[(&str, &str)] = &[
    ("Arrow style", "Ok stili"),
    ("Straight", "Düz"),
    ("Curved", "Eğri"),
    ("Elbow", "Dirsekli"),
    ("Start cap", "Başlangıç"),
    ("End cap", "Bitiş"),
    ("Chevron", "Açık ok"),
    ("Triangle", "Üçgen"),
    ("Dot", "Nokta"),
];

#[rustfmt::skip]
pub(super) const ITALIAN: &[(&str, &str)] = &[
    ("Arrow style", "Stile freccia"),
    ("Straight", "Dritta"),
    ("Curved", "Curva"),
    ("Elbow", "A gomito"),
    ("Start cap", "Inizio"),
    ("End cap", "Fine"),
    ("Chevron", "Freccia aperta"),
    ("Triangle", "Triangolo"),
    ("Dot", "Punto"),
];

#[rustfmt::skip]
pub(super) const DUTCH: &[(&str, &str)] = &[
    ("Arrow style", "Pijlstijl"),
    ("Straight", "Recht"),
    ("Curved", "Gebogen"),
    ("Elbow", "Haaks"),
    ("Start cap", "Begin"),
    ("End cap", "Einde"),
    ("Chevron", "Open pijl"),
    ("Triangle", "Driehoek"),
    ("Dot", "Punt"),
];
