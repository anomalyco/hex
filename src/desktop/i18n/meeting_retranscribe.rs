//! Labs › Transcribe meetings again strings: the Labs card, and the
//! meeting's Transcribe again menu items, language row, and progress.
//!
//! Not yet reviewed by native speakers, like their neighbouring tables.

/// Columns: Polish, Chinese (Simplified), Japanese, German, Spanish, Ukrainian.
#[rustfmt::skip]
pub(super) const TRANSLATIONS: &[(&str, [&str; 6])] = &[
    ("Transcribe meetings again", ["Ponowna transkrypcja spotkań", "重新转写会议", "会議をもう一度文字起こし", "Meetings erneut transkribieren", "Volver a transcribir reuniones", "Повторне розпізнавання зустрічей"]),
    ("Run a finished meeting's saved audio again in another language, keeping the old transcript to restore", ["Przetwórz zapisane audio zakończonego spotkania ponownie w innym języku, zachowując starą transkrypcję do przywrócenia", "用另一种语言重新转写已结束会议保存的音频，并保留旧转写以便恢复", "終了した会議の保存済み音声を別の言語でもう一度文字起こしし、元の文字起こしは復元用に残します", "Die gespeicherte Audioaufnahme eines beendeten Meetings in einer anderen Sprache erneut transkribieren und das alte Transkript zum Wiederherstellen behalten", "Vuelve a procesar el audio guardado de una reunión terminada en otro idioma y conserva la transcripción anterior para restaurarla", "Повторно обробіть збережене аудіо завершеної зустрічі іншою мовою, зберігши старий транскрипт для відновлення"]),
    ("Transcribe again…", ["Transkrybuj ponownie…", "重新转写…", "もう一度文字起こし…", "Erneut transkribieren …", "Volver a transcribir…", "Розпізнати знову…"]),
    ("Restore previous transcript", ["Przywróć poprzednią transkrypcję", "恢复之前的转写", "前の文字起こしに戻す", "Vorheriges Transkript wiederherstellen", "Restaurar la transcripción anterior", "Відновити попередній транскрипт"]),
    ("Replaces the transcript, summary, and chapters. The current transcript is kept as Previous.", ["Zastępuje transkrypcję, podsumowanie i rozdziały. Obecna transkrypcja zostaje zachowana jako poprzednia.", "将替换转写、摘要和章节。当前转写会保留为之前的版本。", "文字起こし、要約、チャプターを置き換えます。今の文字起こしは前のものとして残ります。", "Ersetzt Transkript, Zusammenfassung und Kapitel. Das aktuelle Transkript bleibt als vorheriges erhalten.", "Reemplaza la transcripción, el resumen y los capítulos. La transcripción actual se conserva como la anterior.", "Замінює транскрипт, підсумок і розділи. Поточний транскрипт зберігається як попередній."]),
    ("Writes this meeting's first transcript from its saved audio. Its chapters are kept.", ["Tworzy pierwszą transkrypcję tego spotkania z zapisanego audio. Rozdziały zostają zachowane.", "根据保存的音频生成这场会议的第一份转写。章节会保留。", "保存済みの音声からこの会議の最初の文字起こしを作ります。チャプターはそのまま残ります。", "Erstellt aus der gespeicherten Audioaufnahme das erste Transkript dieses Meetings. Die Kapitel bleiben erhalten.", "Crea la primera transcripción de esta reunión a partir del audio guardado. Los capítulos se conservan.", "Створює перший транскрипт цієї зустрічі зі збереженого аудіо. Розділи зберігаються."]),
    ("Transcribing again… {}%", ["Ponowna transkrypcja… {}%", "正在重新转写… {}%", "もう一度文字起こし中… {}%", "Erneute Transkription … {} %", "Volviendo a transcribir… {} %", "Повторне розпізнавання… {}%"]),
    ("Meeting could not be transcribed again.", ["Nie udało się ponownie przetworzyć spotkania.", "无法重新转写会议。", "会議をもう一度文字起こしできませんでした。", "Das Meeting konnte nicht erneut transkribiert werden.", "No se pudo volver a transcribir la reunión.", "Не вдалося повторно розпізнати зустріч."]),
];

pub(super) const FRENCH: &[(&str, &str)] = &[
    ("Transcribe meetings again", "Retranscrire les réunions"),
    (
        "Run a finished meeting's saved audio again in another language, keeping the old transcript to restore",
        "Retranscrivez l'audio enregistré d'une réunion terminée dans une autre langue, en gardant l'ancienne transcription à restaurer",
    ),
    ("Transcribe again…", "Retranscrire…"),
    (
        "Restore previous transcript",
        "Restaurer la transcription précédente",
    ),
    (
        "Replaces the transcript, summary, and chapters. The current transcript is kept as Previous.",
        "Remplace la transcription, le résumé et les chapitres. La transcription actuelle est gardée comme précédente.",
    ),
    (
        "Writes this meeting's first transcript from its saved audio. Its chapters are kept.",
        "Crée la première transcription de cette réunion à partir de l'audio enregistré. Les chapitres sont conservés.",
    ),
    ("Transcribing again… {}%", "Nouvelle transcription… {} %"),
    (
        "Meeting could not be transcribed again.",
        "La réunion n'a pas pu être retranscrite.",
    ),
];

