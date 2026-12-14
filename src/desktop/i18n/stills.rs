//! Screenshots' still-image settings: the PNG/JPEG output, the timer and
//! screen freeze, and how window shots are framed. Kept out of
//! [`super::screenshots`] so that module stays under the source cap.

/// Columns: Polish, Chinese (Simplified), Japanese, German, Spanish, Ukrainian.
#[rustfmt::skip]
pub(super) const TRANSLATIONS: &[(&str, [&str; 6])] = &[
    ("Reading text…", ["Odczytywanie tekstu…", "正在识别文本…", "テキストを認識中…", "Text wird erkannt…", "Reconociendo texto…", "Розпізнавання тексту…"]),
    ("Copy text", ["Kopiuj tekst", "复制文本", "テキストをコピー", "Text kopieren", "Copiar texto", "Копіювати текст"]),
    ("Select an area to copy its text", ["Zaznacz obszar, aby skopiować tekst", "选择区域以复制文本", "範囲を選択してテキストをコピー", "Bereich auswählen und Text kopieren", "Selecciona un área para copiar el texto", "Виділіть область, щоб скопіювати текст"]),
    ("Open Screenshots settings", ["Otwórz ustawienia zrzutów ekranu", "打开截图设置", "スクリーンショット設定を開く", "Einstellungen für Bildschirmfotos öffnen", "Abrir ajustes de capturas de pantalla", "Відкрити налаштування знімків екрана"]),
    ("After capture", ["Po zrzucie", "截图后", "撮影後", "Nach der Aufnahme", "Después de capturar", "Після знімка"]),
    ("Copy only", ["Tylko kopiuj", "仅复制", "コピーのみ", "Nur kopieren", "Solo copiar", "Лише копіювати"]),
    ("No file, History, or card", ["Bez pliku, Historii i karty", "不保存文件、不添加历史记录，也不显示卡片", "ファイル、履歴、カードは残りません", "Keine Datei, kein Verlauf, keine Karte", "Sin archivo, historial ni tarjeta", "Без файлу, історії та картки"]),
    ("No text found", ["Nie znaleziono tekstu", "未找到文本", "テキストが見つかりません", "Kein Text gefunden", "No se encontró texto", "Текст не знайдено"]),
    ("Image", ["Obraz", "图像", "画像", "Bild", "Imagen", "Зображення"]),
    ("Window screenshots", ["Zrzuty okien", "窗口截图", "ウインドウのスクリーンショット", "Fensteraufnahmen", "Capturas de ventanas", "Знімки вікон"]),
    ("Format", ["Format", "格式", "フォーマット", "Format", "Formato", "Формат"]),
    ("Timer", ["Licznik", "计时器", "タイマー", "Timer", "Temporizador", "Таймер"]),
    ("Timer delay", ["Opóźnienie licznika", "计时器延迟", "タイマーの遅延", "Timer-Verzögerung", "Retardo del temporizador", "Затримка таймера"]),
    ("Freeze screen", ["Zatrzymaj ekran", "冻结屏幕", "画面を固定", "Bildschirm einfrieren", "Congelar pantalla", "Заморозити екран"]),
    ("Optional in the capture picker; Off hides the button", ["Opcjonalne w selektorze przechwytywania; Wył. ukrywa przycisk", "在捕获选择器中可选；选择“关”会隐藏按钮", "キャプチャピッカーでは任意です。オフにするとボタンが隠れます", "Im Aufnahme-Auswahlfenster optional; Aus blendet die Schaltfläche aus", "Opcional en el selector de captura; la opción No oculta el botón", "Необов’язково в засобі вибору захоплення; Вимк. приховує кнопку"]),
    ("JPEG files fill transparent areas with white", ["Pliki JPEG wypełniają przezroczyste obszary bielą", "JPEG 文件将透明区域填充为白色", "JPEG ファイルでは透明部分が白で塗りつぶされます", "JPEG-Dateien füllen transparente Bereiche weiß", "Los archivos JPEG rellenan las áreas transparentes de blanco", "Файли JPEG заповнюють прозорі області білим"]),
    ("Background", ["Tło", "背景", "背景", "Hintergrund", "Fondo", "Фон"]),
    ("Wallpaper", ["Tapeta", "墙纸", "壁紙", "Hintergrundbild", "Fondo de pantalla", "Шпалери"]),
    ("Transparent", ["Przezroczyste", "透明", "透明", "Transparent", "Transparente", "Прозоре"]),
    ("Padding", ["Odstęp", "边距", "余白", "Rand", "Margen", "Відступ"]),
    ("Space around the window", ["Miejsce wokół okna", "窗口周围的空白", "ウインドウの周りの余白", "Platz um das Fenster", "Espacio alrededor de la ventana", "Місце навколо вікна"]),
    ("Window shadow", ["Cień okna", "窗口阴影", "ウインドウの影", "Fensterschatten", "Sombra de la ventana", "Тінь вікна"]),
];

