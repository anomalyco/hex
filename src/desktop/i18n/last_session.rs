//! Labs › Suggest the last session, Repeat the last send, and Arrow keys
//! pick a session.

#[rustfmt::skip]
pub(super) const TRANSLATIONS: &[(&str, [&str; 6])] = &[
    ("Suggest the last session", ["Proponuj ostatnią sesję", "建议上次的会话", "前回のセッションを提案", "Letzte Sitzung vorschlagen", "Sugerir la última sesión", "Пропонувати останню сесію"]),
    ("Suggests the session your last capture of the same site, terminal folder, or app went to", ["Proponuje sesję, do której trafił ostatni zrzut tej samej witryny, folderu terminala lub aplikacji", "建议上一次捕获同一网站、终端文件夹或应用时发送到的会话", "同じサイト、ターミナルのフォルダ、またはアプリの前回のキャプチャを送ったセッションを提案します", "Schlägt die Sitzung vor, an die die letzte Aufnahme derselben Website, desselben Terminal-Ordners oder derselben App ging", "Sugiere la sesión a la que fue la última captura del mismo sitio, carpeta de terminal o app", "Пропонує сесію, до якої потрапив останній запис того самого сайту, теки термінала або програми"]),
    ("Repeat the last send", ["Powtórz ostatnie wysłanie", "重复上次发送", "前回の送信を繰り返す", "Letztes Senden wiederholen", "Repetir el último envío", "Повторити останнє надсилання"]),
    ("Sends a capture to the session you picked for the same site, terminal folder, or app in the last five minutes", ["Wysyła zrzut do sesji wybranej dla tej samej witryny, folderu terminala lub aplikacji w ciągu ostatnich pięciu minut", "将捕获内容发送到过去五分钟内你为同一网站、终端文件夹或应用选择的会话", "同じサイト、ターミナルのフォルダ、またはアプリのために直近5分以内に選んだセッションへキャプチャを送ります", "Sendet eine Aufnahme an die Sitzung, die du in den letzten fünf Minuten für dieselbe Website, denselben Terminal-Ordner oder dieselbe App gewählt hast", "Envía una captura a la sesión que elegiste para el mismo sitio, carpeta de terminal o app en los últimos cinco minutos", "Надсилає запис до сесії, яку ви вибрали для того самого сайту, теки термінала або програми за останні п’ять хвилин"]),
    ("Arrow keys pick a session", ["Strzałki wybierają sesję", "用方向键选择会话", "矢印キーでセッションを選ぶ", "Pfeiltasten wählen eine Sitzung", "Las flechas eligen una sesión", "Стрілки вибирають сесію"]),
    ("Opens a finished capture's top five sessions so the arrow keys and Return send it", ["Otwiera pięć najlepszych sesji gotowego zrzutu, aby wysłać go strzałkami i klawiszem Return", "打开完成的捕获内容最可能的五个会话，用方向键和回车键即可发送", "完了したキャプチャの上位5つのセッションを開き、矢印キーとReturnで送信できます", "Öffnet die fünf wahrscheinlichsten Sitzungen einer fertigen Aufnahme, damit Pfeiltasten und Eingabetaste sie senden", "Abre las cinco sesiones más probables de una captura terminada para enviarla con las flechas y Retorno", "Відкриває п’ять найімовірніших сесій готового запису, щоб надіслати його стрілками та Return"]),
    ("Same as last", ["Jak ostatnio", "同上次", "前回と同じ", "Wie zuletzt", "Igual que la última", "Як минулого разу"]),
];

pub(super) const FRENCH: &[(&str, &str)] = &[
    ("Suggest the last session", "Suggérer la dernière session"),
    (
        "Suggests the session your last capture of the same site, terminal folder, or app went to",
        "Suggère la session à laquelle a été envoyée la dernière capture du même site, dossier de terminal ou app",
    ),
    ("Repeat the last send", "Répéter le dernier envoi"),
    (
        "Sends a capture to the session you picked for the same site, terminal folder, or app in the last five minutes",
        "Envoie une capture à la session choisie pour le même site, dossier de terminal ou app au cours des cinq dernières minutes",
    ),
    ("Same as last", "Comme la dernière"),
    (
        "Arrow keys pick a session",
        "Les flèches choisissent une session",
    ),
    (
        "Opens a finished capture's top five sessions so the arrow keys and Return send it",
        "Ouvre les cinq sessions les plus probables d'une capture terminée pour l'envoyer avec les flèches et Retour",
    ),
];

