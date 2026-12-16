//! Request validation shared by the local API's HTTP paths.

/// A `Host` this machine's loopback API answers to: `127.0.0.1`, `localhost`, or `[::1]`,
/// with any port.
pub(super) fn loopback_host(host: &str) -> bool {
    let host = host.trim();
    let valid_port = |port: &str| !port.is_empty() && port.bytes().all(|b| b.is_ascii_digit());
    let name = match host.strip_prefix('[') {
        Some(rest) => match rest.split_once(']') {
            Some((name, "")) => name,
            Some((name, after)) => match after.strip_prefix(':') {
                Some(port) if valid_port(port) => name,
                _ => return false,
            },
            None => return false,
        },
        None => match host.rsplit_once(':') {
            Some((name, port)) if valid_port(port) => name,
            Some(_) => return false,
            None => host,
        },
    };
    matches!(
        name.to_ascii_lowercase().as_str(),
        "127.0.0.1" | "localhost" | "::1"
    )
}

/// Compares two bearers without returning early on the first different byte.
pub(super) fn constant_time_eq(left: &str, right: &str) -> bool {
    let (left, right) = (left.as_bytes(), right.as_bytes());
    left.len() == right.len()
        && left
            .iter()
            .zip(right)
            .fold(0_u8, |acc, (a, b)| acc | (a ^ b))
            == 0
}
