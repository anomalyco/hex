//! Labs › Translate: its Labs card, target language picker, spoken
//! translation controls, status messages, and language names.
//!
//! Not yet reviewed by native speakers, like their neighbouring tables.

/// Columns: Polish, Chinese (Simplified), Japanese, German, Spanish, Ukrainian.
#[rustfmt::skip]
pub(super) const TRANSLATIONS: &[(&str, [&str; 6])] = &[
    ("Translate", ["Tłumacz", "翻译", "翻訳", "Übersetzen", "Traducir", "Перекладати"]),
    ("Translate your speech into another language.", ["Tłumacz swoją mowę na inny język.", "将你的语音翻译成另一种语言。", "話した内容を別の言語に翻訳します。", "Übersetze dein Gesprochenes in eine andere Sprache.", "Traduce tu voz a otro idioma.", "Перекладайте своє мовлення іншою мовою."]),
    ("Translate to", ["Tłumacz na", "翻译为", "翻訳先", "Übersetzen nach", "Traducir a", "Перекладати на"]),
    ("Speak translation", ["Czytaj tłumaczenie", "朗读译文", "翻訳を読み上げる", "Übersetzung vorlesen", "Leer traducción", "Озвучити переклад"]),
    ("Translating…", ["Tłumaczę…", "正在翻译…", "翻訳中…", "Übersetze…", "Traduciendo…", "Перекладаю…"]),
    ("Download both languages in System Settings → General → Language & Region → Translation Languages.", ["Pobierz oba języki w Ustawieniach systemowych → Ogólne → Język i region → Języki tłumaczenia.", "请前往“系统设置” → “通用” → “语言与地区” → “翻译语言”下载这两种语言。", "システム設定 → 一般 → 言語と地域 → 翻訳言語 で両方の言語をダウンロードしてください。", "Lade beide Sprachen in den Systemeinstellungen → Allgemein → Sprache & Region → Übersetzungssprachen herunter.", "Descarga ambos idiomas en Ajustes del Sistema → General → Idioma y región → Idiomas de traducción.", "Завантажте обидві мови в Системних параметрах → Загальні → Мова й регіон → Мови перекладу."]),
    ("This language pair isn’t supported.", ["Ta para językowa nie jest obsługiwana.", "不支持此语言对。", "この言語ペアはサポートされていません。", "Dieses Sprachpaar wird nicht unterstützt.", "Este par de idiomas no es compatible.", "Ця мовна пара не підтримується."]),
    ("Couldn’t identify the spoken language.", ["Nie udało się rozpoznać języka mowy.", "无法识别所说的语言。", "話されている言語を特定できませんでした。", "Die gesprochene Sprache konnte nicht erkannt werden.", "No se pudo identificar el idioma hablado.", "Не вдалося визначити мову мовлення."]),
    ("Already in the target language.", ["Już w języku docelowym.", "已经是目标语言。", "すでに翻訳先の言語です。", "Bereits in der Zielsprache.", "Ya está en el idioma de destino.", "Уже цільовою мовою."]),
    ("Translation failed. Try again.", ["Tłumaczenie nie powiodło się. Spróbuj ponownie.", "翻译失败。请重试。", "翻訳できませんでした。もう一度お試しください。", "Übersetzung fehlgeschlagen. Versuche es noch einmal.", "Error de traducción. Inténtalo de nuevo.", "Не вдалося перекласти. Спробуйте ще раз."]),
    ("No voice available for this language.", ["Brak dostępnego głosu dla tego języka.", "此语言没有可用的语音。", "この言語で利用できる音声がありません。", "Für diese Sprache ist keine Stimme verfügbar.", "No hay ninguna voz disponible para este idioma.", "Для цієї мови немає доступного голосу."]),
    ("Spoken language", ["Język mówiony", "所说的语言", "話す言語", "Gesprochene Sprache", "Idioma hablado", "Мова мовлення"]),
    ("Japanese", ["Japoński", "日语", "日本語", "Japanisch", "Japonés", "Японська"]),
    ("Spanish", ["Hiszpański", "西班牙语", "スペイン語", "Spanisch", "Español", "Іспанська"]),
    ("French", ["Francuski", "法语", "フランス語", "Französisch", "Francés", "Французька"]),
    ("German", ["Niemiecki", "德语", "ドイツ語", "Deutsch", "Alemán", "Німецька"]),
    ("Italian", ["Włoski", "意大利语", "イタリア語", "Italienisch", "Italiano", "Італійська"]),
    ("Portuguese", ["Portugalski", "葡萄牙语", "ポルトガル語", "Portugiesisch", "Portugués", "Португальська"]),
    ("Korean", ["Koreański", "韩语", "韓国語", "Koreanisch", "Coreano", "Корейська"]),
    ("Simplified Chinese", ["Chiński uproszczony", "简体中文", "中国語（簡体字）", "Chinesisch (vereinfacht)", "Chino simplificado", "Спрощена китайська"]),
];

