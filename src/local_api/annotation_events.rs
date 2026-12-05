//! `GET /annotations/events` (Labs › Capture events for other apps): one
//! subscriber at a time receives `data: {"type":"annotation.finished","id":"<id>"}`
//! once per Annotate capture whose bundle is written, and a comment
//! keepalive between. Only the bundle's name leaves Hex; clients read the rest
//! with `hex annotate show <id> --json`. Screenshots and their recordings are
//! not announced. With nobody subscribed, nothing is queued or kept.

use std::io::Write;
use std::net::TcpStream;
use std::sync::Mutex;
use std::sync::atomic::Ordering;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, SyncSender, TrySendError};
use std::time::{Duration, Instant};

use super::meeting_events::client_closed;
use super::{HttpContext, HttpRequest, HttpResponse, RequestAction, write_sse, write_sse_headers};

pub(super) const PATH: &str = "/annotations/events";
/// How often the stream checks shutdown and the client.
const POLL: Duration = Duration::from_millis(250);
const KEEP_ALIVE: Duration = Duration::from_secs(15);
/// Events waiting for a slow subscriber; more are dropped and logged.
const BACKLOG: usize = 16;

/// The one subscriber slot.
pub(crate) struct Hub {
    subscriber: Mutex<Option<SyncSender<String>>>,
}

static HUB: Hub = Hub::new();

/// Announces a written Annotate capture by its bundle name, while Labs ›
/// Capture events for other apps is on. Called once the bundle settles.
#[cfg_attr(not(hex_capture), allow(dead_code))]
pub(crate) fn publish(id: &str) {
    if crate::labs::annotate_events() {
        HUB.publish(id);
    }
}

impl Hub {
    pub(crate) const fn new() -> Self {
        Self {
            subscriber: Mutex::new(None),
        }
    }

    /// Takes the one subscriber slot; `None` while another subscriber holds it.
    fn subscribe(&'static self) -> Option<Subscription> {
        let mut slot = self
            .subscriber
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if slot.is_some() {
            return None;
        }
        let (sender, receiver) = mpsc::sync_channel(BACKLOG);
        *slot = Some(sender);
        Some(Subscription {
            hub: self,
            receiver,
        })
    }

    /// Hands a written capture's `id` to the subscriber, if someone listens.
    fn publish(&self, id: &str) {
        let mut slot = self
            .subscriber
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let Some(sender) = slot.as_ref() else {
            return;
        };
        match sender.try_send(id.to_owned()) {
            Ok(()) => tracing::info!(annotation = id, "sent annotation event"),
            Err(TrySendError::Full(_)) => {
                tracing::warn!(
                    annotation = id,
                    "annotation event dropped: subscriber is behind"
                );
            }
            Err(TrySendError::Disconnected(_)) => *slot = None,
        }
    }
}

/// The subscriber's end; dropping it frees the slot.
pub(super) struct Subscription {
    hub: &'static Hub,
    receiver: Receiver<String>,
}

impl Drop for Subscription {
    fn drop(&mut self) {
        *self
            .hub
            .subscriber
            .lock()
            .unwrap_or_else(|error| error.into_inner()) = None;
    }
}

/// The event's JSON: its type and the bundle's name; nothing else.
fn json(id: &str) -> serde_json::Value {
    serde_json::json!({ "type": "annotation.finished", "id": id })
}

/// Where the route subscribes, and whether the lab is on (read per request,
/// so turning it off refuses at once).
#[derive(Clone, Copy)]
pub(crate) struct Source {
    hub: &'static Hub,
    enabled: fn() -> bool,
}

impl Default for Source {
    fn default() -> Self {
        Self {
            hub: &HUB,
            enabled: crate::labs::annotate_events,
        }
    }
}

pub(super) fn action(request: &HttpRequest, context: &HttpContext) -> RequestAction {
    if request.method != "GET" {
        return RequestAction::Respond(HttpResponse::code(404, "not_found"));
    }
    let source = context.annotation_events;
    if !(source.enabled)() {
        return RequestAction::Respond(HttpResponse::code(403, "annotation-events-disabled"));
    }
    match source.hub.subscribe() {
        Some(subscription) => RequestAction::AnnotationEvents(subscription),
        None => RequestAction::Respond(HttpResponse::code(409, "subscriber-busy")),
    }
}

