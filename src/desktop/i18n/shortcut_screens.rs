//! Shortcuts pane: the screenshot contexts' groups and fixed-key actions.
//!
//! Not yet reviewed by native speakers, like their neighbouring tables.

/// Columns: Polish, Chinese (Simplified), Japanese, German, Spanish, Ukrainian.
#[rustfmt::skip]
pub(super) const TRANSLATIONS: &[(&str, [&str; 6])] = &[
    ("Start Annotate from unified capture", ["Rozpocznij Adnotacje z zunifikowanego przechwytywania", "从统一捕获开始 Annotate", "統合キャプチャから Annotate を開始", "Annotate aus der einheitlichen Aufnahme starten", "Iniciar Annotate desde la captura unificada", "Почати Annotate з єдиного захоплення"]),
    ("Screenshot picker and recording toolbar", ["Selektor zrzutów ekranu i pasek narzędzi nagrywania", "截图选择器和录制工具栏", "スクリーンショットピッカーと録画ツールバー", "Bildschirmfoto-Auswahlfenster und Aufnahmeleiste", "Selector de capturas de pantalla y barra de herramientas de grabación", "Вибір знімків екрана й панель інструментів запису"]),
    ("Screenshot thumbnails, history and pinned images", ["Miniatury zrzutów ekranu, historia i przypięte obrazy", "截图缩略图、历史记录和置顶图片", "スクリーンショットのサムネイル、履歴、固定した画像", "Bildschirmfoto-Vorschaubilder, Verlauf und angeheftete Bilder", "Miniaturas de capturas de pantalla, historial e imágenes fijadas", "Мініатюри знімків екрана, історія й закріплені зображення"]),
    ("Screenshot editor", ["Edytor zrzutów ekranu", "截图编辑器", "スクリーンショットエディタ", "Bildschirmfoto-Editor", "Editor de capturas de pantalla", "Редактор знімків екрана"]),
    ("Switch area and window", ["Przełącz między obszarem a oknem", "切换区域和窗口", "範囲とウインドウを切り替える", "Zwischen Bereich und Fenster wechseln", "Cambiar entre área y ventana", "Перемкнути область і вікно"]),
    ("Switch screenshot and recording", ["Przełącz między zrzutem a nagrywaniem", "切换截图与录制", "スクリーンショットと録画を切り替える", "Zwischen Bildschirmfoto und Aufnahme wechseln", "Cambiar entre captura y grabación", "Перемкнути знімок і запис"]),
    ("Capture the full display", ["Przechwyć cały ekran", "截取整个显示器", "ディスプレイ全体をキャプチャ", "Gesamtes Display aufnehmen", "Capturar toda la pantalla", "Захопити весь дисплей"]),
    ("Annotate the target", ["Dodaj adnotację do celu", "标注目标", "対象に注釈を付ける", "Ziel annotieren", "Anotar el objetivo", "Анотувати ціль"]),
    ("Start recording the displayed target", ["Rozpocznij nagrywanie wyświetlanego celu", "开始录制显示的目标", "表示中の対象を録画開始", "Aufnahme des angezeigten Ziels starten", "Empezar a grabar el objetivo mostrado", "Почати запис показаної цілі"]),
    ("Close options, cancel picker or countdown, or close toolbar", ["Zamknij opcje, anuluj wybór lub odliczanie albo zamknij pasek narzędzi", "关闭选项、取消选择器或倒计时，或关闭工具栏", "オプションを閉じる、ピッカーやカウントダウンをキャンセル、またはツールバーを閉じる", "Optionen schließen, Auswahl oder Countdown abbrechen oder Symbolleiste schließen", "Cerrar opciones, cancelar el selector o la cuenta atrás, o cerrar la barra de herramientas", "Закрити параметри, скасувати вибір або відлік чи закрити панель інструментів"]),
    ("Close recording toolbar", ["Zamknij pasek narzędzi nagrywania", "关闭录制工具栏", "録画ツールバーを閉じる", "Aufnahmeleiste schließen", "Cerrar la barra de herramientas de grabación", "Закрити панель інструментів запису"]),
    ("Copy a thumbnail", ["Skopiuj miniaturę", "复制缩略图", "サムネイルをコピー", "Vorschaubild kopieren", "Copiar una miniatura", "Копіювати мініатюру"]),
    ("Edit a thumbnail", ["Edytuj miniaturę", "编辑缩略图", "サムネイルを編集", "Vorschaubild bearbeiten", "Editar una miniatura", "Редагувати мініатюру"]),
    ("Reveal a thumbnail in Finder", ["Pokaż miniaturę w Finderze", "在访达中显示缩略图", "Finder にサムネイルを表示", "Vorschaubild im Finder zeigen", "Mostrar una miniatura en Finder", "Показати мініатюру у Finder"]),
    ("Close a thumbnail", ["Zamknij miniaturę", "关闭缩略图", "サムネイルを閉じる", "Vorschaubild schließen", "Cerrar una miniatura", "Закрити мініатюру"]),
    ("Keep and close a hovered thumbnail", ["Zachowaj i zamknij miniaturę pod wskaźnikiem", "保留并关闭指针悬停的缩略图", "ポインタを合わせたサムネイルを保持して閉じる", "Vorschaubild unter dem Zeiger behalten und schließen", "Conservar y cerrar la miniatura bajo el puntero", "Залишити й закрити мініатюру під вказівником"]),
    ("Select the previous screenshot in history", ["Wybierz poprzedni zrzut ekranu w historii", "选择历史记录中的上一张截图", "履歴で前のスクリーンショットを選択", "Vorheriges Bildschirmfoto im Verlauf auswählen", "Seleccionar la captura de pantalla anterior del historial", "Вибрати попередній знімок екрана в історії"]),
    ("Select the next screenshot in history", ["Wybierz następny zrzut ekranu w historii", "选择历史记录中的下一张截图", "履歴で次のスクリーンショットを選択", "Nächstes Bildschirmfoto im Verlauf auswählen", "Seleccionar la siguiente captura de pantalla del historial", "Вибрати наступний знімок екрана в історії"]),
    ("Edit the selected screenshot from history", ["Edytuj wybrany zrzut ekranu z historii", "编辑从历史记录中选择的截图", "履歴から選んだスクリーンショットを編集", "Ausgewähltes Bildschirmfoto aus dem Verlauf bearbeiten", "Editar la captura de pantalla seleccionada del historial", "Редагувати вибраний знімок екрана з історії"]),
    ("Copy the selected screenshot from history", ["Skopiuj wybrany zrzut ekranu z historii", "复制从历史记录中选择的截图", "履歴から選んだスクリーンショットをコピー", "Ausgewähltes Bildschirmfoto aus dem Verlauf kopieren", "Copiar la captura de pantalla seleccionada del historial", "Копіювати вибраний знімок екрана з історії"]),
    ("Save the selected screenshot as…", ["Zapisz wybrany zrzut ekranu jako…", "将选中的截图另存为…", "選択したスクリーンショットを別名で保存…", "Ausgewähltes Bildschirmfoto speichern unter…", "Guardar la captura de pantalla seleccionada como…", "Зберегти вибраний знімок екрана як…"]),
    ("Close screenshot history", ["Zamknij historię zrzutów ekranu", "关闭截图历史记录", "スクリーンショット履歴を閉じる", "Bildschirmfoto-Verlauf schließen", "Cerrar el historial de capturas de pantalla", "Закрити історію знімків екрана"]),
    ("Zoom in on a pinned image", ["Powiększ przypięty obraz", "放大置顶图片", "固定した画像を拡大", "Angeheftetes Bild vergrößern", "Acercar una imagen fijada", "Збільшити закріплене зображення"]),
    ("Zoom out of a pinned image", ["Pomniejsz przypięty obraz", "缩小置顶图片", "固定した画像を縮小", "Angeheftetes Bild verkleinern", "Alejar una imagen fijada", "Зменшити закріплене зображення"]),
    ("Move a pinned image", ["Przesuń przypięty obraz", "移动置顶图片", "固定した画像を移動", "Angeheftetes Bild bewegen", "Mover una imagen fijada", "Перемістити закріплене зображення"]),
    ("Move a pinned image farther", ["Przesuń przypięty obraz dalej", "将置顶图片移动更远", "固定した画像を大きく移動", "Angeheftetes Bild weiter bewegen", "Mover una imagen fijada más lejos", "Перемістити закріплене зображення далі"]),
    ("Close a pinned image", ["Zamknij przypięty obraz", "关闭置顶图片", "固定した画像を閉じる", "Angeheftetes Bild schließen", "Cerrar una imagen fijada", "Закрити закріплене зображення"]),
    ("Pick the pen tool", ["Wybierz narzędzie pióra", "选择钢笔工具", "ペンツールを選ぶ", "Stift-Werkzeug wählen", "Elegir la herramienta de pluma", "Вибрати інструмент пера"]),
    ("Pick the arrow tool", ["Wybierz narzędzie strzałki", "选择箭头工具", "矢印ツールを選ぶ", "Pfeil-Werkzeug wählen", "Elegir la herramienta de flecha", "Вибрати інструмент стрілки"]),
    ("Pick the box tool", ["Wybierz narzędzie ramki", "选择方框工具", "四角ツールを選ぶ", "Rahmen-Werkzeug wählen", "Elegir la herramienta de recuadro", "Вибрати інструмент рамки"]),
    ("Pick the text tool", ["Wybierz narzędzie tekstu", "选择文字工具", "テキストツールを選ぶ", "Text-Werkzeug wählen", "Elegir la herramienta de texto", "Вибрати інструмент тексту"]),
    ("Pick the redaction tool", ["Wybierz narzędzie zaczerniania", "选择遮盖工具", "黒塗りツールを選ぶ", "Werkzeug zum Schwärzen wählen", "Elegir la herramienta de censura", "Вибрати інструмент зачорнення"]),
    ("Pick the crop tool", ["Wybierz narzędzie przycinania", "选择裁剪工具", "切り取りツールを選ぶ", "Zuschneide-Werkzeug wählen", "Elegir la herramienta de recorte", "Вибрати інструмент обрізання"]),
    ("Copy the result", ["Skopiuj wynik", "复制结果", "結果をコピー", "Ergebnis kopieren", "Copiar el resultado", "Копіювати результат"]),
    ("Export or save the result", ["Wyeksportuj lub zapisz wynik", "导出或保存结果", "結果を書き出すか保存", "Ergebnis exportieren oder speichern", "Exportar o guardar el resultado", "Експортувати або зберегти результат"]),
    ("Paste an image layer", ["Wklej warstwę obrazu", "粘贴图像图层", "画像レイヤーを貼り付け", "Bildebene einfügen", "Pegar una capa de imagen", "Вставити шар зображення"]),
    ("Remove the selected layer", ["Usuń zaznaczoną warstwę", "移除所选图层", "選択したレイヤーを削除", "Ausgewählte Ebene entfernen", "Quitar la capa seleccionada", "Вилучити вибраний шар"]),
    ("Finish a text mark", ["Zakończ znacznik tekstu", "完成文字标注", "テキストマークを確定", "Textmarkierung abschließen", "Terminar una marca de texto", "Завершити текстовий маркер"]),
    ("Type to search send destinations", ["Wpisz, aby wyszukać miejsca docelowe wysyłki", "输入以搜索发送目标", "入力して送信先を検索", "Tippen, um Sendeziele zu suchen", "Escribe para buscar destinos de envío", "Введіть текст, щоб шукати місця призначення надсилання"]),
    ("Select a send destination", ["Wybierz miejsce docelowe wysyłki", "选择发送目标", "送信先を選択", "Sendeziel auswählen", "Seleccionar un destino de envío", "Вибрати місце призначення надсилання"]),
    ("Send to the selected destination", ["Wyślij do wybranego miejsca docelowego", "发送到所选目标", "選択した送信先へ送信", "An das ausgewählte Ziel senden", "Enviar al destino seleccionado", "Надіслати у вибране місце призначення"]),
    ("Close the send destination list", ["Zamknij listę miejsc docelowych wysyłki", "关闭发送目标列表", "送信先リストを閉じる", "Liste der Sendeziele schließen", "Cerrar la lista de destinos de envío", "Закрити список місць призначення надсилання"]),
    ("Play or pause a recording", ["Odtwórz lub wstrzymaj nagranie", "播放或暂停录制", "録画を再生または一時停止", "Aufnahme abspielen oder pausieren", "Reproducir o pausar una grabación", "Відтворити або призупинити запис"]),
    ("Cancel narration, deselect a layer, or close the editor", ["Anuluj komentarz, odznacz warstwę lub zamknij edytor", "取消配音、取消选择图层或关闭编辑器", "音声解説をキャンセル、レイヤーの選択を解除、またはエディタを閉じる", "Kommentierung abbrechen, Ebene abwählen oder Editor schließen", "Cancelar la narración, deseleccionar una capa o cerrar el editor", "Скасувати озвучення, зняти виділення шару або закрити редактор"]),
];

