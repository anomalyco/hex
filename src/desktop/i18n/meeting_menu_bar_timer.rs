//! Labs › Hide meeting timer in menu bar's strings: the card that turns the
//! lab on. Kept beside the main table so it stays under the source cap, like
//! `speaker_names`.
//!
//! Not yet reviewed by native speakers, like their neighbouring tables.

/// Columns: Polish, Chinese (Simplified), Japanese, German, Spanish, Ukrainian.
#[rustfmt::skip]
pub(super) const TRANSLATIONS: &[(&str, [&str; 6])] = &[
    ("Hide meeting timer in menu bar", ["Ukryj licznik spotkania na pasku menu", "隐藏菜单栏中的会议计时器", "メニューバーの会議タイマーを隠す", "Meeting-Timer in der Menüleiste ausblenden", "Ocultar el temporizador de reunión en la barra de menús", "Приховати таймер зустрічі в рядку меню"]),
    ("Show only Hex's recording icon in the menu bar while a meeting records, without the elapsed time beside it", ["Pokazuj na pasku menu tylko ikonę nagrywania Hex podczas nagrywania spotkania, bez upływającego czasu obok", "会议录制时仅在菜单栏显示 Hex 的录制图标，不在旁边显示已用时间", "会議の録音中はメニューバーに Hex の録音アイコンだけを表示し、横に経過時間を表示しません", "Zeigt während einer Meeting-Aufnahme nur das Hex-Aufnahmesymbol in der Menüleiste, ohne die verstrichene Zeit daneben", "Muestra solo el icono de grabación de Hex en la barra de menús mientras se graba una reunión, sin el tiempo transcurrido al lado", "Показувати в рядку меню лише значок запису Hex під час запису зустрічі, без часу поруч"]),
];

pub(super) const FRENCH: &[(&str, &str)] = &[
    (
        "Hide meeting timer in menu bar",
        "Masquer le minuteur de réunion dans la barre de menus",
    ),
    (
        "Show only Hex's recording icon in the menu bar while a meeting records, without the elapsed time beside it",
        "Afficher uniquement l'icône d'enregistrement de Hex dans la barre de menus pendant une réunion, sans le temps écoulé à côté",
    ),
];

pub(super) const PORTUGUESE: &[(&str, &str)] = &[
    (
        "Hide meeting timer in menu bar",
        "Ocultar cronômetro de reunião na barra de menus",
    ),
    (
        "Show only Hex's recording icon in the menu bar while a meeting records, without the elapsed time beside it",
        "Mostra apenas o ícone de gravação do Hex na barra de menus enquanto uma reunião é gravada, sem o tempo decorrido ao lado",
    ),
];

pub(super) const RUSSIAN: &[(&str, &str)] = &[
    (
        "Hide meeting timer in menu bar",
        "Скрыть таймер встречи в строке меню",
    ),
    (
        "Show only Hex's recording icon in the menu bar while a meeting records, without the elapsed time beside it",
        "Показывать в строке меню только значок записи Hex во время записи встречи, без прошедшего времени рядом",
    ),
];

pub(super) const HUNGARIAN: &[(&str, &str)] = &[
    (
        "Hide meeting timer in menu bar",
        "Megbeszélés időzítőjének elrejtése a menüsorban",
    ),
    (
        "Show only Hex's recording icon in the menu bar while a meeting records, without the elapsed time beside it",
        "Megbeszélés rögzítésekor csak a Hex felvétel ikonja látszik a menüsorban, az eltelt idő nem",
    ),
];

pub(super) const TURKISH: &[(&str, &str)] = &[
    (
        "Hide meeting timer in menu bar",
        "Menü çubuğunda toplantı zamanlayıcısını gizle",
    ),
    (
        "Show only Hex's recording icon in the menu bar while a meeting records, without the elapsed time beside it",
        "Toplantı kaydedilirken menü çubuğunda yanında geçen süre olmadan yalnızca Hex'in kayıt simgesini gösterin",
    ),
];
