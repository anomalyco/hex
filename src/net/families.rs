//! Addresses in alternating families, IPv6 then IPv4 then IPv6 … (#3861).
//!
//! ureq tries a host's addresses in the order the system lists them and
//! splits the connect timeout between them, halving it each time. Windows
//! lists every IPv6 address of a host like huggingface.co before any IPv4
//! one, so on a network whose IPv6 route to that host is down (while other
//! IPv6 hosts work) the IPv6 tries used almost all of the 15 s and the first
//! IPv4 address got a few milliseconds. Alternating the families, as
//! browsers and curl do (RFC 8305 §4), gives the other family the second
//! try and a quarter of the budget.

use std::net::SocketAddr;

use ureq::unversioned::resolver::{DefaultResolver, ResolvedSocketAddrs, Resolver};
use ureq::unversioned::transport::NextTimeout;

/// Resolves as ureq does, then alternates address families ([`interleave`]).
#[derive(Debug, Default)]
pub struct Interleaved;

impl Resolver for Interleaved {
    fn resolve(
        &self,
        uri: &ureq::http::Uri,
        config: &ureq::config::Config,
        timeout: NextTimeout,
    ) -> Result<ResolvedSocketAddrs, ureq::Error> {
        let resolved = DefaultResolver::default().resolve(uri, config, timeout)?;
        let listed: Vec<SocketAddr> = resolved.iter().copied().collect();
        let mut out = self.empty();
        for address in interleave(&listed) {
            out.push(address);
        }
        Ok(out)
    }
}

/// `addresses` alternating between families, starting with the family the
/// system listed first and keeping its order within each family.
pub fn interleave(addresses: &[SocketAddr]) -> Vec<SocketAddr> {
    let Some(first) = addresses.first() else {
        return Vec::new();
    };
    let (mut preferred, mut other): (Vec<SocketAddr>, Vec<SocketAddr>) = addresses
        .iter()
        .copied()
        .partition(|address| address.is_ipv6() == first.is_ipv6());
    preferred.reverse();
    other.reverse();
    let mut out = Vec::with_capacity(addresses.len());
    while !preferred.is_empty() || !other.is_empty() {
        out.extend(preferred.pop());
        out.extend(other.pop());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v4(last: u8) -> SocketAddr {
        SocketAddr::from(([13, 35, 202, last], 443))
    }

    fn v6(last: u16) -> SocketAddr {
        SocketAddr::from(([0x2600, 0x9000, 0, 0, 0, 0, 0, last], 443))
    }

    #[test]
    fn ipv6_first_lists_alternate_with_ipv4_second() {
        let listed = [v6(1), v6(2), v6(3), v6(4), v4(1), v4(2)];
        assert_eq!(
            interleave(&listed),
            [v6(1), v4(1), v6(2), v4(2), v6(3), v6(4)]
        );
    }

    #[test]
    fn ipv4_first_lists_keep_ipv4_first() {
        let listed = [v4(1), v4(2), v6(1)];
        assert_eq!(interleave(&listed), [v4(1), v6(1), v4(2)]);
    }

    #[test]
    fn one_family_keeps_its_order() {
        assert_eq!(interleave(&[v4(2), v4(1)]), [v4(2), v4(1)]);
        assert!(interleave(&[]).is_empty());
    }
}
