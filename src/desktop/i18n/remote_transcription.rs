//! General's OpenCode Console card strings.
//!
//! Not yet reviewed by native speakers, like their neighbouring tables.

/// Columns: Polish, Chinese (Simplified), Japanese, German, Spanish, Ukrainian.
#[rustfmt::skip]
pub(super) const TRANSLATIONS: &[(&str, [&str; 6])] = &[
    ("Sign in", ["Zaloguj się", "登录", "サインイン", "Anmelden", "Iniciar sesión", "Увійти"]),
    ("Sign out", ["Wyloguj się", "退出登录", "サインアウト", "Abmelden", "Cerrar sesión", "Вийти"]),
    ("Signing in…", ["Logowanie…", "正在登录…", "サインイン中…", "Anmelden…", "Iniciando sesión…", "Вхід…"]),
    ("Loading models…", ["Wczytywanie modeli…", "正在加载模型…", "モデルを読み込み中…", "Modelle werden geladen…", "Cargando modelos…", "Завантаження моделей…"]),
    ("Refreshing…", ["Odświeżanie…", "正在刷新…", "更新中…", "Aktualisieren…", "Actualizando…", "Оновлення…"]),
    ("Signing out…", ["Wylogowywanie…", "正在退出登录…", "サインアウト中…", "Abmelden…", "Cerrando sesión…", "Вихід…"]),
    ("Signed out", ["Wylogowano", "未登录", "サインアウト済み", "Abgemeldet", "Sesión cerrada", "Ви вийшли"]),
    ("Signed in", ["Zalogowano", "已登录", "サインイン済み", "Angemeldet", "Sesión iniciada", "Ви увійшли"]),
    ("Console device authorization", ["Autoryzacja urządzenia Console", "Console 设备授权", "Console デバイス認証", "Console-Geräteautorisierung", "Autorización del dispositivo Console", "Авторизація пристрою Console"]),
    ("Enter this code in the browser:", ["Wpisz ten kod w przeglądarce:", "请在浏览器中输入此代码：", "ブラウザでこのコードを入力してください：", "Gib diesen Code im Browser ein:", "Introduce este código en el navegador:", "Введіть цей код у браузері:"]),
    ("Open verification page", ["Otwórz stronę weryfikacji", "打开验证页面", "確認ページを開く", "Bestätigungsseite öffnen", "Abrir página de verificación", "Відкрити сторінку підтвердження"]),
    ("Include clipboard text with each remote dictation", ["Dołączaj tekst ze schowka do każdego zdalnego dyktowania", "每次远程听写都包含剪贴板文本", "リモート音声入力ごとにクリップボードのテキストを含めます", "Füge bei jedem Remote-Diktat den Text der Zwischenablage hinzu", "Incluye el texto del portapapeles en cada dictado remoto", "Додавайте текст буфера обміну до кожного віддаленого диктування"]),
    ("Clipboard", ["Schowek", "剪贴板", "クリップボード", "Zwischenablage", "Portapapeles", "Буфер обміну"]),
    ("Hotwords", ["Hasła kluczowe", "热词", "ホットワード", "Schlüsselbegriffe", "Palabras clave", "Ключові слова"]),
    ("Include canonical Vocabulary hotwords with each remote dictation", ["Dołączaj kanoniczne terminy ze słownictwa do każdego zdalnego dyktowania", "每次远程听写都包含词汇表中的规范热词", "リモート音声入力ごとに語彙の正規用語をホットワードとして含めます", "Füge bei jedem Remote-Diktat kanonische Begriffe aus dem Vokabular hinzu", "Incluye términos canónicos del vocabulario en cada dictado remoto", "Додавайте канонічні терміни зі словника до кожного віддаленого диктування"]),
    ("Include a window screenshot with each remote dictation", ["Dołączaj zrzut okna do każdego zdalnego dyktowania", "每次远程听写都包含窗口截图", "リモート音声入力ごとにウィンドウのスクリーンショットを含めます", "Füge bei jedem Remote-Diktat einen Fenster-Screenshot hinzu", "Incluye una captura de la ventana en cada dictado remoto", "Додавайте знімок вікна до кожного віддаленого диктування"]),
    ("X11, Sway 1.12+ or compatible wlroots, and KDE only; GNOME and unknown desktops are unsupported", ["X11, Sway 1.12+ lub zgodne wlroots i KDE; GNOME i nieznane środowiska nie są obsługiwane", "仅支持 X11、Sway 1.12+ 或兼容 wlroots 和 KDE；GNOME 和未知桌面环境不支持", "X11、Sway 1.12+ または互換 wlroots、KDE にのみ対応します。GNOME と不明なデスクトップには未対応です", "Nur X11, Sway 1.12+ oder kompatibles wlroots und KDE; GNOME und unbekannte Desktops werden nicht unterstützt", "Solo X11, Sway 1.12+ o wlroots compatibles y KDE; GNOME y los escritorios desconocidos no son compatibles", "Лише X11, Sway 1.12+ або сумісні wlroots і KDE; GNOME та невідомі стільниці не підтримуються"]),
    ("Automatic screenshots are unavailable on Windows", ["Automatyczne zrzuty ekranu są niedostępne w systemie Windows", "Windows 不支持自动截图", "Windows では自動スクリーンショットを利用できません", "Automatische Screenshots sind unter Windows nicht verfügbar", "Las capturas automáticas no están disponibles en Windows", "Автоматичні знімки екрана недоступні у Windows"]),
    ("No compatible Console models are available", ["Brak zgodnych modeli Console", "没有可用的兼容 Console 模型", "互換性のある Console モデルがありません", "Keine kompatiblen Console-Modelle verfügbar", "No hay modelos compatibles de Console disponibles", "Немає сумісних моделей Console"]),
    ("Provider", ["Dostawca", "提供商", "プロバイダー", "Anbieter", "Proveedor", "Провайдер"]),
    ("Choose a model", ["Wybierz model", "选择模型", "モデルを選択", "Modell auswählen", "Elige un modelo", "Виберіть модель"]),
    ("Variant", ["Wariant", "变体", "バリアント", "Variante", "Variante", "Варіант"]),
    ("Refresh models", ["Odśwież modele", "刷新模型", "モデルを更新", "Modelle aktualisieren", "Actualizar modelos", "Оновити моделі"]),
    ("Remote dictations finish as one clip; live words and Stop phrase need Local transcription", ["Zdalne dyktowanie kończy się jako jeden klip; słowa na żywo i fraza zatrzymania wymagają lokalnej transkrypcji", "远程听写以整段音频完成；实时文本和停止短语需要本地转录", "リモート音声入力は1つのクリップで完了します。ライブ文字と停止フレーズにはローカル文字起こしが必要です", "Remote-Diktate werden als ein Clip abgeschlossen; Live-Wörter und Stoppphrase benötigen lokale Transkription", "Los dictados remotos terminan como un solo clip; las palabras en vivo y la frase de parada necesitan transcripción local", "Віддалені диктування завершуються одним кліпом; живі слова та стоп-фраза потребують локальної транскрипції"]),
    ("OpenCode Console", ["OpenCode Console", "OpenCode Console", "OpenCode Console", "OpenCode Console", "OpenCode Console", "OpenCode Console"]),
    ("Use OpenCode Console for dictation and annotated screen recordings", ["Używaj OpenCode Console do dyktowania i nagrań ekranu z adnotacjami", "使用 OpenCode Console 进行听写和带标注的录屏", "OpenCode Console を音声入力と注釈付き画面録画に使用", "Nutze OpenCode Console für Diktate und annotierte Bildschirmaufnahmen", "Usa OpenCode Console para dictados y grabaciones de pantalla anotadas", "Використовуйте OpenCode Console для диктування та анотованих записів екрана"]),
    ("OpenCode Console dictation", ["Dyktowanie OpenCode Console", "OpenCode Console 听写", "OpenCode Console 音声入力", "OpenCode Console-Diktat", "Dictado de OpenCode Console", "Диктування OpenCode Console"]),
    ("Add an OpenCode Console card to the speech model picker to transcribe dictations with a signed-in Console model", ["Dodaj kartę OpenCode Console do wyboru modelu mowy, aby transkrybować dyktowanie zalogowanym modelem Console", "在语音模型选择器中添加 OpenCode Console 卡片，使用已登录的 Console 模型转录听写", "音声モデルピッカーに OpenCode Console カードを追加し、サインイン済みの Console モデルで音声入力を文字起こしします", "Füge der Sprachmodell-Auswahl eine OpenCode-Console-Karte hinzu, um Diktate mit einem angemeldeten Console-Modell zu transkribieren", "Añade una tarjeta de OpenCode Console al selector de modelos de voz para transcribir dictados con un modelo de Console con sesión iniciada", "Додайте картку OpenCode Console до вибору моделі мовлення, щоб транскрибувати диктування за допомогою авторизованої моделі Console"]),
    ("Turn on Labs › OpenCode Console dictation to retry this recording.", ["Włącz Labs › Dyktowanie OpenCode Console, aby ponowić to nagranie.", "打开 Labs › OpenCode Console 听写以重试此录音。", "この録音を再試行するには、Labs › OpenCode Console 音声入力をオンにしてください。", "Aktiviere Labs › OpenCode Console-Diktat, um diese Aufnahme erneut zu versuchen.", "Activa Labs › Dictado de OpenCode Console para volver a intentar esta grabación.", "Увімкніть Labs › Диктування OpenCode Console, щоб повторити цей запис."]),
    ("Turn on Labs › OpenCode Console to retry this recording.", ["Włącz Labs › OpenCode Console, aby ponowić to nagranie.", "打开 Labs › OpenCode Console 以重试此录音。", "この録音を再試行するには、Labs › OpenCode Console をオンにしてください。", "Aktiviere Labs › OpenCode Console, um diese Aufnahme erneut zu versuchen.", "Activa Labs › OpenCode Console para volver a intentar esta grabación.", "Увімкніть Labs › OpenCode Console, щоб повторити цей запис."]),
    ("OpenCode Console annotations", ["Adnotacje OpenCode Console", "OpenCode Console 标注", "OpenCode Console 注釈", "OpenCode Console-Anmerkungen", "Anotaciones de OpenCode Console", "Анотації OpenCode Console"]),
    ("Transcribe annotated screen recordings with a signed-in Console model and send your annotated frames with the audio", ["Transkrybuj nagrania ekranu z adnotacjami zalogowanym modelem Console i wysyłaj oznaczone klatki razem z dźwiękiem", "使用已登录的 Console 模型转录带标注的录屏，并将标注画面随音频一起发送", "注釈付きの画面録画をサインイン済みの Console モデルで文字起こしし、注釈付きフレームを音声と一緒に送信します", "Transkribiere annotierte Bildschirmaufnahmen mit einem angemeldeten Console-Modell und sende die annotierten Bilder zusammen mit dem Ton", "Transcribe grabaciones de pantalla anotadas con un modelo de Console con sesión iniciada y envía los fotogramas anotados junto con el audio", "Транскрибуйте анотовані записи екрана авторизованою моделлю Console і надсилайте анотовані кадри разом із аудіо"]),
    ("Transcribe full Annotate screen recordings with the OpenCode Console model chosen under General's speech model, sending the narration audio and annotated frames with your ink as image context (every OS). The model must accept images. Screenshots clips and phone captures stay local. Turning it off returns Annotate to its local transcriber without erasing your saved Console choice or sign-in", ["Transkrybuj pełne nagrania ekranu Annotate modelem OpenCode Console wybranym w General › model mowy, wysyłając dźwięk narracji oraz oznaczone klatki z Twoimi rysunkami jako kontekst obrazu (każdy system). Model musi obsługiwać obrazy. Klipy Screenshots i nagrania z telefonu pozostają lokalne. Wyłączenie przywraca Annotate do lokalnego transkrybenta bez usuwania zapisanego wyboru Console i logowania", "使用在 General 语音模型中选择的 OpenCode Console 模型转写完整的 Annotate 录屏，并将旁白音频和带你所画笔迹的标注画面作为图像上下文发送（所有系统）。模型必须支持图像输入。Screenshots 片段和手机录制仍保持本地。关闭后会恢复 Annotate 的本地转录，且不会清除已保存的 Console 选择或登录状态", "General の音声モデルで選んだ OpenCode Console モデルで Annotate の画面録画全体を文字起こしし、ナレーション音声と、あなたの描き込みがある注釈フレームを画像コンテキストとして送信します（全 OS）。モデルは画像入力に対応している必要があります。Screenshots のクリップとスマートフォンの録画はローカルのままです。オフにすると、保存した Console の選択やサインインは消さずに Annotate をローカル文字起こしに戻します", "Transkribiere vollständige Annotate-Bildschirmaufnahmen mit dem unter General › Sprachmodell gewählten OpenCode-Console-Modell und sende die Erzählspur sowie annotierte Bilder mit deinen Zeichnungen als Bildkontext (alle Betriebssysteme). Das Modell muss Bilder akzeptieren. Screenshots-Clips und Telefonaufnahmen bleiben lokal. Beim Ausschalten kehrt Annotate zum lokalen Transkribenten zurück, ohne deine gespeicherte Console-Auswahl oder Anmeldung zu löschen", "Transcribe grabaciones completas de pantalla de Annotate con el modelo de OpenCode Console elegido en General › modelo de voz, enviando el audio de la narración y los fotogramas anotados con tus trazos como contexto de imagen (todos los sistemas). El modelo debe aceptar imágenes. Los clips de Screenshots y las capturas del teléfono siguen siendo locales. Al desactivarlo, Annotate vuelve a su transcriptor local sin borrar la selección de Console ni la sesión iniciada", "Транскрибуйте повні записи екрана Annotate моделлю OpenCode Console, вибраною в General › модель мовлення, надсилаючи аудіо нарації та анотовані кадри з вашими штрихами як контекст зображення (усі ОС). Модель має приймати зображення. Кліпи Screenshots і записи з телефона залишаються локальними. Вимкнення повертає Annotate до локального транскрибера, не стираючи збережений вибір Console чи вхід"]),
];

