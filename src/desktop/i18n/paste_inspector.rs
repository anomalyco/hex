//! The Paste Last picker's split inspector strings: its search bar, day
//! labels, stats, and Raw view. Kept beside the main table so it stays under
//! the source cap, like `shortcut_paste`.
//!
//! Not yet reviewed by native speakers, like their neighbouring tables.

/// Columns: Polish, Chinese (Simplified), Japanese, German, Spanish, Ukrainian.
#[rustfmt::skip]
pub(super) const TRANSLATIONS: &[(&str, [&str; 6])] = &[
    ("Type to filter", ["Wpisz, aby filtrować", "输入以筛选", "入力して絞り込み", "Zum Filtern tippen", "Escribe para filtrar", "Введіть для фільтрування"]),
    ("{shown} of {total}", ["{shown} z {total}", "{shown} / {total}", "{shown} / {total}", "{shown} von {total}", "{shown} de {total}", "{shown} з {total}"]),
    ("1 item", ["1 element", "1 项", "1 件", "1 Eintrag", "1 elemento", "1 елемент"]),
    ("{} items", ["Elementy: {}", "{} 项", "{} 件", "{} Einträge", "{} elementos", "Елементів: {}"]),
    ("Filter", ["Filtr", "筛选", "絞り込み", "Filter", "Filtro", "Фільтр"]),
    ("Clear", ["Wyczyść", "清除", "クリア", "Leeren", "Borrar", "Очистити"]),
    ("No matches", ["Brak wyników", "无匹配项", "一致する項目はありません", "Keine Treffer", "Sin coincidencias", "Немає збігів"]),
    ("Earlier", ["Wcześniej", "更早", "それ以前", "Früher", "Anteriores", "Раніше"]),
    ("Cleaned", ["Oczyszczony", "已整理", "整形済み", "Bereinigt", "Limpio", "Очищений"]),
    ("1 word", ["1 słowo", "1 个词", "1 語", "1 Wort", "1 palabra", "1 слово"]),
    ("{} words", ["Słowa: {}", "{} 个词", "{} 語", "{} Wörter", "{} palabras", "Слів: {}"]),
    ("{} audio", ["Dźwięk {}", "音频 {}", "音声 {}", "{} Audio", "{} de audio", "Аудіо {}"]),
    ("Cancelled, so never pasted. Hex kept the words.", ["Anulowano, więc nigdy nie wklejono. Hex zachował słowa.", "已取消，因此从未粘贴。Hex 保留了这些文字。", "キャンセルしたため貼り付けていません。Hex が言葉を残しました。", "Abgebrochen, daher nie eingefügt. Hex hat die Wörter behalten.", "Cancelado, así que nunca se pegó. Hex guardó las palabras.", "Скасовано, тож не вставлено. Hex зберіг слова."]),
];

#[rustfmt::skip]
pub(super) const FRENCH: &[(&str, &str)] = &[
    ("Type to filter", "Tapez pour filtrer"),
    ("{shown} of {total}", "{shown} sur {total}"),
    ("1 item", "1 élément"),
    ("{} items", "{} éléments"),
    ("Filter", "Filtre"),
    ("Clear", "Effacer"),
    ("No matches", "Aucun résultat"),
    ("Earlier", "Plus tôt"),
    ("Cleaned", "Nettoyé"),
    ("1 word", "1 mot"),
    ("{} words", "{} mots"),
    ("{} audio", "{} d'audio"),
    ("Cancelled, so never pasted. Hex kept the words.", "Annulé, donc jamais collé. Hex a gardé les mots."),
];

#[rustfmt::skip]
pub(super) const PORTUGUESE: &[(&str, &str)] = &[
    ("Type to filter", "Digite para filtrar"),
    ("{shown} of {total}", "{shown} de {total}"),
    ("1 item", "1 item"),
    ("{} items", "{} itens"),
    ("Filter", "Filtro"),
    ("Clear", "Limpar"),
    ("No matches", "Nenhum resultado"),
    ("Earlier", "Anteriores"),
    ("Cleaned", "Limpo"),
    ("1 word", "1 palavra"),
    ("{} words", "{} palavras"),
    ("{} audio", "{} de áudio"),
    ("Cancelled, so never pasted. Hex kept the words.", "Cancelado, então nunca foi colado. O Hex guardou as palavras."),
];

#[rustfmt::skip]
pub(super) const RUSSIAN: &[(&str, &str)] = &[
    ("Type to filter", "Введите для фильтрации"),
    ("{shown} of {total}", "{shown} из {total}"),
    ("1 item", "1 элемент"),
    ("{} items", "Элементов: {}"),
    ("Filter", "Фильтр"),
    ("Clear", "Очистить"),
    ("No matches", "Нет совпадений"),
    ("Earlier", "Ранее"),
    ("Cleaned", "Очищенный"),
    ("1 word", "1 слово"),
    ("{} words", "Слов: {}"),
    ("{} audio", "Аудио {}"),
    ("Cancelled, so never pasted. Hex kept the words.", "Отменено, поэтому не вставлено. Hex сохранил слова."),
];

#[rustfmt::skip]
pub(super) const HUNGARIAN: &[(&str, &str)] = &[
    ("Type to filter", "Gépeljen a szűréshez"),
    ("{shown} of {total}", "{shown} / {total}"),
    ("1 item", "1 elem"),
    ("{} items", "{} elem"),
    ("Filter", "Szűrő"),
    ("Clear", "Törlés"),
    ("No matches", "Nincs találat"),
    ("Earlier", "Korábban"),
    ("Cleaned", "Tisztított"),
    ("1 word", "1 szó"),
    ("{} words", "{} szó"),
    ("{} audio", "{} hang"),
    ("Cancelled, so never pasted. Hex kept the words.", "Megszakítva, ezért nem lett beillesztve. A Hex megőrizte a szavakat."),
];

#[rustfmt::skip]
pub(super) const TURKISH: &[(&str, &str)] = &[
    ("Type to filter", "Filtrelemek için yazın"),
    ("{shown} of {total}", "{shown} / {total}"),
    ("1 item", "1 öğe"),
    ("{} items", "{} öğe"),
    ("Filter", "Filtre"),
    ("Clear", "Temizle"),
    ("No matches", "Eşleşme yok"),
    ("Earlier", "Daha önce"),
    ("Cleaned", "Temizlenmiş"),
    ("1 word", "1 kelime"),
    ("{} words", "{} kelime"),
    ("{} audio", "{} ses"),
    ("Cancelled, so never pasted. Hex kept the words.", "İptal edildi, bu yüzden hiç yapıştırılmadı. Hex kelimeleri sakladı."),
];