pub(super) const FRENCH: &[(&str, &str)] = &[
    (
        "Start Annotate from unified capture",
        "Démarrer Annotate depuis la capture unifiée",
    ),
    (
        "Screenshot picker and recording toolbar",
        "Sélecteur de captures d’écran et barre d’outils d’enregistrement",
    ),
    (
        "Screenshot thumbnails, history and pinned images",
        "Vignettes de captures d’écran, historique et images épinglées",
    ),
    ("Screenshot editor", "Éditeur de captures d’écran"),
    ("Switch area and window", "Basculer entre zone et fenêtre"),
    (
        "Switch screenshot and recording",
        "Basculer entre capture et enregistrement",
    ),
    ("Capture the full display", "Capturer tout l’écran"),
    ("Annotate the target", "Annoter la cible"),
    (
        "Start recording the displayed target",
        "Démarrer l’enregistrement de la cible affichée",
    ),
    (
        "Close options, cancel picker or countdown, or close toolbar",
        "Fermer les options, annuler le sélecteur ou le compte à rebours, ou fermer la barre d’outils",
    ),
    (
        "Close recording toolbar",
        "Fermer la barre d’outils d’enregistrement",
    ),
    ("Copy a thumbnail", "Copier une vignette"),
    ("Edit a thumbnail", "Modifier une vignette"),
    (
        "Reveal a thumbnail in Finder",
        "Afficher une vignette dans le Finder",
    ),
    ("Close a thumbnail", "Fermer une vignette"),
    (
        "Keep and close a hovered thumbnail",
        "Conserver et fermer la vignette survolée",
    ),
    (
        "Select the previous screenshot in history",
        "Sélectionner la capture d’écran précédente dans l’historique",
    ),
    (
        "Select the next screenshot in history",
        "Sélectionner la capture d’écran suivante dans l’historique",
    ),
    (
        "Edit the selected screenshot from history",
        "Modifier la capture d’écran sélectionnée de l’historique",
    ),
    (
        "Copy the selected screenshot from history",
        "Copier la capture d’écran sélectionnée de l’historique",
    ),
    (
        "Save the selected screenshot as…",
        "Enregistrer la capture d’écran sélectionnée sous…",
    ),
    (
        "Close screenshot history",
        "Fermer l’historique des captures d’écran",
    ),
    ("Zoom in on a pinned image", "Zoomer sur une image épinglée"),
    ("Zoom out of a pinned image", "Dézoomer une image épinglée"),
    ("Move a pinned image", "Déplacer une image épinglée"),
    (
        "Move a pinned image farther",
        "Déplacer une image épinglée plus loin",
    ),
    ("Close a pinned image", "Fermer une image épinglée"),
    ("Pick the pen tool", "Choisir l’outil plume"),
    ("Pick the arrow tool", "Choisir l’outil flèche"),
    ("Pick the box tool", "Choisir l’outil cadre"),
    ("Pick the text tool", "Choisir l’outil texte"),
    ("Pick the redaction tool", "Choisir l’outil de caviardage"),
    ("Pick the crop tool", "Choisir l’outil de recadrage"),
    ("Copy the result", "Copier le résultat"),
    (
        "Export or save the result",
        "Exporter ou enregistrer le résultat",
    ),
    ("Paste an image layer", "Coller un calque d’image"),
    ("Remove the selected layer", "Retirer le calque sélectionné"),
    ("Finish a text mark", "Terminer une marque de texte"),
    (
        "Type to search send destinations",
        "Taper pour rechercher des destinations d’envoi",
    ),
    (
        "Select a send destination",
        "Sélectionner une destination d’envoi",
    ),
    (
        "Send to the selected destination",
        "Envoyer vers la destination sélectionnée",
    ),
    (
        "Close the send destination list",
        "Fermer la liste des destinations d’envoi",
    ),
    (
        "Play or pause a recording",
        "Lire ou mettre en pause un enregistrement",
    ),
    (
        "Cancel narration, deselect a layer, or close the editor",
        "Annuler le commentaire, désélectionner un calque ou fermer l’éditeur",
    ),
];