#[rustfmt::skip]
pub(super) const FRENCH: &[(&str, &str)] = &[
    ("Translate", "Traduire"),
    ("Translate your speech into another language.", "Traduisez vos paroles dans une autre langue."),
    ("Translate to", "Traduire vers"),
    ("Speak translation", "Lire la traduction"),
    ("Translating…", "Traduction…"),
    ("Download both languages in System Settings → General → Language & Region → Translation Languages.", "Téléchargez les deux langues dans Réglages Système → Général → Langue et région → Langues de traduction."),
    ("This language pair isn’t supported.", "Cette paire de langues n’est pas prise en charge."),
    ("Couldn’t identify the spoken language.", "Impossible d’identifier la langue parlée."),
    ("Already in the target language.", "Déjà dans la langue cible."),
    ("Translation failed. Try again.", "La traduction a échoué. Réessayez."),
    ("No voice available for this language.", "Aucune voix disponible pour cette langue."),
    ("Spoken language", "Langue parlée"),
    ("Japanese", "Japonais"),
    ("Spanish", "Espagnol"),
    ("French", "Français"),
    ("German", "Allemand"),
    ("Italian", "Italien"),
    ("Portuguese", "Portugais"),
    ("Korean", "Coréen"),
    ("Simplified Chinese", "Chinois simplifié"),
];

#[rustfmt::skip]
pub(super) const PORTUGUESE: &[(&str, &str)] = &[
    ("Translate", "Traduzir"),
    ("Translate your speech into another language.", "Traduza sua fala para outro idioma."),
    ("Translate to", "Traduzir para"),
    ("Speak translation", "Falar tradução"),
    ("Translating…", "Traduzindo…"),
    ("Download both languages in System Settings → General → Language & Region → Translation Languages.", "Baixe os dois idiomas em Ajustes do Sistema → Geral → Idioma e Região → Idiomas de tradução."),
    ("This language pair isn’t supported.", "Este par de idiomas não é compatível."),
    ("Couldn’t identify the spoken language.", "Não foi possível identificar o idioma falado."),
    ("Already in the target language.", "Já está no idioma de destino."),
    ("Translation failed. Try again.", "Falha na tradução. Tente novamente."),
    ("No voice available for this language.", "Nenhuma voz disponível para este idioma."),
    ("Spoken language", "Idioma falado"),
    ("Japanese", "Japonês"),
    ("Spanish", "Espanhol"),
    ("French", "Francês"),
    ("German", "Alemão"),
    ("Italian", "Italiano"),
    ("Portuguese", "Português"),
    ("Korean", "Coreano"),
    ("Simplified Chinese", "Chinês simplificado"),
];

