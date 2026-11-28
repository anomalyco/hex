//! Labs › Suggest the last session.

#[rustfmt::skip]
pub(super) const TRANSLATIONS: &[(&str, [&str; 6])] = &[
    ("Suggest the last session", ["Proponuj ostatnią sesję", "建议上次的会话", "前回のセッションを提案", "Letzte Sitzung vorschlagen", "Sugerir la última sesión", "Пропонувати останню сесію"]),
    ("Suggests the session your last capture of the same site, terminal folder, or app went to", ["Proponuje sesję, do której trafił ostatni zrzut tej samej witryny, folderu terminala lub aplikacji", "建议上一次捕获同一网站、终端文件夹或应用时发送到的会话", "同じサイト、ターミナルのフォルダ、またはアプリの前回のキャプチャを送ったセッションを提案します", "Schlägt die Sitzung vor, an die die letzte Aufnahme derselben Website, desselben Terminal-Ordners oder derselben App ging", "Sugiere la sesión a la que fue la última captura del mismo sitio, carpeta de terminal o app", "Пропонує сесію, до якої потрапив останній запис того самого сайту, теки термінала або програми"]),
];

pub(super) const FRENCH: &[(&str, &str)] = &[
    ("Suggest the last session", "Suggérer la dernière session"),
    (
        "Suggests the session your last capture of the same site, terminal folder, or app went to",
        "Suggère la session à laquelle a été envoyée la dernière capture du même site, dossier de terminal ou app",
    ),
];

pub(super) const PORTUGUESE: &[(&str, &str)] = &[
    ("Suggest the last session", "Sugerir a última sessão"),
    (
        "Suggests the session your last capture of the same site, terminal folder, or app went to",
        "Sugere a sessão para onde foi a última captura do mesmo site, pasta do terminal ou app",
    ),
];

pub(super) const RUSSIAN: &[(&str, &str)] = &[
    ("Suggest the last session", "Предлагать последнюю сессию"),
    (
        "Suggests the session your last capture of the same site, terminal folder, or app went to",
        "Предлагает сессию, в которую ушла последняя запись того же сайта, папки терминала или приложения",
    ),
];

pub(super) const HUNGARIAN: &[(&str, &str)] = &[
    ("Suggest the last session", "Az utolsó munkamenet javaslása"),
    (
        "Suggests the session your last capture of the same site, terminal folder, or app went to",
        "Azt a munkamenetet javasolja, ahová ugyanannak a webhelynek, terminálmappának vagy alkalmazásnak a legutóbbi rögzítése került",
    ),
];
