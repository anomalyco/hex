//! Which addresses the phone listener may bind and which peers it may
//! answer. It never binds an unspecified (`0.0.0.0`, `::`) or public
//! address: a tailnet listener binds only this computer's own tailnet
//! addresses, a local network listener only its private one, and This
//! computer only loopback (for a proxy such as `tailscale serve`).
//!
//! The addresses come from the routing table, not from interface names: a
//! UDP socket "connected" to an address sends nothing, but its local
//! address is the one this computer would send from. Tailscale routes its
//! own resolver (`100.100.100.100`, `fd7a:115c:a1e0::53`) through the
//! tailnet interface, so those probes find the tailnet addresses, and the
//! default route's source is the local network address.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, UdpSocket};

use serde::{Deserialize, Serialize};

/// Where phones reach this computer (`labs.phones_network`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PhoneNetwork {
    /// This computer's Tailscale (or compatible WireGuard) addresses.
    #[default]
    Tailnet,
    /// This computer's private home or office network address.
    LocalNetwork,
    /// Loopback only, behind a proxy you run (`tailscale serve`).
    ThisComputer,
}

impl PhoneNetwork {
    #[cfg(test)]
    pub const ALL: [Self; 3] = [Self::Tailnet, Self::LocalNetwork, Self::ThisComputer];
    pub const NAMES: &'static [&'static str] = &["tailnet", "local_network", "this_computer"];

    pub fn name(self) -> &'static str {
        match self {
            Self::Tailnet => "tailnet",
            Self::LocalNetwork => "local_network",
            Self::ThisComputer => "this_computer",
        }
    }
}

/// Tailscale's address ranges: `100.64.0.0/10` (shared with carrier-grade
/// NAT) and `fd7a:115c:a1e0::/48`.
pub fn is_tailnet(ip: IpAddr) -> bool {
    match canonical(ip) {
        IpAddr::V4(ip) => {
            let [a, b, ..] = ip.octets();
            a == 100 && (64..128).contains(&b)
        }
        IpAddr::V6(ip) => {
            let segments = ip.segments();
            segments[0] == 0xfd7a && segments[1] == 0x115c && segments[2] == 0xa1e0
        }
    }
}

/// A private local network address: `10/8`, `172.16/12`, `192.168/16`, or
/// an IPv6 unique local address (`fc00::/7`). Link-local addresses need an
/// interface scope to bind and are left out.
pub fn is_local_network(ip: IpAddr) -> bool {
    match canonical(ip) {
        IpAddr::V4(ip) => ip.is_private(),
        IpAddr::V6(ip) => (ip.segments()[0] & 0xfe00) == 0xfc00 && !is_tailnet(IpAddr::V6(ip)),
    }
}

/// Whether a connection from `peer` may be answered on `network`.
pub fn peer_allowed(network: PhoneNetwork, peer: IpAddr) -> bool {
    let peer = canonical(peer);
    match network {
        PhoneNetwork::Tailnet => is_tailnet(peer),
        PhoneNetwork::LocalNetwork => is_local_network(peer),
        PhoneNetwork::ThisComputer => peer.is_loopback(),
    }
}

/// Whether `ip` may be bound for `network`: never unspecified, never a
/// public address, never outside the network's own ranges.
pub fn bindable(network: PhoneNetwork, ip: IpAddr) -> bool {
    let ip = canonical(ip);
    !ip.is_unspecified() && !ip.is_multicast() && peer_allowed(network, ip)
}

/// This computer's addresses for `network` right now. Empty when there is
/// none, such as Tailscale being down or no private network. A tailnet's
/// IPv4 address counts only beside its `fd7a:115c:a1e0::/48` sibling, so a
/// carrier's `100.64/10` address on the Wi-Fi is never taken for a tailnet.
pub fn addresses(network: PhoneNetwork) -> Vec<IpAddr> {
    addresses_from(network, source_for)
}