#[rustfmt::skip]
pub(super) const RUSSIAN: &[(&str, &str)] = &[
    ("Translate", "Перевести"),
    ("Translate your speech into another language.", "Переводите свою речь на другой язык."),
    ("Translate to", "Переводить на"),
    ("Speak translation", "Озвучить перевод"),
    ("Translating…", "Перевод…"),
    ("Download both languages in System Settings → General → Language & Region → Translation Languages.", "Загрузите оба языка в «Системных настройках» → «Основные» → «Язык и регион» → «Языки перевода»."),
    ("This language pair isn’t supported.", "Эта языковая пара не поддерживается."),
    ("Couldn’t identify the spoken language.", "Не удалось определить язык речи."),
    ("Already in the target language.", "Уже на целевом языке."),
    ("Translation failed. Try again.", "Не удалось перевести. Попробуйте ещё раз."),
    ("No voice available for this language.", "Для этого языка нет доступного голоса."),
    ("Spoken language", "Язык речи"),
    ("Japanese", "Японский"),
    ("Spanish", "Испанский"),
    ("French", "Французский"),
    ("German", "Немецкий"),
    ("Italian", "Итальянский"),
    ("Portuguese", "Португальский"),
    ("Korean", "Корейский"),
    ("Simplified Chinese", "Упрощённый китайский"),
];

#[rustfmt::skip]
pub(super) const HUNGARIAN: &[(&str, &str)] = &[
    ("Translate", "Fordítás"),
    ("Translate your speech into another language.", "Fordítsa le a beszédét egy másik nyelvre."),
    ("Translate to", "Fordítás célnyelve"),
    ("Speak translation", "Fordítás felolvasása"),
    ("Translating…", "Fordítás…"),
    ("Download both languages in System Settings → General → Language & Region → Translation Languages.", "Töltse le mindkét nyelvet a Rendszerbeállítások → Általános → Nyelv és régió → Fordítási nyelvek menüpontban."),
    ("This language pair isn’t supported.", "Ez a nyelvpár nem támogatott."),
    ("Couldn’t identify the spoken language.", "Nem sikerült felismerni a beszélt nyelvet."),
    ("Already in the target language.", "Már a célnyelven van."),
    ("Translation failed. Try again.", "A fordítás sikertelen. Próbálja újra."),
    ("No voice available for this language.", "Ehhez a nyelvhez nem érhető el hang."),
    ("Spoken language", "Beszélt nyelv"),
    ("Japanese", "Japán"),
    ("Spanish", "Spanyol"),
    ("French", "Francia"),
    ("German", "Német"),
    ("Italian", "Olasz"),
    ("Portuguese", "Portugál"),
    ("Korean", "Koreai"),
    ("Simplified Chinese", "Egyszerűsített kínai"),
];

#[rustfmt::skip]
pub(super) const TURKISH: &[(&str, &str)] = &[
    ("Translate", "Çevir"),
    ("Translate your speech into another language.", "Konuşmanızı başka bir dile çevirin."),
    ("Translate to", "Çeviri dili"),
    ("Speak translation", "Çeviriyi seslendir"),
    ("Translating…", "Çevriliyor…"),
    ("Download both languages in System Settings → General → Language & Region → Translation Languages.", "İki dili de Sistem Ayarları → Genel → Dil ve Bölge → Çeviri Dilleri bölümünden indirin."),
    ("This language pair isn’t supported.", "Bu dil çifti desteklenmiyor."),
    ("Couldn’t identify the spoken language.", "Konuşulan dil belirlenemedi."),
    ("Already in the target language.", "Zaten hedef dilde."),
    ("Translation failed. Try again.", "Çeviri başarısız oldu. Yeniden deneyin."),
    ("No voice available for this language.", "Bu dil için kullanılabilir ses yok."),
    ("Spoken language", "Konuşulan dil"),
    ("Japanese", "Japonca"),
    ("Spanish", "İspanyolca"),
    ("French", "Fransızca"),
    ("German", "Almanca"),
    ("Italian", "İtalyanca"),
    ("Portuguese", "Portekizce"),
    ("Korean", "Korece"),
    ("Simplified Chinese", "Basitleştirilmiş Çince"),
];