pub(super) const PORTUGUESE: &[(&str, &str)] = &[
    (
        "Start Annotate from unified capture",
        "Iniciar Annotate da captura unificada",
    ),
    (
        "Screenshot picker and recording toolbar",
        "Seletor de capturas de tela e barra de ferramentas de gravação",
    ),
    (
        "Screenshot thumbnails, history and pinned images",
        "Miniaturas de capturas de tela, histórico e imagens fixadas",
    ),
    ("Screenshot editor", "Editor de capturas de tela"),
    ("Switch area and window", "Alternar entre área e janela"),
    (
        "Switch screenshot and recording",
        "Alternar entre captura e gravação",
    ),
    ("Capture the full display", "Capturar a tela inteira"),
    ("Annotate the target", "Anotar o alvo"),
    (
        "Start recording the displayed target",
        "Começar a gravar o alvo exibido",
    ),
    (
        "Close options, cancel picker or countdown, or close toolbar",
        "Fechar opções, cancelar o seletor ou a contagem regressiva ou fechar a barra de ferramentas",
    ),
    (
        "Close recording toolbar",
        "Fechar a barra de ferramentas de gravação",
    ),
    ("Copy a thumbnail", "Copiar uma miniatura"),
    ("Edit a thumbnail", "Editar uma miniatura"),
    (
        "Reveal a thumbnail in Finder",
        "Mostrar uma miniatura no Finder",
    ),
    ("Close a thumbnail", "Fechar uma miniatura"),
    (
        "Keep and close a hovered thumbnail",
        "Manter e fechar a miniatura sob o ponteiro",
    ),
    (
        "Select the previous screenshot in history",
        "Selecionar a captura de tela anterior no histórico",
    ),
    (
        "Select the next screenshot in history",
        "Selecionar a próxima captura de tela no histórico",
    ),
    (
        "Edit the selected screenshot from history",
        "Editar a captura de tela selecionada do histórico",
    ),
    (
        "Copy the selected screenshot from history",
        "Copiar a captura de tela selecionada do histórico",
    ),
    (
        "Save the selected screenshot as…",
        "Salvar a captura de tela selecionada como…",
    ),
    (
        "Close screenshot history",
        "Fechar o histórico de capturas de tela",
    ),
    ("Zoom in on a pinned image", "Ampliar uma imagem fixada"),
    ("Zoom out of a pinned image", "Reduzir uma imagem fixada"),
    ("Move a pinned image", "Mover uma imagem fixada"),
    (
        "Move a pinned image farther",
        "Mover uma imagem fixada para mais longe",
    ),
    ("Close a pinned image", "Fechar uma imagem fixada"),
    ("Pick the pen tool", "Escolher a ferramenta caneta"),
    ("Pick the arrow tool", "Escolher a ferramenta seta"),
    ("Pick the box tool", "Escolher a ferramenta caixa"),
    ("Pick the text tool", "Escolher a ferramenta texto"),
    (
        "Pick the redaction tool",
        "Escolher a ferramenta de ocultação",
    ),
    ("Pick the crop tool", "Escolher a ferramenta de recorte"),
    ("Copy the result", "Copiar o resultado"),
    (
        "Export or save the result",
        "Exportar ou salvar o resultado",
    ),
    ("Paste an image layer", "Colar uma camada de imagem"),
    ("Remove the selected layer", "Remover a camada selecionada"),
    ("Finish a text mark", "Concluir uma marca de texto"),
    (
        "Type to search send destinations",
        "Digite para pesquisar destinos de envio",
    ),
    (
        "Select a send destination",
        "Selecionar um destino de envio",
    ),
    (
        "Send to the selected destination",
        "Enviar para o destino selecionado",
    ),
    (
        "Close the send destination list",
        "Fechar a lista de destinos de envio",
    ),
    ("Play or pause a recording", "Tocar ou pausar uma gravação"),
    (
        "Cancel narration, deselect a layer, or close the editor",
        "Cancelar a narração, desmarcar uma camada ou fechar o editor",
    ),
];

