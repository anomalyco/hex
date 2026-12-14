//! Labs › Hide unanswered invitations: its Labs card.
//!
//! Not yet reviewed by native speakers, like their neighbouring tables.

/// Columns: Polish, Chinese (Simplified), Japanese, German, Spanish, Ukrainian.
#[rustfmt::skip]
pub(super) const TRANSLATIONS: &[(&str, [&str; 6])] = &[
    ("Hide unanswered invitations", ["Ukrywaj zaproszenia bez odpowiedzi", "隐藏未回复的邀请", "未回答の招待を隠す", "Unbeantwortete Einladungen ausblenden", "Ocultar invitaciones sin responder", "Приховувати запрошення без відповіді"]),
    ("Leave calendar invitations you haven't replied to out of upcoming meetings, reminders, and call matching.", ["Pomijaj zaproszenia z kalendarza, na które nie odpowiedziałeś, w nadchodzących spotkaniach, przypomnieniach i dopasowywaniu połączeń.", "未回复的日历邀请不会出现在即将开始的会议、提醒和通话匹配中。", "返信していないカレンダーの招待を、今後の会議、リマインダー、通話の照合から除外します。", "Kalendereinladungen, auf die du nicht geantwortet hast, erscheinen nicht in anstehenden Meetings, Erinnerungen und beim Zuordnen von Anrufen.", "Deja fuera de las próximas reuniones, los recordatorios y la asociación de llamadas las invitaciones de calendario que no has respondido.", "Не показує запрошення з календаря, на які ви не відповіли, у найближчих зустрічах, нагадуваннях і зіставленні дзвінків."]),
];

pub(super) const FRENCH: &[(&str, &str)] = &[
    (
        "Hide unanswered invitations",
        "Masquer les invitations sans réponse",
    ),
    (
        "Leave calendar invitations you haven't replied to out of upcoming meetings, reminders, and call matching.",
        "Exclut les invitations d'agenda auxquelles vous n'avez pas répondu des réunions à venir, des rappels et de l'association des appels.",
    ),
];

pub(super) const PORTUGUESE: &[(&str, &str)] = &[
    (
        "Hide unanswered invitations",
        "Ocultar convites sem resposta",
    ),
    (
        "Leave calendar invitations you haven't replied to out of upcoming meetings, reminders, and call matching.",
        "Deixa os convites de calendário que você não respondeu fora das próximas reuniões, dos lembretes e da associação de chamadas.",
    ),
];

pub(super) const RUSSIAN: &[(&str, &str)] = &[
    (
        "Hide unanswered invitations",
        "Скрывать приглашения без ответа",
    ),
    (
        "Leave calendar invitations you haven't replied to out of upcoming meetings, reminders, and call matching.",
        "Не показывает приглашения из календаря, на которые вы не ответили, в предстоящих встречах, напоминаниях и сопоставлении звонков.",
    ),
];

pub(super) const HUNGARIAN: &[(&str, &str)] = &[
    (
        "Hide unanswered invitations",
        "Megválaszolatlan meghívások elrejtése",
    ),
    (
        "Leave calendar invitations you haven't replied to out of upcoming meetings, reminders, and call matching.",
        "A naptármeghívások, amelyekre nem válaszoltál, kimaradnak a közelgő megbeszélésekből, emlékeztetőkből és a hívások párosításából.",
    ),
];

pub(super) const TURKISH: &[(&str, &str)] = &[
    (
        "Hide unanswered invitations",
        "Yanıtlanmamış davetleri gizle",
    ),
    (
        "Leave calendar invitations you haven't replied to out of upcoming meetings, reminders, and call matching.",
        "Yanıtlamadığınız takvim davetlerini yaklaşan toplantıların, hatırlatıcıların ve arama eşleştirmenin dışında bırakır.",
    ),
];
