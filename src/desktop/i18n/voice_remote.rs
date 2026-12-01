//! Labs › Voice remote's card and silent HUD echo strings, kept beside the
//! main table so it stays under the source cap.
//!
//! Not yet reviewed by native speakers, like their neighbouring tables.

/// Columns: Polish, Chinese (Simplified), Japanese, German, Spanish, Ukrainian.
#[rustfmt::skip]
pub(super) const TRANSLATIONS: &[(&str, [&str; 6])] = &[
    ("Voice remote", ["Pilot głosowy", "语音遥控", "音声リモート", "Sprachfernsteuerung", "Control por voz", "Голосовий пульт"]),
    ("Scroll windows and switch OpenCode sessions silently by voice, with a brief HUD echo and no spoken reply", ["Przewijaj okna i przełączaj sesje OpenCode głosem po cichu, z krótkim potwierdzeniem przy HUD i bez odpowiedzi głosowej", "通过语音静默滚动窗口并切换 OpenCode 会话，仅在 HUD 旁短暂显示提示，无语音回复", "短い音声コマンドでウィンドウのスクロールや OpenCode セッションの切り替えを無音で行い、HUD 横に短く表示します", "Fenster lautlos per Sprache scrollen und OpenCode-Sitzungen wechseln, mit kurzer Anzeige neben dem HUD ohne Sprachausgabe", "Desplaza ventanas y cambia sesiones de OpenCode en silencio con la voz, con un aviso breve junto al HUD y sin respuesta hablada", "Прокручуйте вікна та перемикайте сесії OpenCode голосом без звуку, з коротким підтвердженням біля HUD і без озвучення"]),
    ("↑ Scroll", ["↑ Przewiń", "↑ 向上滚动", "↑ スクロール", "↑ Scrollen", "↑ Desplazar", "↑ Прокрутка"]),
    ("↓ Scroll", ["↓ Przewiń", "↓ 向下滚动", "↓ スクロール", "↓ Scrollen", "↓ Desplazar", "↓ Прокрутка"]),
    ("⇈ Top", ["⇈ Góra", "⇈ 顶部", "⇈ 先頭", "⇈ Oben", "⇈ Inicio", "⇈ Нагору"]),
    ("⇊ Bottom", ["⇊ Dół", "⇊ 底部", "⇊ 末尾", "⇊ Unten", "⇊ Final", "⇊ Унизу"]),
    ("↳ {}", ["↳ {}", "↳ {}", "↳ {}", "↳ {}", "↳ {}", "↳ {}"]),
    ("↶ {}", ["↶ {}", "↶ {}", "↶ {}", "↶ {}", "↶ {}", "↶ {}"]),
    ("No previous session", ["Brak poprzedniej sesji", "没有上一个会话", "前のセッションがありません", "Keine vorherige Sitzung", "No hay sesión anterior", "Немає попередньої сесії"]),
    ("Multiple matching sessions", ["Wiele pasujących sesji", "有多个匹配的会话", "一致するセッションが複数あります", "Mehrere passende Sitzungen", "Varias sesiones coincidentes", "Кілька відповідних сесій"]),
];

pub(super) const FRENCH: &[(&str, &str)] = &[
    ("Voice remote", "Télécommande vocale"),
    (
        "Scroll windows and switch OpenCode sessions silently by voice, with a brief HUD echo and no spoken reply",
        "Faites défiler les fenêtres et changez de session OpenCode en silence à la voix, avec un bref rappel près du HUD et sans réponse parlée",
    ),
    ("↑ Scroll", "↑ Défiler"),
    ("↓ Scroll", "↓ Défiler"),
    ("⇈ Top", "⇈ Haut"),
    ("⇊ Bottom", "⇊ Bas"),
    ("↳ {}", "↳ {}"),
    ("↶ {}", "↶ {}"),
    ("No previous session", "Aucune session précédente"),
    (
        "Multiple matching sessions",
        "Plusieurs sessions correspondantes",
    ),
];

pub(super) const PORTUGUESE: &[(&str, &str)] = &[
    ("Voice remote", "Controle por voz"),
    (
        "Scroll windows and switch OpenCode sessions silently by voice, with a brief HUD echo and no spoken reply",
        "Role janelas e alterne sessões do OpenCode em silêncio por voz, com um aviso breve junto ao HUD e sem resposta falada",
    ),
    ("↑ Scroll", "↑ Rolar"),
    ("↓ Scroll", "↓ Rolar"),
    ("⇈ Top", "⇈ Topo"),
    ("⇊ Bottom", "⇊ Fim"),
    ("↳ {}", "↳ {}"),
    ("↶ {}", "↶ {}"),
    ("No previous session", "Nenhuma sessão anterior"),
    (
        "Multiple matching sessions",
        "Várias sessões correspondentes",
    ),
];

pub(super) const RUSSIAN: &[(&str, &str)] = &[
    ("Voice remote", "Голосовой пульт"),
    (
        "Scroll windows and switch OpenCode sessions silently by voice, with a brief HUD echo and no spoken reply",
        "Прокручивайте окна и переключайте сессии OpenCode голосом без звука, с коротким подтверждением у HUD и без озвучивания",
    ),
    ("↑ Scroll", "↑ Прокрутка"),
    ("↓ Scroll", "↓ Прокрутка"),
    ("⇈ Top", "⇈ Вверх"),
    ("⇊ Bottom", "⇊ Вниз"),
    ("↳ {}", "↳ {}"),
    ("↶ {}", "↶ {}"),
    ("No previous session", "Нет предыдущей сессии"),
    ("Multiple matching sessions", "Несколько подходящих сессий"),
];

pub(super) const HUNGARIAN: &[(&str, &str)] = &[
    ("Voice remote", "Hangvezérlő"),
    (
        "Scroll windows and switch OpenCode sessions silently by voice, with a brief HUD echo and no spoken reply",
        "Görgesse az ablakokat és váltson OpenCode-munkamenetet némán hanggal, rövid HUD-jelzéssel, beszédválasz nélkül",
    ),
    ("↑ Scroll", "↑ Görgetés"),
    ("↓ Scroll", "↓ Görgetés"),
    ("⇈ Top", "⇈ Tetejére"),
    ("⇊ Bottom", "⇊ Aljára"),
    ("↳ {}", "↳ {}"),
    ("↶ {}", "↶ {}"),
    ("No previous session", "Nincs előző munkamenet"),
    ("Multiple matching sessions", "Több egyező munkamenet"),
];

pub(super) const TURKISH: &[(&str, &str)] = &[
    ("Voice remote", "Sesli kumanda"),
    (
        "Scroll windows and switch OpenCode sessions silently by voice, with a brief HUD echo and no spoken reply",
        "Pencereleri kaydırın ve OpenCode oturumlarını sesle sessizce değiştirin; HUD yanında kısa bir bildirim görünür, sesli yanıt verilmez",
    ),
    ("↑ Scroll", "↑ Kaydır"),
    ("↓ Scroll", "↓ Kaydır"),
    ("⇈ Top", "⇈ En üst"),
    ("⇊ Bottom", "⇊ En alt"),
    ("↳ {}", "↳ {}"),
    ("↶ {}", "↶ {}"),
    ("No previous session", "Önceki oturum yok"),
    ("Multiple matching sessions", "Birden fazla eşleşen oturum"),
];
