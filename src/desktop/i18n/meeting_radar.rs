//! Labs › Meeting radar strings: the Labs card, the Watch terms row in
//! Meetings › Settings, the recording pill's call-audio mute switch and notice,
//! and the quiet shoulder-tap alert card.
//!
//! Not yet reviewed by native speakers, like their neighbouring tables.

/// Columns: Polish, Chinese (Simplified), Japanese, German, Spanish, Ukrainian.
#[rustfmt::skip]
pub(super) const TRANSLATIONS: &[(&str, [&str; 6])] = &[
    ("Meeting radar", ["Radar spotkań", "会议雷达", "会議レーダー", "Meeting-Radar", "Radar de reuniones", "Радар зустрічей"]),
    ("Mute call audio to your ears while Hex keeps transcribing, and tap your shoulder when someone mentions your watched names or topics", ["Wycisz dźwięk rozmowy w słuchawkach, podczas gdy Hex dalej zapisuje tekst, i daj znać, gdy ktoś wspomni obserwowane imiona lub tematy", "将通话声音对双耳静音而 Hex 继续转写，并在有人提到关注的姓名或话题时轻拍提醒", "通話の再生音だけを消したまま Hex で文字起こしを続け、見守る名前や話題が出たら静かに知らせます", "Schaltet den Anrufton für deine Ohren stumm, während Hex weiter transkribiert, und tippt dich an, wenn beobachtete Namen oder Themen fallen", "Silencia el audio de la llamada para tus oídos mientras Hex sigue transcribiendo y avísame cuando alguien mencione tus nombres o temas vigilados", "Вимикає звук дзвінка для ваших вух, поки Hex продовжує транскрибувати, і тихо сповіщає, коли хтось згадує відстежувані імена чи теми"]),
    ("Watch terms", ["Obserwowane hasła", "关注词", "見守る語句", "Suchbegriffe", "Términos vigilados", "Відстежувані слова"]),
    ("Comma-separated names or topics to alert on in remote speech", ["Oddzielone przecinkami imiona lub tematy do wykrywania u rozmówców", "用逗号分隔的姓名或话题，对方提及即提醒", "相手の発言で見守る名前や話題（カンマ区切り）", "Kommagetrennte Namen oder Themen für Hinweise bei anderen Teilnehmenden", "Nombres o temas separados por comas para avisar cuando otros hablen", "Імена або теми через кому для сповіщень у мовленні співрозмовників"]),
    ("Alex, Phoenix", ["Alex, Phoenix", "Alex, Phoenix", "Alex, Phoenix", "Alex, Phoenix", "Alex, Phoenix", "Alex, Phoenix"]),
    ("Mute call audio", ["Wycisz dźwięk rozmowy", "静音通话声音", "通話の音声をミュート", "Anrufton stummschalten", "Silenciar audio de la llamada", "Вимкнути звук дзвінка"]),
    ("Unmute call audio", ["Włącz dźwięk rozmowy", "恢复通话声音", "通話のミュートを解除", "Anrufton einschalten", "Activar audio de la llamada", "Увімкнути звук дзвінка"]),
    ("Call audio muted", ["Dźwięk rozmowy wyciszony", "通话声音已静音", "通話の音声はミュート中", "Anrufton stumm", "Audio de la llamada silenciado", "Звук дзвінка вимкнено"]),
    ("{speaker} mentioned \"{term}\"", ["{speaker} wspomniał(a) „{term}”", "{speaker} 提到了“{term}”", "{speaker} が「{term}」に言及しました", "{speaker} erwähnte „{term}“", "{speaker} mencionó «{term}»", "{speaker} згадав(-ла) «{term}»"]),
    ("Someone mentioned \"{}\"", ["Ktoś wspomniał „{}”", "有人提到了“{}”", "誰かが「{}」に言及しました", "Jemand erwähnte „{}“", "Alguien mencionó «{}»", "Хтось згадав «{}»"]),
    ("Unmute", ["Włącz dźwięk", "取消静音", "ミュート解除", "Ton ein", "Activar sonido", "Увімкнути звук"]),
    ("Dismiss", ["Ukryj", "忽略", "閉じる", "Ausblenden", "Descartar", "Приховати"]),
];

pub(super) const FRENCH: &[(&str, &str)] = &[
    ("Meeting radar", "Radar de réunion"),
    (
        "Mute call audio to your ears while Hex keeps transcribing, and tap your shoulder when someone mentions your watched names or topics",
        "Coupe le son de l’appel pour vos oreilles pendant que Hex continue de transcrire, et vous prévient discrètement quand quelqu’un mentionne vos noms ou sujets suivis",
    ),
    ("Watch terms", "Termes suivis"),
    (
        "Comma-separated names or topics to alert on in remote speech",
        "Noms ou sujets séparés par des virgules à signaler chez les autres participants",
    ),
    ("Alex, Phoenix", "Alex, Phoenix"),
    ("Mute call audio", "Couper le son de l’appel"),
    ("Unmute call audio", "Rétablir le son de l’appel"),
    ("Call audio muted", "Son de l’appel coupé"),
    (
        "{speaker} mentioned \"{term}\"",
        "{speaker} a mentionné « {term} »",
    ),
    ("Someone mentioned \"{}\"", "Quelqu’un a mentionné « {} »"),
    ("Unmute", "Rétablir le son"),
    ("Dismiss", "Fermer"),
];

