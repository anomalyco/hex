//! Capture intro strings: the first-run setup and the Capture pane's intro
//! card, with their macOS shortcut notices and tray fallback.
//!
//! Not yet reviewed by native speakers, like their neighbouring tables.

/// Columns: Polish, Chinese (Simplified), Japanese, German, Spanish, Ukrainian.
#[rustfmt::skip]
pub(super) const TRANSLATIONS: &[(&str, [&str; 6])] = &[
    ("Capture your screen", ["Przechwyć ekran", "捕获屏幕", "画面をキャプチャ", "Bildschirm erfassen", "Capturar la pantalla", "Захопити екран"]),
    ("Record your screen", ["Nagraj ekran", "录制屏幕", "画面を収録", "Bildschirm aufnehmen", "Grabar la pantalla", "Записати екран"]),
    ("Screenshots and recordings stay local. Your shortcuts already work.", ["Zrzuty ekranu i nagrania zostają lokalnie. Twoje skróty już działają.", "截图和录屏留在本地。你的快捷键已经可用。", "スクリーンショットと画面収録はローカルに保存されます。ショートカットはすでに使えます。", "Bildschirmfotos und Aufnahmen bleiben lokal. Deine Kürzel funktionieren bereits.", "Las capturas y grabaciones se quedan en local. Tus atajos ya funcionan.", "Знімки екрана й записи залишаються локально. Ваші комбінації вже працюють."]),
    ("Recordings stay local and appear in History.", ["Nagrania zostają lokalnie i pojawiają się w Historii.", "录屏留在本地并显示在历史记录中。", "画面収録はローカルに保存され、履歴に表示されます。", "Aufnahmen bleiben lokal und erscheinen im Verlauf.", "Las grabaciones se quedan en local y aparecen en Historial.", "Записи залишаються локально й з’являються в Історії."]),
    ("Screenshots & copy text", ["Zrzuty ekranu i kopiowanie tekstu", "截图与复制文本", "スクリーンショットとテキストのコピー", "Bildschirmfotos & Textkopie", "Capturas y copiar texto", "Знімки екрана й копіювання тексту"]),
    ("Snap an area, window, or text. It copies right away and rests in the corner.", ["Uchwyć obszar, okno lub tekst. Od razu się kopiuje i czeka w rogu.", "捕捉区域、窗口或文本。立即复制并停在角落。", "範囲、ウインドウ、またはテキストを撮影します。すぐにコピーされ、隅に置かれます。", "Bereich, Fenster oder Text aufnehmen. Wird sofort kopiert und wartet in der Ecke.", "Captura un área, ventana o texto. Se copia al instante y espera en la esquina.", "Зніміть область, вікно або текст. Одразу копіюється й чекає в куті."]),
    ("Record your screen with your mic or computer audio. Saved clips open in History.", ["Nagraj ekran z mikrofonem lub dźwiękiem komputera. Zapisane klipy otwierają się w Historii.", "使用麦克风或电脑音频录制屏幕。保存的片段会在历史记录中打开。", "マイクまたはコンピュータのオーディオで画面を収録します。保存したクリップは履歴で開きます。", "Nimm deinen Bildschirm mit Mikrofon oder Computer-Audio auf. Gespeicherte Clips öffnen im Verlauf.", "Graba tu pantalla con el micrófono o el audio del ordenador. Los clips guardados se abren en Historial.", "Записуйте екран із мікрофоном або звуком комп’ютера. Збережені кліпи відкриваються в Історії."]),
    ("Record your screen with your microphone. Saved clips open in History.", ["Nagraj ekran z mikrofonem. Zapisane klipy otwierają się w Historii.", "使用麦克风录制屏幕。保存的片段会在历史记录中打开。", "マイクで画面を収録します。保存したクリップは履歴で開きます。", "Nimm deinen Bildschirm mit deinem Mikrofon auf. Gespeicherte Clips öffnen im Verlauf.", "Graba tu pantalla con el micrófono. Los clips guardados se abren en Historial.", "Записуйте екран із мікрофоном. Збережені кліпи відкриваються в Історії."]),
    ("Toolbar", ["Pasek narzędzi", "工具栏", "ツールバー", "Symbolleiste", "Barra de herramientas", "Панель інструментів"]),
    ("Screen Recording is on", ["Nagrywanie ekranu jest włączone", "屏幕录制已开启", "画面収録はオンです", "Bildschirmaufnahme ist aktiv", "La grabación de pantalla está activada", "Запис екрана увімкнено"]),
    ("You're ready to capture any window.", ["Możesz już przechwycić dowolne okno.", "现在可以捕获任意窗口。", "どのウインドウでもキャプチャできます。", "Du kannst jetzt jedes Fenster aufnehmen.", "Ya puedes capturar cualquier ventana.", "Тепер ви можете захопити будь-яке вікно."]),
    ("macOS takes this first", ["macOS przechwytuje ten skrót jako pierwszy", "macOS 会先捕获此快捷键", "macOS がこのショートカットを先に受け取ります", "macOS fängt dieses Kürzel zuerst ab", "macOS captura este atajo primero", "macOS перехоплює це сполучення першим"]),
    ("Using ⇧⌘3, ⇧⌘4, and ⇧⌘5", ["Używane są ⇧⌘3, ⇧⌘4 i ⇧⌘5", "正在使用 ⇧⌘3、⇧⌘4 和 ⇧⌘5", "⇧⌘3、⇧⌘4、⇧⌘5 を使用中", "Verwendet ⇧⌘3, ⇧⌘4 und ⇧⌘5", "Usando ⇧⌘3, ⇧⌘4 y ⇧⌘5", "Використовуються ⇧⌘3, ⇧⌘4 і ⇧⌘5"]),
    ("Use ⇧⌘3–5 instead…", ["Użyj zamiast tego ⇧⌘3–5…", "改用 ⇧⌘3–5…", "代わりに ⇧⌘3–5 を使う…", "Stattdessen ⇧⌘3–5 nutzen…", "Usar ⇧⌘3–5 en su lugar…", "Натомість використовувати ⇧⌘3–5…"]),
    ("Saves to {} and History. Nothing uploads.", ["Zapisuje w {} i w Historii. Nic nie jest przesyłane.", "保存到 {} 和历史记录。不会上传任何内容。", "{} と履歴に保存されます。何もアップロードされません。", "Speichert in {} und im Verlauf. Nichts wird hochgeladen.", "Se guarda en {} y en Historial. No se sube nada.", "Зберігає в {} та в Історії. Нічого не надсилається."]),
    ("Show intro", ["Pokaż wprowadzenie", "显示介绍", "イントロを表示", "Einführung zeigen", "Mostrar introducción", "Показати вступ"]),
    ("Start capturing", ["Rozpocznij przechwytywanie", "开始捕获", "キャプチャを開始", "Erfassung starten", "Empezar a capturar", "Почати захоплення"]),
    ("Your desktop has no shortcuts portal. Start from the system tray, or bind Record screen in its keyboard settings.", ["Twój pulpit nie ma portalu skrótów. Uruchom z zasobnika systemowego lub przypisz „Nagraj ekran” w jego ustawieniach klawiatury.", "你的桌面没有快捷键门户。请从系统托盘启动，或在其键盘设置中绑定“录制屏幕”。", "デスクトップにショートカットポータルがありません。システムトレイから開始するか、キーボード設定で「画面を収録」を割り当ててください。", "Dein Desktop hat kein Tastenkürzel-Portal. Starte über den Infobereich oder weise „Bildschirm aufnehmen“ in den Tastatureinstellungen zu.", "Tu escritorio no tiene portal de atajos. Inicia desde la bandeja del sistema o asigna «Grabar pantalla» en sus ajustes de teclado.", "У вашій системі немає порталу комбінацій клавіш. Запустіть із системного лотка або призначте «Записати екран» у налаштуваннях клавіатури."]),
];

