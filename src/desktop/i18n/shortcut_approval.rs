//! The listener card's hint while the desktop's shortcuts dialog waits for
//! approval (#4568).
//!
//! Not yet reviewed by native speakers, like their neighbouring tables.

const HINT: &str = "Ready anywhere · Approve Hex's shortcuts in your desktop's dialog";

/// Columns: Polish, Chinese (Simplified), Japanese, German, Spanish, Ukrainian.
#[rustfmt::skip]
pub(super) const TRANSLATIONS: &[(&str, [&str; 6])] = &[
    (HINT, ["Gotowe wszędzie · Zatwierdź skróty Hex w oknie dialogowym pulpitu", "随处可用 · 请在桌面的对话框中批准 Hex 的快捷键", "どこでも利用可能 · デスクトップのダイアログで Hex のショートカットを承認してください", "Überall bereit · Bestätige die Tastenkürzel von Hex im Dialog des Desktops", "Listo en cualquier lugar · Aprueba los atajos de Hex en el diálogo del escritorio", "Готово всюди · Схваліть комбінації клавіш Hex у діалозі стільниці"]),
];

pub(super) const FRENCH: &[(&str, &str)] = &[(
    HINT,
    "Prêt partout · Approuvez les raccourcis de Hex dans la fenêtre de votre bureau",
)];

pub(super) const PORTUGUESE: &[(&str, &str)] = &[(
    HINT,
    "Pronto em qualquer lugar · Aprove os atalhos do Hex na caixa de diálogo do ambiente de trabalho",
)];

pub(super) const RUSSIAN: &[(&str, &str)] = &[(
    HINT,
    "Готово везде · Подтвердите сочетания клавиш Hex в диалоге окружения",
)];

pub(super) const HUNGARIAN: &[(&str, &str)] = &[(
    HINT,
    "Bárhol kész · Hagyja jóvá a Hex billentyűparancsait az asztali környezet párbeszédablakában",
)];

pub(super) const TURKISH: &[(&str, &str)] = &[(
    HINT,
    "Her yerde hazır · Hex'in kısayollarını masaüstünüzün iletişim kutusunda onaylayın",
)];

pub(super) const ITALIAN: &[(&str, &str)] = &[(
    HINT,
    "Pronto ovunque · Approva le scorciatoie di Hex nella finestra di dialogo del desktop",
)];

pub(super) const DUTCH: &[(&str, &str)] = &[(
    HINT,
    "Overal klaar · Keur de sneltoetsen van Hex goed in het venster van je bureaublad",
)];
