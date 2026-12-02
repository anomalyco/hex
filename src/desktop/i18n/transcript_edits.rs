//! Labs › Delete transcript lines: one-language strings for the lab card, the
//! selection bar, and its failure notice, kept beside the main language
//! tables.

/// French strings by their English source.
#[rustfmt::skip]
pub(super) const FRENCH: &[(&str, &str)] = &[
    ("Delete transcript lines", "Supprimer des lignes de transcription"),
    ("Select lines in a saved meeting transcript and delete them. Summaries, copies, and the Markdown file use what's left", "Sélectionnez des lignes dans la transcription d’une réunion enregistrée et supprimez-les. Les résumés, les copies et le fichier Markdown utilisent ce qui reste"),
    ("Select lines", "Sélectionner des lignes"),
    ("{} lines selected", "{} lignes sélectionnées"),
    ("1 line selected", "1 ligne sélectionnée"),
    ("Delete lines…", "Supprimer les lignes…"),
    ("Delete {} lines", "Supprimer {} lignes"),
    ("Delete 1 line", "Supprimer 1 ligne"),
    ("Select the lines to delete.", "Sélectionnez les lignes à supprimer."),
    ("Its summary and chapters will be removed. Summarize again for a fresh one.", "Son résumé et ses chapitres seront supprimés. Relancez le résumé pour en créer de nouveaux."),
    ("Lines could not be deleted.", "Impossible de supprimer les lignes."),
];

/// Portuguese strings by their English source.
#[rustfmt::skip]
pub(super) const PORTUGUESE: &[(&str, &str)] = &[
    ("Delete transcript lines", "Excluir linhas da transcrição"),
    ("Select lines in a saved meeting transcript and delete them. Summaries, copies, and the Markdown file use what's left", "Selecione linhas na transcrição de uma reunião salva e exclua-as. Resumos, cópias e o arquivo Markdown usam o que restar"),
    ("Select lines", "Selecionar linhas"),
    ("{} lines selected", "{} linhas selecionadas"),
    ("1 line selected", "1 linha selecionada"),
    ("Delete lines…", "Excluir linhas…"),
    ("Delete {} lines", "Excluir {} linhas"),
    ("Delete 1 line", "Excluir 1 linha"),
    ("Select the lines to delete.", "Selecione as linhas que deseja excluir."),
    ("Its summary and chapters will be removed. Summarize again for a fresh one.", "O resumo e os capítulos serão removidos. Resuma novamente para criar novos."),
    ("Lines could not be deleted.", "Não foi possível excluir as linhas."),
];

/// Russian strings by their English source.
#[rustfmt::skip]
pub(super) const RUSSIAN: &[(&str, &str)] = &[
    ("Delete transcript lines", "Удаление строк расшифровки"),
    ("Select lines in a saved meeting transcript and delete them. Summaries, copies, and the Markdown file use what's left", "Выбирайте строки в сохранённой расшифровке встречи и удаляйте их. Сводки, копии и файл Markdown используют оставшееся"),
    ("Select lines", "Выбрать строки"),
    ("{} lines selected", "Выбрано строк: {}"),
    ("1 line selected", "Выбрана 1 строка"),
    ("Delete lines…", "Удалить строки…"),
    ("Delete {} lines", "Удалить строк: {}"),
    ("Delete 1 line", "Удалить 1 строку"),
    ("Select the lines to delete.", "Выберите строки для удаления."),
    ("Its summary and chapters will be removed. Summarize again for a fresh one.", "Сводка и разделы будут удалены. Запустите сводку снова, чтобы создать новые."),
    ("Lines could not be deleted.", "Не удалось удалить строки."),
];

/// Hungarian, for the strings above.
#[rustfmt::skip]
pub(super) const HUNGARIAN: &[(&str, &str)] = &[
    ("Delete transcript lines", "Átirat sorainak törlése"),
    ("Select lines in a saved meeting transcript and delete them. Summaries, copies, and the Markdown file use what's left", "Jelöljön ki sorokat egy mentett megbeszélés átiratában, és törölje őket. Az összefoglalók, a másolatok és a Markdown-fájl a maradékot használják"),
    ("Select lines", "Sorok kijelölése"),
    ("{} lines selected", "{} sor kijelölve"),
    ("1 line selected", "1 sor kijelölve"),
    ("Delete lines…", "Sorok törlése…"),
    ("Delete {} lines", "{} sor törlése"),
    ("Delete 1 line", "1 sor törlése"),
    ("Select the lines to delete.", "Jelölje ki a törölni kívánt sorokat."),
    ("Its summary and chapters will be removed. Summarize again for a fresh one.", "Az összefoglalója és a fejezetei törlődnek. Új összefoglalóhoz futtassa újra az összegzést."),
    ("Lines could not be deleted.", "A sorokat nem sikerült törölni."),
];

#[rustfmt::skip]
pub(super) const TURKISH: &[(&str, &str)] = &[
    ("Delete transcript lines", "Döküm satırlarını sil"),
    ("Select lines in a saved meeting transcript and delete them. Summaries, copies, and the Markdown file use what's left", "Kaydedilmiş bir toplantı dökümünde satırları seçip silin. Özetler, kopyalar ve Markdown dosyası kalan kısmı kullanır"),
    ("Select lines", "Satırları seç"),
    ("{} lines selected", "{} satır seçildi"),
    ("1 line selected", "1 satır seçildi"),
    ("Delete lines…", "Satırları sil…"),
    ("Delete {} lines", "{} satırı sil"),
    ("Delete 1 line", "1 satırı sil"),
    ("Select the lines to delete.", "Silinecek satırları seçin."),
    ("Its summary and chapters will be removed. Summarize again for a fresh one.", "Özeti ve bölümleri kaldırılacak. Yenisi için tekrar özetleyin."),
    ("Lines could not be deleted.", "Satırlar silinemedi."),
];
