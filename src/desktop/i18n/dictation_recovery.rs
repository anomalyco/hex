//! Labs › Replace and recover dictations: the Labs card title and summary,
//! and the History Retry hint when the Lab is off.
//!
//! Not yet reviewed by native speakers, like their neighbouring tables.

/// Columns: Polish, Chinese (Simplified), Japanese, German, Spanish, Ukrainian.
#[rustfmt::skip]
pub(super) const TRANSLATIONS: &[(&str, [&str; 6])] = &[
    ("Replace and recover dictations", ["Zastępuj i odzyskuj dyktowania", "替换并恢复听写", "音声入力を置き換えて復元", "Diktate ersetzen und wiederherstellen", "Reemplazar y recuperar dictados", "Замінювати й відновлювати диктування"]),
    ("Start a new dictation to cancel an earlier one, and keep cancelled or failed audio in History for manual Retry", ["Rozpocznij nowe dyktowanie, aby anulować wcześniejsze, i zachowuj anulowane lub nieudane nagrania w Historii do ręcznego ponowienia", "开始新的听写以取消较早的听写，并在历史记录中保留已取消或失败的音频以便手动重试", "新しい音声入力を始めると前の音声入力をキャンセルし、キャンセルまたは失敗した音声を履歴に保存して手動で再試行できます", "Starte ein neues Diktat, um ein früheres abzubrechen, und bewahre abgebrochene oder fehlgeschlagene Aufnahmen im Verlauf für ein manuelles Wiederholen auf", "Inicia un nuevo dictado para cancelar uno anterior y guarda el audio cancelado o fallido en el historial para reintentarlo manualmente", "Починайте нове диктування, щоб скасувати попереднє, і зберігайте скасований або невдалий звук в Історії для ручного повтору"]),
    ("Turn on Labs › Replace and recover dictations to retry this recording.", ["Włącz Labs › Zastępuj i odzyskuj dyktowania, aby ponowić to nagranie.", "开启 Labs › 替换并恢复听写以重试此录音。", "この録音を再試行するには Labs › 音声入力を置き換えて復元 をオンにしてください。", "Aktiviere Labs › Diktate ersetzen und wiederherstellen, um diese Aufnahme erneut zu versuchen.", "Activa Labs › Reemplazar y recuperar dictados para reintentar esta grabación.", "Увімкніть Labs › Замінювати й відновлювати диктування, щоб повторити цей запис."]),
];

pub(super) const FRENCH: &[(&str, &str)] = &[
    (
        "Replace and recover dictations",
        "Remplacer et récupérer les dictées",
    ),
    (
        "Start a new dictation to cancel an earlier one, and keep cancelled or failed audio in History for manual Retry",
        "Lancez une nouvelle dictée pour annuler la précédente et conservez l'audio annulé ou échoué dans l'historique pour le réessayer manuellement",
    ),
    (
        "Turn on Labs › Replace and recover dictations to retry this recording.",
        "Activez Labs › Remplacer et récupérer les dictées pour réessayer cet enregistrement.",
    ),
];

pub(super) const PORTUGUESE: &[(&str, &str)] = &[
    (
        "Replace and recover dictations",
        "Substituir e recuperar ditados",
    ),
    (
        "Start a new dictation to cancel an earlier one, and keep cancelled or failed audio in History for manual Retry",
        "Inicie um novo ditado para cancelar um anterior e mantenha o áudio cancelado ou com falha no histórico para tentar de novo manualmente",
    ),
    (
        "Turn on Labs › Replace and recover dictations to retry this recording.",
        "Ative Labs › Substituir e recuperar ditados para tentar de novo esta gravação.",
    ),
];

pub(super) const RUSSIAN: &[(&str, &str)] = &[
    (
        "Replace and recover dictations",
        "Заменять и восстанавливать диктовки",
    ),
    (
        "Start a new dictation to cancel an earlier one, and keep cancelled or failed audio in History for manual Retry",
        "Начните новую диктовку, чтобы отменить предыдущую, а отменённый или неудачный звук сохраняйте в истории для ручного повтора",
    ),
    (
        "Turn on Labs › Replace and recover dictations to retry this recording.",
        "Включите Labs › Заменять и восстанавливать диктовки, чтобы повторить эту запись.",
    ),
];

pub(super) const HUNGARIAN: &[(&str, &str)] = &[
    (
        "Replace and recover dictations",
        "Diktálások lecserélése és visszaállítása",
    ),
    (
        "Start a new dictation to cancel an earlier one, and keep cancelled or failed audio in History for manual Retry",
        "Indítson új diktálást az előző megszakításához, a megszakított vagy sikertelen hangot pedig tartsa meg az előzményekben kézi újrapróbáláshoz",
    ),
    (
        "Turn on Labs › Replace and recover dictations to retry this recording.",
        "Kapcsolja be a Labs › Diktálások lecserélése és visszaállítása lehetőséget a felvétel újrapróbálásához.",
    ),
];

pub(super) const TURKISH: &[(&str, &str)] = &[
    (
        "Replace and recover dictations",
        "Dikteleri değiştir ve kurtar",
    ),
    (
        "Start a new dictation to cancel an earlier one, and keep cancelled or failed audio in History for manual Retry",
        "Önceki bir dikteyi iptal etmek için yeni bir dikte başlatın ve iptal edilen veya başarısız sesi el ile yeniden denemek üzere geçmişte saklayın",
    ),
    (
        "Turn on Labs › Replace and recover dictations to retry this recording.",
        "Bu kaydı yeniden denemek için Labs › Dikteleri değiştir ve kurtar seçeneğini açın.",
    ),
];