pub(super) const PORTUGUESE: &[(&str, &str)] = &[
    ("Suggest the last session", "Sugerir a última sessão"),
    (
        "Suggests the session your last capture of the same site, terminal folder, or app went to",
        "Sugere a sessão para onde foi a última captura do mesmo site, pasta do terminal ou app",
    ),
    ("Repeat the last send", "Repetir o último envio"),
    (
        "Sends a capture to the session you picked for the same site, terminal folder, or app in the last five minutes",
        "Envia uma captura para a sessão que você escolheu para o mesmo site, pasta do terminal ou app nos últimos cinco minutos",
    ),
    ("Same as last", "Igual à última"),
    ("Arrow keys pick a session", "As setas escolhem uma sessão"),
    (
        "Opens a finished capture's top five sessions so the arrow keys and Return send it",
        "Abre as cinco sessões mais prováveis de uma captura pronta para enviá-la com as setas e Return",
    ),
];

pub(super) const RUSSIAN: &[(&str, &str)] = &[
    ("Suggest the last session", "Предлагать последнюю сессию"),
    (
        "Suggests the session your last capture of the same site, terminal folder, or app went to",
        "Предлагает сессию, в которую ушла последняя запись того же сайта, папки терминала или приложения",
    ),
    ("Repeat the last send", "Повторять последнюю отправку"),
    (
        "Sends a capture to the session you picked for the same site, terminal folder, or app in the last five minutes",
        "Отправляет запись в сессию, выбранную для того же сайта, папки терминала или приложения за последние пять минут",
    ),
    ("Same as last", "Как в прошлый раз"),
    ("Arrow keys pick a session", "Стрелки выбирают сессию"),
    (
        "Opens a finished capture's top five sessions so the arrow keys and Return send it",
        "Открывает пять наиболее вероятных сессий готовой записи, чтобы отправить её стрелками и Return",
    ),
];

pub(super) const HUNGARIAN: &[(&str, &str)] = &[
    ("Suggest the last session", "Az utolsó munkamenet javaslása"),
    (
        "Suggests the session your last capture of the same site, terminal folder, or app went to",
        "Azt a munkamenetet javasolja, ahová ugyanannak a webhelynek, terminálmappának vagy alkalmazásnak a legutóbbi rögzítése került",
    ),
    ("Repeat the last send", "Az utolsó küldés ismétlése"),
    (
        "Sends a capture to the session you picked for the same site, terminal folder, or app in the last five minutes",
        "A rögzítést abba a munkamenetbe küldi, amelyet az elmúlt öt percben ugyanahhoz a webhelyhez, terminálmappához vagy alkalmazáshoz választott",
    ),
    ("Same as last", "Mint legutóbb"),
    (
        "Arrow keys pick a session",
        "A nyílbillentyűk választanak munkamenetet",
    ),
    (
        "Opens a finished capture's top five sessions so the arrow keys and Return send it",
        "Megnyitja a kész rögzítés öt legvalószínűbb munkamenetét, hogy a nyilakkal és a Return billentyűvel elküldhesse",
    ),
];

pub(super) const TURKISH: &[(&str, &str)] = &[
    ("Suggest the last session", "Son oturumu öner"),
    (
        "Suggests the session your last capture of the same site, terminal folder, or app went to",
        "Aynı site, terminal klasörü veya uygulamadan son yakalamanızın gittiği oturumu önerir",
    ),
    ("Repeat the last send", "Son gönderimi tekrarla"),
    (
        "Sends a capture to the session you picked for the same site, terminal folder, or app in the last five minutes",
        "Yakalamayı, son beş dakikada aynı site, terminal klasörü veya uygulama için seçtiğiniz oturuma gönderir",
    ),
    ("Same as last", "Sonuncuyla aynı"),
    ("Arrow keys pick a session", "Ok tuşlarıyla oturum seçme"),
    (
        "Opens a finished capture's top five sessions so the arrow keys and Return send it",
        "Biten bir yakalamanın ilk beş oturumunu açar; ok tuşları ve Return ile gönderilir",
    ),
];
