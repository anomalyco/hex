//! The proxy for a URL, as the computer would choose it: the standard
//! environment variables first on every OS, then the system's settings
//! (Windows: WinINet's per-user settings, a PAC file or WPAD, then WinHTTP's
//! machine proxy; macOS: the network's proxy settings). Linux has only the
//! environment variables. Answers are kept for a minute per scheme and host,
//! since WPAD can take seconds. Old answers are evicted, and at most 256
//! hosts are kept even when transformations contact new hosts continuously.

use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

#[cfg(target_os = "macos")]
mod macos;
#[cfg(windows)]
mod windows;

const KEEP: Duration = Duration::from_secs(60);
const MAX_ANSWERS: usize = 256;

/// Each scheme and host's proxy, and when it was looked up.
type Answers = HashMap<String, (Instant, Option<String>)>;

static ANSWERS: LazyLock<Mutex<Answers>> = LazyLock::new(Mutex::default);

/// The proxy for `url`, or `None` to connect directly.
pub fn proxy_for(url: &str) -> Option<ureq::Proxy> {
    let parsed = url::Url::parse(url).ok()?;
    let host = parsed.host_str()?.to_owned();
    let key = format!("{}://{host}", parsed.scheme());
    let cached = ANSWERS
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .get(&key)
        .filter(|(at, _)| at.elapsed() < KEEP)
        .map(|(_, proxy)| proxy.clone());
    let proxy = match cached {
        Some(proxy) => proxy,
        None => {
            let (source, proxy) = resolve(&parsed, &host);
            match &proxy {
                Some(proxy) => {
                    tracing::info!(
                        host,
                        proxy = %redact(proxy),
                        source = source.as_str(),
                        "using a proxy"
                    );
                }
                // Only a setting's answer is worth a line: with no proxy
                // settings at all, hosts stay out of the log (a transform's
                // `fetch` goes through here too).
                None if source != Source::NoSettings => {
                    tracing::info!(host, source = source.as_str(), "connecting without a proxy");
                }
                None => {}
            }
            remember(
                &mut ANSWERS.lock().unwrap_or_else(|error| error.into_inner()),
                key,
                proxy.clone(),
                Instant::now(),
            );
            proxy
        }
    };
    let proxy = proxy?;
    match ureq::Proxy::new(&proxy) {
        Ok(proxy) => Some(proxy),
        Err(error) => {
            tracing::warn!(%error, proxy = %redact(&proxy), "ignoring a proxy Hex can't use");
            None
        }
    }
}

fn remember(answers: &mut Answers, key: String, proxy: Option<String>, now: Instant) {
    answers.retain(|_, (at, _)| now.saturating_duration_since(*at) < KEEP);
    if answers.len() >= MAX_ANSWERS && !answers.contains_key(&key) {
        let oldest = answers
            .iter()
            .min_by_key(|(_, (at, _))| *at)
            .map(|(key, _)| key.clone());
        if let Some(oldest) = oldest {
            answers.remove(&oldest);
        }
    }
    answers.insert(key, (now, proxy));
}

/// Where a proxy answer came from, named in logs so a failed download on a
/// managed network shows which setting Hex followed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Source {
    /// `HTTPS_PROXY`, `HTTP_PROXY`, or `ALL_PROXY`.
    Environment,
    /// An environment proxy is set, but `NO_PROXY` exempts the host.
    NoProxy,
    /// The signed-in Windows user's PAC file or WPAD.
    #[cfg_attr(not(windows), allow(dead_code))]
    WindowsPac,
    /// The signed-in Windows user's manual proxy (or its bypass list).
    #[cfg_attr(not(windows), allow(dead_code))]
    WindowsUser,
    /// The machine-wide WinHTTP proxy.
    #[cfg_attr(not(windows), allow(dead_code))]
    WindowsMachine,
    /// macOS' network proxy settings.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    MacosSystem,
    /// No proxy setting applies.
    NoSettings,
}

impl Source {
    pub(super) fn as_str(self) -> &'static str {
        match self {
            Source::Environment => "environment",
            Source::NoProxy => "environment, exempted by NO_PROXY",
            Source::WindowsPac => "Windows user PAC or WPAD",
            Source::WindowsUser => "Windows user settings",
            Source::WindowsMachine => "Windows machine WinHTTP proxy",
            Source::MacosSystem => "macOS network settings",
            Source::NoSettings => "no proxy settings",
        }
    }
}

