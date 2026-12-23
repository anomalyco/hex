//! Labs › Transforms can paste nothing: its Labs card.
//!
//! Not yet reviewed by native speakers, like their neighbouring tables.

/// Columns: Polish, Chinese (Simplified), Japanese, German, Spanish, Ukrainian.
#[rustfmt::skip]
pub(super) const TRANSLATIONS: &[(&str, [&str; 6])] = &[
    ("Transforms can paste nothing", ["Przekształcenia mogą nic nie wklejać", "转换可以不粘贴任何内容", "変換で何も貼り付けないようにする", "Transformationen dürfen nichts einfügen", "Las transformaciones pueden no pegar nada", "Перетворення можуть нічого не вставляти"]),
    ("When a transformation returns empty text, the dictation ends quietly: nothing is pasted and no error shows.", ["Gdy przekształcenie zwróci pusty tekst, dyktowanie kończy się po cichu: nic nie zostaje wklejone i nie pojawia się błąd.", "当转换返回空文本时，听写会静默结束：不粘贴任何内容，也不显示错误。", "変換が空のテキストを返すと、音声入力は静かに終了します。何も貼り付けられず、エラーも表示されません。", "Gibt eine Transformation leeren Text zurück, endet das Diktat still: Es wird nichts eingefügt und kein Fehler angezeigt.", "Cuando una transformación devuelve texto vacío, el dictado termina sin avisar: no se pega nada y no aparece ningún error.", "Коли перетворення повертає порожній текст, диктування завершується тихо: нічого не вставляється і помилка не з'являється."]),
];

pub(super) const FRENCH: &[(&str, &str)] = &[
    (
        "Transforms can paste nothing",
        "Les transformations peuvent ne rien coller",
    ),
    (
        "When a transformation returns empty text, the dictation ends quietly: nothing is pasted and no error shows.",
        "Quand une transformation renvoie un texte vide, la dictée se termine discrètement : rien n'est collé et aucune erreur ne s'affiche.",
    ),
];

pub(super) const PORTUGUESE: &[(&str, &str)] = &[
    (
        "Transforms can paste nothing",
        "Transformações podem não colar nada",
    ),
    (
        "When a transformation returns empty text, the dictation ends quietly: nothing is pasted and no error shows.",
        "Quando uma transformação devolve texto vazio, o ditado termina em silêncio: nada é colado e nenhum erro aparece.",
    ),
];

pub(super) const RUSSIAN: &[(&str, &str)] = &[
    (
        "Transforms can paste nothing",
        "Преобразования могут ничего не вставлять",
    ),
    (
        "When a transformation returns empty text, the dictation ends quietly: nothing is pasted and no error shows.",
        "Если преобразование возвращает пустой текст, диктовка завершается тихо: ничего не вставляется и ошибка не показывается.",
    ),
];

pub(super) const HUNGARIAN: &[(&str, &str)] = &[
    (
        "Transforms can paste nothing",
        "Az átalakítások semmit sem illeszthetnek be",
    ),
    (
        "When a transformation returns empty text, the dictation ends quietly: nothing is pasted and no error shows.",
        "Ha egy átalakítás üres szöveget ad vissza, a diktálás csendben véget ér: semmi sem kerül beillesztésre, és nem jelenik meg hiba.",
    ),
];

pub(super) const TURKISH: &[(&str, &str)] = &[
    (
        "Transforms can paste nothing",
        "Dönüşümler hiçbir şey yapıştırmayabilir",
    ),
    (
        "When a transformation returns empty text, the dictation ends quietly: nothing is pasted and no error shows.",
        "Bir dönüşüm boş metin döndürdüğünde dikte sessizce biter: hiçbir şey yapıştırılmaz ve hata gösterilmez.",
    ),
];
