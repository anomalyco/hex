//! The address the phone posts to and the setup link that carries it: discovery over the
//! LAN and USB, URL normalization, and the token check that guards each request.

use super::*;

/// Constant-time comparison for bearer tokens so timing does not leak token bytes.
pub fn constant_time_eq(provided: &str, expected: &str) -> bool {
    let a = provided.as_bytes();
    let b = expected.as_bytes();
    if b.is_empty() {
        return false;
    }
    let mut diff = (a.len() ^ b.len()) as u8;
    for (i, &expected_byte) in b.iter().enumerate() {
        let provided_byte = a.get(i).copied().unwrap_or(0);
        diff |= provided_byte ^ expected_byte;
    }
    diff == 0 && a.len() == b.len()
}

pub(super) fn bearer_token(header: &str) -> Option<&str> {
    header.lines().skip(1).find_map(|line| {
        let (k, v) = line.split_once(':')?;
        if !k.trim().eq_ignore_ascii_case("authorization") {
            return None;
        }
        let v = v.trim();
        let rest = v
            .strip_prefix("Bearer ")
            .or_else(|| v.strip_prefix("bearer "))?;
        let tok = rest.trim();
        (!tok.is_empty()).then_some(tok)
    })
}

/// Discovers this Mac's candidate Scrawl ingest base URLs on `port`: Tailscale IPv4 first,
/// followed by `en0` / `en1` LAN IPs.
pub fn discover_default_ingest_urls(port: u16) -> Vec<String> {
    let mut urls = Vec::new();
    let push_ip = |urls: &mut Vec<String>, raw: &str| {
        for line in raw.lines() {
            let ip = line.trim();
            if !ip.is_empty()
                && ip
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b".-".contains(&b))
            {
                let candidate = format!("http://{ip}:{port}");
                if !urls.contains(&candidate) {
                    urls.push(candidate);
                }
            }
        }
    };

    for bin in [
        "/Applications/Tailscale.app/Contents/MacOS/Tailscale",
        "tailscale",
    ] {
        let mut ts_cmd = Command::new(bin);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            ts_cmd.creation_flags(0x0800_0000);
        }
        if let Ok(out) = ts_cmd.args(["ip", "-4"]).output()
            && out.status.success()
        {
            push_ip(&mut urls, &String::from_utf8_lossy(&out.stdout));
            if !urls.is_empty() {
                break;
            }
        }
    }

    for iface in ["en0", "en1"] {
        if let Ok(out) = Command::new("/usr/sbin/ipconfig")
            .args(["getifaddr", iface])
            .output()
            && out.status.success()
        {
            push_ip(&mut urls, &String::from_utf8_lossy(&out.stdout));
        }
    }
    urls
}

fn normalize_http_base_url(raw: &str) -> Result<String> {
    let trimmed = raw.trim().trim_end_matches('/');
    let lower = trimmed.to_ascii_lowercase();
    let rest = lower
        .strip_prefix("http://")
        .or_else(|| lower.strip_prefix("https://"))
        .with_context(|| format!("Base URL must start with http:// or https://: {raw}"))?;
    ensure!(
        !rest.is_empty() && !rest.starts_with('/'),
        "Base URL is missing a host: {raw}"
    );
    Ok(trimmed.to_owned())
}

/// Formats `<scheme>://scrawl?url=<urlencoded base>[&url=<second>]&token=<token>[&session=ses_…]`.
pub fn format_setup_link(
    scheme: &str,
    urls: &[String],
    token: &str,
    session: Option<&str>,
) -> Result<String> {
    let scheme = scheme.trim().trim_end_matches("://").trim_end_matches(':');
    ensure!(
        !scheme.is_empty()
            && scheme
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"+-.".contains(&b)),
        "Invalid URL scheme: {scheme}"
    );
    let token = token.trim();
    ensure!(!token.is_empty(), "Missing ingest token");

    let mut clean_urls = Vec::new();
    for raw in urls {
        let normalized = normalize_http_base_url(raw)?;
        if !clean_urls.contains(&normalized) {
            clean_urls.push(normalized);
        }
    }
    ensure!(
        !clean_urls.is_empty(),
        "At least one http:// or https:// base URL is required"
    );

    let mut query = Vec::with_capacity(clean_urls.len() + 2);
    for url in &clean_urls {
        query.push(format!("url={}", crate::handoff::query_escape(url)));
    }
    query.push(format!("token={}", crate::handoff::query_escape(token)));
    if let Some(session) = session.map(str::trim).filter(|s| !s.is_empty()) {
        query.push(format!("session={}", crate::handoff::query_escape(session)));
    }
    Ok(format!("{scheme}://scrawl?{}", query.join("&")))
}
