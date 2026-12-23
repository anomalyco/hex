//! HTTP transport bridge between opencode-ai and Hex's blocking net client.

use std::collections::BTreeMap;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::task::{Context, Poll};

use bytes::Bytes;
use futures_core::Stream;
use opencode_ai::transport::{
    BodyStream, BoxFuture, HttpRequest, HttpResponse, Transport, TransportError,
};

const RESPONSE_LIMIT: usize = 4 * 1024 * 1024;
const CANCELLED: &str = "remote transcription was cancelled";

pub(crate) struct HexTransport {
    cancel: Arc<AtomicBool>,
}

impl HexTransport {
    pub(crate) fn new(cancel: Arc<AtomicBool>) -> Self {
        Self { cancel }
    }
}

impl Transport for HexTransport {
    fn send(&self, request: HttpRequest) -> BoxFuture<'_, Result<HttpResponse, TransportError>> {
        let cancel = Arc::clone(&self.cancel);
        let future: BoxFuture<'_, Result<HttpResponse, TransportError>> = Box::pin(async move {
            if cancel.load(Ordering::Acquire) {
                return Err(TransportError::new(CANCELLED));
            }
            let parsed = url::Url::parse(&request.url)
                .map_err(|_| TransportError::new("custom API URL is invalid"))?;
            match parsed.scheme() {
                "http" | "https" => {}
                _ => {
                    return Err(TransportError::new(
                        "custom API URL scheme is not supported",
                    ));
                }
            }
            let loopback = is_loopback(&parsed);
            let url = request.url;
            let method = request.method;
            let headers = request.headers.into_iter().collect::<Vec<_>>();
            let body = request.body;
            let task_cancel = Arc::clone(&cancel);
            tokio::task::spawn_blocking(move || {
                send_blocking(&url, &method, &headers, body, loopback, &task_cancel)
            })
            .await
            .map_err(|_| TransportError::new("custom API request task failed"))?
        });
        future
    }
}

fn is_loopback(url: &url::Url) -> bool {
    match url.host() {
        Some(url::Host::Domain(domain)) => domain.eq_ignore_ascii_case("localhost"),
        Some(url::Host::Ipv4(ip)) => ip.is_loopback(),
        Some(url::Host::Ipv6(ip)) => ip.is_loopback(),
        None => false,
    }
}

fn configure(config: crate::net::Config) -> crate::net::Config {
    config
        .https_only(false)
        .max_redirects(0)
        .http_status_as_error(false)
        .timeout_global(None)
}

fn send_blocking(
    url: &str,
    method: &str,
    headers: &[(String, String)],
    body: Option<Bytes>,
    loopback: bool,
    cancel: &AtomicBool,
) -> Result<HttpResponse, TransportError> {
    if cancel.load(Ordering::Acquire) {
        return Err(TransportError::new(CANCELLED));
    }
    let agent = if loopback {
        crate::net::loopback_agent(configure)
    } else {
        crate::net::agent(url, configure)
    };
    let method = ureq::http::Method::from_bytes(method.as_bytes())
        .map_err(|_| TransportError::new("custom API request method is invalid"))?;
    let mut builder = ureq::http::Request::builder().method(method).uri(url);
    for (name, value) in headers {
        builder = builder.header(name.as_str(), value.as_str());
    }
    let mut response = match body {
        Some(body) if !body.is_empty() => agent.run(
            builder
                .body(body.to_vec())
                .map_err(|_| TransportError::new("custom API request is invalid"))?,
        ),
        _ => agent.run(
            builder
                .body(())
                .map_err(|_| TransportError::new("custom API request is invalid"))?,
        ),
    }
    .map_err(|error| TransportError::new(crate::net::unreachable(url, &error)))?;
    let status = response.status().as_u16();
    let headers = response
        .headers()
        .iter()
        .filter_map(|(name, value)| {
            value
                .to_str()
                .ok()
                .map(|value| (name.as_str().to_ascii_lowercase(), value.to_owned()))
        })
        .collect::<BTreeMap<_, _>>();
    let body = response
        .body_mut()
        .with_config()
        .limit(RESPONSE_LIMIT as u64)
        .read_to_vec()
        .map_err(|error| match error {
            ureq::Error::BodyExceedsLimit(_) => {
                TransportError::new("custom API response is too large")
            }
            error => TransportError::new(crate::net::unreachable(url, &error)),
        })?;
    let chunk = (!body.is_empty()).then(|| Bytes::from(body));
    let body: BodyStream = Box::pin(OneChunk { chunk });
    Ok(HttpResponse {
        status,
        headers,
        body,
    })
}

struct OneChunk {
    chunk: Option<Bytes>,
}

impl Stream for OneChunk {
    type Item = Result<Bytes, TransportError>;

    fn poll_next(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        Poll::Ready(self.get_mut().chunk.take().map(Ok))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn block_on<F: std::future::Future>(future: F) -> F::Output {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(future)
    }

    #[test]
    fn cancelled_and_unsupported_requests_do_not_connect() {
        let cancelled = HexTransport::new(Arc::new(AtomicBool::new(true)));
        let result = block_on(cancelled.send(HttpRequest::new("POST", "http://127.0.0.1:1/")));
        assert!(result.is_err());
        let transport = HexTransport::new(Arc::new(AtomicBool::new(false)));
        let result = block_on(transport.send(HttpRequest::new("GET", "ftp://example.com/")));
        assert!(result.is_err());
    }
}