pub(super) const FRENCH: &[(&str, &str)] = &[
    ("Sign in", "Se connecter"),
    ("Sign out", "Se déconnecter"),
    ("Signing in…", "Connexion…"),
    ("Loading models…", "Chargement des modèles…"),
    ("Refreshing…", "Actualisation…"),
    ("Signing out…", "Déconnexion…"),
    ("Signed out", "Déconnecté"),
    ("Signed in", "Connecté"),
    (
        "Console device authorization",
        "Autorisation de l’appareil Console",
    ),
    (
        "Enter this code in the browser:",
        "Saisissez ce code dans le navigateur :",
    ),
    ("Open verification page", "Ouvrir la page de vérification"),
    (
        "Include clipboard text with each remote dictation",
        "Inclure le texte du presse-papiers dans chaque dictée à distance",
    ),
    ("Clipboard", "Presse-papiers"),
    ("Hotwords", "Mots clés"),
    (
        "Include canonical Vocabulary hotwords with each remote dictation",
        "Inclure les termes canoniques du vocabulaire dans chaque dictée à distance",
    ),
    (
        "Include a window screenshot with each remote dictation",
        "Inclure une capture de la fenêtre dans chaque dictée à distance",
    ),
    (
        "X11, Sway 1.12+ or compatible wlroots, and KDE only; GNOME and unknown desktops are unsupported",
        "X11, Sway 1.12+ ou wlroots compatibles et KDE uniquement ; GNOME et les environnements inconnus ne sont pas pris en charge",
    ),
    (
        "Automatic screenshots are unavailable on Windows",
        "Les captures automatiques ne sont pas disponibles sous Windows",
    ),
    (
        "No compatible Console models are available",
        "Aucun modèle Console compatible n’est disponible",
    ),
    ("Provider", "Fournisseur"),
    ("Choose a model", "Choisir un modèle"),
    ("Variant", "Variante"),
    ("Refresh models", "Actualiser les modèles"),
    (
        "Remote dictations finish as one clip; live words and Stop phrase need Local transcription",
        "Les dictées à distance se terminent en un seul clip ; les mots en direct et la phrase d’arrêt nécessitent la transcription locale",
    ),
    ("OpenCode Console", "OpenCode Console"),
    (
        "Use OpenCode Console for dictation and annotated screen recordings",
        "Utilisez OpenCode Console pour la dictée et les enregistrements d’écran annotés",
    ),
    ("OpenCode Console dictation", "Dictée OpenCode Console"),
    (
        "Add an OpenCode Console card to the speech model picker to transcribe dictations with a signed-in Console model",
        "Ajouter une carte OpenCode Console au sélecteur de modèle vocal pour transcrire les dictées avec un modèle Console connecté",
    ),
    (
        "Turn on Labs › OpenCode Console dictation to retry this recording.",
        "Activez Labs › Dictée OpenCode Console pour réessayer cet enregistrement.",
    ),
    (
        "Turn on Labs › OpenCode Console to retry this recording.",
        "Activez Labs › OpenCode Console pour réessayer cet enregistrement.",
    ),
    (
        "OpenCode Console annotations",
        "Annotations OpenCode Console",
    ),
    (
        "Transcribe annotated screen recordings with a signed-in Console model and send your annotated frames with the audio",
        "Transcrire les enregistrements d’écran annotés avec un modèle Console connecté et envoyer les images annotées avec l’audio",
    ),
    (
        "Transcribe full Annotate screen recordings with the OpenCode Console model chosen under General's speech model, sending the narration audio and annotated frames with your ink as image context (every OS). The model must accept images. Screenshots clips and phone captures stay local. Turning it off returns Annotate to its local transcriber without erasing your saved Console choice or sign-in",
        "Transcrire les enregistrements d’écran complets d’Annotate avec le modèle OpenCode Console choisi dans Général › modèle vocal, en envoyant l’audio de la narration et les images annotées avec vos traits comme contexte d’image (tous les systèmes). Le modèle doit accepter les images. Les clips Screenshots et les captures du téléphone restent locaux. La désactivation remet Annotate sur son transcripteur local sans effacer votre choix Console ni votre connexion",
    ),
];

