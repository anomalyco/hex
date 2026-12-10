//! Labs › Phones can dictate through this computer: paired phones send
//! their dictation audio to this computer's Hex over a tailnet or the local
//! network and get the text back, transcribed on the model dictation holds.
//!
//! The listener and its routes are `crate::local_api::phones`; this module
//! owns where it may listen (`network`), the paired phones (`registry`),
//! the published settings, the address and `Host` names phones use, and
//! `hex phones` (`cli`). The wire protocol is `docs/phones.md`.

use std::net::{IpAddr, SocketAddr};
use std::sync::RwLock;

use crate::app_settings::LabsSettings;

mod cli;
pub mod network;
pub mod registry;

pub use self::cli::{PhonesCommand, run};
pub use self::network::PhoneNetwork;

/// `labs.phones_port`'s default.
pub const DEFAULT_PORT: u16 = 47831;

/// The phone listener's settings, as the running app last applied them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Settings {
    pub network: PhoneNetwork,
    pub port: u16,
    /// `labs.phones_url`: the address phones are told to use instead of
    /// this computer's own, such as a `tailscale serve` HTTPS name.
    pub url: Option<String>,
}

impl Settings {
    pub fn from_labs(labs: &LabsSettings) -> Self {
        Self {
            network: labs.phones_network,
            port: labs.phones_port,
            url: Some(labs.phones_url.trim())
                .filter(|url| !url.is_empty())
                .map(str::to_owned),
        }
    }
}

static SETTINGS: RwLock<Option<Settings>> = RwLock::new(None);

/// Publishes the saved phone listener settings (each settings apply).
pub fn apply(labs: &LabsSettings) {
    *SETTINGS.write().unwrap_or_else(|error| error.into_inner()) = Some(Settings::from_labs(labs));
}

pub fn settings() -> Settings {
    SETTINGS
        .read()
        .unwrap_or_else(|error| error.into_inner())
        .clone()
        .unwrap_or_else(|| Settings::from_labs(&LabsSettings::default()))
}

/// Whether `url` may be saved as `labs.phones_url`: empty, or an `http` or
/// `https` URL with a host and nothing after it but a port.
pub fn url_problem(url: &str) -> Option<&'static str> {
    let url = url.trim();
    if url.is_empty() {
        return None;
    }
    let Ok(parsed) = url::Url::parse(url) else {
        return Some("must be an http:// or https:// address");
    };
    if !matches!(parsed.scheme(), "http" | "https") || parsed.host_str().is_none() {
        return Some("must be an http:// or https:// address");
    }
    if parsed.path() != "/" || parsed.query().is_some() || !parsed.username().is_empty() {
        return Some("must be only a scheme, a host, and an optional port");
    }
    None
}

/// The addresses phones are told to use: `labs.phones_url` when set,
/// otherwise this computer's own address on the chosen network.
pub fn phone_urls(settings: &Settings, addresses: &[IpAddr]) -> Vec<String> {
    if let Some(url) = &settings.url {
        return vec![url.trim_end_matches('/').to_owned()];
    }
    if settings.network == PhoneNetwork::ThisComputer {
        // Loopback is no address for a phone; a proxy's address is needed.
        return Vec::new();
    }
    addresses
        .iter()
        .map(|ip| format!("http://{}", SocketAddr::new(*ip, settings.port)))
        .collect()
}

/// The text the pairing QR code holds.
pub fn pairing_link(url: &str, code: &str) -> String {
    let query: String = url::form_urlencoded::Serializer::new(String::new())
        .append_pair("url", url)
        .append_pair("code", code)
        .finish();
    format!("hex-pair://v1?{query}")
}

/// Whether a phone request's `Host` names this listener: one of the
/// addresses it is bound to (with its port, if one is given), or the host
/// of `labs.phones_url` (a proxy may use its own port).
pub fn host_allowed(host: &str, bound: &[SocketAddr], url: Option<&str>) -> bool {
    let Some((name, port)) = split_host(host) else {
        return false;
    };
    if let Ok(ip) = name.parse::<IpAddr>() {
        let ip = network::canonical(ip);
        return bound.iter().any(|address| {
            network::canonical(address.ip()) == ip && port.is_none_or(|port| port == address.port())
        });
    }
    url.and_then(|url| url::Url::parse(url).ok())
        .and_then(|url| url.host_str().map(str::to_ascii_lowercase))
        .is_some_and(|allowed| allowed == name.to_ascii_lowercase())
}

