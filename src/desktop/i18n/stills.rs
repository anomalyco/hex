//! Screenshots' still-image settings: the PNG/JPEG output, the timer and
//! screen freeze, and how window shots are framed. Kept out of
//! [`super::screenshots`] so that module stays under the source cap.

/// Columns: Polish, Chinese (Simplified), Japanese, German, Spanish, Ukrainian.
#[rustfmt::skip]
pub(super) const TRANSLATIONS: &[(&str, [&str; 6])] = &[
    ("Reading text…", ["Odczytywanie tekstu…", "正在识别文本…", "テキストを認識中…", "Text wird erkannt…", "Reconociendo texto…", "Розпізнавання тексту…"]),
    ("Copy text", ["Kopiuj tekst", "复制文本", "テキストをコピー", "Text kopieren", "Copiar texto", "Копіювати текст"]),
    ("Select an area to copy its text", ["Zaznacz obszar, aby skopiować tekst", "选择区域以复制文本", "範囲を選択してテキストをコピー", "Bereich auswählen und Text kopieren", "Selecciona un área para copiar el texto", "Виділіть область, щоб скопіювати текст"]),
    ("No text found", ["Nie znaleziono tekstu", "未找到文本", "テキストが見つかりません", "Kein Text gefunden", "No se encontró texto", "Текст не знайдено"]),
    ("Image", ["Obraz", "图像", "画像", "Bild", "Imagen", "Зображення"]),
    ("Window screenshots", ["Zrzuty okien", "窗口截图", "ウインドウのスクリーンショット", "Fensteraufnahmen", "Capturas de ventanas", "Знімки вікон"]),
    ("Format", ["Format", "格式", "フォーマット", "Format", "Formato", "Формат"]),
    ("Timer", ["Licznik", "计时器", "タイマー", "Timer", "Temporizador", "Таймер"]),
    ("Freeze screen", ["Zatrzymaj ekran", "冻结屏幕", "画面を固定", "Bildschirm einfrieren", "Congelar pantalla", "Заморозити екран"]),
    ("Freeze the display while selecting an area or full screen", ["Zatrzymaj ekran, gdy wybierasz obszar lub cały ekran", "选择区域或全屏时冻结屏幕", "範囲または全画面を選ぶ間、画面を固定します", "Friert den Bildschirm ein, während du einen Bereich oder den ganzen Bildschirm auswählst", "Congela la pantalla mientras eliges un área o la pantalla completa", "Заморожує екран, поки ви вибираєте область або весь екран"]),
    ("Not used while a timer is set; delayed shots take the live screen", ["Nieaktywne przy włączonym liczniku; opóźnione zrzuty łapią bieżący ekran", "开启计时器时不使用；延时截图拍摄实时屏幕", "タイマー中は使われません。遅延撮影は現在の画面を撮ります", "Wird bei gesetztem Timer nicht verwendet; verzögerte Aufnahmen nehmen den aktuellen Bildschirm auf", "No se usa con un temporizador; las capturas retardadas toman la pantalla en vivo", "Не використовується з таймером; відкладені знімки беруть поточний екран"]),
    ("JPEG files fill transparent areas with white", ["Pliki JPEG wypełniają przezroczyste obszary bielą", "JPEG 文件将透明区域填充为白色", "JPEG ファイルでは透明部分が白で塗りつぶされます", "JPEG-Dateien füllen transparente Bereiche weiß", "Los archivos JPEG rellenan las áreas transparentes de blanco", "Файли JPEG заповнюють прозорі області білим"]),
    ("Background", ["Tło", "背景", "背景", "Hintergrund", "Fondo", "Фон"]),
    ("Wallpaper", ["Tapeta", "墙纸", "壁紙", "Hintergrundbild", "Fondo de pantalla", "Шпалери"]),
    ("Transparent", ["Przezroczyste", "透明", "透明", "Transparent", "Transparente", "Прозоре"]),
    ("Padding", ["Odstęp", "边距", "余白", "Rand", "Margen", "Відступ"]),
    ("Space around the window", ["Miejsce wokół okna", "窗口周围的空白", "ウインドウの周りの余白", "Platz um das Fenster", "Espacio alrededor de la ventana", "Місце навколо вікна"]),
    ("Window shadow", ["Cień okna", "窗口阴影", "ウインドウの影", "Fensterschatten", "Sombra de la ventana", "Тінь вікна"]),
    ("Keep the window's shadow", ["Zachowaj cień okna", "保留窗口阴影", "ウインドウの影を残す", "Behält den Schatten des Fensters", "Mantén la sombra de la ventana", "Зберегти тінь вікна"]),
];

/// French, for the strings above.
#[rustfmt::skip]
pub(super) const FRENCH: &[(&str, &str)] = &[
    ("Reading text…", "Reconnaissance du texte…"),
    ("Copy text", "Copier le texte"),
    ("Select an area to copy its text", "Sélectionnez une zone pour copier son texte"),
    ("No text found", "Aucun texte trouvé"),
    ("Image", "Image"),
    ("Window screenshots", "Captures de fenêtres"),
    ("Format", "Format"),
    ("Timer", "Minuteur"),
    ("Freeze screen", "Figer l’écran"),
    ("Freeze the display while selecting an area or full screen", "Fige l’écran pendant que vous sélectionnez une zone ou tout l’écran"),
    ("Not used while a timer is set; delayed shots take the live screen", "Inutilisé avec un minuteur ; les captures différées prennent l’écran en direct"),
    ("JPEG files fill transparent areas with white", "Les fichiers JPEG remplissent les zones transparentes en blanc"),
    ("Background", "Arrière-plan"),
    ("Wallpaper", "Fond d’écran"),
    ("Transparent", "Transparent"),
    ("Padding", "Marge"),
    ("Space around the window", "Espace autour de la fenêtre"),
    ("Window shadow", "Ombre de la fenêtre"),
    ("Keep the window's shadow", "Conserve l’ombre de la fenêtre"),
];