/// French, for the strings above.
#[rustfmt::skip]
pub(super) const FRENCH: &[(&str, &str)] = &[
    ("Reading text…", "Reconnaissance du texte…"),
    ("Copy text", "Copier le texte"),
    ("Select an area to copy its text", "Sélectionnez une zone pour copier son texte"),
    ("Open Screenshots settings", "Ouvrir les réglages des captures d’écran"),
    ("After capture", "Après la capture"),
    ("Copy only", "Copier seulement"),
    ("No file, History, or card", "Aucun fichier, historique ni vignette"),
    ("No text found", "Aucun texte trouvé"),
    ("Image", "Image"),
    ("Window screenshots", "Captures de fenêtres"),
    ("Format", "Format"),
    ("Timer", "Minuteur"),
    ("Timer delay", "Délai du minuteur"),
    ("Freeze screen", "Figer l’écran"),
    ("Optional in the capture picker; Off hides the button", "Facultatif dans le sélecteur de capture ; Désactivé masque le bouton"),
    ("JPEG files fill transparent areas with white", "Les fichiers JPEG remplissent les zones transparentes en blanc"),
    ("Background", "Arrière-plan"),
    ("Wallpaper", "Fond d’écran"),
    ("Transparent", "Transparent"),
    ("Padding", "Marge"),
    ("Space around the window", "Espace autour de la fenêtre"),
    ("Window shadow", "Ombre de la fenêtre"),
];

/// Brazilian Portuguese, for the strings above.
#[rustfmt::skip]
pub(super) const PORTUGUESE: &[(&str, &str)] = &[
    ("Reading text…", "Reconhecendo texto…"),
    ("Copy text", "Copiar texto"),
    ("Select an area to copy its text", "Selecione uma área para copiar o texto"),
    ("Open Screenshots settings", "Abrir ajustes de capturas de tela"),
    ("After capture", "Após a captura"),
    ("Copy only", "Apenas copiar"),
    ("No file, History, or card", "Sem arquivo, histórico ou cartão"),
    ("No text found", "Nenhum texto encontrado"),
    ("Image", "Imagem"),
    ("Window screenshots", "Capturas de janelas"),
    ("Format", "Formato"),
    ("Timer", "Temporizador"),
    ("Timer delay", "Atraso do temporizador"),
    ("Freeze screen", "Congelar tela"),
    ("Optional in the capture picker; Off hides the button", "Opcional no seletor de captura; Desligado oculta o botão"),
    ("JPEG files fill transparent areas with white", "Arquivos JPEG preenchem áreas transparentes com branco"),
    ("Background", "Fundo"),
    ("Wallpaper", "Papel de parede"),
    ("Transparent", "Transparente"),
    ("Padding", "Margem"),
    ("Space around the window", "Espaço ao redor da janela"),
    ("Window shadow", "Sombra da janela"),
];

