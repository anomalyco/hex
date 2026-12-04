//! Strings the window refresh added: History's empty-state hints, Output's
//! Cleanup section and Custom tag, and Labs' search and Turned on tab
//! without their counts, and the folder rows' Change.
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
    ("Search labs", ["Szukaj eksperymentów", "搜索实验功能", "ラボを検索", "Labs durchsuchen", "Buscar labs", "Пошук експериментів"]),
    ("Turned on", ["Włączone", "已开启", "オン", "Aktiviert", "Activados", "Увімкнені"]),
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
    ("Search labs", "Rechercher des labs"),
    ("Turned on", "Activés"),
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
    ("Search labs", "Pesquisar labs"),
    ("Turned on", "Ativados"),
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
    ("Search labs", "Поиск экспериментов"),
    ("Turned on", "Включено"),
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
    ("Search labs", "Labor-funkciók keresése"),
    ("Turned on", "Bekapcsolva"),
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
    ("Search labs", "Lab ara"),
    ("Turned on", "Açık"),
];
