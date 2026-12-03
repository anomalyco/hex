//! The Hugging Face host model downloads go to. `HF_ENDPOINT` (the variable
//! Hugging Face's own tools read) names an HTTPS mirror such as
//! `https://hf-mirror.com`; unset, empty, or invalid keeps `huggingface.co`.
//! Every download is still checked against its pinned SHA-256, so a mirror can
//! only serve the same bytes. Source and license links keep huggingface.co.

use std::sync::OnceLock;

pub(crate) const DEFAULT: &str = "https://huggingface.co";

struct Endpoint {
    url: String,
    host: String,
}

fn current() -> &'static Endpoint {
    static ENDPOINT: OnceLock<Endpoint> = OnceLock::new();
    ENDPOINT.get_or_init(|| {
        let value = std::env::var("HF_ENDPOINT").ok();
        let url = match parse(value.as_deref()) {
            Ok(Some(url)) => url,
            Ok(None) => DEFAULT.to_owned(),
            Err(reason) => {
                tracing::warn!(
                    reason,
                    "ignoring HF_ENDPOINT; model downloads use huggingface.co"
                );
                DEFAULT.to_owned()
            }
        };
        let host = crate::net::host(&url);
        if url != DEFAULT {
            tracing::info!(host = %host, "model downloads use HF_ENDPOINT");
        }
        Endpoint { url, host }
    })
}

/// The endpoint without a trailing slash, read once per process at the
/// first model download.
pub(crate) fn endpoint() -> &'static str {
    &current().url
}

/// The host name of [`endpoint`], for failure guidance.
pub(crate) fn endpoint_host() -> &'static str {
    &current().host
}

/// `Ok(None)` for unset or blank; `Err` names why a value is refused.
fn parse(value: Option<&str>) -> Result<Option<String>, &'static str> {
    let Some(value) = value.map(str::trim).filter(|value| !value.is_empty()) else {
        return Ok(None);
    };
    let url = url::Url::parse(value).map_err(|_| "not a URL")?;
    if url.scheme() != "https" {
        return Err("not an https URL");
    }
    if url.host_str().is_none_or(str::is_empty) {
        return Err("no host");
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err("contains a user name or password");
    }
    if url.query().is_some() || url.fragment().is_some() {
        return Err("contains a query or fragment");
    }
    Ok(Some(url.as_str().trim_end_matches('/').to_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unset_or_blank_keeps_hugging_face() {
        assert_eq!(parse(None), Ok(None));
        assert_eq!(parse(Some("  ")), Ok(None));
    }

    #[test]
    fn accepts_https_mirrors_without_a_trailing_slash() {
        assert_eq!(
            parse(Some("https://hf-mirror.com/")),
            Ok(Some("https://hf-mirror.com".into()))
        );
        assert_eq!(
            parse(Some(" https://mirror.example:8443/hf ")),
            Ok(Some("https://mirror.example:8443/hf".into()))
        );
        assert_eq!(
            crate::net::host("https://mirror.example:8443/hf"),
            "mirror.example"
        );
        assert_eq!(crate::net::host(DEFAULT), "huggingface.co");
    }

    #[test]
    fn refuses_anything_but_a_plain_https_url() {
        for value in [
            "http://hf-mirror.com",
            "hf-mirror.com",
            "file:///tmp/models",
            "https://user:secret@hf-mirror.com",
            "https://hf-mirror.com/?x=1",
            "https://hf-mirror.com/#x",
        ] {
            assert!(parse(Some(value)).is_err(), "{value}");
        }
    }
}
