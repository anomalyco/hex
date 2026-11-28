//! Labs › Screenshots' recording strings, kept beside [`super::TRANSLATIONS`]
//! and the French, Portuguese, Russian, and Hungarian tables so those stay
//! under the source cap.

use std::collections::HashMap;

/// The language whose own table (here, and in the Annotate Agents section)
/// merges over the main rows.
#[derive(Clone, Copy)]
pub(super) enum Language {
    French,
    Portuguese,
    Russian,
    Hungarian,
}

/// Every `(english, translated)` entry for a one-language table plus all
/// overflow sections, preserving duplicates so tests can catch them.
pub(super) fn entries(
    table: &'static [(&'static str, &'static str)],
    language: Language,
) -> impl Iterator<Item = (&'static str, &'static str)> {
    let sections: &'static [&'static [(&'static str, &'static str)]] = match language {
        Language::French => &[
            FRENCH,
            super::agents::FRENCH,
            super::signature::FRENCH,
            super::clipboard_phrase::FRENCH,
            super::style::FRENCH,
            super::hud_height::FRENCH,
            super::voice_isolation::FRENCH,
            super::cleanup::FRENCH,
            super::calls::FRENCH,
            super::transcript_edits::FRENCH,
            super::routing::FRENCH,
            super::meeting_audio_source::FRENCH,
            super::meeting_mute::FRENCH,
            super::middle_mouse::FRENCH,
            super::shortcut_paste::FRENCH,
            super::last_session::FRENCH,
            super::speaker_names::FRENCH,
            super::model_switch::FRENCH,
            super::confirm_cancel::FRENCH,
        ],
        Language::Portuguese => &[
            PORTUGUESE,
            super::agents::PORTUGUESE,
            super::signature::PORTUGUESE,
            super::clipboard_phrase::PORTUGUESE,
            super::style::PORTUGUESE,
            super::hud_height::PORTUGUESE,
            super::voice_isolation::PORTUGUESE,
            super::cleanup::PORTUGUESE,
            super::calls::PORTUGUESE,
            super::transcript_edits::PORTUGUESE,
            super::routing::PORTUGUESE,
            super::meeting_audio_source::PORTUGUESE,
            super::meeting_mute::PORTUGUESE,
            super::middle_mouse::PORTUGUESE,
            super::shortcut_paste::PORTUGUESE,
            super::last_session::PORTUGUESE,
            super::speaker_names::PORTUGUESE,
            super::model_switch::PORTUGUESE,
            super::confirm_cancel::PORTUGUESE,
        ],
        Language::Russian => &[
            RUSSIAN,
            super::agents::RUSSIAN,
            super::signature::RUSSIAN,
            super::clipboard_phrase::RUSSIAN,
            super::style::RUSSIAN,
            super::hud_height::RUSSIAN,
            super::voice_isolation::RUSSIAN,
            super::cleanup::RUSSIAN,
            super::calls::RUSSIAN,
            super::transcript_edits::RUSSIAN,
            super::routing::RUSSIAN,
            super::meeting_audio_source::RUSSIAN,
            super::meeting_mute::RUSSIAN,
            super::middle_mouse::RUSSIAN,
            super::shortcut_paste::RUSSIAN,
            super::last_session::RUSSIAN,
            super::speaker_names::RUSSIAN,
            super::model_switch::RUSSIAN,
            super::confirm_cancel::RUSSIAN,
        ],
        Language::Hungarian => &[
            HUNGARIAN,
            super::agents::HUNGARIAN,
            super::signature::HUNGARIAN,
            super::clipboard_phrase::HUNGARIAN,
            super::style::HUNGARIAN,
            super::hud_height::HUNGARIAN,
            super::voice_isolation::HUNGARIAN,
            super::cleanup::HUNGARIAN,
            super::calls::HUNGARIAN,
            super::transcript_edits::HUNGARIAN,
            super::routing::HUNGARIAN,
            super::meeting_audio_source::HUNGARIAN,
            super::meeting_mute::HUNGARIAN,
            super::middle_mouse::HUNGARIAN,
            super::shortcut_paste::HUNGARIAN,
            super::last_session::HUNGARIAN,
            super::speaker_names::HUNGARIAN,
            super::model_switch::HUNGARIAN,
            super::confirm_cancel::HUNGARIAN,
        ],
    };

    table
        .iter()
        .chain(sections.iter().flat_map(|section| section.iter()))
        .copied()
}

/// A one-language table with these strings added.
pub(super) fn merged(
    table: &'static [(&'static str, &'static str)],
    language: Language,
) -> HashMap<&'static str, &'static str> {
    entries(table, language).collect()
}

