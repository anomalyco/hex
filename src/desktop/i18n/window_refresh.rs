//! Strings the window refresh added: History's empty-state hints, Output's
//! Cleanup section and Custom tag, Labs' search, the folder rows' Change,
//! Annotate's setup screen, and General › History's Retention and Clear.
//!
//! Not yet reviewed by native speakers, like their neighbouring tables.

/// Columns: Polish, Chinese (Simplified), Japanese, German, Spanish, Ukrainian.
#[rustfmt::skip]
pub(super) const TRANSLATIONS: &[(&str, [&str; 6])] = &[
    ("Change", ["Zmień", "更改", "変更", "Ändern", "Cambiar", "Змінити"]),
    ("Try another type", ["Spróbuj innego typu", "试试其他类型", "別の種類をお試しください", "Versuche einen anderen Typ", "Prueba otro tipo", "Спробуйте інший тип"]),
    ("Its text and details show here", ["Tutaj pojawi się jego tekst i szczegóły", "其文本和详细信息会显示在这里", "テキストと詳細がここに表示されます", "Text und Details erscheinen hier", "Su texto y sus detalles aparecen aquí", "Тут з'являться його текст і подробиці"]),
    ("Custom", ["Własny", "自定义", "カスタム", "Benutzerdefiniert", "Personalizado", "Власний"]),
    ("Cleanup", ["Czyszczenie", "清理", "クリーンアップ", "Bereinigung", "Limpieza", "Очищення"]),
    ("English only", ["Tylko angielski", "仅限英语", "英語のみ", "Nur Englisch", "Solo inglés", "Лише англійська"]),
    ("Removes ums and repeats, and writes numbers, emails, and links as text", ["Usuwa „um” i powtórzenia oraz zapisuje liczby, adresy e-mail i linki jako tekst", "移除“um”和重复，并将数字、电子邮件和链接写成文本", "「um」や繰り返しを取り除き、数字、メールアドレス、リンクを文字にします", "Entfernt „um“ und Wiederholungen und schreibt Zahlen, E-Mail-Adressen und Links als Text", "Quita los «um» y las repeticiones, y escribe como texto los números, correos y enlaces", "Прибирає «um» і повтори та записує числа, адреси e-mail і посилання як текст"]),
    ("Paused: dictation language is Detect", ["Wstrzymane: język dyktowania to Rozpoznawanie języka", "已暂停：听写语言为“自动识别语言”", "一時停止中：音声入力の言語は「言語を自動判別」です", "Pausiert: Diktiersprache ist „Sprache erkennen“", "En pausa: el idioma del dictado es «Detectar el idioma»", "Призупинено: мова диктування — «Визначення мови»"]),
    ("Skipped when the dictation language is Detect", ["Pomijane, gdy językiem dyktowania jest Rozpoznawanie języka", "听写语言为“自动识别语言”时跳过", "音声入力の言語が「言語を自動判別」のときはスキップされます", "Wird übersprungen, wenn die Diktiersprache „Sprache erkennen“ ist", "Se omite cuando el idioma del dictado es «Detectar el idioma»", "Пропускається, коли мова диктування — «Визначення мови»"]),
    ("Search labs", ["Szukaj eksperymentów", "搜索实验功能", "ラボを検索", "Labs durchsuchen", "Buscar labs", "Пошук експериментів"]),
    ("Annotate your screen", ["Dodawaj adnotacje do ekranu", "标注你的屏幕", "画面に注釈を付ける", "Annotiere deinen Bildschirm", "Anota tu pantalla", "Анотуйте свій екран"]),
    ("Turn on Annotate", ["Włącz Adnotacje", "打开 Annotate", "Annotate をオンにする", "Annotate aktivieren", "Activar Annotate", "Увімкнути Annotate"]),
    ("Retention", ["Przechowywanie", "保留时间", "保持期間", "Aufbewahrung", "Retención", "Зберігання"]),
    ("Clear…", ["Wyczyść…", "清除…", "消去…", "Löschen…", "Borrar…", "Очистити…"]),
];

#[rustfmt::skip]
pub(super) const FRENCH: &[(&str, &str)] = &[
    ("Change", "Modifier"),
    ("Try another type", "Essayez un autre type"),
    ("Its text and details show here", "Son texte et ses détails s'affichent ici"),
    ("Custom", "Personnalisé"),
    ("Cleanup", "Nettoyage"),
    ("English only", "Anglais uniquement"),
    ("Removes ums and repeats, and writes numbers, emails, and links as text", "Supprime les « euh » et les répétitions, et écrit les nombres, e-mails et liens sous forme de texte"),
    ("Paused: dictation language is Detect", "En pause : la langue de dictée est « Détecter la langue »"),
    ("Skipped when the dictation language is Detect", "Ignoré quand la langue de dictée est « Détecter la langue »"),
    ("Search labs", "Rechercher des labs"),
    ("Annotate your screen", "Annotez votre écran"),
    ("Turn on Annotate", "Activer Annotate"),
    ("Retention", "Conservation"),
    ("Clear…", "Effacer…"),
];