fn resolve(url: &url::Url, host: &str) -> (Source, Option<String>) {
    let environment = |name: &str| {
        std::env::var(name)
            .ok()
            .or_else(|| std::env::var(name.to_lowercase()).ok())
    };
    match from_environment(url, host, environment) {
        Some(answer) => answer,
        None => {
            let (source, proxy) = system(url.as_str(), host);
            (source, proxy.map(|proxy| with_scheme(&proxy)))
        }
    }
}

/// The environment's answer for `url`, read through `variable` (an upper case
/// name; callers also try lower case), or `None` when no proxy variable is set.
fn from_environment(
    url: &url::Url,
    host: &str,
    variable: impl Fn(&str) -> Option<String>,
) -> Option<(Source, Option<String>)> {
    let environment = |name: &str| variable(name).filter(|value| !value.trim().is_empty());
    let proxy = if url.scheme() == "https" {
        environment("HTTPS_PROXY")
    } else {
        environment("HTTP_PROXY")
    }
    .or_else(|| environment("ALL_PROXY"))?;
    let bypassed = environment("NO_PROXY").is_some_and(|list| no_proxy_matches(&list, host));
    Some(if bypassed {
        (Source::NoProxy, None)
    } else {
        (Source::Environment, Some(with_scheme(&proxy)))
    })
}

#[cfg(windows)]
fn system(url: &str, host: &str) -> (Source, Option<String>) {
    windows::proxy(url, host)
}

#[cfg(target_os = "macos")]
fn system(url: &str, _host: &str) -> (Source, Option<String>) {
    match macos::proxy(url) {
        Some(proxy) => (Source::MacosSystem, Some(proxy)),
        None => (Source::NoSettings, None),
    }
}

#[cfg(not(any(windows, target_os = "macos")))]
fn system(_url: &str, _host: &str) -> (Source, Option<String>) {
    (Source::NoSettings, None)
}

/// `proxy` as a URL: a bare `host:port`, as system settings write it, is an
/// HTTP proxy.
fn with_scheme(proxy: &str) -> String {
    let proxy = proxy.trim();
    if proxy.contains("://") {
        proxy.to_owned()
    } else {
        format!("http://{proxy}")
    }
}

/// `proxy` without a user name or password, for logs.
fn redact(proxy: &str) -> String {
    match proxy.split_once('@') {
        Some((scheme_and_credentials, rest)) => {
            let scheme = scheme_and_credentials
                .split_once("://")
                .map_or("", |(scheme, _)| scheme);
            if scheme.is_empty() {
                rest.to_owned()
            } else {
                format!("{scheme}://{rest}")
            }
        }
        None => proxy.to_owned(),
    }
}

/// Whether `NO_PROXY` (comma or space separated) exempts `host`: `*`, an
/// exact host, or a domain suffix (`example.com` and `.example.com` both
/// cover `a.example.com`). A port after a name is ignored.
pub(crate) fn no_proxy_matches(list: &str, host: &str) -> bool {
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    list.split([',', ' '])
        .map(str::trim)
        .filter(|entry| !entry.is_empty())
        .any(|entry| {
            if entry == "*" {
                return true;
            }
            let entry = entry
                .rsplit_once(':')
                .filter(|(name, port)| !name.contains(':') && port.parse::<u16>().is_ok())
                .map_or(entry, |(name, _)| name);
            let entry = entry.trim_start_matches("*.").trim_start_matches('.');
            let entry = entry.to_ascii_lowercase();
            host == entry || host.ends_with(&format!(".{entry}"))
        })
}

/// Whether a Windows-style bypass list (`;`-separated, `*` wildcards,
/// `<local>` for names without a dot) exempts `host`.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn bypass_matches(list: &str, host: &str) -> bool {
    let host = host.to_ascii_lowercase();
    list.split([';', ',', ' '])
        .map(str::trim)
        .filter(|entry| !entry.is_empty())
        .any(|entry| {
            if entry.eq_ignore_ascii_case("<local>") {
                return !host.contains('.');
            }
            wildcard(&entry.to_ascii_lowercase(), &host)
        })
}