/// Columns: Polish, Chinese (Simplified), Japanese, German, Spanish, Ukrainian.
#[rustfmt::skip]
pub(super) const TRANSLATIONS: &[(&str, [&str; 6])] = &[
    ("Scale Retina to 1x", ["Skaluj Retina do 1x", "将 Retina 缩放到 1x", "Retina を 1x に縮小", "Retina auf 1x skalieren", "Escalar Retina a 1x", "Масштабувати Retina до 1x"]),
    ("Max resolution", ["Maks. rozdzielczość", "最大分辨率", "最大解像度", "Max. Auflösung", "Resolución máxima", "Макс. роздільність"]),
    ("Frame rate", ["Liczba klatek", "帧率", "フレームレート", "Bildrate", "Fotogramas por segundo", "Частота кадрів"]),
    ("Quality", ["Jakość", "画质", "画質", "Qualität", "Calidad", "Якість"]),
    ("30 fps", ["30 kl./s", "30 帧/秒", "30 fps", "30 fps", "30 fps", "30 кадр/с"]),
    ("60 fps", ["60 kl./s", "60 帧/秒", "60 fps", "60 fps", "60 fps", "60 кадр/с"]),
    ("High", ["Wysoka", "高", "高", "Hoch", "Alta", "Висока"]),
    ("Medium", ["Średnia", "中", "中", "Mittel", "Media", "Середня"]),
    ("Low", ["Niska", "低", "低", "Niedrig", "Baja", "Низька"]),
    ("1440p", ["1440p", "1440p", "1440p", "1440p", "1440p", "1440p"]),
    ("1080p", ["1080p", "1080p", "1080p", "1080p", "1080p", "1080p"]),
    ("720p", ["720p", "720p", "720p", "720p", "720p", "720p"]),
    ("Full screen", ["Cały ekran", "全屏", "全画面", "Ganzer Bildschirm", "Pantalla completa", "Увесь екран"]),
    ("No microphone", ["Bez mikrofonu", "无麦克风", "マイクなし", "Kein Mikrofon", "Sin micrófono", "Без мікрофона"]),
    ("Computer audio", ["Dźwięk komputera", "电脑音频", "コンピュータのオーディオ", "Computer-Audio", "Audio del ordenador", "Звук комп’ютера"]),
    ("Options", ["Opcje", "选项", "オプション", "Optionen", "Opciones", "Параметри"]),
    ("Same as dictation", ["Jak przy dyktowaniu", "与听写相同", "音声入力と同じ", "Wie beim Diktieren", "El mismo que el dictado", "Як для диктування"]),
    ("Record computer audio", ["Nagrywaj dźwięk komputera", "录制电脑音频", "コンピュータのオーディオを録音", "Computer-Audio aufnehmen", "Grabar el audio del ordenador", "Записувати звук комп’ютера"]),
    ("Display {}", ["Ekran {}", "显示器 {}", "ディスプレイ {}", "Display {}", "Pantalla {}", "Дисплей {}"]),
    ("Export size", ["Rozmiar eksportu", "导出尺寸", "書き出しサイズ", "Exportgröße", "Tamaño de exportación", "Розмір експорту"]),
    ("Pause", ["Wstrzymaj", "暂停", "一時停止", "Pause", "Pausar", "Пауза"]),
    ("Open in Preview", ["Otwórz w Podglądzie", "在“预览”中打开", "プレビューで開く", "In Vorschau öffnen", "Abrir en Vista Previa", "Відкрити в Оглядачі"]),
    ("Open in default viewer", ["Otwórz w domyślnej przeglądarce", "在默认查看器中打开", "デフォルトのビューアで開く", "Im Standardprogramm öffnen", "Abrir en el visor predeterminado", "Відкрити в стандартному переглядачі"]),
    ("Delete image", ["Usuń obraz", "删除图片", "画像を削除", "Bild löschen", "Eliminar imagen", "Видалити зображення"]),
    ("Couldn't open", ["Nie udało się otworzyć", "无法打开", "開けませんでした", "Öffnen fehlgeschlagen", "No se pudo abrir", "Не вдалося відкрити"]),
    ("No image on clipboard", ["Brak obrazu w schowku", "剪贴板中没有图片", "クリップボードに画像がありません", "Kein Bild in der Zwischenablage", "No hay ninguna imagen en el portapapeles", "У буфері обміну немає зображення"]),
    ("Couldn't paste image", ["Nie udało się wkleić obrazu", "无法粘贴图片", "画像を貼り付けられませんでした", "Bild konnte nicht eingefügt werden", "No se pudo pegar la imagen", "Не вдалося вставити зображення"]),
];

#[rustfmt::skip]
pub(super) const FRENCH: &[(&str, &str)] = &[
    ("Scale Retina to 1x", "Ramener Retina à 1x"),
    ("Max resolution", "Résolution max."),
    ("Frame rate", "Fréquence d’images"),
    ("Quality", "Qualité"),
    ("30 fps", "30 i/s"),
    ("60 fps", "60 i/s"),
    ("High", "Élevée"),
    ("Medium", "Moyenne"),
    ("Low", "Faible"),
    ("1440p", "1440p"),
    ("1080p", "1080p"),
    ("720p", "720p"),
    ("Full screen", "Plein écran"),
    ("No microphone", "Aucun micro"),
    ("Computer audio", "Son de l’ordinateur"),
    ("Options", "Options"),
    ("Same as dictation", "Comme la dictée"),
    ("Record computer audio", "Enregistrer le son de l’ordinateur"),
    ("Display {}", "Écran {}"),
    ("Export size", "Taille d’export"),
    ("Pause", "Pause"),
    ("Open in Preview", "Ouvrir dans Aperçu"),
    ("Open in default viewer", "Ouvrir dans la visionneuse par défaut"),
    ("Delete image", "Supprimer l’image"),
    ("Couldn't open", "Ouverture impossible"),
    ("No image on clipboard", "Aucune image dans le presse-papiers"),
    ("Couldn't paste image", "Impossible de coller l’image"),
];

