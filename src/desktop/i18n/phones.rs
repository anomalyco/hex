//! Labs › Phones can dictate through this computer strings: the Labs card
//! title and summary.
//!
//! Not yet reviewed by native speakers, like their neighbouring tables.

/// Columns: Polish, Chinese (Simplified), Japanese, German, Spanish, Ukrainian.
#[rustfmt::skip]
pub(super) const TRANSLATIONS: &[(&str, [&str; 6])] = &[
    ("Phones can dictate through this computer", ["Telefony mogą dyktować przez ten komputer", "手机可通过这台电脑听写", "スマートフォンがこのコンピュータ経由で音声入力できるようにする", "Telefone können über diesen Computer diktieren", "Los teléfonos pueden dictar a través de este equipo", "Телефони можуть диктувати через цей комп'ютер"]),
    ("Let your paired phones send their dictation to this computer's Hex over your tailnet or local network and get the text back", ["Pozwól sparowanym telefonom wysyłać dyktowanie do Hex na tym komputerze przez tailnet lub sieć lokalną i odbierać tekst", "让已配对的手机通过你的 tailnet 或本地网络把听写发送到这台电脑上的 Hex，并取回文字", "ペアリングしたスマートフォンが tailnet またはローカルネットワーク経由でこのコンピュータの Hex に音声入力を送り、テキストを受け取れるようにします", "Lässt deine gekoppelten Telefone ihr Diktat über dein Tailnet oder lokales Netzwerk an Hex auf diesem Computer senden und den Text zurückbekommen", "Permite que tus teléfonos vinculados envíen su dictado a Hex en este equipo por tu tailnet o red local y reciban el texto", "Дозволяє спареним телефонам надсилати диктування до Hex на цьому комп'ютері через tailnet або локальну мережу й отримувати текст"]),
];

pub(super) const FRENCH: &[(&str, &str)] = &[
    (
        "Phones can dictate through this computer",
        "Les téléphones peuvent dicter via cet ordinateur",
    ),
    (
        "Let your paired phones send their dictation to this computer's Hex over your tailnet or local network and get the text back",
        "Permettez à vos téléphones associés d'envoyer leur dictée au Hex de cet ordinateur via votre tailnet ou réseau local et d'en recevoir le texte",
    ),
];

pub(super) const PORTUGUESE: &[(&str, &str)] = &[
    (
        "Phones can dictate through this computer",
        "Celulares podem ditar por este computador",
    ),
    (
        "Let your paired phones send their dictation to this computer's Hex over your tailnet or local network and get the text back",
        "Permite que seus celulares pareados enviem o ditado ao Hex deste computador pela sua tailnet ou rede local e recebam o texto",
    ),
];

pub(super) const RUSSIAN: &[(&str, &str)] = &[
    (
        "Phones can dictate through this computer",
        "Телефоны могут диктовать через этот компьютер",
    ),
    (
        "Let your paired phones send their dictation to this computer's Hex over your tailnet or local network and get the text back",
        "Позволяет сопряжённым телефонам отправлять диктовку в Hex на этом компьютере через tailnet или локальную сеть и получать текст",
    ),
];

pub(super) const HUNGARIAN: &[(&str, &str)] = &[
    (
        "Phones can dictate through this computer",
        "A telefonok ezen a számítógépen keresztül diktálhatnak",
    ),
    (
        "Let your paired phones send their dictation to this computer's Hex over your tailnet or local network and get the text back",
        "A párosított telefonok a tailneten vagy a helyi hálózaton át elküldhetik diktálásukat a számítógép Hexének, és visszakapják a szöveget",
    ),
];

pub(super) const TURKISH: &[(&str, &str)] = &[
    (
        "Phones can dictate through this computer",
        "Telefonlar bu bilgisayar üzerinden dikte edebilir",
    ),
    (
        "Let your paired phones send their dictation to this computer's Hex over your tailnet or local network and get the text back",
        "Eşlenmiş telefonlarınızın dikte kaydını tailnet veya yerel ağ üzerinden bu bilgisayardaki Hex'e göndermesini ve metni geri almasını sağlayın",
    ),
];