/// Russian, for the strings above.
#[rustfmt::skip]
pub(super) const RUSSIAN: &[(&str, &str)] = &[
    ("Reading text…", "Распознавание текста…"),
    ("Copy text", "Скопировать текст"),
    ("Select an area to copy its text", "Выделите область, чтобы скопировать текст"),
    ("Open Screenshots settings", "Открыть настройки снимков экрана"),
    ("After capture", "После снимка"),
    ("Copy only", "Только копировать"),
    ("No file, History, or card", "Без файла, истории и карточки"),
    ("No text found", "Текст не найден"),
    ("Image", "Изображение"),
    ("Window screenshots", "Снимки окон"),
    ("Format", "Формат"),
    ("Timer", "Таймер"),
    ("Timer delay", "Задержка таймера"),
    ("Freeze screen", "Заморозить экран"),
    ("Optional in the capture picker; Off hides the button", "Необязательно в средстве выбора захвата; Выкл. скрывает кнопку"),
    ("JPEG files fill transparent areas with white", "Файлы JPEG заполняют прозрачные области белым"),
    ("Background", "Фон"),
    ("Wallpaper", "Обои"),
    ("Transparent", "Прозрачный"),
    ("Padding", "Отступ"),
    ("Space around the window", "Пространство вокруг окна"),
    ("Window shadow", "Тень окна"),
];

/// Hungarian, for the strings above.
#[rustfmt::skip]
pub(super) const HUNGARIAN: &[(&str, &str)] = &[
    ("Reading text…", "Szövegfelismerés…"),
    ("Copy text", "Szöveg másolása"),
    ("Select an area to copy its text", "Jelöljön ki egy területet a szöveg másolásához"),
    ("Open Screenshots settings", "Képernyőkép-beállítások megnyitása"),
    ("After capture", "Készítés után"),
    ("Copy only", "Csak másolás"),
    ("No file, History, or card", "Nincs fájl, előzmények vagy kártya"),
    ("No text found", "Nem található szöveg"),
    ("Image", "Kép"),
    ("Window screenshots", "Ablakképernyőképek"),
    ("Format", "Formátum"),
    ("Timer", "Időzítő"),
    ("Timer delay", "Időzítő késleltetése"),
    ("Freeze screen", "Képernyő befagyasztása"),
    ("Optional in the capture picker; Off hides the button", "A rögzítési választóban nem kötelező; a Ki elrejti a gombot"),
    ("JPEG files fill transparent areas with white", "A JPEG-fájlok fehérrel töltik ki az átlátszó területeket"),
    ("Background", "Háttér"),
    ("Wallpaper", "Asztalháttér"),
    ("Transparent", "Átlátszó"),
    ("Padding", "Margó"),
    ("Space around the window", "Hely az ablak körül"),
    ("Window shadow", "Ablakárnyék"),
];

/// Turkish, for the strings above.
#[rustfmt::skip]
pub(super) const TURKISH: &[(&str, &str)] = &[
    ("Reading text…", "Metin okunuyor…"),
    ("Copy text", "Metni kopyala"),
    ("Select an area to copy its text", "Metni kopyalamak için bir alan seçin"),
    ("Open Screenshots settings", "Ekran görüntüsü ayarlarını aç"),
    ("After capture", "Yakalamadan sonra"),
    ("Copy only", "Yalnızca kopyala"),
    ("No file, History, or card", "Dosya, geçmiş veya kart yok"),
    ("No text found", "Metin bulunamadı"),
    ("Image", "Görüntü"),
    ("Window screenshots", "Pencere ekran görüntüleri"),
    ("Format", "Biçim"),
    ("Timer", "Zamanlayıcı"),
    ("Timer delay", "Zamanlayıcı gecikmesi"),
    ("Freeze screen", "Ekranı dondur"),
    ("Optional in the capture picker; Off hides the button", "Yakalama seçicisinde isteğe bağlıdır; Kapalı, düğmeyi gizler"),
    ("JPEG files fill transparent areas with white", "JPEG dosyaları saydam alanları beyazla doldurur"),
    ("Background", "Arka plan"),
    ("Wallpaper", "Duvar kağıdı"),
    ("Transparent", "Saydam"),
    ("Padding", "Kenar boşluğu"),
    ("Space around the window", "Pencere çevresindeki boşluk"),
    ("Window shadow", "Pencere gölgesi"),
];
