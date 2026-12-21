//! Unified Capture settings strings: the sections, fold headings, output
//! choices, and the shortcut leads for Capture, Screenshots, Screen
//! recording, After capture, and Annotate.
//!
//! Not yet reviewed by native speakers, like their neighbouring tables.

/// Columns: Polish, Chinese (Simplified), Japanese, German, Spanish, Ukrainian.
#[rustfmt::skip]
pub(super) const TRANSLATIONS: &[(&str, [&str; 6])] = &[
    ("Direct shortcuts & macOS replacement", ["Bezpośrednie skróty i zastąpienie skrótów macOS", "直接快捷键与替换 macOS 快捷键", "直接ショートカットと macOS の置き換え", "Direkte Kürzel und Ersatz der macOS-Kürzel", "Atajos directos y sustitución de los de macOS", "Прямі комбінації та заміна комбінацій macOS"]),
    ("Picker & window framing", ["Selektor i obramowanie okien", "捕获选择器与窗口边框", "ピッカーとウインドウの枠", "Auswahlfenster und Fensterrahmen", "Selector y marco de ventanas", "Засіб вибору та обрамлення вікон"]),
    ("Action", ["Działanie", "操作", "アクション", "Aktion", "Acción", "Дія"]),
    ("Review", ["Przejrzyj", "查看", "確認", "Prüfen", "Revisar", "Переглянути"]),
    ("Deliver & keep", ["Dostarcz i zachowaj", "交付并保留", "届けて保存", "Ausliefern und behalten", "Entregar y conservar", "Доставити й зберегти"]),
    ("Scale", ["Skala", "缩放", "スケール", "Skalierung", "Escala", "Масштаб"]),
    ("Show quick-access card", ["Pokazuj kartę szybkiego dostępu", "显示快速访问卡片", "クイックアクセスのカードを表示", "Karte für Schnellzugriff anzeigen", "Mostrar tarjeta de acceso rápido", "Показувати картку швидкого доступу"]),
    ("Open Markup", ["Otwórz Adnotację", "打开标记", "マークアップを開く", "Markieren öffnen", "Abrir Marcar", "Відкрити розмітку"]),
    ("Pin to the screen", ["Przypnij do ekranu", "固定到屏幕", "画面にピン留め", "An den Bildschirm anheften", "Fijar en la pantalla", "Закріпити на екрані"]),
    ("Add to History", ["Dodaj do Historii", "添加到历史记录", "履歴に追加", "Zum Verlauf hinzufügen", "Añadir al historial", "Додати до історії"]),
    ("Files, cards & overlays", ["Pliki, karty i nakładki", "文件、卡片与叠加层", "ファイル、カード、オーバーレイ", "Dateien, Karten und Overlays", "Archivos, tarjetas y superposiciones", "Файли, картки та накладання"]),
    ("Record now", ["Nagraj teraz", "立即录制", "今すぐ録画", "Jetzt aufnehmen", "Grabar ahora", "Записати зараз"]),
    ("3 steps", ["3 kroki", "3 个步骤", "3 ステップ", "3 Schritte", "3 pasos", "3 кроки"]),
    ("Open Capture settings", ["Otwórz ustawienia przechwytywania", "打开捕获设置", "キャプチャ設定を開く", "Aufnahme-Einstellungen öffnen", "Abrir ajustes de captura", "Відкрити налаштування захоплення"]),
    ("Quarter the pixels on Retina displays", ["Zmniejsz liczbę pikseli na ekranach Retina czterokrotnie", "将 Retina 显示屏的像素减少到四分之一", "Retina ディスプレイの画素を 4 分の 1 にする", "Die Pixelzahl auf Retina-Displays auf ein Viertel reduzieren", "Reduce a una cuarta parte los píxeles en pantallas Retina", "Зменшити кількість пікселів на дисплеях Retina учетверо"]),
    ("Auto-close quick access cards", ["Automatycznie zamykaj karty szybkiego dostępu", "自动关闭快速访问卡片", "クイックアクセスのカードを自動で閉じる", "Karten für Schnellzugriff automatisch schließen", "Cerrar automáticamente las tarjetas de acceso rápido", "Автоматично закривати картки швидкого доступу"]),
];

/// French, for the strings above.
#[rustfmt::skip]
pub(super) const FRENCH: &[(&str, &str)] = &[
    ("Direct shortcuts & macOS replacement", "Raccourcis directs et remplacement de ceux de macOS"),
    ("Picker & window framing", "Sélecteur et cadre des fenêtres"),
    ("Action", "Action"),
    ("Review", "Vérifier"),
    ("Deliver & keep", "Livrer et conserver"),
    ("Scale", "Échelle"),
    ("Show quick-access card", "Afficher la vignette d’accès rapide"),
    ("Open Markup", "Ouvrir Marquer"),
    ("Pin to the screen", "Épingler à l’écran"),
    ("Add to History", "Ajouter à l’historique"),
    ("Files, cards & overlays", "Fichiers, vignettes et incrustations"),
    ("Record now", "Enregistrer maintenant"),
    ("3 steps", "3 étapes"),
    ("Open Capture settings", "Ouvrir les réglages de capture"),
    ("Quarter the pixels on Retina displays", "Diviser par quatre le nombre de pixels sur les écrans Retina"),
    ("Auto-close quick access cards", "Fermer automatiquement les vignettes d’accès rapide"),
];

