//! Annotate's Shift strings: the recording capsule's pen tooltips and the
//! How it works steps that say Shift alone draws, and lifts the pen while it
//! is on. Kept beside the main table so it and the one-language tables stay
//! under the source cap.
//!
//! Not yet reviewed by native speakers, like their neighbouring tables.

/// Columns: Polish, Chinese (Simplified), Japanese, German, Spanish, Ukrainian.
#[rustfmt::skip]
pub(super) const TRANSLATIONS: &[(&str, [&str; 6])] = &[
    ("Draw · Hold Shift to draw", ["Rysuj · Przytrzymaj Shift, aby rysować", "绘制 · 按住 Shift 即可绘制", "描く · Shift を押している間も描けます", "Zeichnen · Umschalt halten zum Zeichnen", "Dibujar · Mantén Mayús para dibujar", "Малювати · Утримуйте Shift, щоб малювати"]),
    ("Stop drawing · Hold Shift to use the pointer", ["Zakończ rysowanie · Przytrzymaj Shift, aby użyć wskaźnika", "停止绘制 · 按住 Shift 可使用指针", "描画を終了 · Shift を押している間はポインタを使えます", "Zeichnen beenden · Umschalt halten, um den Zeiger zu nutzen", "Dejar de dibujar · Mantén Mayús para usar el puntero", "Припинити малювання · Утримуйте Shift, щоб користуватися вказівником"]),
    ("While it records, hold Shift and move the pointer; no click needed. Holding the shortcut draws too", ["Podczas nagrywania przytrzymaj Shift i poruszaj wskaźnikiem; bez klikania. Przytrzymanie skrótu też rysuje", "录制时按住 Shift 并移动指针，无需点击。按住快捷键也能绘制", "録画中に Shift を押したままポインタを動かします。クリックは不要です。ショートカットの長押しでも描けます", "Halte während der Aufnahme Umschalt und bewege den Zeiger; ohne Klicken. Das Kürzel zu halten zeichnet auch", "Mientras graba, mantén Mayús y mueve el puntero; sin hacer clic. Mantener el atajo también dibuja", "Під час запису утримуйте Shift і рухайте вказівником; клацати не треба. Утримування сполучення клавіш теж малює"]),
    ("Or click the pen on the bar, then drag to draw. Hold Shift to use the pointer; click the pen again or press Esc to stop", ["Albo kliknij pióro na pasku i przeciągnij, aby rysować. Przytrzymaj Shift, aby użyć wskaźnika; kliknij pióro ponownie lub naciśnij Esc, aby zakończyć", "或点击栏上的画笔，然后拖动绘制。按住 Shift 可使用指针；再次点击画笔或按 Esc 停止", "またはバーのペンをクリックし、ドラッグして描きます。Shift を押している間はポインタを使えます。ペンをもう一度クリックするか Esc で終了します", "Oder klicke auf den Stift in der Leiste und ziehe zum Zeichnen. Halte Umschalt, um den Zeiger zu nutzen; klicke erneut auf den Stift oder drücke Esc zum Beenden", "O haz clic en el lápiz de la barra y arrastra para dibujar. Mantén Mayús para usar el puntero; haz clic de nuevo en el lápiz o pulsa Esc para parar", "Або натисніть перо на панелі й перетягуйте, щоб малювати. Утримуйте Shift, щоб користуватися вказівником; натисніть перо знову або Esc, щоб зупинити"]),
];

#[rustfmt::skip]
pub(super) const FRENCH: &[(&str, &str)] = &[
    ("Draw · Hold Shift to draw", "Dessiner · Maintenez Maj pour dessiner"),
    ("Stop drawing · Hold Shift to use the pointer", "Arrêter de dessiner · Maintenez Maj pour utiliser le pointeur"),
    ("While it records, hold Shift and move the pointer; no click needed. Holding the shortcut draws too", "Pendant l'enregistrement, maintenez Maj et déplacez le pointeur ; pas besoin de cliquer. Maintenir le raccourci dessine aussi"),
    ("Or click the pen on the bar, then drag to draw. Hold Shift to use the pointer; click the pen again or press Esc to stop", "Ou cliquez sur le stylo de la barre, puis faites glisser pour dessiner. Maintenez Maj pour utiliser le pointeur ; cliquez à nouveau sur le stylo ou appuyez sur Échap pour arrêter"),
];