fn addresses_from(network: PhoneNetwork, source: impl Fn(IpAddr) -> Option<IpAddr>) -> Vec<IpAddr> {
    let found: Vec<IpAddr> = match network {
        PhoneNetwork::ThisComputer => vec![IpAddr::V4(Ipv4Addr::LOCALHOST)],
        PhoneNetwork::Tailnet => {
            let v6 = source(IpAddr::V6(Ipv6Addr::new(
                0xfd7a, 0x115c, 0xa1e0, 0, 0, 0, 0, 0x53,
            )))
            .filter(|ip| is_tailnet(*ip));
            let v4 = source(IpAddr::V4(Ipv4Addr::new(100, 100, 100, 100)))
                .filter(|ip| is_tailnet(*ip) && v6.is_some());
            v4.into_iter().chain(v6).collect()
        }
        PhoneNetwork::LocalNetwork => [
            IpAddr::V4(Ipv4Addr::new(192, 0, 2, 1)),
            IpAddr::V6(Ipv6Addr::new(0x2001, 0xdb8, 0, 0, 0, 0, 0, 1)),
        ]
        .into_iter()
        .filter_map(&source)
        .collect(),
    };
    let mut addresses = Vec::new();
    for ip in found.into_iter().map(canonical) {
        if bindable(network, ip) && !addresses.contains(&ip) {
            addresses.push(ip);
        }
    }
    addresses
}

/// The source address the routing table picks for `target`. Connecting a
/// UDP socket sends no packet.
fn source_for(target: IpAddr) -> Option<IpAddr> {
    let any: SocketAddr = match target {
        IpAddr::V4(_) => (Ipv4Addr::UNSPECIFIED, 0).into(),
        IpAddr::V6(_) => (Ipv6Addr::UNSPECIFIED, 0).into(),
    };
    let socket = UdpSocket::bind(any).ok()?;
    socket.connect((target, 9)).ok()?;
    let local = socket.local_addr().ok()?.ip();
    (!local.is_unspecified()).then_some(local)
}

