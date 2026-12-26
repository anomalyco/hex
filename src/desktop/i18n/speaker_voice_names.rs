//! Labs › Name voices from call apps: its Labs card.
//!
//! Not yet reviewed by native speakers, like their neighbouring tables.

/// Columns: Polish, Chinese (Simplified), Japanese, German, Spanish, Ukrainian.
#[rustfmt::skip]
pub(super) const TRANSLATIONS: &[(&str, [&str; 6])] = &[
    ("Name voices from call apps", ["Nazywaj głosy na podstawie aplikacji do rozmów", "用通话应用中的姓名标注声音", "通話アプリの名前で声に名前を付ける", "Stimmen mit Namen aus Anruf-Apps benennen", "Nombrar voces con la app de llamadas", "Називати голоси з програм для дзвінків"]),
    ("With Speaker names and Speaker diarization on, give a named speaker's other lines in the same voice their name instead of Them", ["Gdy Imiona rozmówców i Rozróżnianie rozmówców są włączone, inne wypowiedzi tym samym głosem dostają imię rozmówcy zamiast Rozmówcy", "开启发言人姓名和发言人分离后，同一声音的其他发言会显示该发言人的姓名，而不是对方", "話者名と話者の識別がオンのとき、名前の付いた話者と同じ声の他の発言にも相手ではなくその名前を付けます", "Mit Sprechernamen und Sprechertrennung bekommen weitere Zeilen mit derselben Stimme den Namen der Person statt Andere", "Con Nombres de quienes hablan y Separación de interlocutores activados, las demás líneas con la misma voz reciben su nombre en lugar de Ellos", "Коли увімкнено Імена мовців і Розрізнення мовців, інші репліки тим самим голосом отримують ім’я мовця замість Співрозмовники"]),
];

pub(super) const FRENCH: &[(&str, &str)] = &[
    (
        "Name voices from call apps",
        "Nommer les voix d'après l'appli d'appel",
    ),
    (
        "With Speaker names and Speaker diarization on, give a named speaker's other lines in the same voice their name instead of Them",
        "Avec Noms des intervenants et Séparation des intervenants activés, les autres lignes de la même voix reçoivent le nom de l'intervenant au lieu de Eux",
    ),
];

pub(super) const PORTUGUESE: &[(&str, &str)] = &[
    (
        "Name voices from call apps",
        "Nomear vozes pelo app de chamadas",
    ),
    (
        "With Speaker names and Speaker diarization on, give a named speaker's other lines in the same voice their name instead of Them",
        "Com Nomes de quem fala e Separação de quem fala ativados, as outras falas com a mesma voz recebem o nome da pessoa em vez de Outros",
    ),
];

pub(super) const RUSSIAN: &[(&str, &str)] = &[
    (
        "Name voices from call apps",
        "Называть голоса по приложению для звонков",
    ),
    (
        "With Speaker names and Speaker diarization on, give a named speaker's other lines in the same voice their name instead of Them",
        "Когда включены Имена говорящих и Разделение говорящих, другие реплики тем же голосом получают имя говорящего вместо Собеседники",
    ),
];

pub(super) const HUNGARIAN: &[(&str, &str)] = &[
    (
        "Name voices from call apps",
        "Hangok elnevezése a hívásalkalmazásból",
    ),
    (
        "With Speaker names and Speaker diarization on, give a named speaker's other lines in the same voice their name instead of Them",
        "Ha a Beszélők neve és a Beszélők szétválasztása be van kapcsolva, az azonos hangú többi sor a beszélő nevét kapja A többiek helyett",
    ),
];

pub(super) const TURKISH: &[(&str, &str)] = &[
    (
        "Name voices from call apps",
        "Sesleri arama uygulamasındaki adlarla adlandır",
    ),
    (
        "With Speaker names and Speaker diarization on, give a named speaker's other lines in the same voice their name instead of Them",
        "Konuşmacı adları ve Konuşmacı ayrıştırma açıkken, aynı sesteki diğer satırlar Onlar yerine konuşmacının adını alır",
    ),
];