/// French, for the strings above.
#[rustfmt::skip]
pub(super) const FRENCH: &[(&str, &str)] = &[
    ("Capture your screen", "Capturer votre écran"),
    ("Record your screen", "Enregistrer votre écran"),
    ("Screenshots and recordings stay local. Your shortcuts already work.", "Les captures et les enregistrements restent en local. Vos raccourcis fonctionnent déjà."),
    ("Recordings stay local and appear in History.", "Les enregistrements restent en local et apparaissent dans l’historique."),
    ("Screenshots & copy text", "Captures et copie de texte"),
    ("Snap an area, window, or text. It copies right away and rests in the corner.", "Capturez une zone, une fenêtre ou du texte. Copié immédiatement et prêt dans le coin."),
    ("Record your screen with your mic or computer audio. Saved clips open in History.", "Enregistrez votre écran avec le micro ou le son de l’ordinateur. Les clips enregistrés s’ouvrent dans l’historique."),
    ("Record your screen with your microphone. Saved clips open in History.", "Enregistrez votre écran avec votre micro. Les clips enregistrés s’ouvrent dans l’historique."),
    ("Toolbar", "Barre d’outils"),
    ("Screen Recording is on", "L’enregistrement de l’écran est activé"),
    ("You're ready to capture any window.", "Vous pouvez capturer n’importe quelle fenêtre."),
    ("macOS takes this first", "macOS intercepte d’abord ce raccourci"),
    ("Using ⇧⌘3, ⇧⌘4, and ⇧⌘5", "Utilise ⇧⌘3, ⇧⌘4 et ⇧⌘5"),
    ("Use ⇧⌘3–5 instead…", "Utiliser plutôt ⇧⌘3–5…"),
    ("Saves to {} and History. Nothing uploads.", "Enregistre dans {} et dans l’historique. Rien n’est envoyé."),
    ("Show intro", "Afficher l’introduction"),
    ("Start capturing", "Commencer à capturer"),
    ("Your desktop has no shortcuts portal. Start from the system tray, or bind Record screen in its keyboard settings.", "Votre bureau n’a pas de portail de raccourcis. Lancez depuis la zone de notification ou associez « Enregistrer l’écran » dans ses réglages clavier."),
];