pub(super) const PORTUGUESE: &[(&str, &str)] = &[
    ("Sign in", "Entrar"),
    ("Sign out", "Sair"),
    ("Signing in…", "Entrando…"),
    ("Loading models…", "Carregando modelos…"),
    ("Refreshing…", "Atualizando…"),
    ("Signing out…", "Saindo…"),
    ("Signed out", "Desconectado"),
    ("Signed in", "Conectado"),
    (
        "Console device authorization",
        "Autorização do dispositivo Console",
    ),
    (
        "Enter this code in the browser:",
        "Digite este código no navegador:",
    ),
    ("Open verification page", "Abrir página de verificação"),
    (
        "Include clipboard text with each remote dictation",
        "Incluir o texto da área de transferência em cada ditado remoto",
    ),
    ("Clipboard", "Área de transferência"),
    ("Hotwords", "Palavras-chave"),
    (
        "Include canonical Vocabulary hotwords with each remote dictation",
        "Incluir os termos canônicos do vocabulário em cada ditado remoto",
    ),
    (
        "Include a window screenshot with each remote dictation",
        "Incluir uma captura da janela em cada ditado remoto",
    ),
    (
        "X11, Sway 1.12+ or compatible wlroots, and KDE only; GNOME and unknown desktops are unsupported",
        "Somente X11, Sway 1.12+ ou wlroots compatíveis e KDE; GNOME e ambientes desconhecidos não são suportados",
    ),
    (
        "Automatic screenshots are unavailable on Windows",
        "As capturas automáticas não estão disponíveis no Windows",
    ),
    (
        "No compatible Console models are available",
        "Nenhum modelo Console compatível está disponível",
    ),
    ("Provider", "Provedor"),
    ("Choose a model", "Escolher um modelo"),
    ("Variant", "Variante"),
    ("Refresh models", "Atualizar modelos"),
    (
        "Remote dictations finish as one clip; live words and Stop phrase need Local transcription",
        "Os ditados remotos terminam como um único clipe; palavras ao vivo e a frase de parada exigem transcrição local",
    ),
    ("OpenCode Console", "OpenCode Console"),
    (
        "Use OpenCode Console for dictation and annotated screen recordings",
        "Use o OpenCode Console para ditado e gravações de tela anotadas",
    ),
    ("OpenCode Console dictation", "Ditado do OpenCode Console"),
    (
        "Add an OpenCode Console card to the speech model picker to transcribe dictations with a signed-in Console model",
        "Adicionar um cartão do OpenCode Console ao seletor de modelos de fala para transcrever ditados com um modelo Console conectado",
    ),
    (
        "Turn on Labs › OpenCode Console dictation to retry this recording.",
        "Ative Labs › Ditado do OpenCode Console para tentar esta gravação novamente.",
    ),
    (
        "Turn on Labs › OpenCode Console to retry this recording.",
        "Ative Labs › OpenCode Console para tentar esta gravação novamente.",
    ),
    (
        "OpenCode Console annotations",
        "Anotações do OpenCode Console",
    ),
    (
        "Transcribe annotated screen recordings with a signed-in Console model and send your annotated frames with the audio",
        "Transcreva gravações de tela anotadas com um modelo Console conectado e envie os quadros anotados junto com o áudio",
    ),
    (
        "Transcribe full Annotate screen recordings with the OpenCode Console model chosen under General's speech model, sending the narration audio and annotated frames with your ink as image context (every OS). The model must accept images. Screenshots clips and phone captures stay local. Turning it off returns Annotate to its local transcriber without erasing your saved Console choice or sign-in",
        "Transcreva gravações completas de tela do Annotate com o modelo OpenCode Console escolhido em General › modelo de voz, enviando o áudio da narração e os quadros anotados com seus traços como contexto de imagem (todos os sistemas). O modelo precisa aceitar imagens. Os clipes do Screenshots e as capturas do telefone continuam locais. Desativar volta o Annotate ao transcritor local sem apagar a escolha do Console nem o login",
    ),
];