#[rustfmt::skip]
pub(super) const PORTUGUESE: &[(&str, &str)] = &[
    ("Draw · Hold Shift to draw", "Desenhar · Segure Shift para desenhar"),
    ("Stop drawing · Hold Shift to use the pointer", "Parar de desenhar · Segure Shift para usar o ponteiro"),
    ("While it records, hold Shift and move the pointer; no click needed. Holding the shortcut draws too", "Durante a gravação, segure Shift e mova o ponteiro; não é preciso clicar. Segurar o atalho também desenha"),
    ("Or click the pen on the bar, then drag to draw. Hold Shift to use the pointer; click the pen again or press Esc to stop", "Ou clique na caneta da barra e arraste para desenhar. Segure Shift para usar o ponteiro; clique na caneta de novo ou pressione Esc para parar"),
];

#[rustfmt::skip]
pub(super) const RUSSIAN: &[(&str, &str)] = &[
    ("Draw · Hold Shift to draw", "Рисовать · Удерживайте Shift, чтобы рисовать"),
    ("Stop drawing · Hold Shift to use the pointer", "Закончить рисование · Удерживайте Shift, чтобы пользоваться указателем"),
    ("While it records, hold Shift and move the pointer; no click needed. Holding the shortcut draws too", "Во время записи удерживайте Shift и двигайте указатель; щёлкать не нужно. Удержание сочетания клавиш тоже рисует"),
    ("Or click the pen on the bar, then drag to draw. Hold Shift to use the pointer; click the pen again or press Esc to stop", "Или щёлкните перо на панели и рисуйте перетаскиванием. Удерживайте Shift, чтобы пользоваться указателем; щёлкните перо снова или нажмите Esc, чтобы закончить"),
];

#[rustfmt::skip]
pub(super) const HUNGARIAN: &[(&str, &str)] = &[
    ("Draw · Hold Shift to draw", "Rajzolás · Rajzoláshoz tartsa nyomva a Shiftet"),
    ("Stop drawing · Hold Shift to use the pointer", "Rajzolás befejezése · A mutató használatához tartsa nyomva a Shiftet"),
    ("While it records, hold Shift and move the pointer; no click needed. Holding the shortcut draws too", "Felvétel közben tartsa nyomva a Shiftet és mozgassa a mutatót; kattintás nem kell. A billentyűparancs nyomva tartása is rajzol"),
    ("Or click the pen on the bar, then drag to draw. Hold Shift to use the pointer; click the pen again or press Esc to stop", "Vagy kattintson a sávon lévő tollra, majd húzással rajzoljon. A mutató használatához tartsa nyomva a Shiftet; a befejezéshez kattintson újra a tollra, vagy nyomja meg az Esc billentyűt"),
];

#[rustfmt::skip]
pub(super) const TURKISH: &[(&str, &str)] = &[
    ("Draw · Hold Shift to draw", "Çiz · Çizmek için Shift'i basılı tutun"),
    ("Stop drawing · Hold Shift to use the pointer", "Çizmeyi durdur · İmleci kullanmak için Shift'i basılı tutun"),
    ("While it records, hold Shift and move the pointer; no click needed. Holding the shortcut draws too", "Kayıt sürerken Shift'i basılı tutup imleci hareket ettirin; tıklamaya gerek yok. Kısayolu basılı tutmak da çizer"),
    ("Or click the pen on the bar, then drag to draw. Hold Shift to use the pointer; click the pen again or press Esc to stop", "Ya da çubuktaki kaleme tıklayıp sürükleyerek çizin. İmleci kullanmak için Shift'i basılı tutun; durdurmak için kaleme tekrar tıklayın veya Esc'ye basın"),
];
