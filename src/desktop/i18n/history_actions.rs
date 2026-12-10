//! Labs › History actions: the Labs card, the detail card's Compare view,
//! and its Transform and copy row.
//!
//! Not yet reviewed by native speakers, like their neighbouring tables.

/// Columns: Polish, Chinese (Simplified), Japanese, German, Spanish, Ukrainian.
#[rustfmt::skip]
pub(super) const TRANSLATIONS: &[(&str, [&str; 6])] = &[
    ("History actions", ["Działania historii", "历史操作", "履歴の操作", "Verlaufsaktionen", "Acciones del historial", "Дії з історією"]),
    ("Compare a dictation with the transcript it started from, and copy an old dictation rewritten by one of your modes", ["Porównaj dyktowanie z transkrypcją, od której zaczęło, i kopiuj stare dyktowanie przepisane przez jeden z twoich trybów", "对比听写与它最初的转录，并复制由你的某个模式重写的旧听写", "音声入力を元の書き起こしと比べ、モードで書き直した古い音声入力をコピーします", "Vergleiche ein Diktat mit der Transkription, von der es ausging, und kopiere ein altes Diktat, das einer deiner Modi umgeschrieben hat", "Compara un dictado con la transcripción de la que partió y copia un dictado antiguo reescrito por uno de tus modos", "Порівняйте диктування з транскрипцією, з якої воно почалося, і копіюйте старе диктування, переписане одним із ваших режимів"]),
    ("Compare", ["Porównaj", "对比", "比べる", "Vergleichen", "Comparar", "Порівняти"]),
    ("Hide compare", ["Ukryj porównanie", "隐藏对比", "比較を隠す", "Vergleich ausblenden", "Ocultar comparación", "Сховати порівняння"]),
    ("Transform and copy", ["Przekształć i kopiuj", "转换并复制", "変換してコピー", "Umwandeln und kopieren", "Transformar y copiar", "Перетворити й копіювати"]),
    ("The {} version is on the clipboard", ["Wersja {} jest w schowku", "{} 版本已复制到剪贴板", "{} 版をクリップボードにコピーしました", "Die Version von {} liegt in der Zwischenablage", "La versión de {} está en el portapapeles", "Версію {} скопійовано в буфер обміну"]),
];

pub(super) const FRENCH: &[(&str, &str)] = &[
    ("History actions", "Actions de l'historique"),
    (
        "Compare a dictation with the transcript it started from, and copy an old dictation rewritten by one of your modes",
        "Comparez une dictée au texte dont elle est partie et copiez une ancienne dictée réécrite par l'un de vos modes",
    ),
    ("Compare", "Comparer"),
    ("Hide compare", "Masquer la comparaison"),
    ("Transform and copy", "Transformer et copier"),
    (
        "The {} version is on the clipboard",
        "La version « {} » est dans le presse-papiers",
    ),
];

pub(super) const PORTUGUESE: &[(&str, &str)] = &[
    ("History actions", "Ações do histórico"),
    (
        "Compare a dictation with the transcript it started from, and copy an old dictation rewritten by one of your modes",
        "Compare um ditado com a transcrição de onde partiu e copie um ditado antigo reescrito por um dos seus modos",
    ),
    ("Compare", "Comparar"),
    ("Hide compare", "Ocultar comparação"),
    ("Transform and copy", "Transformar e copiar"),
    (
        "The {} version is on the clipboard",
        "A versão de {} está na área de transferência",
    ),
];

pub(super) const RUSSIAN: &[(&str, &str)] = &[
    ("History actions", "Действия с историей"),
    (
        "Compare a dictation with the transcript it started from, and copy an old dictation rewritten by one of your modes",
        "Сравнивайте диктовку с исходной расшифровкой и копируйте старую диктовку, переписанную одним из ваших режимов",
    ),
    ("Compare", "Сравнить"),
    ("Hide compare", "Скрыть сравнение"),
    ("Transform and copy", "Преобразовать и скопировать"),
    (
        "The {} version is on the clipboard",
        "Версия «{}» в буфере обмена",
    ),
];

pub(super) const HUNGARIAN: &[(&str, &str)] = &[
    ("History actions", "Előzményműveletek"),
    (
        "Compare a dictation with the transcript it started from, and copy an old dictation rewritten by one of your modes",
        "Hasonlítson össze egy diktálást a kiinduló átirattal, és másoljon egy régi diktálást az egyik módjával átírva",
    ),
    ("Compare", "Összehasonlítás"),
    ("Hide compare", "Összehasonlítás elrejtése"),
    ("Transform and copy", "Átalakítás és másolás"),
    (
        "The {} version is on the clipboard",
        "A(z) {} változat a vágólapon van",
    ),
];

pub(super) const TURKISH: &[(&str, &str)] = &[
    ("History actions", "Geçmiş işlemleri"),
    (
        "Compare a dictation with the transcript it started from, and copy an old dictation rewritten by one of your modes",
        "Bir dikte kaydını başladığı transkriptle karşılaştırın ve eski bir dikte kaydını modlarınızdan biriyle yeniden yazılmış olarak kopyalayın",
    ),
    ("Compare", "Karşılaştır"),
    ("Hide compare", "Karşılaştırmayı gizle"),
    ("Transform and copy", "Dönüştür ve kopyala"),
    ("The {} version is on the clipboard", "{} sürümü panoda"),
];