fn wildcard(pattern: &str, text: &str) -> bool {
    match pattern.split_once('*') {
        None => pattern == text,
        Some((head, rest)) => {
            text.starts_with(head)
                && (0..=text.len() - head.len())
                    .any(|skip| wildcard(rest, &text[head.len() + skip..]))
        }
    }
}

/// One entry of macOS' proxy list for a URL, in the order it would be tried.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) enum SystemEntry {
    /// An HTTP or HTTPS proxy, with its `host:port` when it has one.
    Http(Option<String>),
    /// Any other kind, by its type name: `kCFProxyTypeNone` (connect
    /// directly), a PAC file, SOCKS, or FTP.
    Other(String),
}

/// The first entry Hex can use (#1235): a direct entry ends the search, and
/// kinds Hex can't use (a PAC file it doesn't evaluate, SOCKS) are passed
/// over for the next one, as a manual proxy listed after a PAC.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) fn first_usable(entries: &[SystemEntry]) -> Option<String> {
    for entry in entries {
        match entry {
            SystemEntry::Http(Some(address)) => return Some(address.clone()),
            SystemEntry::Http(None) => {}
            SystemEntry::Other(kind) if kind == "kCFProxyTypeNone" => return None,
            SystemEntry::Other(kind) => {
                tracing::info!(kind, "passing over a system proxy entry Hex can't use");
            }
        }
    }
    None
}

