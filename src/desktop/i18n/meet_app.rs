//! Labs › Google Meet speaker names strings: the Labs card title
//! and summary.
//!
//! Not yet reviewed by native speakers, like their neighbouring tables.

/// Columns: Polish, Chinese (Simplified), Japanese, German, Spanish, Ukrainian.
#[rustfmt::skip]
pub(super) const TRANSLATIONS: &[(&str, [&str; 6])] = &[
    ("Google Meet speaker names", ["Nazwy mówców w aplikacji Google Meet", "Google Meet 应用中的说话人姓名", "Google Meet アプリでの話者名", "Sprechernamen in der Google Meet-App", "Nombres de hablantes en la app de Google Meet", "Імена мовців у застосунку Google Meet"]),
    ("Name remote speakers in calls you take in the installed Google Meet app, from who its window shows speaking", ["Nazywaj zdalnych mówców w rozmowach prowadzonych w zainstalowanej aplikacji Google Meet na podstawie tego, kogo jej okno pokazuje jako mówiącego", "根据已安装的 Google Meet 应用窗口显示的发言者，为通话中的远程说话人命名", "インストールした Google Meet アプリでの通話で、ウィンドウに話している人として表示された人からリモートの話者に名前を付けます", "Benennt entfernte Sprecher in Anrufen in der installierten Google Meet-App danach, wen ihr Fenster als sprechend zeigt", "Pone nombre a los hablantes remotos en las llamadas de la app de Google Meet instalada, según a quién muestra hablando su ventana", "Називає віддалених мовців у дзвінках у встановленому застосунку Google Meet за тим, кого його вікно показує як мовця"]),
];

pub(super) const FRENCH: &[(&str, &str)] = &[
    (
        "Google Meet speaker names",
        "Noms des intervenants dans l'app Google Meet",
    ),
    (
        "Name remote speakers in calls you take in the installed Google Meet app, from who its window shows speaking",
        "Nommez les intervenants distants des appels passés dans l'app Google Meet installée, d'après la personne que sa fenêtre montre en train de parler",
    ),
];

pub(super) const PORTUGUESE: &[(&str, &str)] = &[
    (
        "Google Meet speaker names",
        "Nomes de quem fala no app Google Meet",
    ),
    (
        "Name remote speakers in calls you take in the installed Google Meet app, from who its window shows speaking",
        "Dê nome a quem fala remotamente nas chamadas do app Google Meet instalado, a partir de quem a janela dele mostra falando",
    ),
];

pub(super) const RUSSIAN: &[(&str, &str)] = &[
    (
        "Google Meet speaker names",
        "Имена говорящих в приложении Google Meet",
    ),
    (
        "Name remote speakers in calls you take in the installed Google Meet app, from who its window shows speaking",
        "Называть удалённых говорящих в звонках в установленном приложении Google Meet по тому, кого его окно показывает говорящим",
    ),
];

pub(super) const HUNGARIAN: &[(&str, &str)] = &[
    (
        "Google Meet speaker names",
        "Beszélők neve a Google Meet alkalmazásban",
    ),
    (
        "Name remote speakers in calls you take in the installed Google Meet app, from who its window shows speaking",
        "Megnevezi a távoli beszélőket a telepített Google Meet alkalmazásban folytatott hívásokban az alapján, hogy az ablaka kit mutat beszélőként",
    ),
];

pub(super) const TURKISH: &[(&str, &str)] = &[
    (
        "Google Meet speaker names",
        "Google Meet uygulamasında konuşmacı adları",
    ),
    (
        "Name remote speakers in calls you take in the installed Google Meet app, from who its window shows speaking",
        "Yüklü Google Meet uygulamasındaki görüşmelerde uzak konuşmacıları, penceresinin konuşuyor gösterdiği kişiye göre adlandırın",
    ),
];
