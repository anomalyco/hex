//! HTTP transport bridge between opencode-ai and Hex's blocking net client.

use std::collections::BTreeMap;
use std::io::Read;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::task::{Context, Poll};
use std::time::Duration;

use bytes::Bytes;
use futures_core::Stream;
use opencode_ai::transport::{
    BodyStream, BoxFuture, HttpRequest, HttpResponse, Transport, TransportError,
};
use tokio::sync::{mpsc, oneshot};

use super::is_loopback;

const RESPONSE_LIMIT: usize = 64 * 1024 * 1024;
const CHANNEL_CAPACITY: usize = 4;
const CHUNK_BYTES: usize = 64 * 1024;
/// How often an idle header/body wait re-checks cancellation.
const CANCEL_POLL: Duration = Duration::from_millis(100);
/// Backstops on blocking ureq threads matching opencode-ai's default phase timeouts.
const HEADERS_TIMEOUT: Duration = Duration::from_secs(300);
const BODY_TIMEOUT: Duration = Duration::from_secs(900);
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
        Box::pin(async move {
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
            let (sender, mut receiver) = oneshot::channel();
            drop(tokio::task::spawn_blocking(move || {
                let result = send_headers(&url, &method, &headers, body, loopback, &task_cancel);
                let _ = sender.send(result);
            }));
            // Return headers as soon as they arrive so opencode-ai's headers and
            // chunk timeouts measure their own phases. Drop of receiver cancels
            // delivery of a late result and closes its response body. Awaiting
            // the receiver wakes as soon as headers land; the timeout only bounds
            // how long a cancel can go unnoticed.
            let (status, headers, reader) = loop {
                if cancel.load(Ordering::Acquire) {
                    return Err(TransportError::new(CANCELLED));
                }
                match tokio::time::timeout(CANCEL_POLL, &mut receiver).await {
                    Ok(Ok(result)) => break result?,
                    Ok(Err(_)) => {
                        return Err(TransportError::new("custom API request task failed"));
                    }
                    Err(_) => {}
                }
            };
            if cancel.load(Ordering::Acquire) {
                drop(reader);
                return Err(TransportError::new(CANCELLED));
            }
            let body = body_stream(reader, cancel);
            Ok(HttpResponse {
                status,
                headers,
                body,
            })
        })
    }
}

fn configure(config: crate::net::Config) -> crate::net::Config {
    config
        .https_only(false)
        .max_redirects(0)
        .http_status_as_error(false)
        .timeout_recv_response(Some(HEADERS_TIMEOUT))
        .timeout_recv_body(Some(BODY_TIMEOUT))
        .timeout_global(None)
}

type HeaderResponse = (
    u16,
    BTreeMap<String, String>,
    Box<dyn Read + Send + 'static>,
);

fn send_headers(
    url: &str,
    method: &str,
    headers: &[(String, String)],
    body: Option<Bytes>,
    loopback: bool,
    cancel: &AtomicBool,
) -> Result<HeaderResponse, TransportError> {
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
    let response = match body {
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
    let reader: Box<dyn Read + Send + 'static> = Box::new(
        response
            .into_body()
            .into_with_config()
            .limit(RESPONSE_LIMIT as u64)
            .reader(),
    );
    Ok((status, headers, reader))
}

fn body_stream(reader: Box<dyn Read + Send + 'static>, cancel: Arc<AtomicBool>) -> BodyStream {
    let (sender, receiver) = mpsc::channel::<Result<Bytes, TransportError>>(CHANNEL_CAPACITY);
    let reader_cancel = Arc::clone(&cancel);
    drop(tokio::task::spawn_blocking(move || {
        read_body(reader, sender, reader_cancel)
    }));
    let stream: BodyStream = Box::pin(ChannelBody {
        receiver,
        cancel,
        done: false,
        wake_scheduled: false,
    });
    stream
}

fn read_body(
    mut reader: Box<dyn Read + Send + 'static>,
    sender: mpsc::Sender<Result<Bytes, TransportError>>,
    cancel: Arc<AtomicBool>,
) {
    let mut buf = vec![0_u8; CHUNK_BYTES];
    loop {
        if cancel.load(Ordering::Acquire) {
            break;
        }
        match reader.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                if sender
                    .blocking_send(Ok(Bytes::copy_from_slice(&buf[..n])))
                    .is_err()
                {
                    break;
                }
            }
            Err(error) => {
                let message = match error
                    .get_ref()
                    .and_then(|inner| inner.downcast_ref::<ureq::Error>())
                {
                    Some(ureq::Error::BodyExceedsLimit(_)) => {
                        "custom API response is too large".to_owned()
                    }
                    Some(ureq_error) => {
                        format!(
                            "custom API response failed: {}",
                            crate::net::reason(ureq_error)
                        )
                    }
                    None => format!("custom API response failed: {error}"),
                };
                let _ = sender.blocking_send(Err(TransportError::new(message)));
                break;
            }
        }
    }
}

struct ChannelBody {
    receiver: mpsc::Receiver<Result<Bytes, TransportError>>,
    cancel: Arc<AtomicBool>,
    done: bool,
    wake_scheduled: bool,
}

impl Stream for ChannelBody {
    type Item = Result<Bytes, TransportError>;

    fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        self.wake_scheduled = false;
        if self.done {
            return Poll::Ready(None);
        }
        if self.cancel.load(Ordering::Acquire) {
            self.done = true;
            self.receiver.close();
            return Poll::Ready(Some(Err(TransportError::new(CANCELLED))));
        }
        match self.receiver.poll_recv(cx) {
            Poll::Ready(Some(item)) => Poll::Ready(Some(item)),
            Poll::Ready(None) => {
                self.done = true;
                Poll::Ready(None)
            }
            Poll::Pending => {
                if !self.wake_scheduled
                    && let Ok(handle) = tokio::runtime::Handle::try_current()
                {
                    self.wake_scheduled = true;
                    let waker = cx.waker().clone();
                    drop(handle.spawn(async move {
                        tokio::time::sleep(CANCEL_POLL).await;
                        waker.wake();
                    }));
                }
                Poll::Pending
            }
        }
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

    #[test]
    fn fast_headers_return_without_waiting_for_cancel_poll() {
        use std::io::Write;

        let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let url = format!("http://{}/", listener.local_addr().unwrap());
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let mut request = Vec::new();
            let mut buf = [0_u8; 1024];
            while !request.windows(4).any(|w| w == b"\r\n\r\n") {
                let n = stream.read(&mut buf).unwrap();
                assert!(n > 0);
                request.extend_from_slice(&buf[..n]);
            }
            stream
                .write_all(b"HTTP/1.1 200 OK\r\ncontent-length: 2\r\nconnection: close\r\n\r\nok")
                .unwrap();
        });
        let transport = HexTransport::new(Arc::new(AtomicBool::new(false)));
        let started = std::time::Instant::now();
        let response = block_on(transport.send(HttpRequest::new("GET", &url))).unwrap();
        let elapsed = started.elapsed();
        assert_eq!(response.status, 200);
        server.join().unwrap();
        assert!(
            elapsed < CANCEL_POLL,
            "headers took {elapsed:?}, expected to arrive before the cancel poll"
        );
    }
}