/// Brazilian Portuguese, for the strings above.
#[rustfmt::skip]
pub(super) const PORTUGUESE: &[(&str, &str)] = &[
    ("Capture your screen", "Capturar a tela"),
    ("Record your screen", "Gravar a tela"),
    ("Screenshots and recordings stay local. Your shortcuts already work.", "Capturas e gravações ficam locais. Seus atalhos já funcionam."),
    ("Recordings stay local and appear in History.", "Gravações ficam locais e aparecem no histórico."),
    ("Screenshots & copy text", "Capturas de tela e copiar texto"),
    ("Snap an area, window, or text. It copies right away and rests in the corner.", "Capture uma área, janela ou texto. É copiado na hora e fica no canto."),
    ("Record your screen with your mic or computer audio. Saved clips open in History.", "Grave a tela com o microfone ou o áudio do computador. Os clipes salvos abrem no histórico."),
    ("Record your screen with your microphone. Saved clips open in History.", "Grave a tela com o microfone. Os clipes salvos abrem no histórico."),
    ("Toolbar", "Barra de ferramentas"),
    ("Screen Recording is on", "A gravação de tela está ativada"),
    ("You're ready to capture any window.", "Você já pode capturar qualquer janela."),
    ("macOS takes this first", "O macOS captura este atalho primeiro"),
    ("Using ⇧⌘3, ⇧⌘4, and ⇧⌘5", "Usando ⇧⌘3, ⇧⌘4 e ⇧⌘5"),
    ("Use ⇧⌘3–5 instead…", "Usar ⇧⌘3–5 em vez disso…"),
    ("Saves to {} and History. Nothing uploads.", "Salva em {} e no histórico. Nada é enviado."),
    ("Show intro", "Mostrar introdução"),
    ("Start capturing", "Começar a capturar"),
    ("Your desktop has no shortcuts portal. Start from the system tray, or bind Record screen in its keyboard settings.", "Seu ambiente de trabalho não tem portal de atalhos. Inicie pela bandeja do sistema ou associe «Gravar tela» nas configurações de teclado."),
];