pub(super) const RUSSIAN: &[(&str, &str)] = &[
    ("Sign in", "Войти"),
    ("Sign out", "Выйти"),
    ("Signing in…", "Вход…"),
    ("Loading models…", "Загрузка моделей…"),
    ("Refreshing…", "Обновление…"),
    ("Signing out…", "Выход…"),
    ("Signed out", "Вы вышли"),
    ("Signed in", "Вы вошли"),
    (
        "Console device authorization",
        "Авторизация устройства Console",
    ),
    (
        "Enter this code in the browser:",
        "Введите этот код в браузере:",
    ),
    ("Open verification page", "Открыть страницу проверки"),
    (
        "Include clipboard text with each remote dictation",
        "Добавлять текст буфера обмена в каждую удалённую диктовку",
    ),
    ("Clipboard", "Буфер обмена"),
    ("Hotwords", "Ключевые слова"),
    (
        "Include canonical Vocabulary hotwords with each remote dictation",
        "Добавлять канонические термины словаря в каждую удалённую диктовку",
    ),
    (
        "Include a window screenshot with each remote dictation",
        "Добавлять снимок окна в каждую удалённую диктовку",
    ),
    (
        "X11, Sway 1.12+ or compatible wlroots, and KDE only; GNOME and unknown desktops are unsupported",
        "Только X11, Sway 1.12+ или совместимые wlroots и KDE; GNOME и неизвестные окружения не поддерживаются",
    ),
    (
        "Automatic screenshots are unavailable on Windows",
        "Автоматические снимки экрана недоступны в Windows",
    ),
    (
        "No compatible Console models are available",
        "Нет совместимых моделей Console",
    ),
    ("Provider", "Провайдер"),
    ("Choose a model", "Выберите модель"),
    ("Variant", "Вариант"),
    ("Refresh models", "Обновить модели"),
    (
        "Remote dictations finish as one clip; live words and Stop phrase need Local transcription",
        "Удалённые диктовки завершаются одним клипом; живые слова и стоп-фраза требуют локальной транскрипции",
    ),
    ("OpenCode Console", "OpenCode Console"),
    (
        "Use OpenCode Console for dictation and annotated screen recordings",
        "Используйте OpenCode Console для диктовки и аннотированных записей экрана",
    ),
    ("OpenCode Console dictation", "Диктовка OpenCode Console"),
    (
        "Add an OpenCode Console card to the speech model picker to transcribe dictations with a signed-in Console model",
        "Добавить карточку OpenCode Console в выбор модели речи для транскрипции диктовок авторизованной моделью Console",
    ),
    (
        "Turn on Labs › OpenCode Console dictation to retry this recording.",
        "Включите Labs › Диктовка OpenCode Console, чтобы повторить эту запись.",
    ),
    (
        "Turn on Labs › OpenCode Console to retry this recording.",
        "Включите Labs › OpenCode Console, чтобы повторить эту запись.",
    ),
    ("OpenCode Console annotations", "Аннотации OpenCode Console"),
    (
        "Transcribe annotated screen recordings with a signed-in Console model and send your annotated frames with the audio",
        "Транскрибируйте аннотированные записи экрана авторизованной моделью Console и отправляйте аннотированные кадры вместе с аудио",
    ),
    (
        "Transcribe full Annotate screen recordings with the OpenCode Console model chosen under General's speech model, sending the narration audio and annotated frames with your ink as image context (every OS). The model must accept images. Screenshots clips and phone captures stay local. Turning it off returns Annotate to its local transcriber without erasing your saved Console choice or sign-in",
        "Транскрибируйте полные записи экрана Annotate моделью OpenCode Console, выбранной в General › модель речи, отправляя аудио озвучивания и аннотированные кадры с вашими штрихами как контекст изображения (все ОС). Модель должна принимать изображения. Клипы Screenshots и записи с телефона остаются локальными. Выключение возвращает Annotate к локальному транскриберу, не стирая сохранённый выбор Console или вход",
    ),
];