pub(super) const PORTUGUESE: &[(&str, &str)] = &[
    ("Meeting radar", "Radar de reunião"),
    (
        "Mute call audio to your ears while Hex keeps transcribing, and tap your shoulder when someone mentions your watched names or topics",
        "Silencia o áudio da chamada para seus ouvidos enquanto o Hex continua transcrevendo e avisa discretamente quando alguém menciona seus nomes ou tópicos monitorados",
    ),
    ("Watch terms", "Termos monitorados"),
    (
        "Comma-separated names or topics to alert on in remote speech",
        "Nomes ou tópicos separados por vírgula para alertar na fala dos outros participantes",
    ),
    ("Alex, Phoenix", "Alex, Phoenix"),
    ("Mute call audio", "Silenciar áudio da chamada"),
    ("Unmute call audio", "Ativar áudio da chamada"),
    ("Call audio muted", "Áudio da chamada silenciado"),
    (
        "{speaker} mentioned \"{term}\"",
        "{speaker} mencionou “{term}”",
    ),
    ("Someone mentioned \"{}\"", "Alguém mencionou “{}”"),
    ("Unmute", "Ativar som"),
    ("Dismiss", "Dispensar"),
];

pub(super) const RUSSIAN: &[(&str, &str)] = &[
    ("Meeting radar", "Радар встреч"),
    (
        "Mute call audio to your ears while Hex keeps transcribing, and tap your shoulder when someone mentions your watched names or topics",
        "Выключает звук звонка для ваших ушей, пока Hex продолжает расшифровку, и тихо уведомляет, когда кто-то упоминает отслеживаемые имена или темы",
    ),
    ("Watch terms", "Отслеживаемые слова"),
    (
        "Comma-separated names or topics to alert on in remote speech",
        "Имена или темы через запятую для уведомлений в речи собеседников",
    ),
    ("Alex, Phoenix", "Alex, Phoenix"),
    ("Mute call audio", "Выключить звук звонка"),
    ("Unmute call audio", "Включить звук звонка"),
    ("Call audio muted", "Звук звонка выключен"),
    (
        "{speaker} mentioned \"{term}\"",
        "{speaker} упомянул(а) «{term}»",
    ),
    ("Someone mentioned \"{}\"", "Кто-то упомянул «{}»"),
    ("Unmute", "Включить звук"),
    ("Dismiss", "Скрыть"),
];

pub(super) const HUNGARIAN: &[(&str, &str)] = &[
    ("Meeting radar", "Megbeszélés-radar"),
    (
        "Mute call audio to your ears while Hex keeps transcribing, and tap your shoulder when someone mentions your watched names or topics",
        "Lenémítja a hívás hangját a fülének, miközben a Hex tovább írja át a beszédet, és finoman jelez, ha valaki megemlíti a figyelt neveket vagy témákat",
    ),
    ("Watch terms", "Figyelt kifejezések"),
    (
        "Comma-separated names or topics to alert on in remote speech",
        "Vesszővel elválasztott nevek vagy témák a másik fél beszédének figyeléséhez",
    ),
    ("Alex, Phoenix", "Alex, Phoenix"),
    ("Mute call audio", "Híváshang némítása"),
    ("Unmute call audio", "Híváshang visszaállítása"),
    ("Call audio muted", "Híváshang némítva"),
    (
        "{speaker} mentioned \"{term}\"",
        "{speaker} említette: „{term}”",
    ),
    ("Someone mentioned \"{}\"", "Valaki említette: „{}”"),
    ("Unmute", "Hang vissza"),
    ("Dismiss", "Bezárás"),
];

pub(super) const TURKISH: &[(&str, &str)] = &[
    ("Meeting radar", "Toplantı radarı"),
    (
        "Mute call audio to your ears while Hex keeps transcribing, and tap your shoulder when someone mentions your watched names or topics",
        "Hex yazıya dökmeye devam ederken aramanın sesini kulağınıza kapatır ve izlenen isimler veya konular geçtiğinde sessizce haber verir",
    ),
    ("Watch terms", "İzlenen ifadeler"),
    (
        "Comma-separated names or topics to alert on in remote speech",
        "Karşı tarafın konuşmasında uyarı verilecek virgülle ayrılmış isim veya konular",
    ),
    ("Alex, Phoenix", "Alex, Phoenix"),
    ("Mute call audio", "Arama sesini kapat"),
    ("Unmute call audio", "Arama sesini aç"),
    ("Call audio muted", "Arama sesi kapalı"),
    (
        "{speaker} mentioned \"{term}\"",
        "{speaker} “{term}” ifadesinden bahsetti",
    ),
    ("Someone mentioned \"{}\"", "Biri “{}” ifadesinden bahsetti"),
    ("Unmute", "Sesi aç"),
    ("Dismiss", "Kapat"),
];