/// Streams capture events until shutdown or the client leaving; the
/// subscription's drop frees the slot.
pub(super) fn stream(stream: &mut TcpStream, subscription: Subscription, context: &HttpContext) {
    if let Err(error) = write_sse_headers(stream) {
        tracing::debug!(%error, "annotation events client disconnected before streaming");
        return;
    }
    let mut last_write = Instant::now();
    loop {
        if context.shutdown.load(Ordering::Acquire) || client_closed(stream) {
            return;
        }
        let written = match subscription.receiver.recv_timeout(POLL) {
            Ok(id) => write_sse(stream, &json(&id)),
            Err(RecvTimeoutError::Timeout) if last_write.elapsed() >= KEEP_ALIVE => stream
                .write_all(b": keep-alive\n\n")
                .and_then(|()| stream.flush()),
            Err(RecvTimeoutError::Timeout) => continue,
            Err(RecvTimeoutError::Disconnected) => return,
        };
        if let Err(error) = written {
            tracing::debug!(%error, "annotation events client disconnected");
            return;
        }
        last_write = Instant::now();
    }
}

#[cfg(test)]
mod tests {
    use std::io::Read;
    use std::sync::Arc;

    use super::super::{LocalApi, LocalApiOptions, current_health};
    use super::*;
    use crate::desktop::events::EventLog;

    fn get(port: u16, token: &str) -> TcpStream {
        let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        stream
            .write_all(
                format!(
                    "GET {PATH} HTTP/1.1\r\nHost: 127.0.0.1\r\nAuthorization: Bearer {token}\r\n\r\n"
                )
                .as_bytes(),
            )
            .unwrap();
        stream
    }

    fn whole(mut stream: TcpStream) -> String {
        let mut response = String::new();
        stream.read_to_string(&mut response).unwrap();
        response
    }

    /// Reads until `needle` arrives.
    fn read_until(stream: &mut TcpStream, needle: &str) -> String {
        let mut seen = Vec::new();
        let mut buffer = [0_u8; 512];
        while !String::from_utf8_lossy(&seen).contains(needle) {
            let read = stream.read(&mut buffer).unwrap();
            assert!(read > 0, "closed before {needle:?}");
            seen.extend_from_slice(&buffer[..read]);
        }
        String::from_utf8(seen).unwrap()
    }

    fn start(hub: &'static Hub, enabled: fn() -> bool, name: &str) -> LocalApi {
        let directory = std::env::temp_dir().join(format!(
            "hex-annotation-events-{}-{}-{name}",
            std::process::id(),
            crate::desktop::events::now_ms()
        ));
        std::fs::create_dir_all(&directory).unwrap();
        let events = EventLog::create(&directory.join("events.ndjson")).unwrap();
        LocalApi::start_bound(
            None,
            Arc::new(current_health),
            events,
            LocalApiOptions {
                annotation_events: Source { hub, enabled },
                ..Default::default()
            },
            None,
        )
        .unwrap()
    }

    #[test]
    fn the_lab_off_refuses_subscribers() {
        static OFF_HUB: Hub = Hub::new();
        let mut api = start(&OFF_HUB, || false, "off");
        let refused = whole(get(api.document.port, &api.document.token));
        assert!(refused.starts_with("HTTP/1.1 403"), "{refused}");
        assert!(refused.contains("annotation-events-disabled"));
        assert!(
            OFF_HUB.subscribe().is_some(),
            "a refused request never held the slot"
        );
        api.shutdown();
    }

    #[test]
    fn a_written_capture_is_streamed_as_its_id_to_one_subscriber() {
        static ON_HUB: Hub = Hub::new();
        ON_HUB.publish("before-anyone-listened");
        let mut api = start(&ON_HUB, || true, "on");
        let (port, token) = (api.document.port, api.document.token.clone());

        let mut subscriber = get(port, &token);
        let headers = read_until(&mut subscriber, "\r\n\r\n");
        assert!(headers.starts_with("HTTP/1.1 200"), "{headers}");
        assert!(headers.contains("text/event-stream"));
        let busy = whole(get(port, &token));
        assert!(busy.starts_with("HTTP/1.1 409"), "{busy}");
        assert!(busy.contains("subscriber-busy"));

        ON_HUB.publish("2026-12-05 10.00.00.hexannotation");
        let event = read_until(&mut subscriber, "\n\n");
        let data = event
            .strip_prefix("data: ")
            .and_then(|data| data.strip_suffix("\n\n"))
            .unwrap();
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(data).unwrap(),
            json("2026-12-05 10.00.00.hexannotation"),
            "only the id, and nothing kept from before the subscriber"
        );

        // A subscriber leaving frees the slot.
        drop(subscriber);
        let reopened = loop {
            let mut again = get(port, &token);
            let headers = read_until(&mut again, "\r\n\r\n");
            if headers.starts_with("HTTP/1.1 200") {
                break headers;
            }
            assert!(headers.starts_with("HTTP/1.1 409"), "{headers}");
            std::thread::sleep(POLL);
        };
        assert!(reopened.contains("text/event-stream"));
        api.shutdown();
    }
}