/// Russian, for the strings above.
#[rustfmt::skip]
pub(super) const RUSSIAN: &[(&str, &str)] = &[
    ("Capture your screen", "Захватить экран"),
    ("Record your screen", "Записать экран"),
    ("Screenshots and recordings stay local. Your shortcuts already work.", "Снимки экрана и записи остаются локально. Ваши сочетания уже работают."),
    ("Recordings stay local and appear in History.", "Записи остаются локально и появляются в Истории."),
    ("Screenshots & copy text", "Снимки экрана и копирование текста"),
    ("Snap an area, window, or text. It copies right away and rests in the corner.", "Снимите область, окно или текст. Сразу копируется и ждёт в углу."),
    ("Record your screen with your mic or computer audio. Saved clips open in History.", "Записывайте экран с микрофоном или звуком компьютера. Сохранённые клипы открываются в Истории."),
    ("Record your screen with your microphone. Saved clips open in History.", "Записывайте экран с микрофоном. Сохранённые клипы открываются в Истории."),
    ("Toolbar", "Панель инструментов"),
    ("Screen Recording is on", "Запись экрана включена"),
    ("You're ready to capture any window.", "Теперь можно захватить любое окно."),
    ("macOS takes this first", "macOS перехватывает это сочетание первым"),
    ("Using ⇧⌘3, ⇧⌘4, and ⇧⌘5", "Используются ⇧⌘3, ⇧⌘4 и ⇧⌘5"),
    ("Use ⇧⌘3–5 instead…", "Вместо этого использовать ⇧⌘3–5…"),
    ("Saves to {} and History. Nothing uploads.", "Сохраняет в {} и в Истории. Ничего не отправляется."),
    ("Show intro", "Показать введение"),
    ("Start capturing", "Начать захват"),
    ("Your desktop has no shortcuts portal. Start from the system tray, or bind Record screen in its keyboard settings.", "В вашем окружении рабочего стола нет портала сочетаний клавиш. Запустите из системного трея или назначьте «Записать экран» в настройках клавиатуры."),
];

/// Hungarian, for the strings above.
#[rustfmt::skip]
pub(super) const HUNGARIAN: &[(&str, &str)] = &[
    ("Capture your screen", "Képernyő rögzítése"),
    ("Record your screen", "Képernyő felvétele"),
    ("Screenshots and recordings stay local. Your shortcuts already work.", "A képernyőképek és felvételek helyben maradnak. A billentyűparancsai már működnek."),
    ("Recordings stay local and appear in History.", "A felvételek helyben maradnak, és az Előzményekben jelennek meg."),
    ("Screenshots & copy text", "Képernyőképek és szöveg másolása"),
    ("Snap an area, window, or text. It copies right away and rests in the corner.", "Rögzítsen egy területet, ablakot vagy szöveget. Azonnal a vágólapra kerül, és a sarokban vár."),
    ("Record your screen with your mic or computer audio. Saved clips open in History.", "Képernyő rögzítése mikrofonnal vagy a számítógép hangjával. A mentett klipek az Előzményekben nyílnak meg."),
    ("Record your screen with your microphone. Saved clips open in History.", "Képernyő rögzítése a mikrofonjával. A mentett klipek az Előzményekben nyílnak meg."),
    ("Toolbar", "Eszköztár"),
    ("Screen Recording is on", "A képernyőfelvétel be van kapcsolva"),
    ("You're ready to capture any window.", "Most már bármelyik ablakot rögzítheti."),
    ("macOS takes this first", "A macOS előbb kapja el ezt a billentyűparancsot"),
    ("Using ⇧⌘3, ⇧⌘4, and ⇧⌘5", "⇧⌘3, ⇧⌘4 és ⇧⌘5 használatban"),
    ("Use ⇧⌘3–5 instead…", "Helyette ⇧⌘3–5 használata…"),
    ("Saves to {} and History. Nothing uploads.", "A {} mappába és az Előzményekbe menti. Semmi sem kerül feltöltésre."),
    ("Show intro", "Bevezető megjelenítése"),
    ("Start capturing", "Rögzítés indítása"),
    ("Your desktop has no shortcuts portal. Start from the system tray, or bind Record screen in its keyboard settings.", "Az asztali környezetnek nincs billentyűparancs-portálja. Indítsa a rendszertálcáról, vagy rendelje hozzá a „Képernyő felvétele” parancsot a billentyűzetbeállításaiban."),
];