pub(super) const PORTUGUESE: &[(&str, &str)] = &[
    ("Transcribe meetings again", "Transcrever reuniões de novo"),
    (
        "Run a finished meeting's saved audio again in another language, keeping the old transcript to restore",
        "Transcreva de novo o áudio salvo de uma reunião terminada em outro idioma, mantendo a transcrição antiga para restaurar",
    ),
    ("Transcribe again…", "Transcrever de novo…"),
    (
        "Restore previous transcript",
        "Restaurar a transcrição anterior",
    ),
    (
        "Replaces the transcript, summary, and chapters. The current transcript is kept as Previous.",
        "Substitui a transcrição, o resumo e os capítulos. A transcrição atual fica guardada como anterior.",
    ),
    (
        "Writes this meeting's first transcript from its saved audio. Its chapters are kept.",
        "Cria a primeira transcrição desta reunião a partir do áudio salvo. Os capítulos são mantidos.",
    ),
    ("Transcribing again… {}%", "Transcrevendo de novo… {}%"),
    (
        "Meeting could not be transcribed again.",
        "Não foi possível transcrever a reunião de novo.",
    ),
];

pub(super) const RUSSIAN: &[(&str, &str)] = &[
    (
        "Transcribe meetings again",
        "Повторное распознавание встреч",
    ),
    (
        "Run a finished meeting's saved audio again in another language, keeping the old transcript to restore",
        "Повторно распознайте сохранённое аудио завершённой встречи на другом языке, сохранив старую расшифровку для восстановления",
    ),
    ("Transcribe again…", "Распознать заново…"),
    (
        "Restore previous transcript",
        "Восстановить предыдущую расшифровку",
    ),
    (
        "Replaces the transcript, summary, and chapters. The current transcript is kept as Previous.",
        "Заменяет расшифровку, сводку и главы. Текущая расшифровка сохраняется как предыдущая.",
    ),
    (
        "Writes this meeting's first transcript from its saved audio. Its chapters are kept.",
        "Создаёт первую расшифровку этой встречи из сохранённого аудио. Главы сохраняются.",
    ),
    ("Transcribing again… {}%", "Повторное распознавание… {}%"),
    (
        "Meeting could not be transcribed again.",
        "Не удалось повторно распознать встречу.",
    ),
];

pub(super) const HUNGARIAN: &[(&str, &str)] = &[
    ("Transcribe meetings again", "Megbeszélések újbóli átírása"),
    (
        "Run a finished meeting's saved audio again in another language, keeping the old transcript to restore",
        "Egy befejezett megbeszélés mentett hangjának újbóli átírása más nyelven, a régi átirat visszaállításra megmarad",
    ),
    ("Transcribe again…", "Átírás újra…"),
    ("Restore previous transcript", "Előző átirat visszaállítása"),
    (
        "Replaces the transcript, summary, and chapters. The current transcript is kept as Previous.",
        "Lecseréli az átiratot, az összefoglalót és a fejezeteket. A jelenlegi átirat előzőként megmarad.",
    ),
    (
        "Writes this meeting's first transcript from its saved audio. Its chapters are kept.",
        "A mentett hangból elkészíti a megbeszélés első átiratát. A fejezetek megmaradnak.",
    ),
    ("Transcribing again… {}%", "Újbóli átírás… {}%"),
    (
        "Meeting could not be transcribed again.",
        "A megbeszélést nem sikerült újra átírni.",
    ),
];

pub(super) const TURKISH: &[(&str, &str)] = &[
    (
        "Transcribe meetings again",
        "Toplantıları yeniden yazıya dök",
    ),
    (
        "Run a finished meeting's saved audio again in another language, keeping the old transcript to restore",
        "Biten bir toplantının kayıtlı sesini başka bir dilde yeniden yazıya dökün; eski döküm geri yüklemek için saklanır",
    ),
    ("Transcribe again…", "Yeniden yazıya dök…"),
    ("Restore previous transcript", "Önceki dökümü geri yükle"),
    (
        "Replaces the transcript, summary, and chapters. The current transcript is kept as Previous.",
        "Dökümü, özeti ve bölümleri değiştirir. Geçerli döküm önceki olarak saklanır.",
    ),
    (
        "Writes this meeting's first transcript from its saved audio. Its chapters are kept.",
        "Bu toplantının ilk dökümünü kayıtlı sesten oluşturur. Bölümler korunur.",
    ),
    ("Transcribing again… {}%", "Yeniden yazıya dökülüyor… %{}"),
    (
        "Meeting could not be transcribed again.",
        "Toplantı yeniden yazıya dökülemedi.",
    ),
];
