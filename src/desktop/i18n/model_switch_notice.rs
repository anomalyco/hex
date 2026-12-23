//! Labs › Show model after switching: its Labs card.
//!
//! Not yet reviewed by native speakers, like their neighbouring tables.

/// Columns: Polish, Chinese (Simplified), Japanese, German, Spanish, Ukrainian.
#[rustfmt::skip]
pub(super) const TRANSLATIONS: &[(&str, [&str; 6])] = &[
    ("Show model after switching", ["Pokazuj model po przełączeniu", "切换后显示模型", "切り替え後にモデルを表示", "Modell nach dem Wechsel anzeigen", "Mostrar el modelo al cambiar", "Показувати модель після перемикання"]),
    ("After the model switch shortcut swaps models, briefly show the new language and model beside the HUD", ["Gdy skrót zmiany modelu przełączy model, na chwilę pokaż nowy język i model obok HUD", "模型切换快捷键切换模型后，在 HUD 旁短暂显示新的语言和模型", "モデル切り替えショートカットでモデルを切り替えたあと、新しい言語とモデルを HUD の横に短く表示します", "Nachdem das Modellwechsel-Kürzel das Modell gewechselt hat, kurz die neue Sprache und das neue Modell neben dem HUD anzeigen", "Cuando el atajo de cambio de modelo cambia de modelo, muestra brevemente el nuevo idioma y modelo junto al HUD", "Коли скорочення зміни моделі перемикає модель, ненадовго показує нову мову й модель поруч із HUD"]),
];

#[rustfmt::skip]
pub(super) const FRENCH: &[(&str, &str)] = &[
    ("Show model after switching", "Afficher le modèle après le changement"),
    ("After the model switch shortcut swaps models, briefly show the new language and model beside the HUD", "Après un changement de modèle par le raccourci, affiche brièvement la nouvelle langue et le nouveau modèle à côté du HUD"),
];

#[rustfmt::skip]
pub(super) const PORTUGUESE: &[(&str, &str)] = &[
    ("Show model after switching", "Mostrar o modelo após a troca"),
    ("After the model switch shortcut swaps models, briefly show the new language and model beside the HUD", "Depois que o atalho troca de modelo, mostra rapidamente o novo idioma e modelo ao lado do HUD"),
];

#[rustfmt::skip]
pub(super) const RUSSIAN: &[(&str, &str)] = &[
    ("Show model after switching", "Показывать модель после переключения"),
    ("After the model switch shortcut swaps models, briefly show the new language and model beside the HUD", "Когда сочетание для смены модели переключает модель, ненадолго показывает новый язык и модель рядом с HUD"),
];

#[rustfmt::skip]
pub(super) const HUNGARIAN: &[(&str, &str)] = &[
    ("Show model after switching", "Modell megjelenítése váltás után"),
    ("After the model switch shortcut swaps models, briefly show the new language and model beside the HUD", "Miután a modellváltó billentyűparancs modellt vált, rövid időre megmutatja az új nyelvet és modellt a HUD mellett"),
];

#[rustfmt::skip]
pub(super) const TURKISH: &[(&str, &str)] = &[
    ("Show model after switching", "Geçişten sonra modeli göster"),
    ("After the model switch shortcut swaps models, briefly show the new language and model beside the HUD", "Model değiştirme kısayolu modeli değiştirdikten sonra yeni dili ve modeli HUD'un yanında kısa süre gösterir"),
];

#[rustfmt::skip]
pub(super) const ITALIAN: &[(&str, &str)] = &[
    ("Show model after switching", "Mostra il modello dopo il cambio"),
    ("After the model switch shortcut swaps models, briefly show the new language and model beside the HUD", "Dopo che la scorciatoia cambia modello, mostra per un attimo la nuova lingua e il nuovo modello accanto all'HUD"),
];

#[rustfmt::skip]
pub(super) const DUTCH: &[(&str, &str)] = &[
    ("Show model after switching", "Model tonen na het wisselen"),
    ("After the model switch shortcut swaps models, briefly show the new language and model beside the HUD", "Nadat de sneltoets voor modelwissel van model wisselt, kort de nieuwe taal en het nieuwe model naast de HUD tonen"),
];
