//! Labs › Join Meet with calendar account: its Labs card.
//!
//! Not yet reviewed by native speakers, like their neighbouring tables.

/// Columns: Polish, Chinese (Simplified), Japanese, German, Spanish, Ukrainian.
#[rustfmt::skip]
pub(super) const TRANSLATIONS: &[(&str, [&str; 6])] = &[
    ("Join Meet with calendar account", ["Dołączaj do Meet kontem z kalendarza", "使用日历账号加入 Meet", "カレンダーのアカウントで Meet に参加", "Meet mit dem Kalenderkonto beitreten", "Unirse a Meet con la cuenta del calendario", "Приєднуватися до Meet обліковим записом календаря"]),
    ("Join Google Meet calls in the Google account of the meeting's calendar, for browsers signed in to more than one.", ["Dołączaj do rozmów Google Meet na koncie Google kalendarza, w którym jest spotkanie, gdy przeglądarka jest zalogowana na więcej niż jedno konto.", "使用会议所在日历的 Google 账号加入 Google Meet 通话，适用于登录了多个账号的浏览器。", "会議があるカレンダーの Google アカウントで Google Meet の通話に参加します。複数のアカウントにログインしているブラウザ向けです。", "Tritt Google-Meet-Anrufen mit dem Google-Konto des Kalenders bei, in dem das Meeting steht – für Browser, die bei mehreren Konten angemeldet sind.", "Únete a las llamadas de Google Meet con la cuenta de Google del calendario de la reunión, para navegadores con más de una cuenta iniciada.", "Приєднується до дзвінків Google Meet з обліковим записом Google календаря зустрічі, для браузерів, де ви ввійшли в кілька облікових записів."]),
];

pub(super) const FRENCH: &[(&str, &str)] = &[
    (
        "Join Meet with calendar account",
        "Rejoindre Meet avec le compte de l'agenda",
    ),
    (
        "Join Google Meet calls in the Google account of the meeting's calendar, for browsers signed in to more than one.",
        "Rejoint les appels Google Meet avec le compte Google de l'agenda de la réunion, pour les navigateurs connectés à plusieurs comptes.",
    ),
];

pub(super) const PORTUGUESE: &[(&str, &str)] = &[
    (
        "Join Meet with calendar account",
        "Entrar no Meet com a conta da agenda",
    ),
    (
        "Join Google Meet calls in the Google account of the meeting's calendar, for browsers signed in to more than one.",
        "Entra nas chamadas do Google Meet com a conta Google da agenda da reunião, para navegadores conectados a mais de uma conta.",
    ),
];

pub(super) const RUSSIAN: &[(&str, &str)] = &[
    (
        "Join Meet with calendar account",
        "Входить в Meet с аккаунтом календаря",
    ),
    (
        "Join Google Meet calls in the Google account of the meeting's calendar, for browsers signed in to more than one.",
        "Подключается к звонкам Google Meet с аккаунтом Google календаря встречи — для браузеров, где выполнен вход в несколько аккаунтов.",
    ),
];

pub(super) const HUNGARIAN: &[(&str, &str)] = &[
    (
        "Join Meet with calendar account",
        "Csatlakozás a Meethez a naptár fiókjával",
    ),
    (
        "Join Google Meet calls in the Google account of the meeting's calendar, for browsers signed in to more than one.",
        "A Google Meet-hívásokhoz a megbeszélés naptárának Google-fiókjával csatlakozik, ha a böngészőben több fiókkal is be vagy jelentkezve.",
    ),
];

pub(super) const TURKISH: &[(&str, &str)] = &[
    (
        "Join Meet with calendar account",
        "Meet'e takvim hesabıyla katıl",
    ),
    (
        "Join Google Meet calls in the Google account of the meeting's calendar, for browsers signed in to more than one.",
        "Google Meet görüşmelerine toplantının takviminin Google hesabıyla katılır; birden fazla hesapla oturum açılmış tarayıcılar için.",
    ),
];
