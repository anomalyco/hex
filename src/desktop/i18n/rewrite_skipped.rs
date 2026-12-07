//! Labs › Rewrite skipped notices' strings: its card and the notice beside
//! the HUD when a mode's OpenCode rewrite was skipped. Kept beside the main
//! table so it stays under the source cap.
//!
//! Not yet reviewed by native speakers, like their neighbouring tables.

/// Columns: Polish, Chinese (Simplified), Japanese, German, Spanish, Ukrainian.
#[rustfmt::skip]
pub(super) const TRANSLATIONS: &[(&str, [&str; 6])] = &[
    ("Rewrite skipped notices", ["Powiadomienia o pominiętym przepisaniu", "改写跳过通知", "書き換えスキップのお知らせ", "Hinweise bei übersprungener Umschreibung", "Avisos de reescritura omitida", "Сповіщення про пропущене переписування"]),
    ("When a mode's OpenCode rewrite is skipped, show why next to the small recording indicator (Dictation HUD)", ["Gdy przepisywanie OpenCode w trybie zostanie pominięte, pokazuj przyczynę obok małego wskaźnika nagrywania (wskaźnik dyktowania)", "模式的 OpenCode 改写被跳过时，在小录音指示器（听写指示器）旁显示原因", "モードの OpenCode による書き換えがスキップされたとき、理由を小さな録音インジケーター（音声入力インジケーター）の横に表示します", "Wenn die OpenCode-Umschreibung eines Modus übersprungen wird, den Grund neben der kleinen Aufnahmeanzeige (Diktatanzeige) zeigen", "Cuando se omite la reescritura de OpenCode de un modo, muestra el motivo junto al pequeño indicador de grabación (indicador de dictado)", "Коли переписування OpenCode для режиму пропущено, показуйте причину поруч із маленьким індикатором запису (HUD диктування)"]),
    ("Rewrite skipped: {}", ["Pominięto przepisanie: {}", "已跳过改写：{}", "書き換えをスキップしました: {}", "Umschreibung übersprungen: {}", "Reescritura omitida: {}", "Переписування пропущено: {}"]),
];

pub(super) const FRENCH: &[(&str, &str)] = &[
    (
        "Rewrite skipped notices",
        "Notifications de réécriture ignorée",
    ),
    (
        "When a mode's OpenCode rewrite is skipped, show why next to the small recording indicator (Dictation HUD)",
        "Quand la réécriture OpenCode d'un mode est ignorée, affichez la raison à côté du petit indicateur d'enregistrement (indicateur de dictée)",
    ),
    ("Rewrite skipped: {}", "Réécriture ignorée : {}"),
];

pub(super) const PORTUGUESE: &[(&str, &str)] = &[
    ("Rewrite skipped notices", "Avisos de reescrita ignorada"),
    (
        "When a mode's OpenCode rewrite is skipped, show why next to the small recording indicator (Dictation HUD)",
        "Quando a reescrita do OpenCode de um modo é ignorada, mostra o motivo ao lado do pequeno indicador de gravação (indicador de ditado)",
    ),
    ("Rewrite skipped: {}", "Reescrita ignorada: {}"),
];

pub(super) const RUSSIAN: &[(&str, &str)] = &[
    (
        "Rewrite skipped notices",
        "Уведомления о пропущенном переписывании",
    ),
    (
        "When a mode's OpenCode rewrite is skipped, show why next to the small recording indicator (Dictation HUD)",
        "Если переписывание OpenCode для режима пропущено, показывайте причину рядом с маленьким индикатором записи (HUD диктовки)",
    ),
    ("Rewrite skipped: {}", "Переписывание пропущено: {}"),
];

pub(super) const HUNGARIAN: &[(&str, &str)] = &[
    ("Rewrite skipped notices", "Kihagyott átírás értesítések"),
    (
        "When a mode's OpenCode rewrite is skipped, show why next to the small recording indicator (Dictation HUD)",
        "Ha egy mód OpenCode-átírása kimarad, az okot a kis felvételjelző (diktálás-kijelző) mellett mutatja",
    ),
    ("Rewrite skipped: {}", "Átírás kihagyva: {}"),
];

pub(super) const TURKISH: &[(&str, &str)] = &[
    (
        "Rewrite skipped notices",
        "Atlanan yeniden yazma bildirimleri",
    ),
    (
        "When a mode's OpenCode rewrite is skipped, show why next to the small recording indicator (Dictation HUD)",
        "Bir modun OpenCode ile yeniden yazması atlandığında nedenini küçük kayıt göstergesinin (dikte göstergesi) yanında gösterin",
    ),
    ("Rewrite skipped: {}", "Yeniden yazma atlandı: {}"),
];
