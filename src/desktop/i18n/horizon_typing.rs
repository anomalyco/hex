//! Labs › Type into Omnissa Horizon strings: the Labs card title and summary.
//!
//! Not yet reviewed by native speakers, like their neighbouring tables.

/// Columns: Polish, Chinese (Simplified), Japanese, German, Spanish, Ukrainian.
#[rustfmt::skip]
pub(super) const TRANSLATIONS: &[(&str, [&str; 6])] = &[
    ("Type into Omnissa Horizon", ["Wpisuj w Omnissa Horizon", "在 Omnissa Horizon 中键入", "Omnissa Horizon に入力する", "In Omnissa Horizon tippen", "Escribir en Omnissa Horizon", "Друкувати в Omnissa Horizon"]),
    ("Type dictations into Omnissa Horizon one key at a time instead of pasting, for sessions that block the clipboard", ["Wpisuje dyktowany tekst w Omnissa Horizon klawisz po klawiszu zamiast go wklejać, dla sesji, które blokują schowek", "将听写内容逐键键入 Omnissa Horizon，而不是粘贴，适用于禁用剪贴板的会话", "クリップボードがブロックされたセッション向けに、音声入力の内容を貼り付けずに Omnissa Horizon へ 1 キーずつ入力します", "Tippt Diktate Taste für Taste in Omnissa Horizon, statt sie einzufügen, für Sitzungen, die die Zwischenablage sperren", "Escribe los dictados en Omnissa Horizon tecla a tecla en lugar de pegarlos, para sesiones que bloquean el portapapeles", "Друкує диктування в Omnissa Horizon по одній клавіші замість вставлення, для сеансів, що блокують буфер обміну"]),
];

pub(super) const FRENCH: &[(&str, &str)] = &[
    ("Type into Omnissa Horizon", "Taper dans Omnissa Horizon"),
    (
        "Type dictations into Omnissa Horizon one key at a time instead of pasting, for sessions that block the clipboard",
        "Tape les dictées dans Omnissa Horizon touche par touche au lieu de les coller, pour les sessions qui bloquent le presse-papiers",
    ),
];

pub(super) const PORTUGUESE: &[(&str, &str)] = &[
    ("Type into Omnissa Horizon", "Digitar no Omnissa Horizon"),
    (
        "Type dictations into Omnissa Horizon one key at a time instead of pasting, for sessions that block the clipboard",
        "Digita os ditados no Omnissa Horizon tecla por tecla em vez de colar, para sessões que bloqueiam a área de transferência",
    ),
];

pub(super) const RUSSIAN: &[(&str, &str)] = &[
    ("Type into Omnissa Horizon", "Печатать в Omnissa Horizon"),
    (
        "Type dictations into Omnissa Horizon one key at a time instead of pasting, for sessions that block the clipboard",
        "Печатает диктовку в Omnissa Horizon по одной клавише вместо вставки, для сеансов, где буфер обмена заблокирован",
    ),
];

pub(super) const HUNGARIAN: &[(&str, &str)] = &[
    ("Type into Omnissa Horizon", "Gépelés az Omnissa Horizonba"),
    (
        "Type dictations into Omnissa Horizon one key at a time instead of pasting, for sessions that block the clipboard",
        "A diktálást beillesztés helyett billentyűnként gépeli be az Omnissa Horizonba, a vágólapot tiltó munkamenetekhez",
    ),
];

pub(super) const TURKISH: &[(&str, &str)] = &[
    ("Type into Omnissa Horizon", "Omnissa Horizon'a yaz"),
    (
        "Type dictations into Omnissa Horizon one key at a time instead of pasting, for sessions that block the clipboard",
        "Panoyu engelleyen oturumlar için dikteleri yapıştırmak yerine Omnissa Horizon'a tuş tuş yazar",
    ),
];
