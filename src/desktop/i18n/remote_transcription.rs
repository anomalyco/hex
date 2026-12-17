//! Labs › Transcribe with OpenCode: its Labs card, speech model picker,
//! unavailable notices, and off-device reminder.
//!
//! Not yet reviewed by native speakers, like their neighbouring tables.

/// Columns: Polish, Chinese (Simplified), Japanese, German, Spanish, Ukrainian.
#[rustfmt::skip]
pub(super) const TRANSLATIONS: &[(&str, [&str; 6])] = &[
    ("Transcribe with OpenCode", ["Transkrybuj przez OpenCode", "使用 OpenCode 转录", "OpenCode で文字起こし", "Mit OpenCode transkribieren", "Transcribir con OpenCode", "Транскрибувати через OpenCode"]),
    ("Not on-device. With this on, your dictation recordings are sent to your OpenCode server and the speech model you pick there, and billed to your OpenCode balance. If OpenCode can't answer, Hex transcribes on this computer instead.", ["Nie działa lokalnie. Gdy ta opcja jest włączona, nagrania dyktowania są wysyłane na twój serwer OpenCode do wybranego tam modelu mowy i rozliczane z salda OpenCode. Jeśli OpenCode nie odpowie, Hex wykona transkrypcję na tym komputerze.", "非本地运行。开启后，你的听写录音会发送到你的 OpenCode 服务器及你在其中选择的语音模型，并从你的 OpenCode 余额扣费。如果 OpenCode 无法响应，Hex 会改为在这台电脑上转录。", "オンデバイス処理ではありません。オンにすると、音声入力の録音は OpenCode サーバーとそこで選んだ音声モデルに送信され、OpenCode の残高から課金されます。OpenCode が応答できない場合、Hex は代わりにこのコンピューターで文字起こしします。", "Nicht lokal auf dem Gerät. Wenn aktiviert, werden deine Diktataufnahmen an deinen OpenCode-Server und das dort gewählte Sprachmodell gesendet und über dein OpenCode-Guthaben abgerechnet. Antwortet OpenCode nicht, transkribiert Hex stattdessen auf diesem Computer.", "No se ejecuta en el dispositivo. Con esta opción activada, tus grabaciones de dictado se envían a tu servidor de OpenCode y al modelo de voz que elijas allí, y se cargan a tu saldo de OpenCode. Si OpenCode no responde, Hex transcribe en este equipo en su lugar.", "Не локально на пристрої. Коли увімкнено, ваші записи диктування надсилаються на ваш сервер OpenCode до обраної там моделі мовлення й оплачуються з балансу OpenCode. Якщо OpenCode не відповідає, Hex транскрибує на цьому комп'ютері."]),
    ("Recordings leave this computer while this is on.", ["Nagrania opuszczają ten komputer, gdy ta opcja jest włączona.", "开启此选项时，录音会离开这台电脑。", "オンの間、録音はこのコンピューターの外へ送信されます。", "Solange dies aktiviert ist, verlassen Aufnahmen diesen Computer.", "Las grabaciones salen de este equipo mientras esto esté activado.", "Поки це увімкнено, записи залишають цей комп'ютер."]),
    ("None (on-device)", ["Brak (na urządzeniu)", "无（本地）", "なし（オンデバイス）", "Keines (auf dem Gerät)", "Ninguno (en el dispositivo)", "Немає (на пристрої)"]),
    ("{} (unavailable)", ["{} (niedostępny)", "{}（不可用）", "{}（利用不可）", "{} (nicht verfügbar)", "{} (no disponible)", "{} (недоступно)"]),
    ("No speech models available in OpenCode.", ["W OpenCode nie ma dostępnych modeli mowy.", "OpenCode 中没有可用的语音模型。", "OpenCode で利用できる音声モデルがありません。", "In OpenCode sind keine Sprachmodelle verfügbar.", "No hay modelos de voz disponibles en OpenCode.", "В OpenCode немає доступних моделей мовлення."]),
    ("The saved model isn't offered by OpenCode right now. Hex will transcribe on this computer instead.", ["Zapisany model nie jest teraz dostępny w OpenCode. Hex wykona transkrypcję na tym komputerze.", "OpenCode 当前未提供已保存的模型。Hex 将改为在这台电脑上转录。", "保存されたモデルは現在 OpenCode で提供されていません。Hex は代わりにこのコンピューターで文字起こしします。", "Das gespeicherte Modell wird von OpenCode derzeit nicht angeboten. Hex transkribiert stattdessen auf diesem Computer.", "OpenCode no ofrece el modelo guardado en este momento. Hex transcribirá en este equipo en su lugar.", "Збережена модель зараз недоступна в OpenCode. Hex транскрибуватиме на цьому комп'ютері."]),
    ("Speech models show once Hex connects to OpenCode.", ["Modele mowy pojawią się, gdy Hex połączy się z OpenCode.", "Hex 连接到 OpenCode 后会显示语音模型。", "Hex が OpenCode に接続すると音声モデルが表示されます。", "Sprachmodelle erscheinen, sobald Hex mit OpenCode verbunden ist.", "Los modelos de voz aparecerán cuando Hex se conecte a OpenCode.", "Моделі мовлення з'являться після підключення Hex до OpenCode."]),
    ("Start OpenCode to choose a speech model. Hex keeps the saved one.", ["Uruchom OpenCode, aby wybrać model mowy. Hex zachowa zapisany.", "启动 OpenCode 以选择语音模型。Hex 会保留已保存的模型。", "音声モデルを選ぶには OpenCode を起動してください。保存済みのモデルは維持されます。", "Starte OpenCode, um ein Sprachmodell auszuwählen. Hex behält das gespeicherte bei.", "Inicia OpenCode para elegir un modelo de voz. Hex conserva el guardado.", "Запустіть OpenCode, щоб вибрати модель мовлення. Hex збереже поточну."]),
    ("Hex could not load the OpenCode speech models.", ["Hex nie mógł wczytać modeli mowy OpenCode.", "Hex 无法加载 OpenCode 语音模型。", "Hex は OpenCode の音声モデルを読み込めませんでした。", "Hex konnte die OpenCode-Sprachmodelle nicht laden.", "Hex no pudo cargar los modelos de voz de OpenCode.", "Hex не зміг завантажити моделі мовлення OpenCode."]),
];