/// Turkish, for the strings above.
#[rustfmt::skip]
pub(super) const TURKISH: &[(&str, &str)] = &[
    ("Capture your screen", "Ekranınızı yakalayın"),
    ("Record your screen", "Ekranınızı kaydedin"),
    ("Screenshots and recordings stay local. Your shortcuts already work.", "Ekran görüntüleri ve kayıtlar yerelde kalır. Kısayollarınız zaten çalışıyor."),
    ("Recordings stay local and appear in History.", "Kayıtlar yerelde kalır ve Geçmiş'te görünür."),
    ("Screenshots & copy text", "Ekran görüntüleri ve metin kopyalama"),
    ("Snap an area, window, or text. It copies right away and rests in the corner.", "Bir alan, pencere veya metin yakalayın. Hemen kopyalanır ve köşede bekler."),
    ("Record your screen with your mic or computer audio. Saved clips open in History.", "Ekranınızı mikrofonla veya bilgisayar sesiyle kaydedin. Kaydedilen klipler Geçmiş'te açılır."),
    ("Record your screen with your microphone. Saved clips open in History.", "Ekranınızı mikrofonunuzla kaydedin. Kaydedilen klipler Geçmiş'te açılır."),
    ("Toolbar", "Araç çubuğu"),
    ("Screen Recording is on", "Ekran Kaydı açık"),
    ("You're ready to capture any window.", "Artık herhangi bir pencereyi yakalayabilirsiniz."),
    ("macOS takes this first", "Bu kısayolu önce macOS yakalar"),
    ("Using ⇧⌘3, ⇧⌘4, and ⇧⌘5", "⇧⌘3, ⇧⌘4 ve ⇧⌘5 kullanılıyor"),
    ("Use ⇧⌘3–5 instead…", "Bunun yerine ⇧⌘3–5 kullan…"),
    ("Saves to {} and History. Nothing uploads.", "{} ve Geçmiş'e kaydeder. Hiçbir şey yüklenmez."),
    ("Show intro", "Tanıtımı göster"),
    ("Start capturing", "Yakalamaya başla"),
    ("Your desktop has no shortcuts portal. Start from the system tray, or bind Record screen in its keyboard settings.", "Masaüstünüzde kısayol portalı yok. Sistem tepsisinden başlatın veya klavye ayarlarında “Ekranı kaydet” komutunu atayın."),
];