/// `::ffff:a.b.c.d` read as `a.b.c.d`.
pub fn canonical(ip: IpAddr) -> IpAddr {
    match ip {
        IpAddr::V6(v6) => v6.to_ipv4_mapped().map_or(IpAddr::V6(v6), IpAddr::V4),
        ip => ip,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ip(text: &str) -> IpAddr {
        text.parse().unwrap()
    }

    #[test]
    fn tailnet_ranges_are_exactly_tailscales() {
        for inside in [
            "100.64.0.1",
            "100.101.102.103",
            "100.127.255.254",
            "fd7a:115c:a1e0::1",
            "fd7a:115c:a1e0:ab12::99",
        ] {
            assert!(is_tailnet(ip(inside)), "{inside}");
        }
        for outside in [
            "100.63.255.255",
            "100.128.0.1",
            "10.0.0.1",
            "8.8.8.8",
            "fd7a:115c:a1e1::1",
            "fd00::1",
            "::1",
            "127.0.0.1",
        ] {
            assert!(!is_tailnet(ip(outside)), "{outside}");
        }
        assert!(is_tailnet(ip("::ffff:100.100.1.1")));
    }

    #[test]
    fn local_network_means_private_ranges_only() {
        for inside in [
            "10.1.2.3",
            "172.16.0.1",
            "172.31.255.255",
            "192.168.1.20",
            "fd12:3456::1",
            "fc00::1",
        ] {
            assert!(is_local_network(ip(inside)), "{inside}");
        }
        for outside in [
            "172.32.0.1",
            "192.169.0.1",
            "100.100.1.1",
            "8.8.8.8",
            "1.1.1.1",
            "169.254.1.1",
            "fe80::1",
            "2001:db8::1",
            "fd7a:115c:a1e0::1",
            "127.0.0.1",
            "::1",
            "0.0.0.0",
        ] {
            assert!(!is_local_network(ip(outside)), "{outside}");
        }
    }

    #[test]
    fn peers_must_come_from_the_chosen_network() {
        assert!(peer_allowed(PhoneNetwork::Tailnet, ip("100.90.1.2")));
        assert!(!peer_allowed(PhoneNetwork::Tailnet, ip("192.168.1.5")));
        assert!(!peer_allowed(PhoneNetwork::Tailnet, ip("127.0.0.1")));
        assert!(!peer_allowed(PhoneNetwork::Tailnet, ip("203.0.113.9")));
        assert!(peer_allowed(PhoneNetwork::LocalNetwork, ip("192.168.1.5")));
        assert!(peer_allowed(
            PhoneNetwork::LocalNetwork,
            ip("::ffff:10.0.0.7")
        ));
        assert!(!peer_allowed(PhoneNetwork::LocalNetwork, ip("100.90.1.2")));
        assert!(!peer_allowed(PhoneNetwork::LocalNetwork, ip("203.0.113.9")));
        assert!(peer_allowed(PhoneNetwork::ThisComputer, ip("127.0.0.1")));
        assert!(peer_allowed(PhoneNetwork::ThisComputer, ip("::1")));
        assert!(!peer_allowed(PhoneNetwork::ThisComputer, ip("192.168.1.5")));
        assert!(!peer_allowed(PhoneNetwork::ThisComputer, ip("100.90.1.2")));
    }

    #[test]
    fn nothing_unspecified_or_public_is_ever_bindable() {
        for network in [
            PhoneNetwork::Tailnet,
            PhoneNetwork::LocalNetwork,
            PhoneNetwork::ThisComputer,
        ] {
            for never in [
                "0.0.0.0",
                "::",
                "8.8.8.8",
                "203.0.113.9",
                "2606:4700::1111",
                "224.0.0.1",
                "ff02::1",
            ] {
                assert!(!bindable(network, ip(never)), "{network:?} {never}");
            }
        }
        assert!(!bindable(PhoneNetwork::Tailnet, ip("127.0.0.1")));
        assert!(!bindable(PhoneNetwork::LocalNetwork, ip("127.0.0.1")));
    }

    #[test]
    fn a_carrier_nat_address_without_a_tailnet_ipv6_sibling_is_not_a_tailnet() {
        let carrier = |target: IpAddr| match target {
            IpAddr::V4(_) => Some(ip("100.70.1.2")),
            IpAddr::V6(_) => Some(ip("2001:db8::5")),
        };
        assert!(addresses_from(PhoneNetwork::Tailnet, carrier).is_empty());
        let tailnet = |target: IpAddr| match target {
            IpAddr::V4(_) => Some(ip("100.70.1.2")),
            IpAddr::V6(_) => Some(ip("fd7a:115c:a1e0::77")),
        };
        assert_eq!(
            addresses_from(PhoneNetwork::Tailnet, tailnet),
            vec![ip("100.70.1.2"), ip("fd7a:115c:a1e0::77")]
        );
    }

    #[test]
    fn local_network_takes_only_private_default_route_sources() {
        let home = |target: IpAddr| match target {
            IpAddr::V4(_) => Some(ip("192.168.1.20")),
            IpAddr::V6(_) => Some(ip("2a01:4f8::20")),
        };
        assert_eq!(
            addresses_from(PhoneNetwork::LocalNetwork, home),
            vec![ip("192.168.1.20")]
        );
        let public = |_: IpAddr| Some(ip("203.0.113.9"));
        assert!(addresses_from(PhoneNetwork::LocalNetwork, public).is_empty());
        // An exit node routes everything through the tailnet; that is not a
        // local network.
        let exit_node = |_: IpAddr| Some(ip("100.70.1.2"));
        assert!(addresses_from(PhoneNetwork::LocalNetwork, exit_node).is_empty());
        assert!(addresses_from(PhoneNetwork::LocalNetwork, |_| None).is_empty());
    }

    #[test]
    fn this_computer_is_loopback_only() {
        assert_eq!(
            addresses_from(PhoneNetwork::ThisComputer, |_| Some(ip("192.168.1.20"))),
            vec![ip("127.0.0.1")]
        );
    }
}
