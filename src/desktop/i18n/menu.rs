//! The macOS menu bar menu's translated strings, kept beside
//! [`super::TRANSLATIONS`] so the main table stays under the source cap.
//! Most of the menu reuses the window's labels; these are its own.

/// Columns: Polish, Chinese (Simplified), Japanese, German, Spanish, Ukrainian.
#[rustfmt::skip]
pub(super) const TRANSLATIONS: &[(&str, [&str; 6])] = &[
    ("Pause Hex", ["Wstrzymaj Hex", "暂停 Hex", "Hex を一時停止", "Hex pausieren", "Pausar Hex", "Призупинити Hex"]),
    ("Resume Hex", ["Wznów Hex", "恢复 Hex", "Hex を再開", "Hex fortsetzen", "Reanudar Hex", "Відновити Hex"]),
    ("Restore last capture", ["Przywróć ostatnie przechwycenie", "恢复上次捕获", "前回のキャプチャを復元", "Letzte Aufnahme wiederherstellen", "Restaurar la última captura", "Відновити останнє захоплення"]),
    ("Quit {}", ["Zakończ {}", "退出 {}", "{} を終了", "{} beenden", "Salir de {}", "Вийти з {}"]),
    ("No downloaded models", ["Brak pobranych modeli", "没有已下载的模型", "ダウンロード済みのモデルはありません", "Keine geladenen Modelle", "No hay modelos descargados", "Немає завантажених моделей"]),
    ("Preparing {}…", ["Przygotowywanie {}…", "正在准备 {}…", "{} を準備中…", "{} wird vorbereitet…", "Preparando {}…", "Підготовка {}…"]),
    ("Cancel model switch", ["Anuluj zmianę modelu", "取消切换模型", "モデルの切り替えをキャンセル", "Modellwechsel abbrechen", "Cancelar el cambio de modelo", "Скасувати зміну моделі"]),
    ("Model switch failed — open Settings…", ["Nie udało się zmienić modelu — otwórz Ustawienia…", "切换模型失败 — 打开设置…", "モデルを切り替えられませんでした — 設定を開く…", "Modellwechsel fehlgeschlagen — Einstellungen öffnen…", "No se pudo cambiar de modelo — abrir Ajustes…", "Не вдалося змінити модель — відкрити Налаштування…"]),
    ("Manage models", ["Zarządzaj modelami", "管理模型", "モデルを管理", "Modelle verwalten", "Gestionar modelos", "Керувати моделями"]),
    ("Starting meeting recording…", ["Rozpoczynanie nagrywania spotkania…", "正在开始录制会议…", "会議の録音を開始中…", "Besprechungsaufnahme wird gestartet…", "Iniciando la grabación de la reunión…", "Початок запису зустрічі…"]),
    ("Transcribing meeting…", ["Transkrypcja spotkania…", "正在转写会议…", "会議を文字起こし中…", "Besprechung wird transkribiert…", "Transcribiendo la reunión…", "Розпізнавання зустрічі…"]),
    ("Updates managed by your organization", ["Aktualizacje zarządzane przez Twoją organizację", "更新由你的组织管理", "アップデートは組織によって管理されています", "Updates werden von deiner Organisation verwaltet", "Actualizaciones gestionadas por tu organización", "Оновленнями керує ваша організація"]),
    ("Upcoming", ["Nadchodzące", "即将开始", "今後の予定", "Kommende", "Próximas", "Найближчі"]),
    ("No upcoming meetings", ["Brak nadchodzących spotkań", "没有即将开始的会议", "今後の予定はありません", "Keine kommenden Termine", "No hay reuniones próximas", "Немає найближчих зустрічей"]),
    ("Now · {}", ["Teraz · {}", "现在 · {}", "進行中 · {}", "Jetzt · {}", "Ahora · {}", "Зараз · {}"]),
    ("Sun", ["Ndz", "周日", "日", "So", "Dom", "Нд"]),
    ("Mon", ["Pon", "周一", "月", "Mo", "Lun", "Пн"]),
    ("Tue", ["Wt", "周二", "火", "Di", "Mar", "Вт"]),
    ("Wed", ["Śr", "周三", "水", "Mi", "Mié", "Ср"]),
    ("Thu", ["Czw", "周四", "木", "Do", "Jue", "Чт"]),
    ("Fri", ["Pt", "周五", "金", "Fr", "Vie", "Пт"]),
    ("Sat", ["Sob", "周六", "土", "Sa", "Sáb", "Сб"]),
    ("Take screenshot", ["Zrób zrzut ekranu", "截屏", "スクリーンショットを撮る", "Bildschirmfoto aufnehmen", "Hacer captura de pantalla", "Зробити знімок екрана"]),
    ("Copy text (OCR)", ["Kopiuj tekst (OCR)", "复制文本（OCR）", "テキストをコピー（OCR）", "Text kopieren (OCR)", "Copiar texto (OCR)", "Копіювати текст (OCR)"]),
    ("Stop screen recording", ["Zatrzymaj nagrywanie ekranu", "停止屏幕录制", "画面収録を停止", "Bildschirmaufnahme stoppen", "Detener la grabación de pantalla", "Зупинити запис екрана"]),
    ("Recording screen · {}", ["Nagrywanie ekranu · {}", "正在录制屏幕 · {}", "画面を収録中 · {}", "Bildschirmaufnahme · {}", "Grabando pantalla · {}", "Запис екрана · {}"]),
    ("Recording screen…", ["Nagrywanie ekranu…", "正在录制屏幕…", "画面を収録中…", "Bildschirmaufnahme…", "Grabando pantalla…", "Запис екрана…"]),
    ("More capture", ["Więcej opcji przechwytywania", "更多捕获选项", "その他のキャプチャ", "Weitere Aufnahmeoptionen", "Más opciones de captura", "Більше варіантів захоплення"]),
    ("Open screenshots folder", ["Otwórz folder zrzutów ekranu", "打开截图文件夹", "スクリーンショットフォルダーを開く", "Bildschirmfoto-Ordner öffnen", "Abrir la carpeta de capturas de pantalla", "Відкрити теку знімків екрана"]),
    ("Open recordings folder", ["Otwórz folder nagrań", "打开屏幕录制文件夹", "画面収録フォルダーを開く", "Aufnahmeordner öffnen", "Abrir la carpeta de grabaciones", "Відкрити теку записів"]),
    ("View history", ["Zobacz historię", "查看历史记录", "履歴を表示", "Verlauf anzeigen", "Ver historial", "Переглянути історію"]),
];