pub(super) const FRENCH: &[(&str, &str)] = &[
    ("Transcribe with OpenCode", "Transcrire avec OpenCode"),
    (
        "Not on-device. With this on, your dictation recordings are sent to your OpenCode server and the speech model you pick there, and billed to your OpenCode balance. If OpenCode can't answer, Hex transcribes on this computer instead.",
        "Pas en local. Lorsque cette option est activée, vos enregistrements de dictée sont envoyés à votre serveur OpenCode et au modèle vocal choisi là-bas, et facturés sur votre solde OpenCode. Si OpenCode ne répond pas, Hex transcrit sur cet ordinateur à la place.",
    ),
    (
        "Recordings leave this computer while this is on.",
        "Les enregistrements quittent cet ordinateur tant que cette option est activée.",
    ),
    ("None (on-device)", "Aucun (sur l'appareil)"),
    ("{} (unavailable)", "{} (indisponible)"),
    (
        "No speech models available in OpenCode.",
        "Aucun modèle vocal disponible dans OpenCode.",
    ),
    (
        "The saved model isn't offered by OpenCode right now. Hex will transcribe on this computer instead.",
        "Le modèle enregistré n'est pas proposé par OpenCode pour le moment. Hex transcrira sur cet ordinateur à la place.",
    ),
    (
        "Speech models show once Hex connects to OpenCode.",
        "Les modèles vocaux s'affichent une fois Hex connecté à OpenCode.",
    ),
    (
        "Start OpenCode to choose a speech model. Hex keeps the saved one.",
        "Démarrez OpenCode pour choisir un modèle vocal. Hex conserve celui enregistré.",
    ),
    (
        "Hex could not load the OpenCode speech models.",
        "Hex n'a pas pu charger les modèles vocaux d'OpenCode.",
    ),
];

pub(super) const PORTUGUESE: &[(&str, &str)] = &[
    ("Transcribe with OpenCode", "Transcrever com o OpenCode"),
    (
        "Not on-device. With this on, your dictation recordings are sent to your OpenCode server and the speech model you pick there, and billed to your OpenCode balance. If OpenCode can't answer, Hex transcribes on this computer instead.",
        "Não é local. Com isto ativado, suas gravações de ditado são enviadas ao seu servidor OpenCode e ao modelo de fala escolhido lá, e cobradas do seu saldo do OpenCode. Se o OpenCode não responder, o Hex transcreve neste computador.",
    ),
    (
        "Recordings leave this computer while this is on.",
        "As gravações saem deste computador enquanto isto estiver ativado.",
    ),
    ("None (on-device)", "Nenhum (no dispositivo)"),
    ("{} (unavailable)", "{} (indisponível)"),
    (
        "No speech models available in OpenCode.",
        "Nenhum modelo de fala disponível no OpenCode.",
    ),
    (
        "The saved model isn't offered by OpenCode right now. Hex will transcribe on this computer instead.",
        "O modelo salvo não está disponível no OpenCode no momento. O Hex vai transcrever neste computador.",
    ),
    (
        "Speech models show once Hex connects to OpenCode.",
        "Os modelos de fala aparecem quando o Hex se conectar ao OpenCode.",
    ),
    (
        "Start OpenCode to choose a speech model. Hex keeps the saved one.",
        "Inicie o OpenCode para escolher um modelo de fala. O Hex mantém o salvo.",
    ),
    (
        "Hex could not load the OpenCode speech models.",
        "O Hex não conseguiu carregar os modelos de fala do OpenCode.",
    ),
];