pub(super) const HUNGARIAN: &[(&str, &str)] = &[
    ("Sign in", "Bejelentkezés"),
    ("Sign out", "Kijelentkezés"),
    ("Signing in…", "Bejelentkezés…"),
    ("Loading models…", "Modellek betöltése…"),
    ("Refreshing…", "Frissítés…"),
    ("Signing out…", "Kijelentkezés…"),
    ("Signed out", "Kijelentkezve"),
    ("Signed in", "Bejelentkezve"),
    (
        "Console device authorization",
        "Console-eszköz engedélyezése",
    ),
    (
        "Enter this code in the browser:",
        "Írja be ezt a kódot a böngészőben:",
    ),
    ("Open verification page", "Ellenőrző oldal megnyitása"),
    (
        "Include clipboard text with each remote dictation",
        "Minden távoli diktáláshoz csatolja a vágólapszöveget",
    ),
    ("Clipboard", "Vágólap"),
    ("Hotwords", "Kulcsszavak"),
    (
        "Include canonical Vocabulary hotwords with each remote dictation",
        "Minden távoli diktáláshoz csatolja a szótár kanonikus kifejezéseit",
    ),
    (
        "Include a window screenshot with each remote dictation",
        "Minden távoli diktáláshoz csatoljon egy ablak-képernyőképet",
    ),
    (
        "X11, Sway 1.12+ or compatible wlroots, and KDE only; GNOME and unknown desktops are unsupported",
        "Csak X11, Sway 1.12+ vagy kompatibilis wlroots és KDE; a GNOME és az ismeretlen asztali környezetek nem támogatottak",
    ),
    (
        "Automatic screenshots are unavailable on Windows",
        "Az automatikus képernyőképek Windowson nem érhetők el",
    ),
    (
        "No compatible Console models are available",
        "Nincs elérhető kompatibilis Console-modell",
    ),
    ("Provider", "Szolgáltató"),
    ("Choose a model", "Válasszon modellt"),
    ("Variant", "Változat"),
    ("Refresh models", "Modellek frissítése"),
    (
        "Remote dictations finish as one clip; live words and Stop phrase need Local transcription",
        "A távoli diktálások egy klipben fejeződnek be; az élő szavak és a leállítási kifejezés helyi átiratot igényelnek",
    ),
    ("OpenCode Console", "OpenCode Console"),
    (
        "Use OpenCode Console for dictation and annotated screen recordings",
        "Használja az OpenCode Console-t diktáláshoz és jelölt képernyőfelvételekhez",
    ),
    ("OpenCode Console dictation", "OpenCode Console diktálás"),
    (
        "Add an OpenCode Console card to the speech model picker to transcribe dictations with a signed-in Console model",
        "Adjon hozzá egy OpenCode Console kártyát a beszédmodell-választóhoz, hogy bejelentkezett Console-modellel írja át a diktálásokat",
    ),
    (
        "Turn on Labs › OpenCode Console dictation to retry this recording.",
        "Kapcsolja be a Labs › OpenCode Console diktálás funkciót a felvétel újrapróbálásához.",
    ),
    (
        "Turn on Labs › OpenCode Console to retry this recording.",
        "Kapcsolja be a Labs › OpenCode Console funkciót a felvétel újrapróbálásához.",
    ),
    ("OpenCode Console annotations", "OpenCode Console jegyzetek"),
    (
        "Transcribe annotated screen recordings with a signed-in Console model and send your annotated frames with the audio",
        "Jelölten felvett képernyők átírása bejelentkezett Console-modellel, a jelölt képek és a hang együttes küldésével",
    ),
    (
        "Transcribe full Annotate screen recordings with the OpenCode Console model chosen under General's speech model, sending the narration audio and annotated frames with your ink as image context (every OS). The model must accept images. Screenshots clips and phone captures stay local. Turning it off returns Annotate to its local transcriber without erasing your saved Console choice or sign-in",
        "A General › beszédmodell alatt választott OpenCode Console-modellel írja át az Annotate teljes képernyőfelvételeit, a narráció hangját és a tollvonásokkal jelölt képeket képkontextusként küldve (minden rendszeren). A modellnek támogatnia kell a képeket. A Screenshots klipek és a telefonfelvételek helyben maradnak. Kikapcsolva az Annotate visszatér a helyi átiratozóhoz anélkül, hogy törölné a mentett Console-választást vagy bejelentkezést",
    ),
];