/// `name[:port]` or `[v6][:port]`.
fn split_host(host: &str) -> Option<(&str, Option<u16>)> {
    let host = host.trim();
    if host.is_empty() {
        return None;
    }
    if let Some(rest) = host.strip_prefix('[') {
        let (name, after) = rest.split_once(']')?;
        return match after {
            "" => Some((name, None)),
            after => Some((name, Some(after.strip_prefix(':')?.parse().ok()?))),
        };
    }
    match host.rsplit_once(':') {
        Some((name, port)) if !name.contains(':') => Some((name, Some(port.parse().ok()?))),
        Some(_) => None,
        None => Some((host, None)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bound() -> Vec<SocketAddr> {
        vec![
            "100.101.1.2:47831".parse().unwrap(),
            "[fd7a:115c:a1e0::9]:47831".parse().unwrap(),
        ]
    }

    #[test]
    fn host_must_name_a_bound_address_or_the_phone_url() {
        let bound = bound();
        for allowed in [
            "100.101.1.2",
            "100.101.1.2:47831",
            "[fd7a:115c:a1e0::9]:47831",
            "[fd7a:115c:a1e0::9]",
        ] {
            assert!(host_allowed(allowed, &bound, None), "{allowed}");
        }
        for refused in [
            "",
            "100.101.1.2:80",
            "100.101.1.3:47831",
            "127.0.0.1:47831",
            "localhost:47831",
            "evil.example",
            "evil.example:47831",
            "fd7a:115c:a1e0::9",
            "[fd7a:115c:a1e0::9]:x",
            "mac.tail1234.ts.net",
        ] {
            assert!(!host_allowed(refused, &bound, None), "{refused}");
        }
        let url = Some("https://mac.tail1234.ts.net");
        assert!(host_allowed("mac.tail1234.ts.net", &bound, url));
        assert!(host_allowed("MAC.tail1234.ts.net:443", &bound, url));
        assert!(!host_allowed("other.tail1234.ts.net", &bound, url));
    }

    #[test]
    fn phones_are_told_the_proxy_address_or_this_computers_own() {
        let mut settings = Settings {
            network: PhoneNetwork::Tailnet,
            port: 47831,
            url: None,
        };
        let addresses = [
            "100.101.1.2".parse().unwrap(),
            "fd7a:115c:a1e0::9".parse().unwrap(),
        ];
        assert_eq!(
            phone_urls(&settings, &addresses),
            [
                "http://100.101.1.2:47831",
                "http://[fd7a:115c:a1e0::9]:47831"
            ]
        );
        settings.network = PhoneNetwork::ThisComputer;
        assert!(phone_urls(&settings, &["127.0.0.1".parse().unwrap()]).is_empty());
        settings.url = Some("https://mac.tail1234.ts.net/".into());
        assert_eq!(phone_urls(&settings, &[]), ["https://mac.tail1234.ts.net"]);
    }

    #[test]
    fn the_phone_url_is_only_a_scheme_host_and_port() {
        assert_eq!(url_problem(""), None);
        assert_eq!(url_problem("https://mac.tail1234.ts.net"), None);
        assert_eq!(url_problem("http://100.101.1.2:8080/"), None);
        for bad in [
            "mac.local",
            "ftp://mac.local",
            "https://mac.local/hex",
            "https://me@mac.local",
            "https://mac.local/?a=1",
        ] {
            assert!(url_problem(bad).is_some(), "{bad}");
        }
    }

    #[test]
    fn the_pairing_link_encodes_the_address_and_code() {
        assert_eq!(
            pairing_link("http://[fd7a::9]:47831", "ABCDE-FGHJK"),
            "hex-pair://v1?url=http%3A%2F%2F%5Bfd7a%3A%3A9%5D%3A47831&code=ABCDE-FGHJK"
        );
    }
}
