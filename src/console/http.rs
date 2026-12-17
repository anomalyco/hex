//! Small HTTPS exchanges for Console. Most are bounded; a transcription POST
//! has no overall deadline, though every exchange keeps net's connect cap.
//! No helper ever logs a URL, header, request body, or response body.

use std::time::Duration;

pub(crate) struct Response {
    pub(crate) status: u16,
    pub(crate) body: Vec<u8>,
}

pub(crate) fn get(
    url: &str,
    headers: &[(&str, &str)],
    timeout: Duration,
    max_response: usize,
) -> Result<Response, String> {
    let agent = agent(url, Some(timeout));
    let mut request = agent
        .get(url)
        .header("Accept", "application/json")
        .header("User-Agent", user_agent());
    for (name, value) in headers {
        request = request.header(*name, *value);
    }
    finish(url, request.call(), max_response)
}

pub(crate) fn post_json(
    url: &str,
    body: &[u8],
    headers: &[(&str, &str)],
    timeout: Duration,
    max_response: usize,
) -> Result<Response, String> {
    post_json_with_timeout(url, body, headers, Some(timeout), max_response)
}

/// One Console POST with no overall client-side deadline. A transcription
/// may legitimately wait on a slow upload or a provider that reasons for
/// minutes, so this exchange ends only with a response, a transport error,
/// or the process; connecting still fails after net's 15 seconds.
pub(crate) fn post_json_unbounded(
    url: &str,
    body: &[u8],
    headers: &[(&str, &str)],
    max_response: usize,
) -> Result<Response, String> {
    post_json_with_timeout(url, body, headers, None, max_response)
}

/// An unbounded raw-body POST with an explicit content type, used for the
/// OpenAI-compatible audio transcription multipart upload.
pub(crate) fn post_bytes_unbounded(
    url: &str,
    body: &[u8],
    content_type: &str,
    headers: &[(&str, &str)],
    max_response: usize,
) -> Result<Response, String> {
    post_with_timeout(url, body, content_type, headers, None, max_response)
}

/// An unbounded multipart/form-data POST.
pub(crate) fn post_multipart_unbounded(
    url: &str,
    body: &[u8],
    boundary: &str,
    headers: &[(&str, &str)],
    max_response: usize,
) -> Result<Response, String> {
    let content_type = format!("multipart/form-data; boundary={boundary}");
    post_bytes_unbounded(url, body, &content_type, headers, max_response)
}

fn post_json_with_timeout(
    url: &str,
    body: &[u8],
    headers: &[(&str, &str)],
    timeout: Option<Duration>,
    max_response: usize,
) -> Result<Response, String> {
    post_with_timeout(
        url,
        body,
        "application/json",
        headers,
        timeout,
        max_response,
    )
}

fn post_with_timeout(
    url: &str,
    body: &[u8],
    content_type: &str,
    headers: &[(&str, &str)],
    timeout: Option<Duration>,
    max_response: usize,
) -> Result<Response, String> {
    let agent = agent(url, timeout);
    let mut request = agent
        .post(url)
        .header("Accept", "application/json")
        .header("Content-Type", content_type)
        .header("User-Agent", user_agent());
    for (name, value) in headers {
        request = request.header(*name, *value);
    }
    finish(url, request.send(body), max_response)
}

fn agent(url: &str, timeout: Option<Duration>) -> ureq::Agent {
    // A transcription with no overall deadline keeps one where it starts:
    // net's 15-second connect cap, so a dead or blackholed host fails instead
    // of holding the dictation forever. Only the whole exchange is
    // unbounded, never the connection.
    crate::net::agent(url, |config| {
        config
            .https_only(true)
            // In particular, device and token POSTs must never replay their
            // payload at a redirect target. Authenticated requests also keep
            // their bearer token on this one origin.
            .max_redirects(0)
            .http_status_as_error(false)
            .timeout_global(timeout)
    })
}

fn finish(
    url: &str,
    response: Result<ureq::http::Response<ureq::Body>, ureq::Error>,
    max_response: usize,
) -> Result<Response, String> {
    let mut response = response.map_err(|error| crate::net::unreachable(url, &error))?;
    let status = response.status().as_u16();
    let body = response
        .body_mut()
        .with_config()
        .limit(max_response as u64)
        .read_to_vec()
        .map_err(|error| match error {
            ureq::Error::BodyExceedsLimit(_) => {
                format!(
                    "{} sent a response that is too large",
                    crate::net::host(url)
                )
            }
            error => crate::net::unreachable(url, &error),
        })?;
    Ok(Response { status, body })
}

fn user_agent() -> String {
    format!("hex/{}", crate::VERSION)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A transcription with no overall deadline still fails a dead host:
    /// the agent keeps net's connect timeout and adds no global one.
    #[test]
    fn an_unbounded_exchange_keeps_the_connect_timeout() {
        let bounded = agent("https://api.opencode.ai/", Some(Duration::from_secs(45)))
            .config()
            .timeouts();
        assert_eq!(bounded.global, Some(Duration::from_secs(45)));
        assert_eq!(bounded.connect, Some(Duration::from_secs(15)));

        let unbounded = agent("https://api.opencode.ai/", None).config().timeouts();
        assert_eq!(unbounded.global, None);
        assert_eq!(unbounded.connect, Some(Duration::from_secs(15)));
    }
}