pub(super) const RUSSIAN: &[(&str, &str)] = &[
    (
        "Start Annotate from unified capture",
        "Запустить Annotate из единого захвата",
    ),
    (
        "Screenshot picker and recording toolbar",
        "Выбор снимков экрана и панель инструментов записи",
    ),
    (
        "Screenshot thumbnails, history and pinned images",
        "Миниатюры снимков экрана, история и закреплённые изображения",
    ),
    ("Screenshot editor", "Редактор снимков экрана"),
    ("Switch area and window", "Переключить область и окно"),
    (
        "Switch screenshot and recording",
        "Переключить снимок экрана и запись",
    ),
    ("Capture the full display", "Захватить весь экран"),
    ("Annotate the target", "Аннотировать цель"),
    (
        "Start recording the displayed target",
        "Начать запись показанной цели",
    ),
    (
        "Close options, cancel picker or countdown, or close toolbar",
        "Закрыть параметры, отменить выбор или обратный отсчёт либо закрыть панель инструментов",
    ),
    (
        "Close recording toolbar",
        "Закрыть панель инструментов записи",
    ),
    ("Copy a thumbnail", "Копировать миниатюру"),
    ("Edit a thumbnail", "Редактировать миниатюру"),
    (
        "Reveal a thumbnail in Finder",
        "Показать миниатюру в Finder",
    ),
    ("Close a thumbnail", "Закрыть миниатюру"),
    (
        "Keep and close a hovered thumbnail",
        "Оставить и закрыть миниатюру под указателем",
    ),
    (
        "Select the previous screenshot in history",
        "Выбрать предыдущий снимок экрана в истории",
    ),
    (
        "Select the next screenshot in history",
        "Выбрать следующий снимок экрана в истории",
    ),
    (
        "Edit the selected screenshot from history",
        "Редактировать выбранный снимок экрана из истории",
    ),
    (
        "Copy the selected screenshot from history",
        "Копировать выбранный снимок экрана из истории",
    ),
    (
        "Save the selected screenshot as…",
        "Сохранить выбранный снимок экрана как…",
    ),
    ("Close screenshot history", "Закрыть историю снимков экрана"),
    (
        "Zoom in on a pinned image",
        "Увеличить закреплённое изображение",
    ),
    (
        "Zoom out of a pinned image",
        "Уменьшить закреплённое изображение",
    ),
    (
        "Move a pinned image",
        "Переместить закреплённое изображение",
    ),
    (
        "Move a pinned image farther",
        "Переместить закреплённое изображение дальше",
    ),
    ("Close a pinned image", "Закрыть закреплённое изображение"),
    ("Pick the pen tool", "Выбрать инструмент «Перо»"),
    ("Pick the arrow tool", "Выбрать инструмент «Стрелка»"),
    ("Pick the box tool", "Выбрать инструмент «Рамка»"),
    ("Pick the text tool", "Выбрать инструмент «Текст»"),
    ("Pick the redaction tool", "Выбрать инструмент закрашивания"),
    ("Pick the crop tool", "Выбрать инструмент «Обрезка»"),
    ("Copy the result", "Копировать результат"),
    (
        "Export or save the result",
        "Экспортировать или сохранить результат",
    ),
    ("Paste an image layer", "Вставить слой изображения"),
    ("Remove the selected layer", "Удалить выбранный слой"),
    ("Finish a text mark", "Завершить текстовую пометку"),
    (
        "Type to search send destinations",
        "Введите текст для поиска назначений отправки",
    ),
    ("Select a send destination", "Выбрать назначение отправки"),
    (
        "Send to the selected destination",
        "Отправить в выбранное назначение",
    ),
    (
        "Close the send destination list",
        "Закрыть список назначений отправки",
    ),
    (
        "Play or pause a recording",
        "Воспроизвести или приостановить запись",
    ),
    (
        "Cancel narration, deselect a layer, or close the editor",
        "Отменить озвучивание, снять выделение слоя или закрыть редактор",
    ),
];