/// Brazilian Portuguese, for the strings above.
#[rustfmt::skip]
pub(super) const PORTUGUESE: &[(&str, &str)] = &[
    ("Direct shortcuts & macOS replacement", "Atalhos diretos e substituição dos do macOS"),
    ("Picker & window framing", "Seletor e moldura de janelas"),
    ("Action", "Ação"),
    ("Review", "Revisar"),
    ("Deliver & keep", "Entregar e manter"),
    ("Scale", "Escala"),
    ("Show quick-access card", "Mostrar cartão de acesso rápido"),
    ("Open Markup", "Abrir Marcar"),
    ("Pin to the screen", "Fixar na tela"),
    ("Add to History", "Adicionar ao histórico"),
    ("Files, cards & overlays", "Arquivos, cartões e sobreposições"),
    ("Record now", "Gravar agora"),
    ("3 steps", "3 etapas"),
    ("Open Capture settings", "Abrir ajustes de captura"),
    ("Quarter the pixels on Retina displays", "Reduzir para um quarto os pixels em telas Retina"),
    ("Auto-close quick access cards", "Fechar cartões de acesso rápido automaticamente"),
];

/// Russian, for the strings above.
#[rustfmt::skip]
pub(super) const RUSSIAN: &[(&str, &str)] = &[
    ("Direct shortcuts & macOS replacement", "Прямые сочетания и замена сочетаний macOS"),
    ("Picker & window framing", "Средство выбора и рамка окон"),
    ("Action", "Действие"),
    ("Review", "Просмотреть"),
    ("Deliver & keep", "Доставить и сохранить"),
    ("Scale", "Масштаб"),
    ("Show quick-access card", "Показывать карточку быстрого доступа"),
    ("Open Markup", "Открыть разметку"),
    ("Pin to the screen", "Закрепить на экране"),
    ("Add to History", "Добавить в историю"),
    ("Files, cards & overlays", "Файлы, карточки и наложения"),
    ("Record now", "Записать сейчас"),
    ("3 steps", "3 шага"),
    ("Open Capture settings", "Открыть настройки захвата"),
    ("Quarter the pixels on Retina displays", "Уменьшить число пикселей на дисплеях Retina в четыре раза"),
    ("Auto-close quick access cards", "Автоматически закрывать карточки быстрого доступа"),
];

/// Hungarian, for the strings above.
#[rustfmt::skip]
pub(super) const HUNGARIAN: &[(&str, &str)] = &[
    ("Direct shortcuts & macOS replacement", "Közvetlen gyorsbillentyűk és a macOS gyorsbillentyűk lecserélése"),
    ("Picker & window framing", "Választó és ablakkeretezés"),
    ("Action", "Művelet"),
    ("Review", "Áttekintés"),
    ("Deliver & keep", "Kézbesítés és megőrzés"),
    ("Scale", "Méretarány"),
    ("Show quick-access card", "Gyorshozzáférési kártya megjelenítése"),
    ("Open Markup", "Jelölés megnyitása"),
    ("Pin to the screen", "Rögzítés a képernyőn"),
    ("Add to History", "Hozzáadás az előzményekhez"),
    ("Files, cards & overlays", "Fájlok, kártyák és átfedések"),
    ("Record now", "Felvétel most"),
    ("3 steps", "3 lépés"),
    ("Open Capture settings", "Rögzítési beállítások megnyitása"),
    ("Quarter the pixels on Retina displays", "A Retina kijelzők pixeleit negyedére csökkenti"),
    ("Auto-close quick access cards", "Gyorshozzáférési kártyák automatikus bezárása"),
];

/// Turkish, for the strings above.
#[rustfmt::skip]
pub(super) const TURKISH: &[(&str, &str)] = &[
    ("Direct shortcuts & macOS replacement", "Doğrudan kısayollar ve macOS kısayollarının değiştirilmesi"),
    ("Picker & window framing", "Seçici ve pencere çerçeveleme"),
    ("Action", "Eylem"),
    ("Review", "Gözden geçir"),
    ("Deliver & keep", "Teslim et ve sakla"),
    ("Scale", "Ölçek"),
    ("Show quick-access card", "Hızlı erişim kartını göster"),
    ("Open Markup", "İşaretlemeyi aç"),
    ("Pin to the screen", "Ekrana sabitle"),
    ("Add to History", "Geçmişe ekle"),
    ("Files, cards & overlays", "Dosyalar, kartlar ve katmanlar"),
    ("Record now", "Şimdi kaydet"),
    ("3 steps", "3 adım"),
    ("Open Capture settings", "Yakalama ayarlarını aç"),
    ("Quarter the pixels on Retina displays", "Retina ekranlardaki pikselleri dörtte bire indirir"),
    ("Auto-close quick access cards", "Hızlı erişim kartlarını otomatik kapat"),
];