pub(super) const TURKISH: &[(&str, &str)] = &[
    ("Sign in", "Oturum aç"),
    ("Sign out", "Oturumu kapat"),
    ("Signing in…", "Oturum açılıyor…"),
    ("Loading models…", "Modeller yükleniyor…"),
    ("Refreshing…", "Yenileniyor…"),
    ("Signing out…", "Oturum kapatılıyor…"),
    ("Signed out", "Oturum kapatıldı"),
    ("Signed in", "Oturum açık"),
    (
        "Console device authorization",
        "Console cihaz yetkilendirmesi",
    ),
    (
        "Enter this code in the browser:",
        "Bu kodu tarayıcıya girin:",
    ),
    ("Open verification page", "Doğrulama sayfasını aç"),
    (
        "Include clipboard text with each remote dictation",
        "Her uzak dikteye pano metnini ekle",
    ),
    ("Clipboard", "Pano"),
    ("Hotwords", "Anahtar kelimeler"),
    (
        "Include canonical Vocabulary hotwords with each remote dictation",
        "Her uzak dikteye sözlükteki kurallı terimleri ekle",
    ),
    (
        "Include a window screenshot with each remote dictation",
        "Her uzak dikteye pencere ekran görüntüsü ekle",
    ),
    (
        "X11, Sway 1.12+ or compatible wlroots, and KDE only; GNOME and unknown desktops are unsupported",
        "Yalnızca X11, Sway 1.12+ veya uyumlu wlroots ve KDE; GNOME ve bilinmeyen masaüstleri desteklenmez",
    ),
    (
        "Automatic screenshots are unavailable on Windows",
        "Windows'ta otomatik ekran görüntüleri kullanılamaz",
    ),
    (
        "No compatible Console models are available",
        "Kullanılabilir uyumlu Console modeli yok",
    ),
    ("Provider", "Sağlayıcı"),
    ("Choose a model", "Bir model seç"),
    ("Variant", "Varyant"),
    ("Refresh models", "Modelleri yenile"),
    (
        "Remote dictations finish as one clip; live words and Stop phrase need Local transcription",
        "Uzak dikteler tek klip olarak tamamlanır; canlı kelimeler ve durdurma ifadesi yerel transkripsiyon gerektirir",
    ),
    ("OpenCode Console", "OpenCode Console"),
    (
        "Use OpenCode Console for dictation and annotated screen recordings",
        "Dikte ve not eklenmiş ekran kayıtları için OpenCode Console'u kullanın",
    ),
    ("OpenCode Console dictation", "OpenCode Console diktesi"),
    (
        "Add an OpenCode Console card to the speech model picker to transcribe dictations with a signed-in Console model",
        "Oturum açılmış bir Console modeliyle dikteleri yazıya dökmek için konuşma modeli seçicisine bir OpenCode Console kartı ekleyin",
    ),
    (
        "Turn on Labs › OpenCode Console dictation to retry this recording.",
        "Bu kaydı yeniden denemek için Labs › OpenCode Console diktesi özelliğini açın.",
    ),
    (
        "Turn on Labs › OpenCode Console to retry this recording.",
        "Bu kaydı yeniden denemek için Labs › OpenCode Console özelliğini açın.",
    ),
    ("OpenCode Console annotations", "OpenCode Console notları"),
    (
        "Transcribe annotated screen recordings with a signed-in Console model and send your annotated frames with the audio",
        "Not eklenmiş ekran kayıtlarını oturum açılmış bir Console modeliyle yazıya dökün ve not eklenmiş kareleri sesle birlikte gönderin",
    ),
    (
        "Transcribe full Annotate screen recordings with the OpenCode Console model chosen under General's speech model, sending the narration audio and annotated frames with your ink as image context (every OS). The model must accept images. Screenshots clips and phone captures stay local. Turning it off returns Annotate to its local transcriber without erasing your saved Console choice or sign-in",
        "Annotate tam ekran kayıtlarını General › konuşma modeli altında seçilen OpenCode Console modeliyle yazıya dökün; anlatım sesini ve çizimlerinizin bulunduğu not eklenmiş kareleri görüntü bağlamı olarak gönderin (tüm işletim sistemleri). Model görselleri kabul etmelidir. Screenshots klipleri ve telefon kayıtları yerelde kalır. Kapatıldığında Annotate yerel yazıya dökücüsüne döner; kayıtlı Console seçimi veya oturum silinmez",
    ),
];