#[rustfmt::skip]
pub(super) const PORTUGUESE: &[(&str, &str)] = &[
    ("Change", "Alterar"),
    ("Try another type", "Tente outro tipo"),
    ("Its text and details show here", "O texto e os detalhes aparecem aqui"),
    ("Custom", "Personalizado"),
    ("Cleanup", "Limpeza"),
    ("English only", "Somente inglês"),
    ("Removes ums and repeats, and writes numbers, emails, and links as text", "Remove os “hum” e as repetições e escreve números, e-mails e links como texto"),
    ("Paused: dictation language is Detect", "Pausado: o idioma do ditado é “Detectar o idioma”"),
    ("Skipped when the dictation language is Detect", "Ignorado quando o idioma do ditado é “Detectar o idioma”"),
    ("Search labs", "Pesquisar labs"),
    ("Annotate your screen", "Anote sua tela"),
    ("Turn on Annotate", "Ativar o Annotate"),
    ("Retention", "Retenção"),
    ("Clear…", "Limpar…"),
];

#[rustfmt::skip]
pub(super) const RUSSIAN: &[(&str, &str)] = &[
    ("Change", "Изменить"),
    ("Try another type", "Попробуйте другой тип"),
    ("Its text and details show here", "Здесь появятся её текст и сведения"),
    ("Custom", "Свой"),
    ("Cleanup", "Очистка"),
    ("English only", "Только английский"),
    ("Removes ums and repeats, and writes numbers, emails, and links as text", "Убирает «э-э» и повторы и записывает числа, адреса почты и ссылки текстом"),
    ("Paused: dictation language is Detect", "Приостановлено: язык диктовки — «Определять язык»"),
    ("Skipped when the dictation language is Detect", "Пропускается, когда язык диктовки — «Определять язык»"),
    ("Search labs", "Поиск экспериментов"),
    ("Annotate your screen", "Аннотируйте свой экран"),
    ("Turn on Annotate", "Включить Annotate"),
    ("Retention", "Хранение"),
    ("Clear…", "Очистить…"),
];

#[rustfmt::skip]
pub(super) const HUNGARIAN: &[(&str, &str)] = &[
    ("Change", "Módosítás"),
    ("Try another type", "Próbáljon másik típust"),
    ("Its text and details show here", "A szövege és a részletei itt jelennek meg"),
    ("Custom", "Egyéni"),
    ("Cleanup", "Tisztítás"),
    ("English only", "Csak angolul"),
    ("Removes ums and repeats, and writes numbers, emails, and links as text", "Eltávolítja a töltelékszavakat és az ismétléseket, és szövegként írja le a számokat, e-mail-címeket és linkeket"),
    ("Paused: dictation language is Detect", "Szüneteltetve: a diktálás nyelve „Nyelv felismerése”"),
    ("Skipped when the dictation language is Detect", "Kimarad, ha a diktálás nyelve „Nyelv felismerése”"),
    ("Search labs", "Labor-funkciók keresése"),
    ("Annotate your screen", "Annotálja a képernyőjét"),
    ("Turn on Annotate", "Annotálás bekapcsolása"),
    ("Retention", "Megőrzés"),
    ("Clear…", "Törlés…"),
];

#[rustfmt::skip]
pub(super) const TURKISH: &[(&str, &str)] = &[
    ("Change", "Değiştir"),
    ("Try another type", "Başka bir tür deneyin"),
    ("Its text and details show here", "Metni ve ayrıntıları burada görünür"),
    ("Custom", "Özel"),
    ("Cleanup", "Temizleme"),
    ("English only", "Yalnızca İngilizce"),
    ("Removes ums and repeats, and writes numbers, emails, and links as text", "“Iıı” seslerini ve tekrarları kaldırır, sayıları, e-postaları ve bağlantıları metin olarak yazar"),
    ("Paused: dictation language is Detect", "Duraklatıldı: dikte dili “Dili algıla”"),
    ("Skipped when the dictation language is Detect", "Dikte dili “Dili algıla” olduğunda atlanır"),
    ("Search labs", "Lab ara"),
    ("Annotate your screen", "Ekranınıza not düşün"),
    ("Turn on Annotate", "Annotate'i aç"),
    ("Retention", "Saklama"),
    ("Clear…", "Temizle…"),
];
