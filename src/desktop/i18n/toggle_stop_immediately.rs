//! Labs › Stop immediately in Toggle mode: its Labs card.
//!
//! Not yet reviewed by native speakers, like their neighbouring tables.

/// Columns: Polish, Chinese (Simplified), Japanese, German, Spanish, Ukrainian.
#[rustfmt::skip]
pub(super) const TRANSLATIONS: &[(&str, [&str; 6])] = &[
    ("Stop immediately in Toggle mode", ["Zatrzymuj od razu w trybie przełączania", "切换模式下立即停止", "切り替えモードですぐに停止", "Im Umschaltmodus sofort stoppen", "Detener al instante en modo alternar", "Зупиняти одразу в режимі перемикання"]),
    ("Stop listening when you press the shortcut again. Text can appear sooner, but pressing too early can cut off your last word.", ["Przestań słuchać, gdy ponownie naciśniesz skrót. Tekst może pojawić się szybciej, ale zbyt wczesne naciśnięcie może uciąć ostatnie słowo.", "再次按下快捷键时立即停止收听。文字会更快出现，但按得太早可能会截掉最后一个词。", "ショートカットをもう一度押した時点で聞き取りを止めます。テキストが早く表示されますが、押すのが早すぎると最後の単語が切れることがあります。", "Hört auf zuzuhören, sobald du das Kürzel erneut drückst. Der Text erscheint früher, aber ein zu früher Druck kann dein letztes Wort abschneiden.", "Deja de escuchar al pulsar de nuevo el atajo. El texto puede aparecer antes, pero pulsar demasiado pronto puede cortar tu última palabra.", "Припиняє слухати, щойно ви знову натискаєте комбінацію. Текст може з'явитися швидше, але надто раннє натискання може обрізати останнє слово."]),
];

pub(super) const FRENCH: &[(&str, &str)] = &[
    (
        "Stop immediately in Toggle mode",
        "Arrêter immédiatement en mode bascule",
    ),
    (
        "Stop listening when you press the shortcut again. Text can appear sooner, but pressing too early can cut off your last word.",
        "Arrête l'écoute dès que vous appuyez à nouveau sur le raccourci. Le texte peut apparaître plus tôt, mais appuyer trop tôt peut couper votre dernier mot.",
    ),
];

pub(super) const PORTUGUESE: &[(&str, &str)] = &[
    (
        "Stop immediately in Toggle mode",
        "Parar imediatamente no modo alternar",
    ),
    (
        "Stop listening when you press the shortcut again. Text can appear sooner, but pressing too early can cut off your last word.",
        "Para de ouvir quando você pressiona o atalho de novo. O texto pode aparecer mais cedo, mas pressionar cedo demais pode cortar sua última palavra.",
    ),
];

pub(super) const RUSSIAN: &[(&str, &str)] = &[
    (
        "Stop immediately in Toggle mode",
        "Останавливать сразу в режиме переключения",
    ),
    (
        "Stop listening when you press the shortcut again. Text can appear sooner, but pressing too early can cut off your last word.",
        "Перестаёт слушать, как только вы снова нажимаете сочетание клавиш. Текст может появиться раньше, но слишком раннее нажатие может обрезать последнее слово.",
    ),
];

pub(super) const HUNGARIAN: &[(&str, &str)] = &[
    (
        "Stop immediately in Toggle mode",
        "Azonnali leállítás Koppintás módban",
    ),
    (
        "Stop listening when you press the shortcut again. Text can appear sooner, but pressing too early can cut off your last word.",
        "Abbahagyja a hallgatást, amikor újra megnyomod a billentyűparancsot. A szöveg hamarabb megjelenhet, de a túl korai lenyomás levághatja az utolsó szavad.",
    ),
];

pub(super) const TURKISH: &[(&str, &str)] = &[
    (
        "Stop immediately in Toggle mode",
        "Aç/Kapat modunda hemen durdur",
    ),
    (
        "Stop listening when you press the shortcut again. Text can appear sooner, but pressing too early can cut off your last word.",
        "Kısayola yeniden bastığınızda dinlemeyi durdurur. Metin daha erken görünebilir, ancak çok erken basmak son kelimenizi kesebilir.",
    ),
];
