//! Labs › Wait longer for summaries: its Labs card.
//!
//! Not yet reviewed by native speakers, like their neighbouring tables.

/// Columns: Polish, Chinese (Simplified), Japanese, German, Spanish, Ukrainian.
#[rustfmt::skip]
pub(super) const TRANSLATIONS: &[(&str, [&str; 6])] = &[
    ("Wait longer for summaries", ["Dłużej czekaj na podsumowania", "延长摘要等待时间", "要約をもっと長く待つ", "Länger auf Zusammenfassungen warten", "Esperar más los resúmenes", "Довше чекати на підсумки"]),
    ("Give a finished meeting's summary up to five minutes, for slower local models", ["Daj podsumowaniu zakończonego spotkania do pięciu minut, dla wolniejszych modeli lokalnych", "为已结束会议的摘要最多等待五分钟，适用于较慢的本地模型", "終了した会議の要約に最大 5 分かけられるようにします。遅めのローカルモデル向けです", "Gib der Zusammenfassung eines beendeten Meetings bis zu fünf Minuten Zeit, für langsamere lokale Modelle", "Da hasta cinco minutos al resumen de una reunión terminada, para modelos locales más lentos", "Дає підсумку завершеної зустрічі до п’яти хвилин, для повільніших локальних моделей"]),
];

#[rustfmt::skip]
pub(super) const FRENCH: &[(&str, &str)] = &[
    ("Wait longer for summaries", "Attendre plus longtemps les résumés"),
    ("Give a finished meeting's summary up to five minutes, for slower local models", "Laisse jusqu’à cinq minutes au résumé d’une réunion terminée, pour les modèles locaux plus lents"),
];

#[rustfmt::skip]
pub(super) const PORTUGUESE: &[(&str, &str)] = &[
    ("Wait longer for summaries", "Esperar mais pelos resumos"),
    ("Give a finished meeting's summary up to five minutes, for slower local models", "Dá até cinco minutos ao resumo de uma reunião terminada, para modelos locais mais lentos"),
];

#[rustfmt::skip]
pub(super) const RUSSIAN: &[(&str, &str)] = &[
    ("Wait longer for summaries", "Дольше ждать сводки"),
    ("Give a finished meeting's summary up to five minutes, for slower local models", "Даёт сводке завершённой встречи до пяти минут — для более медленных локальных моделей"),
];

#[rustfmt::skip]
pub(super) const HUNGARIAN: &[(&str, &str)] = &[
    ("Wait longer for summaries", "Hosszabb várakozás az összefoglalókra"),
    ("Give a finished meeting's summary up to five minutes, for slower local models", "Akár öt percet ad egy befejezett megbeszélés összefoglalójának, a lassabb helyi modellekhez"),
];

#[rustfmt::skip]
pub(super) const TURKISH: &[(&str, &str)] = &[
    ("Wait longer for summaries", "Özetler için daha uzun bekle"),
    ("Give a finished meeting's summary up to five minutes, for slower local models", "Biten bir toplantının özetine beş dakikaya kadar süre tanır; daha yavaş yerel modeller için"),
];

#[rustfmt::skip]
pub(super) const ITALIAN: &[(&str, &str)] = &[
    ("Wait longer for summaries", "Attendi più a lungo i riassunti"),
    ("Give a finished meeting's summary up to five minutes, for slower local models", "Concede fino a cinque minuti al riassunto di una riunione terminata, per i modelli locali più lenti"),
];

#[rustfmt::skip]
pub(super) const DUTCH: &[(&str, &str)] = &[
    ("Wait longer for summaries", "Langer wachten op samenvattingen"),
    ("Give a finished meeting's summary up to five minutes, for slower local models", "Geeft de samenvatting van een afgelopen vergadering tot vijf minuten, voor tragere lokale modellen"),
];