/// Italian, for the strings above.
#[rustfmt::skip]
pub(super) const ITALIAN: &[(&str, &str)] = &[
    ("Capture your screen", "Acquisisci lo schermo"),
    ("Record your screen", "Registra lo schermo"),
    ("Screenshots and recordings stay local. Your shortcuts already work.", "Screenshot e registrazioni restano in locale. Le tue scorciatoie funzionano già."),
    ("Recordings stay local and appear in History.", "Le registrazioni restano in locale e compaiono in Cronologia."),
    ("Screenshots & copy text", "Screenshot e copia testo"),
    ("Snap an area, window, or text. It copies right away and rests in the corner.", "Acquisisci un'area, una finestra o testo. Viene copiato subito e attende nell'angolo."),
    ("Record your screen with your mic or computer audio. Saved clips open in History.", "Registra lo schermo con il microfono o l'audio del computer. Le clip salvate si aprono in Cronologia."),
    ("Record your screen with your microphone. Saved clips open in History.", "Registra lo schermo con il microfono. Le clip salvate si aprono in Cronologia."),
    ("Toolbar", "Barra degli strumenti"),
    ("Screen Recording is on", "La registrazione schermo è attiva"),
    ("You're ready to capture any window.", "Ora puoi acquisire qualsiasi finestra."),
    ("macOS takes this first", "macOS intercetta prima questa scorciatoia"),
    ("Using ⇧⌘3, ⇧⌘4, and ⇧⌘5", "Usa ⇧⌘3, ⇧⌘4 e ⇧⌘5"),
    ("Use ⇧⌘3–5 instead…", "Usa invece ⇧⌘3–5…"),
    ("Saves to {} and History. Nothing uploads.", "Salva in {} e in Cronologia. Niente viene caricato."),
    ("Show intro", "Mostra introduzione"),
    ("Start capturing", "Inizia ad acquisire"),
    ("Your desktop has no shortcuts portal. Start from the system tray, or bind Record screen in its keyboard settings.", "Il desktop non ha un portale per le scorciatoie. Avvia dal vassoio di sistema o associa «Registra schermo» nelle sue impostazioni della tastiera."),
];

/// Dutch, for the strings above.
#[rustfmt::skip]
pub(super) const DUTCH: &[(&str, &str)] = &[
    ("Capture your screen", "Scherm vastleggen"),
    ("Record your screen", "Scherm opnemen"),
    ("Screenshots and recordings stay local. Your shortcuts already work.", "Schermafbeeldingen en opnamen blijven lokaal. Je sneltoetsen werken al."),
    ("Recordings stay local and appear in History.", "Opnamen blijven lokaal en verschijnen in Geschiedenis."),
    ("Screenshots & copy text", "Schermafbeeldingen en tekst kopiëren"),
    ("Snap an area, window, or text. It copies right away and rests in the corner.", "Leg een gebied, venster of tekst vast. Direct gekopieerd en klaar in de hoek."),
    ("Record your screen with your mic or computer audio. Saved clips open in History.", "Neem je scherm op met je microfoon of computergeluid. Opgeslagen clips openen in Geschiedenis."),
    ("Record your screen with your microphone. Saved clips open in History.", "Neem je scherm op met je microfoon. Opgeslagen clips openen in Geschiedenis."),
    ("Toolbar", "Knoppenbalk"),
    ("Screen Recording is on", "Schermopname staat aan"),
    ("You're ready to capture any window.", "Je kunt nu elk venster vastleggen."),
    ("macOS takes this first", "macOS onderschept dit eerst"),
    ("Using ⇧⌘3, ⇧⌘4, and ⇧⌘5", "Gebruikt ⇧⌘3, ⇧⌘4 en ⇧⌘5"),
    ("Use ⇧⌘3–5 instead…", "Gebruik ⇧⌘3–5 in plaats hiervan…"),
    ("Saves to {} and History. Nothing uploads.", "Slaat op in {} en Geschiedenis. Niets wordt geüpload."),
    ("Show intro", "Intro tonen"),
    ("Start capturing", "Beginnen met vastleggen"),
    ("Your desktop has no shortcuts portal. Start from the system tray, or bind Record screen in its keyboard settings.", "Je bureaublad heeft geen sneltoetsenportal. Start vanuit het systeemvak of koppel “Neem scherm op” in de toetsenbordinstellingen."),
];