/// Brazilian Portuguese, for the strings above.
#[rustfmt::skip]
pub(super) const PORTUGUESE: &[(&str, &str)] = &[
    ("Reading text…", "Reconhecendo texto…"),
    ("Copy text", "Copiar texto"),
    ("Select an area to copy its text", "Selecione uma área para copiar o texto"),
    ("No text found", "Nenhum texto encontrado"),
    ("Image", "Imagem"),
    ("Window screenshots", "Capturas de janelas"),
    ("Format", "Formato"),
    ("Timer", "Temporizador"),
    ("Freeze screen", "Congelar tela"),
    ("Freeze the display while selecting an area or full screen", "Congela a tela enquanto você seleciona uma área ou a tela inteira"),
    ("Not used while a timer is set; delayed shots take the live screen", "Não é usado com um temporizador; capturas adiadas capturam a tela ao vivo"),
    ("JPEG files fill transparent areas with white", "Arquivos JPEG preenchem áreas transparentes com branco"),
    ("Background", "Fundo"),
    ("Wallpaper", "Papel de parede"),
    ("Transparent", "Transparente"),
    ("Padding", "Margem"),
    ("Space around the window", "Espaço ao redor da janela"),
    ("Window shadow", "Sombra da janela"),
    ("Keep the window's shadow", "Mantém a sombra da janela"),
];

/// Russian, for the strings above.
#[rustfmt::skip]
pub(super) const RUSSIAN: &[(&str, &str)] = &[
    ("Reading text…", "Распознавание текста…"),
    ("Copy text", "Скопировать текст"),
    ("Select an area to copy its text", "Выделите область, чтобы скопировать текст"),
    ("No text found", "Текст не найден"),
    ("Image", "Изображение"),
    ("Window screenshots", "Снимки окон"),
    ("Format", "Формат"),
    ("Timer", "Таймер"),
    ("Freeze screen", "Заморозить экран"),
    ("Freeze the display while selecting an area or full screen", "Замораживает экран, пока вы выбираете область или весь экран"),
    ("Not used while a timer is set; delayed shots take the live screen", "Не используется с таймером; отложенные снимки берут текущий экран"),
    ("JPEG files fill transparent areas with white", "Файлы JPEG заполняют прозрачные области белым"),
    ("Background", "Фон"),
    ("Wallpaper", "Обои"),
    ("Transparent", "Прозрачный"),
    ("Padding", "Отступ"),
    ("Space around the window", "Пространство вокруг окна"),
    ("Window shadow", "Тень окна"),
    ("Keep the window's shadow", "Сохраняет тень окна"),
];

/// Hungarian, for the strings above.
#[rustfmt::skip]
pub(super) const HUNGARIAN: &[(&str, &str)] = &[
    ("Reading text…", "Szövegfelismerés…"),
    ("Copy text", "Szöveg másolása"),
    ("Select an area to copy its text", "Jelöljön ki egy területet a szöveg másolásához"),
    ("No text found", "Nem található szöveg"),
    ("Image", "Kép"),
    ("Window screenshots", "Ablakképernyőképek"),
    ("Format", "Formátum"),
    ("Timer", "Időzítő"),
    ("Freeze screen", "Képernyő befagyasztása"),
    ("Freeze the display while selecting an area or full screen", "Befagyasztja a képernyőt, amíg kijelöl egy területet vagy a teljes képernyőt"),
    ("Not used while a timer is set; delayed shots take the live screen", "Időzítővel nem használatos; a késleltetett felvételek az élő képernyőt rögzítik"),
    ("JPEG files fill transparent areas with white", "A JPEG-fájlok fehérrel töltik ki az átlátszó területeket"),
    ("Background", "Háttér"),
    ("Wallpaper", "Asztalháttér"),
    ("Transparent", "Átlátszó"),
    ("Padding", "Margó"),
    ("Space around the window", "Hely az ablak körül"),
    ("Window shadow", "Ablakárnyék"),
    ("Keep the window's shadow", "Megtartja az ablak árnyékát"),
];

/// Turkish, for the strings above.
#[rustfmt::skip]
pub(super) const TURKISH: &[(&str, &str)] = &[
    ("Reading text…", "Metin okunuyor…"),
    ("Copy text", "Metni kopyala"),
    ("Select an area to copy its text", "Metni kopyalamak için bir alan seçin"),
    ("No text found", "Metin bulunamadı"),
    ("Image", "Görüntü"),
    ("Window screenshots", "Pencere ekran görüntüleri"),
    ("Format", "Biçim"),
    ("Timer", "Zamanlayıcı"),
    ("Freeze screen", "Ekranı dondur"),
    ("Freeze the display while selecting an area or full screen", "Bir alan veya tam ekran seçerken ekranı dondurur"),
    ("Not used while a timer is set; delayed shots take the live screen", "Zamanlayıcı açıkken kullanılmaz; gecikmeli çekimler canlı ekranı alır"),
    ("JPEG files fill transparent areas with white", "JPEG dosyaları saydam alanları beyazla doldurur"),
    ("Background", "Arka plan"),
    ("Wallpaper", "Duvar kağıdı"),
    ("Transparent", "Saydam"),
    ("Padding", "Kenar boşluğu"),
    ("Space around the window", "Pencere çevresindeki boşluk"),
    ("Window shadow", "Pencere gölgesi"),
    ("Keep the window's shadow", "Pencerenin gölgesini korur"),
];