pub(super) const RUSSIAN: &[(&str, &str)] = &[
    ("Transcribe with OpenCode", "Распознавание через OpenCode"),
    (
        "Not on-device. With this on, your dictation recordings are sent to your OpenCode server and the speech model you pick there, and billed to your OpenCode balance. If OpenCode can't answer, Hex transcribes on this computer instead.",
        "Не на устройстве. Когда опция включена, записи диктовки отправляются на ваш сервер OpenCode и выбранную там модель речи и оплачиваются с баланса OpenCode. Если OpenCode не отвечает, Hex распознаёт речь на этом компьютере.",
    ),
    (
        "Recordings leave this computer while this is on.",
        "Пока это включено, записи покидают этот компьютер.",
    ),
    ("None (on-device)", "Нет (на устройстве)"),
    ("{} (unavailable)", "{} (недоступно)"),
    (
        "No speech models available in OpenCode.",
        "В OpenCode нет доступных моделей речи.",
    ),
    (
        "The saved model isn't offered by OpenCode right now. Hex will transcribe on this computer instead.",
        "Сохранённая модель сейчас недоступна в OpenCode. Hex будет распознавать речь на этом компьютере.",
    ),
    (
        "Speech models show once Hex connects to OpenCode.",
        "Модели речи появятся после подключения Hex к OpenCode.",
    ),
    (
        "Start OpenCode to choose a speech model. Hex keeps the saved one.",
        "Запустите OpenCode, чтобы выбрать модель речи. Hex сохранит выбранную ранее.",
    ),
    (
        "Hex could not load the OpenCode speech models.",
        "Hex не удалось загрузить модели речи OpenCode.",
    ),
];

pub(super) const HUNGARIAN: &[(&str, &str)] = &[
    ("Transcribe with OpenCode", "Átírás az OpenCode-dal"),
    (
        "Not on-device. With this on, your dictation recordings are sent to your OpenCode server and the speech model you pick there, and billed to your OpenCode balance. If OpenCode can't answer, Hex transcribes on this computer instead.",
        "Nem helyi feldolgozás. Ha be van kapcsolva, a diktálási felvételek az OpenCode szerveredre és az ott választott beszédmodellhez kerülnek, az OpenCode-egyenleged terhére. Ha az OpenCode nem válaszol, a Hex ezen a számítógépen írja át.",
    ),
    (
        "Recordings leave this computer while this is on.",
        "Amíg ez be van kapcsolva, a felvételek elhagyják ezt a számítógépet.",
    ),
    ("None (on-device)", "Nincs (eszközön)"),
    ("{} (unavailable)", "{} (nem érhető el)"),
    (
        "No speech models available in OpenCode.",
        "Nincs elérhető beszédmodell az OpenCode-ban.",
    ),
    (
        "The saved model isn't offered by OpenCode right now. Hex will transcribe on this computer instead.",
        "A mentett modell jelenleg nem érhető el az OpenCode-ban. A Hex helyette ezen a számítógépen írja át.",
    ),
    (
        "Speech models show once Hex connects to OpenCode.",
        "A beszédmodellek akkor jelennek meg, amikor a Hex csatlakozik az OpenCode-hoz.",
    ),
    (
        "Start OpenCode to choose a speech model. Hex keeps the saved one.",
        "Indítsd el az OpenCode-ot beszédmodell választásához. A Hex megtartja a mentettet.",
    ),
    (
        "Hex could not load the OpenCode speech models.",
        "A Hex nem tudta betölteni az OpenCode beszédmodelljeit.",
    ),
];

pub(super) const TURKISH: &[(&str, &str)] = &[
    ("Transcribe with OpenCode", "OpenCode ile metne dönüştür"),
    (
        "Not on-device. With this on, your dictation recordings are sent to your OpenCode server and the speech model you pick there, and billed to your OpenCode balance. If OpenCode can't answer, Hex transcribes on this computer instead.",
        "Cihaz içi değil. Bu açıkken dikte kayıtlarınız OpenCode sunucunuza ve orada seçtiğiniz konuşma modeline gönderilir ve OpenCode bakiyenizden ücretlendirilir. OpenCode yanıt vermezse Hex bunun yerine bu bilgisayarda metne dönüştürür.",
    ),
    (
        "Recordings leave this computer while this is on.",
        "Bu açıkken kayıtlar bu bilgisayardan dışarı gönderilir.",
    ),
    ("None (on-device)", "Yok (cihazda)"),
    ("{} (unavailable)", "{} (kullanılamıyor)"),
    (
        "No speech models available in OpenCode.",
        "OpenCode'da kullanılabilir konuşma modeli yok.",
    ),
    (
        "The saved model isn't offered by OpenCode right now. Hex will transcribe on this computer instead.",
        "Kaydedilen model şu anda OpenCode tarafından sunulmuyor. Hex bunun yerine bu bilgisayarda metne dönüştürecek.",
    ),
    (
        "Speech models show once Hex connects to OpenCode.",
        "Hex, OpenCode'a bağlandığında konuşma modelleri görünür.",
    ),
    (
        "Start OpenCode to choose a speech model. Hex keeps the saved one.",
        "Bir konuşma modeli seçmek için OpenCode'u başlatın. Hex kayıtlı olanı korur.",
    ),
    (
        "Hex could not load the OpenCode speech models.",
        "Hex, OpenCode konuşma modellerini yükleyemedi.",
    ),
];