#[rustfmt::skip]
pub(super) const PORTUGUESE: &[(&str, &str)] = &[
    ("Scale Retina to 1x", "Reduzir Retina para 1x"),
    ("Max resolution", "Resolução máxima"),
    ("Frame rate", "Taxa de quadros"),
    ("Quality", "Qualidade"),
    ("30 fps", "30 qps"),
    ("60 fps", "60 qps"),
    ("High", "Alta"),
    ("Medium", "Média"),
    ("Low", "Baixa"),
    ("1440p", "1440p"),
    ("1080p", "1080p"),
    ("720p", "720p"),
    ("Full screen", "Tela inteira"),
    ("No microphone", "Sem microfone"),
    ("Computer audio", "Áudio do computador"),
    ("Options", "Opções"),
    ("Same as dictation", "O mesmo do ditado"),
    ("Record computer audio", "Gravar o áudio do computador"),
    ("Display {}", "Tela {}"),
    ("Export size", "Tamanho da exportação"),
    ("Pause", "Pausar"),
    ("Open in Preview", "Abrir na Pré-Visualização"),
    ("Open in default viewer", "Abrir no visualizador padrão"),
    ("Delete image", "Excluir imagem"),
    ("Couldn't open", "Não foi possível abrir"),
    ("No image on clipboard", "Nenhuma imagem na área de transferência"),
    ("Couldn't paste image", "Não foi possível colar a imagem"),
];

#[rustfmt::skip]
pub(super) const RUSSIAN: &[(&str, &str)] = &[
    ("Scale Retina to 1x", "Масштабировать Retina до 1x"),
    ("Max resolution", "Макс. разрешение"),
    ("Frame rate", "Частота кадров"),
    ("Quality", "Качество"),
    ("30 fps", "30 кадр/с"),
    ("60 fps", "60 кадр/с"),
    ("High", "Высокое"),
    ("Medium", "Среднее"),
    ("Low", "Низкое"),
    ("1440p", "1440p"),
    ("1080p", "1080p"),
    ("720p", "720p"),
    ("Full screen", "Весь экран"),
    ("No microphone", "Без микрофона"),
    ("Computer audio", "Звук компьютера"),
    ("Options", "Параметры"),
    ("Same as dictation", "Как для диктовки"),
    ("Record computer audio", "Записывать звук компьютера"),
    ("Display {}", "Дисплей {}"),
    ("Export size", "Размер экспорта"),
    ("Pause", "Пауза"),
    ("Open in Preview", "Открыть в Просмотре"),
    ("Open in default viewer", "Открыть в просмотрщике по умолчанию"),
    ("Delete image", "Удалить изображение"),
    ("Couldn't open", "Не удалось открыть"),
    ("No image on clipboard", "В буфере обмена нет изображения"),
    ("Couldn't paste image", "Не удалось вставить изображение"),
];

/// Hungarian, for the strings above.
#[rustfmt::skip]
pub(super) const HUNGARIAN: &[(&str, &str)] = &[
    ("Scale Retina to 1x", "Retina méretezése 1x-re"),
    ("Max resolution", "Max. felbontás"),
    ("Frame rate", "Képsebesség"),
    ("Quality", "Minőség"),
    ("30 fps", "30 fps"),
    ("60 fps", "60 fps"),
    ("High", "Magas"),
    ("Medium", "Közepes"),
    ("Low", "Alacsony"),
    ("1440p", "1440p"),
    ("1080p", "1080p"),
    ("720p", "720p"),
    ("Full screen", "Teljes képernyő"),
    ("No microphone", "Nincs mikrofon"),
    ("Computer audio", "Számítógép hangja"),
    ("Options", "Opciók"),
    ("Same as dictation", "Ugyanaz, mint a diktálásnál"),
    ("Record computer audio", "Számítógép hangjának rögzítése"),
    ("Display {}", "Képernyő {}"),
    ("Export size", "Export mérete"),
    ("Pause", "Szünet"),
    ("Open in Preview", "Megnyitás a Megtekintőben"),
    ("Open in default viewer", "Megnyitás az alapértelmezett megjelenítőben"),
    ("Delete image", "Kép törlése"),
    ("Couldn't open", "Nem sikerült megnyitni"),
    ("No image on clipboard", "Nincs kép a vágólapon"),
    ("Couldn't paste image", "Nem sikerült beilleszteni a képet"),
];
