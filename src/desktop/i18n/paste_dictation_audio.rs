//! Labs › Paste dictation audio strings: the Labs card title and summary.
//!
//! Not yet reviewed by native speakers, like their neighbouring tables.

/// Columns: Polish, Chinese (Simplified), Japanese, German, Spanish, Ukrainian.
#[rustfmt::skip]
pub(super) const TRANSLATIONS: &[(&str, [&str; 6])] = &[
    ("Paste dictation audio", ["Wklejaj dźwięk dyktowania", "粘贴听写音频", "音声入力の音声も貼り付ける", "Diktat-Audio einfügen", "Pegar audio del dictado", "Вставляти аудіо диктування"]),
    ("When you dictate into the OpenCode desktop app, Hex pastes the recording along with the words. OpenCode uses the audio when its model can listen, and the words otherwise. Nothing is saved.", ["Gdy dyktujesz w aplikacji komputerowej OpenCode, Hex wkleja nagranie razem ze słowami. OpenCode używa dźwięku, gdy jego model potrafi słuchać, a w przeciwnym razie słów. Nic nie jest zapisywane.", "当你向 OpenCode 桌面应用听写时，Hex 会将录音与文字一起粘贴。若当前模型支持音频输入，OpenCode 会使用录音，否则使用文字。不会保存任何内容。", "OpenCode デスクトップアプリに音声入力すると、Hex はテキストと一緒に録音も貼り付けます。モデルが音声を聴ける場合は OpenCode が音声を使い、そうでなければテキストを使います。何も保存されません。", "Wenn du in die OpenCode-Desktop-App diktierst, fügt Hex die Aufnahme zusammen mit den Wörtern ein. OpenCode nutzt das Audio, wenn sein Modell zuhören kann, und sonst die Wörter. Nichts wird gespeichert.", "Cuando dictas en la app de escritorio de OpenCode, Hex pega la grabación junto con las palabras. OpenCode usa el audio cuando su modelo puede escuchar y las palabras en caso contrario. No se guarda nada.", "Коли ви диктуєте в настільний застосунок OpenCode, Hex вставляє запис разом зі словами. OpenCode використовує аудіо, коли його модель може слухати, а інакше — слова. Нічого не зберігається."]),
];

pub(super) const FRENCH: &[(&str, &str)] = &[
    ("Paste dictation audio", "Coller l’audio de la dictée"),
    (
        "When you dictate into the OpenCode desktop app, Hex pastes the recording along with the words. OpenCode uses the audio when its model can listen, and the words otherwise. Nothing is saved.",
        "Lorsque vous dictez dans l’application de bureau OpenCode, Hex colle l’enregistrement avec les mots. OpenCode utilise l’audio si son modèle peut écouter, et les mots sinon. Rien n’est enregistré.",
    ),
];

pub(super) const PORTUGUESE: &[(&str, &str)] = &[
    ("Paste dictation audio", "Colar áudio do ditado"),
    (
        "When you dictate into the OpenCode desktop app, Hex pastes the recording along with the words. OpenCode uses the audio when its model can listen, and the words otherwise. Nothing is saved.",
        "Quando você dita no app para computador do OpenCode, o Hex cola a gravação junto com as palavras. O OpenCode usa o áudio quando o modelo pode ouvir e as palavras caso contrário. Nada é salvo.",
    ),
];

pub(super) const RUSSIAN: &[(&str, &str)] = &[
    ("Paste dictation audio", "Вставлять аудио диктовки"),
    (
        "When you dictate into the OpenCode desktop app, Hex pastes the recording along with the words. OpenCode uses the audio when its model can listen, and the words otherwise. Nothing is saved.",
        "Когда вы диктуете в настольное приложение OpenCode, Hex вставляет запись вместе со словами. OpenCode использует аудио, если его модель умеет слушать, и слова в противном случае. Ничего не сохраняется.",
    ),
];

pub(super) const HUNGARIAN: &[(&str, &str)] = &[
    ("Paste dictation audio", "Diktálás hangjának beillesztése"),
    (
        "When you dictate into the OpenCode desktop app, Hex pastes the recording along with the words. OpenCode uses the audio when its model can listen, and the words otherwise. Nothing is saved.",
        "Amikor az OpenCode asztali alkalmazásba diktálsz, a Hex a szavakkal együtt a hangfelvételt is beilleszti. Az OpenCode a hangot használja, ha a modellje képes hallgatni, különben a szavakat. Semmi sem kerül mentésre.",
    ),
];

pub(super) const TURKISH: &[(&str, &str)] = &[
    ("Paste dictation audio", "Dikte sesini yapıştır"),
    (
        "When you dictate into the OpenCode desktop app, Hex pastes the recording along with the words. OpenCode uses the audio when its model can listen, and the words otherwise. Nothing is saved.",
        "OpenCode masaüstü uygulamasına dikte ettiğinizde Hex kaydı sözcüklerle birlikte yapıştırır. Modeli dinleyebiliyorsa OpenCode sesi, aksi halde sözcükleri kullanır. Hiçbir şey kaydedilmez.",
    ),
];