/// From a Windows proxy list (`host:port`, or `http=a:80;https=b:443`, `;` or
/// space separated), the proxy for `scheme`.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn pick_from_list(list: &str, scheme: &str) -> Option<String> {
    let entries: Vec<&str> = list
        .split([';', ' '])
        .map(str::trim)
        .filter(|entry| !entry.is_empty())
        .collect();
    let named = |name: &str| {
        entries.iter().find_map(|entry| {
            entry
                .split_once('=')
                .filter(|(key, _)| key.eq_ignore_ascii_case(name))
                .map(|(_, value)| value.to_owned())
        })
    };
    named(scheme)
        .or_else(|| {
            entries
                .iter()
                .find(|entry| !entry.contains('='))
                .map(|entry| (*entry).to_owned())
        })
        .or_else(|| named("http"))
        .filter(|entry| !entry.eq_ignore_ascii_case("DIRECT"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn proxy_answers_stay_bounded_across_new_hosts() {
        let mut answers = Answers::new();
        let now = Instant::now();
        for cycle in 0..10_000 {
            remember(
                &mut answers,
                format!("https://{cycle}.example.com"),
                None,
                now,
            );
        }
        eprintln!(
            "retained proxy answers after 10000 new hosts: {}",
            answers.len()
        );
        assert!(answers.len() <= 256);
    }

    #[test]
    fn proxy_answers_remove_expired_hosts_when_another_host_is_used() {
        let mut answers = Answers::new();
        let now = Instant::now();
        remember(&mut answers, "https://old.example.com".into(), None, now);
        remember(
            &mut answers,
            "https://new.example.com".into(),
            None,
            now + KEEP,
        );
        assert_eq!(answers.len(), 1);
        assert!(answers.contains_key("https://new.example.com"));
    }

    #[test]
    fn proxy_answers_replace_in_place_and_evict_the_oldest_resolution() {
        let mut answers = Answers::new();
        let now = Instant::now();
        for i in 0..MAX_ANSWERS {
            remember(
                &mut answers,
                i.to_string(),
                None,
                now + Duration::from_millis(i as u64),
            );
        }
        let later = now + Duration::from_secs(1);
        remember(
            &mut answers,
            "0".into(),
            Some("http://proxy:80".into()),
            later,
        );
        assert_eq!(answers.len(), MAX_ANSWERS);
        assert!(answers.contains_key("1"));
        remember(&mut answers, "new".into(), None, later);
        assert_eq!(answers.len(), MAX_ANSWERS);
        assert!(!answers.contains_key("1"));
        assert_eq!(answers["0"].1.as_deref(), Some("http://proxy:80"));
        assert!(answers["new"].1.is_none());
    }

    #[test]
    fn no_proxy_covers_hosts_and_domains() {
        let list = "localhost, .corp.example,internal.net:8080 10.0.0.1";
        assert!(no_proxy_matches(list, "localhost"));
        assert!(no_proxy_matches(list, "a.corp.example"));
        assert!(no_proxy_matches(list, "corp.example"));
        assert!(no_proxy_matches(list, "x.internal.net"));
        assert!(no_proxy_matches(list, "10.0.0.1"));
        assert!(!no_proxy_matches(list, "huggingface.co"));
        assert!(no_proxy_matches("*", "huggingface.co"));
    }

    #[test]
    fn windows_bypass_lists_use_wildcards_and_local() {
        assert!(bypass_matches("<local>;*.corp.example", "intranet"));
        assert!(bypass_matches(
            "<local>;*.corp.example",
            "wiki.corp.example"
        ));
        assert!(!bypass_matches("<local>;*.corp.example", "huggingface.co"));
        assert!(bypass_matches("10.*", "10.1.2.3"));
    }

    #[test]
    fn windows_proxy_lists_pick_the_scheme() {
        assert_eq!(
            pick_from_list("proxy.corp:8080", "https").as_deref(),
            Some("proxy.corp:8080")
        );
        assert_eq!(
            pick_from_list("http=a:80;https=b:443", "https").as_deref(),
            Some("b:443")
        );
        assert_eq!(
            pick_from_list("http=a:80", "https").as_deref(),
            Some("a:80")
        );
        assert_eq!(
            pick_from_list("p1.corp:3128;p2.corp:3128", "https").as_deref(),
            Some("p1.corp:3128")
        );
        assert_eq!(pick_from_list("DIRECT", "https"), None);
    }

    #[test]
    fn system_proxy_lists_pass_over_a_pac_entry() {
        let pac = || SystemEntry::Other("kCFProxyTypeAutoConfigurationURL".into());
        let direct = || SystemEntry::Other("kCFProxyTypeNone".into());
        assert_eq!(
            first_usable(&[pac(), SystemEntry::Http(Some("127.0.0.1:8080".into()))]).as_deref(),
            Some("127.0.0.1:8080")
        );
        assert_eq!(first_usable(&[pac()]), None);
        assert_eq!(
            first_usable(&[direct(), SystemEntry::Http(Some("p:1".into()))]),
            None
        );
        assert_eq!(
            first_usable(&[
                SystemEntry::Http(None),
                SystemEntry::Other("kCFProxyTypeSOCKS".into()),
                SystemEntry::Http(Some("p:3128".into())),
            ])
            .as_deref(),
            Some("p:3128")
        );
    }

    #[test]
    fn environment_proxies_name_their_source() {
        type Pairs = &'static [(&'static str, &'static str)];
        fn variables(pairs: Pairs) -> impl Fn(&str) -> Option<String> {
            move |name| {
                pairs
                    .iter()
                    .find(|(key, _)| *key == name)
                    .map(|(_, value)| (*value).to_owned())
            }
        }
        let url = url::Url::parse("https://huggingface.co/x").unwrap();
        assert_eq!(
            from_environment(
                &url,
                "huggingface.co",
                variables(&[("HTTPS_PROXY", "p:3128")])
            ),
            Some((Source::Environment, Some("http://p:3128".into())))
        );
        assert_eq!(
            from_environment(
                &url,
                "huggingface.co",
                variables(&[("ALL_PROXY", "p:1"), ("NO_PROXY", "huggingface.co")])
            ),
            Some((Source::NoProxy, None))
        );
        assert_eq!(
            from_environment(&url, "huggingface.co", variables(&[("HTTPS_PROXY", " ")])),
            None
        );
        assert_eq!(
            from_environment(&url, "huggingface.co", variables(&[("HTTP_PROXY", "p:80")])),
            None
        );
    }

    #[test]
    fn proxies_get_a_scheme_and_logs_drop_credentials() {
        assert_eq!(with_scheme("proxy:8080"), "http://proxy:8080");
        assert_eq!(with_scheme("socks5://p:1080"), "socks5://p:1080");
        assert_eq!(redact("http://me:secret@proxy:8080"), "http://proxy:8080");
    }
}