pub(super) const HUNGARIAN: &[(&str, &str)] = &[
    (
        "Start Annotate from unified capture",
        "Annotálás indítása az egységes rögzítésből",
    ),
    (
        "Screenshot picker and recording toolbar",
        "Képernyőkép-választó és felvételi eszköztár",
    ),
    (
        "Screenshot thumbnails, history and pinned images",
        "Képernyőkép-bélyegképek, előzmények és rögzített képek",
    ),
    ("Screenshot editor", "Képernyőkép-szerkesztő"),
    ("Switch area and window", "Váltás terület és ablak között"),
    (
        "Switch screenshot and recording",
        "Váltás képernyőkép és felvétel között",
    ),
    ("Capture the full display", "A teljes kijelző rögzítése"),
    ("Annotate the target", "A cél annotálása"),
    (
        "Start recording the displayed target",
        "A megjelenített cél felvételének indítása",
    ),
    (
        "Close options, cancel picker or countdown, or close toolbar",
        "Beállítások bezárása, választó vagy visszaszámlálás megszakítása, illetve eszköztár bezárása",
    ),
    ("Close recording toolbar", "A felvételi eszköztár bezárása"),
    ("Copy a thumbnail", "Bélyegkép másolása"),
    ("Edit a thumbnail", "Bélyegkép szerkesztése"),
    (
        "Reveal a thumbnail in Finder",
        "Bélyegkép megjelenítése a Finderben",
    ),
    ("Close a thumbnail", "Bélyegkép bezárása"),
    (
        "Keep and close a hovered thumbnail",
        "A mutató alatti bélyegkép megtartása és bezárása",
    ),
    (
        "Select the previous screenshot in history",
        "Az előző képernyőkép kiválasztása az előzményekben",
    ),
    (
        "Select the next screenshot in history",
        "A következő képernyőkép kiválasztása az előzményekben",
    ),
    (
        "Edit the selected screenshot from history",
        "A kiválasztott képernyőkép szerkesztése az előzményekből",
    ),
    (
        "Copy the selected screenshot from history",
        "A kiválasztott képernyőkép másolása az előzményekből",
    ),
    (
        "Save the selected screenshot as…",
        "A kiválasztott képernyőkép mentése másként…",
    ),
    (
        "Close screenshot history",
        "Képernyőkép-előzmények bezárása",
    ),
    ("Zoom in on a pinned image", "Rögzített kép nagyítása"),
    ("Zoom out of a pinned image", "Rögzített kép kicsinyítése"),
    ("Move a pinned image", "Rögzített kép mozgatása"),
    (
        "Move a pinned image farther",
        "Rögzített kép mozgatása nagyobb távolságra",
    ),
    ("Close a pinned image", "Rögzített kép bezárása"),
    ("Pick the pen tool", "Toll eszköz kiválasztása"),
    ("Pick the arrow tool", "Nyíl eszköz kiválasztása"),
    ("Pick the box tool", "Téglalap eszköz kiválasztása"),
    ("Pick the text tool", "Szöveg eszköz kiválasztása"),
    ("Pick the redaction tool", "Kitakarás eszköz kiválasztása"),
    ("Pick the crop tool", "Kivágás eszköz kiválasztása"),
    ("Copy the result", "Az eredmény másolása"),
    (
        "Export or save the result",
        "Az eredmény exportálása vagy mentése",
    ),
    ("Paste an image layer", "Képréteg beillesztése"),
    ("Remove the selected layer", "A kijelölt réteg eltávolítása"),
    ("Finish a text mark", "Szövegjelölés befejezése"),
    (
        "Type to search send destinations",
        "Gépelés a küldési célok kereséséhez",
    ),
    ("Select a send destination", "Küldési cél kiválasztása"),
    (
        "Send to the selected destination",
        "Küldés a kiválasztott célra",
    ),
    (
        "Close the send destination list",
        "A küldési célok listájának bezárása",
    ),
    (
        "Play or pause a recording",
        "Felvétel lejátszása vagy szüneteltetése",
    ),
    (
        "Cancel narration, deselect a layer, or close the editor",
        "Narrálás megszakítása, réteg kijelölésének megszüntetése vagy szerkesztő bezárása",
    ),
];

