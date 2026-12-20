//! Labs › Turn off Hex's login service: its Labs card.
//!
//! Not yet reviewed by native speakers, like their neighbouring tables.

/// Columns: Polish, Chinese (Simplified), Japanese, German, Spanish, Ukrainian.
#[rustfmt::skip]
pub(super) const TRANSLATIONS: &[(&str, [&str; 6])] = &[
    ("Turn off Hex's login service", ["Wyłączanie usługi logowania Hex", "关闭 Hex 的登录服务", "Hex のログインサービスをオフにする", "Hex-Anmeldedienst ausschalten", "Desactivar el servicio de inicio de Hex", "Вимкнення служби входу Hex"]),
    ("Turning off Launch at login also turns off Hex's systemd service if you turned it on yourself. A Home Manager setup is left alone.", ["Wyłączenie uruchamiania po zalogowaniu wyłącza też usługę systemd Hex, jeśli włączyłeś ją sam. Konfiguracja Home Manager pozostaje bez zmian.", "关闭“登录时启动”也会关闭你自己开启的 Hex systemd 服务。Home Manager 配置保持不变。", "「ログイン時に起動」をオフにすると、自分でオンにした Hex の systemd サービスもオフになります。Home Manager の設定はそのままです。", "Wenn du „Beim Anmelden starten“ ausschaltest, wird auch der systemd-Dienst von Hex ausgeschaltet, sofern du ihn selbst eingeschaltet hast. Eine Home-Manager-Einrichtung bleibt unverändert.", "Al desactivar Iniciar al iniciar sesión también se desactiva el servicio systemd de Hex si lo activaste tú. Una configuración de Home Manager no se toca.", "Вимкнення запуску під час входу також вимикає службу systemd Hex, якщо ви ввімкнули її самі. Налаштування Home Manager не змінюється."]),
];

pub(super) const FRENCH: &[(&str, &str)] = &[
    (
        "Turn off Hex's login service",
        "Désactiver le service de connexion de Hex",
    ),
    (
        "Turning off Launch at login also turns off Hex's systemd service if you turned it on yourself. A Home Manager setup is left alone.",
        "Désactiver le lancement à la connexion désactive aussi le service systemd de Hex si vous l'avez activé vous-même. Une configuration Home Manager n'est pas modifiée.",
    ),
];

pub(super) const PORTUGUESE: &[(&str, &str)] = &[
    (
        "Turn off Hex's login service",
        "Desativar o serviço de login do Hex",
    ),
    (
        "Turning off Launch at login also turns off Hex's systemd service if you turned it on yourself. A Home Manager setup is left alone.",
        "Desativar Abrir ao iniciar sessão também desativa o serviço systemd do Hex se você mesmo o ativou. Uma configuração do Home Manager não é alterada.",
    ),
];

pub(super) const RUSSIAN: &[(&str, &str)] = &[
    (
        "Turn off Hex's login service",
        "Отключение службы входа Hex",
    ),
    (
        "Turning off Launch at login also turns off Hex's systemd service if you turned it on yourself. A Home Manager setup is left alone.",
        "Отключение запуска при входе также отключает службу systemd Hex, если вы включили её сами. Настройка Home Manager не меняется.",
    ),
];

pub(super) const HUNGARIAN: &[(&str, &str)] = &[
    (
        "Turn off Hex's login service",
        "A Hex bejelentkezési szolgáltatásának kikapcsolása",
    ),
    (
        "Turning off Launch at login also turns off Hex's systemd service if you turned it on yourself. A Home Manager setup is left alone.",
        "Az indítás bejelentkezéskor kikapcsolása a Hex systemd szolgáltatását is kikapcsolja, ha te kapcsoltad be. A Home Manager beállítás változatlan marad.",
    ),
];

pub(super) const TURKISH: &[(&str, &str)] = &[
    (
        "Turn off Hex's login service",
        "Hex'in oturum açma hizmetini kapat",
    ),
    (
        "Turning off Launch at login also turns off Hex's systemd service if you turned it on yourself. A Home Manager setup is left alone.",
        "Oturum açılışında başlatmayı kapatmak, kendiniz açtıysanız Hex'in systemd hizmetini de kapatır. Home Manager kurulumuna dokunulmaz.",
    ),
];
