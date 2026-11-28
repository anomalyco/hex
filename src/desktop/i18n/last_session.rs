//! Labs › Suggest the last session and Keep sending to the last session.

#[rustfmt::skip]
pub(super) const TRANSLATIONS: &[(&str, [&str; 6])] = &[
    ("Suggest the last session", ["Proponuj ostatnią sesję", "建议上次的会话", "前回のセッションを提案", "Letzte Sitzung vorschlagen", "Sugerir la última sesión", "Пропонувати останню сесію"]),
    ("Suggests the session your last capture of the same site, terminal folder, or app went to", ["Proponuje sesję, do której trafił ostatni zrzut tej samej witryny, folderu terminala lub aplikacji", "建议上一次捕获同一网站、终端文件夹或应用时发送到的会话", "同じサイト、ターミナルのフォルダ、またはアプリの前回のキャプチャを送ったセッションを提案します", "Schlägt die Sitzung vor, an die die letzte Aufnahme derselben Website, desselben Terminal-Ordners oder derselben App ging", "Sugiere la sesión a la que fue la última captura del mismo sitio, carpeta de terminal o app", "Пропонує сесію, до якої потрапив останній запис того самого сайту, теки термінала або програми"]),
    ("Keep sending to the last session", ["Wysyłaj dalej do ostatniej sesji", "继续发送到上次的会话", "前回のセッションに送り続ける", "Weiter an die letzte Sitzung senden", "Seguir enviando a la última sesión", "Надсилати далі до останньої сесії"]),
    ("Sends a capture to the session you picked for the same site, terminal folder, or app in the last five minutes", ["Wysyła zrzut do sesji wybranej dla tej samej witryny, folderu terminala lub aplikacji w ciągu ostatnich pięciu minut", "将捕获内容发送到过去五分钟内你为同一网站、终端文件夹或应用选择的会话", "同じサイト、ターミナルのフォルダ、またはアプリのために直近5分以内に選んだセッションへキャプチャを送ります", "Sendet eine Aufnahme an die Sitzung, die du in den letzten fünf Minuten für dieselbe Website, denselben Terminal-Ordner oder dieselbe App gewählt hast", "Envía una captura a la sesión que elegiste para el mismo sitio, carpeta de terminal o app en los últimos cinco minutos", "Надсилає запис до сесії, яку ви вибрали для того самого сайту, теки термінала або програми за останні п’ять хвилин"]),
    ("Same as last", ["Jak ostatnio", "同上次", "前回と同じ", "Wie zuletzt", "Igual que la última", "Як минулого разу"]),
];

pub(super) const FRENCH: &[(&str, &str)] = &[
    ("Suggest the last session", "Suggérer la dernière session"),
    (
        "Suggests the session your last capture of the same site, terminal folder, or app went to",
        "Suggère la session à laquelle a été envoyée la dernière capture du même site, dossier de terminal ou app",
    ),
    (
        "Keep sending to the last session",
        "Continuer d'envoyer à la dernière session",
    ),
    (
        "Sends a capture to the session you picked for the same site, terminal folder, or app in the last five minutes",
        "Envoie une capture à la session choisie pour le même site, dossier de terminal ou app au cours des cinq dernières minutes",
    ),
    ("Same as last", "Comme la dernière"),
];

pub(super) const PORTUGUESE: &[(&str, &str)] = &[
    ("Suggest the last session", "Sugerir a última sessão"),
    (
        "Suggests the session your last capture of the same site, terminal folder, or app went to",
        "Sugere a sessão para onde foi a última captura do mesmo site, pasta do terminal ou app",
    ),
    (
        "Keep sending to the last session",
        "Continuar enviando para a última sessão",
    ),
    (
        "Sends a capture to the session you picked for the same site, terminal folder, or app in the last five minutes",
        "Envia uma captura para a sessão que você escolheu para o mesmo site, pasta do terminal ou app nos últimos cinco minutos",
    ),
    ("Same as last", "Igual à última"),
];

pub(super) const RUSSIAN: &[(&str, &str)] = &[
    ("Suggest the last session", "Предлагать последнюю сессию"),
    (
        "Suggests the session your last capture of the same site, terminal folder, or app went to",
        "Предлагает сессию, в которую ушла последняя запись того же сайта, папки терминала или приложения",
    ),
    (
        "Keep sending to the last session",
        "Продолжать отправлять в последнюю сессию",
    ),
    (
        "Sends a capture to the session you picked for the same site, terminal folder, or app in the last five minutes",
        "Отправляет запись в сессию, выбранную для того же сайта, папки терминала или приложения за последние пять минут",
    ),
    ("Same as last", "Как в прошлый раз"),
];

pub(super) const HUNGARIAN: &[(&str, &str)] = &[
    ("Suggest the last session", "Az utolsó munkamenet javaslása"),
    (
        "Suggests the session your last capture of the same site, terminal folder, or app went to",
        "Azt a munkamenetet javasolja, ahová ugyanannak a webhelynek, terminálmappának vagy alkalmazásnak a legutóbbi rögzítése került",
    ),
    (
        "Keep sending to the last session",
        "Küldés tovább az utolsó munkamenetbe",
    ),
    (
        "Sends a capture to the session you picked for the same site, terminal folder, or app in the last five minutes",
        "A rögzítést abba a munkamenetbe küldi, amelyet az elmúlt öt percben ugyanahhoz a webhelyhez, terminálmappához vagy alkalmazáshoz választott",
    ),
    ("Same as last", "Mint legutóbb"),
];
