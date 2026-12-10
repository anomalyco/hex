//! Labs › Compositor shortcuts: the Labs card.
//!
//! Not yet reviewed by native speakers, like their neighbouring tables.

/// Columns: Polish, Chinese (Simplified), Japanese, German, Spanish, Ukrainian.
#[rustfmt::skip]
pub(super) const TRANSLATIONS: &[(&str, [&str; 6])] = &[
    ("Compositor shortcuts", ["Skróty kompozytora", "合成器快捷键", "コンポジターのショートカット", "Compositor-Kürzel", "Atajos del compositor", "Скорочення компоновника"]),
    ("On Wayland desktops that offer it, such as Hyprland, the desktop binds the exact keys you record, without a config edit", ["Na pulpitach Wayland, które to oferują, takich jak Hyprland, pulpit przypisuje dokładnie nagrane klawisze, bez edycji konfiguracji", "在提供此功能的 Wayland 桌面（例如 Hyprland）上，桌面会绑定你录制的确切按键，无需编辑配置", "対応している Wayland デスクトップ（Hyprland など）では、記録したキーがそのままデスクトップに割り当てられ、設定ファイルの編集は不要です", "Auf Wayland-Desktops, die es anbieten, etwa Hyprland, belegt der Desktop genau die aufgenommenen Tasten, ohne Änderung an der Konfiguration", "En escritorios Wayland que lo ofrecen, como Hyprland, el escritorio asigna exactamente las teclas que grabas, sin editar la configuración", "На стільницях Wayland, які це підтримують, як-от Hyprland, стільниця призначає саме ті клавіші, які ви записали, без редагування конфігурації"]),
];

pub(super) const FRENCH: &[(&str, &str)] = &[
    ("Compositor shortcuts", "Raccourcis du compositeur"),
    (
        "On Wayland desktops that offer it, such as Hyprland, the desktop binds the exact keys you record, without a config edit",
        "Sur les bureaux Wayland qui le proposent, comme Hyprland, le bureau associe exactement les touches enregistrées, sans modifier la configuration",
    ),
];

pub(super) const PORTUGUESE: &[(&str, &str)] = &[
    ("Compositor shortcuts", "Atalhos do compositor"),
    (
        "On Wayland desktops that offer it, such as Hyprland, the desktop binds the exact keys you record, without a config edit",
        "Em desktops Wayland que oferecem isso, como o Hyprland, o desktop associa exatamente as teclas que você grava, sem editar a configuração",
    ),
];

pub(super) const RUSSIAN: &[(&str, &str)] = &[
    ("Compositor shortcuts", "Сочетания композитора"),
    (
        "On Wayland desktops that offer it, such as Hyprland, the desktop binds the exact keys you record, without a config edit",
        "На рабочих столах Wayland, которые это поддерживают, например Hyprland, рабочий стол назначает именно записанные клавиши, без правки конфигурации",
    ),
];

pub(super) const HUNGARIAN: &[(&str, &str)] = &[
    ("Compositor shortcuts", "Kompozitor-gyorsbillentyűk"),
    (
        "On Wayland desktops that offer it, such as Hyprland, the desktop binds the exact keys you record, without a config edit",
        "Az ezt kínáló Wayland asztali környezetekben, például a Hyprlandben, az asztal pontosan a rögzített billentyűket köti be, a konfiguráció szerkesztése nélkül",
    ),
];

pub(super) const TURKISH: &[(&str, &str)] = &[
    ("Compositor shortcuts", "Bileştirici kısayolları"),
    (
        "On Wayland desktops that offer it, such as Hyprland, the desktop binds the exact keys you record, without a config edit",
        "Bunu sunan Wayland masaüstlerinde, örneğin Hyprland'de, masaüstü kaydettiğiniz tuşları yapılandırma düzenlemeden aynen atar",
    ),
];
