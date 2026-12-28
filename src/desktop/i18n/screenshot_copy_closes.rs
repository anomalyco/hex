//! Capture › Screenshots › Close editor after copy.
//!
//! Not yet reviewed by native speakers, like their neighbouring tables.

/// Columns: Polish, Chinese (Simplified), Japanese, German, Spanish, Ukrainian.
#[rustfmt::skip]
pub(super) const TRANSLATIONS: &[(&str, [&str; 6])] = &[
    ("Close editor after copy", ["Zamykaj edytor po skopiowaniu", "复制后关闭编辑器", "コピー後にエディタを閉じる", "Editor nach dem Kopieren schließen", "Cerrar el editor al copiar", "Закривати редактор після копіювання"]),
    ("Copying an edited screenshot closes the editor and dismisses its card in the corner", ["Skopiowanie edytowanego zrzutu zamyka edytor i odrzuca jego kartę w rogu", "复制编辑过的截图后，编辑器会关闭，角落里的卡片也会消失", "編集したスクリーンショットをコピーすると、エディタが閉じて隅のカードも消えます", "Das Kopieren eines bearbeiteten Bildschirmfotos schließt den Editor und blendet seine Karte in der Ecke aus", "Al copiar una captura editada se cierra el editor y se descarta su tarjeta de la esquina", "Копіювання відредагованого знімка закриває редактор і прибирає його картку в куті"]),
];

#[rustfmt::skip]
pub(super) const FRENCH: &[(&str, &str)] = &[
    ("Close editor after copy", "Fermer l’éditeur après la copie"),
    ("Copying an edited screenshot closes the editor and dismisses its card in the corner", "Copier une capture modifiée ferme l’éditeur et retire sa vignette du coin"),
];

#[rustfmt::skip]
pub(super) const PORTUGUESE: &[(&str, &str)] = &[
    ("Close editor after copy", "Fechar o editor após copiar"),
    ("Copying an edited screenshot closes the editor and dismisses its card in the corner", "Copiar uma captura editada fecha o editor e dispensa o cartão no canto"),
];

#[rustfmt::skip]
pub(super) const RUSSIAN: &[(&str, &str)] = &[
    ("Close editor after copy", "Закрывать редактор после копирования"),
    ("Copying an edited screenshot closes the editor and dismisses its card in the corner", "Копирование отредактированного снимка закрывает редактор и убирает его карточку в углу"),
];

#[rustfmt::skip]
pub(super) const HUNGARIAN: &[(&str, &str)] = &[
    ("Close editor after copy", "Szerkesztő bezárása másolás után"),
    ("Copying an edited screenshot closes the editor and dismisses its card in the corner", "A szerkesztett képernyőkép másolása bezárja a szerkesztőt, és elrejti a kártyáját a sarokban"),
];

#[rustfmt::skip]
pub(super) const TURKISH: &[(&str, &str)] = &[
    ("Close editor after copy", "Kopyaladıktan sonra düzenleyiciyi kapat"),
    ("Copying an edited screenshot closes the editor and dismisses its card in the corner", "Düzenlenmiş bir ekran görüntüsünü kopyalamak düzenleyiciyi kapatır ve köşedeki kartını kaldırır"),
];

#[rustfmt::skip]
pub(super) const ITALIAN: &[(&str, &str)] = &[
    ("Close editor after copy", "Chiudi l’editor dopo la copia"),
    ("Copying an edited screenshot closes the editor and dismisses its card in the corner", "Copiare uno screenshot modificato chiude l’editor e rimuove la sua scheda nell’angolo"),
];

#[rustfmt::skip]
pub(super) const DUTCH: &[(&str, &str)] = &[
    ("Close editor after copy", "Editor sluiten na kopiëren"),
    ("Copying an edited screenshot closes the editor and dismisses its card in the corner", "Een bewerkte schermafbeelding kopiëren sluit de editor en verwijdert de kaart in de hoek"),
];