pub(super) const TURKISH: &[(&str, &str)] = &[
    (
        "Start Annotate from unified capture",
        "Birleşik yakalamadan Annotate'i başlat",
    ),
    (
        "Screenshot picker and recording toolbar",
        "Ekran görüntüsü seçici ve kayıt araç çubuğu",
    ),
    (
        "Screenshot thumbnails, history and pinned images",
        "Ekran görüntüsü küçük resimleri, geçmiş ve sabitlenmiş görüntüler",
    ),
    ("Screenshot editor", "Ekran görüntüsü düzenleyicisi"),
    (
        "Switch area and window",
        "Alan ve pencere arasında geçiş yap",
    ),
    (
        "Switch screenshot and recording",
        "Ekran görüntüsü ve kayıt arasında geçiş yap",
    ),
    ("Capture the full display", "Tüm ekranı yakala"),
    ("Annotate the target", "Hedefi Annotate et"),
    (
        "Start recording the displayed target",
        "Gösterilen hedefi kaydetmeye başla",
    ),
    (
        "Close options, cancel picker or countdown, or close toolbar",
        "Seçenekleri kapat, seçiciyi veya geri sayımı iptal et ya da araç çubuğunu kapat",
    ),
    ("Close recording toolbar", "Kayıt araç çubuğunu kapat"),
    ("Copy a thumbnail", "Küçük resmi kopyala"),
    ("Edit a thumbnail", "Küçük resmi düzenle"),
    (
        "Reveal a thumbnail in Finder",
        "Küçük resmi Finder'da göster",
    ),
    ("Close a thumbnail", "Küçük resmi kapat"),
    (
        "Keep and close a hovered thumbnail",
        "Üzerine gelinen küçük resmi tut ve kapat",
    ),
    (
        "Select the previous screenshot in history",
        "Geçmişteki önceki ekran görüntüsünü seç",
    ),
    (
        "Select the next screenshot in history",
        "Geçmişteki sonraki ekran görüntüsünü seç",
    ),
    (
        "Edit the selected screenshot from history",
        "Geçmişten seçilen ekran görüntüsünü düzenle",
    ),
    (
        "Copy the selected screenshot from history",
        "Geçmişten seçilen ekran görüntüsünü kopyala",
    ),
    (
        "Save the selected screenshot as…",
        "Seçilen ekran görüntüsünü farklı kaydet…",
    ),
    (
        "Close screenshot history",
        "Ekran görüntüsü geçmişini kapat",
    ),
    (
        "Zoom in on a pinned image",
        "Sabitlenmiş görüntüyü yakınlaştır",
    ),
    (
        "Zoom out of a pinned image",
        "Sabitlenmiş görüntüyü uzaklaştır",
    ),
    ("Move a pinned image", "Sabitlenmiş görüntüyü taşı"),
    (
        "Move a pinned image farther",
        "Sabitlenmiş görüntüyü daha uzağa taşı",
    ),
    ("Close a pinned image", "Sabitlenmiş görüntüyü kapat"),
    ("Pick the pen tool", "Kalem aracını seç"),
    ("Pick the arrow tool", "Ok aracını seç"),
    ("Pick the box tool", "Kutu aracını seç"),
    ("Pick the text tool", "Metin aracını seç"),
    ("Pick the redaction tool", "Karartma aracını seç"),
    ("Pick the crop tool", "Kırpma aracını seç"),
    ("Copy the result", "Sonucu kopyala"),
    ("Export or save the result", "Sonucu dışa aktar veya kaydet"),
    ("Paste an image layer", "Görüntü katmanı yapıştır"),
    ("Remove the selected layer", "Seçili katmanı kaldır"),
    ("Finish a text mark", "Metin işaretini tamamla"),
    (
        "Type to search send destinations",
        "Gönderme hedeflerini aramak için yazın",
    ),
    ("Select a send destination", "Bir gönderme hedefi seç"),
    ("Send to the selected destination", "Seçili hedefe gönder"),
    (
        "Close the send destination list",
        "Gönderme hedefi listesini kapat",
    ),
    ("Play or pause a recording", "Bir kaydı oynat veya duraklat"),
    (
        "Cancel narration, deselect a layer, or close the editor",
        "Anlatımı iptal et, katman seçimini kaldır veya düzenleyiciyi kapat",
    ),
];
