//! `GET /meetings/events`: one subscriber at a time receives `data: {"type":"meeting.finished","id":"<id>"}` once
//! per meeting whose final transcript is written, and a comment keepalive
//! between. With `?events=lifecycle` (Labs › Meeting events for other apps)
//! it also receives `meeting.starting`, `started`, `stopping`,
//! `transcribing`, `discarded`, and `failed`. Only the id is sent; clients
//! read the rest with `hex meetings show <id>`.

use std::io::Write;
use std::net::TcpStream;
use std::sync::atomic::Ordering;
use std::sync::mpsc::RecvTimeoutError;
use std::time::{Duration, Instant};

use super::{HttpContext, HttpRequest, HttpResponse, RequestAction, write_sse, write_sse_headers};
use crate::meeting::finished_events::{Hub, Subscription};

pub(super) const PATH: &str = "/meetings/events";
/// How often the stream checks shutdown and the client.
const POLL: Duration = Duration::from_millis(250);
const KEEP_ALIVE: Duration = Duration::from_secs(15);

/// Where the route subscribes, and whether lifecycle events may be asked for
/// (read per request so turning the lab off refuses at once).
#[derive(Clone, Copy)]
pub(crate) struct Source {
    pub(crate) hub: &'static Hub,
    pub(crate) lifecycle: fn() -> bool,
}

impl Default for Source {
    fn default() -> Self {
        Self {
            hub: crate::meeting::finished_events::global(),
            lifecycle: crate::labs::meeting_lifecycle_events,
        }
    }
}

impl Source {
    /// `hub` under another lifecycle gate, so route tests need no global
    /// Labs state.
    #[cfg(test)]
    pub(crate) fn on(hub: &'static Hub, lifecycle: fn() -> bool) -> Self {
        Self { hub, lifecycle }
    }
}

/// Whether the query asks for lifecycle events: `events=lifecycle`, or
/// `events=finished` (the default). Anything else is `invalid-request`.
fn wants_lifecycle(path: &str) -> Result<bool, ()> {
    let query = path
        .split_once('?')
        .map(|(_, query)| query)
        .unwrap_or_default();
    let mut wanted = None;
    for (name, value) in url::form_urlencoded::parse(query.as_bytes()) {
        if name != "events" {
            continue;
        }
        if wanted.is_some() {
            return Err(());
        }
        wanted = Some(match value.as_ref() {
            "finished" => false,
            "lifecycle" => true,
            _ => return Err(()),
        });
    }
    Ok(wanted.unwrap_or(false))
}

pub(super) fn action(request: &HttpRequest, context: &HttpContext) -> RequestAction {
    if request.method != "GET" {
        return RequestAction::Respond(HttpResponse::code(404, "not_found"));
    }
    let Ok(lifecycle) = wants_lifecycle(&request.path) else {
        return RequestAction::Respond(HttpResponse::code(400, "invalid-request"));
    };
    if lifecycle && !(context.meeting_events.lifecycle)() {
        return RequestAction::Respond(HttpResponse::code(403, "lifecycle-events-disabled"));
    }
    match context.meeting_events.hub.subscribe(lifecycle) {
        Some(subscription) => RequestAction::MeetingEvents(subscription),
        None => RequestAction::Respond(HttpResponse::code(409, "subscriber-busy")),
    }
}

/// Streams meeting events until shutdown or the client leaving; the subscription's drop frees the slot.
pub(super) fn stream(stream: &mut TcpStream, subscription: Subscription, context: &HttpContext) {
    if let Err(error) = write_sse_headers(stream) {
        tracing::debug!(%error, "meeting events client disconnected before streaming");
        return;
    }
    let mut last_write = Instant::now();
    loop {
        if context.shutdown.load(Ordering::Acquire) || client_closed(stream) {
            return;
        }
        let written = match subscription.next(POLL) {
            Ok(event) => write_sse(stream, &event.json()),
            Err(RecvTimeoutError::Timeout) if last_write.elapsed() >= KEEP_ALIVE => stream
                .write_all(b": keep-alive\n\n")
                .and_then(|()| stream.flush()),
            Err(RecvTimeoutError::Timeout) => continue,
            Err(RecvTimeoutError::Disconnected) => return,
        };
        if let Err(error) = written {
            tracing::debug!(%error, "meeting events client disconnected");
            return;
        }
        last_write = Instant::now();
    }
}

/// Whether the client closed its end; it never sends anything after the
/// request.
pub(super) fn client_closed(stream: &TcpStream) -> bool {
    if stream.set_nonblocking(true).is_err() {
        return true;
    }
    let mut byte = [0_u8; 1];
    let closed = match stream.peek(&mut byte) {
        Ok(0) => true,
        Ok(_) => false,
        Err(error) => error.kind() != std::io::ErrorKind::WouldBlock,
    };
    stream.set_nonblocking(false).is_err() || closed
}

#[cfg(test)]
mod tests {
    use std::io::Read;
    use std::sync::Arc;

    use super::super::{LocalApi, LocalApiOptions, current_health};
    use super::*;
    use crate::desktop::events::EventLog;
    use crate::meeting::finished_events::MeetingEvent;

    fn send(port: u16, request: &str) -> TcpStream {
        let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        stream.write_all(request.as_bytes()).unwrap();
        stream
    }

    fn get(port: u16, token: Option<&str>) -> TcpStream {
        get_path(port, token, PATH)
    }

    fn get_path(port: u16, token: Option<&str>, path: &str) -> TcpStream {
        let authorization = token
            .map(|token| format!("Authorization: Bearer {token}\r\n"))
            .unwrap_or_default();
        send(
            port,
            &format!("GET {path} HTTP/1.1\r\nHost: 127.0.0.1\r\n{authorization}\r\n"),
        )
    }

    fn data(event: &str) -> serde_json::Value {
        let data = event
            .strip_prefix("data: ")
            .and_then(|data| data.strip_suffix("\n\n"))
            .unwrap();
        serde_json::from_str(data).unwrap()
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

    #[test]
    fn a_finished_meeting_is_streamed_as_its_id_to_one_authenticated_subscriber() {
        static HUB: Hub = Hub::new();
        let directory = std::env::temp_dir().join(format!(
            "hex-meeting-events-{}-{}",
            std::process::id(),
            crate::desktop::events::now_ms()
        ));
        std::fs::create_dir_all(&directory).unwrap();
        let events = EventLog::create(&directory.join("events.ndjson")).unwrap();
        let mut api = LocalApi::start_with_meeting_events(
            None,
            Arc::new(current_health),
            events,
            LocalApiOptions::default(),
            None,
            Source::on(&HUB, || false),
        )
        .unwrap();
        let port = api.document.port;
        let token = api.document.token.clone();

        assert!(whole(get(port, None)).starts_with("HTTP/1.1 401"));
        let mut subscriber = get(port, Some(&token));
        let headers = read_until(&mut subscriber, "\r\n\r\n");
        assert!(headers.starts_with("HTTP/1.1 200"));
        assert!(headers.contains("text/event-stream"));
        let busy = whole(get(port, Some(&token)));
        assert!(busy.starts_with("HTTP/1.1 409"), "{busy}");
        assert!(busy.contains("subscriber-busy"));

        HUB.publish("1700000000000-42");
        let event = read_until(&mut subscriber, "\n\n");
        assert_eq!(
            data(&event),
            serde_json::json!({ "type": "meeting.finished", "id": "1700000000000-42" }),
            "only the id"
        );

        // A subscriber leaving frees the slot.
        drop(subscriber);
        let mut again = get(port, Some(&token));
        let reopened = loop {
            let headers = read_until(&mut again, "\r\n\r\n");
            if headers.starts_with("HTTP/1.1 200") {
                break headers;
            }
            assert!(headers.starts_with("HTTP/1.1 409"), "{headers}");
            std::thread::sleep(POLL);
            again = get(port, Some(&token));
        };
        assert!(reopened.contains("text/event-stream"));
        drop(again);

        api.shutdown();
        let _ = std::fs::remove_dir_all(directory);
    }

    #[test]
    fn lifecycle_events_need_the_lab_and_the_query() {
        static OFF_HUB: Hub = Hub::new();
        static ON_HUB: Hub = Hub::new();
        let directory = std::env::temp_dir().join(format!(
            "hex-meeting-lifecycle-{}-{}",
            std::process::id(),
            crate::desktop::events::now_ms()
        ));
        std::fs::create_dir_all(&directory).unwrap();
        let start = |hub: &'static Hub, lifecycle: fn() -> bool, name: &str| {
            let events = EventLog::create(&directory.join(name)).unwrap();
            LocalApi::start_with_meeting_events(
                None,
                Arc::new(current_health),
                events,
                LocalApiOptions::default(),
                None,
                Source::on(hub, lifecycle),
            )
            .unwrap()
        };
        let lifecycle_path = format!("{PATH}?events=lifecycle");

        // Lab off: the query is refused, and nothing subscribes.
        let mut off = start(&OFF_HUB, || false, "off.ndjson");
        let refused = whole(get_path(
            off.document.port,
            Some(&off.document.token),
            &lifecycle_path,
        ));
        assert!(refused.starts_with("HTTP/1.1 403"), "{refused}");
        assert!(refused.contains("lifecycle-events-disabled"));
        let invalid = whole(get_path(
            off.document.port,
            Some(&off.document.token),
            &format!("{PATH}?events=everything"),
        ));
        assert!(invalid.starts_with("HTTP/1.1 400"), "{invalid}");
        off.shutdown();

        // Lab on: a plain subscriber still hears only finished meetings.
        let mut on = start(&ON_HUB, || true, "on.ndjson");
        let (port, token) = (on.document.port, on.document.token.clone());
        let mut plain = get(port, Some(&token));
        assert!(read_until(&mut plain, "\r\n\r\n").starts_with("HTTP/1.1 200"));
        ON_HUB.send(MeetingEvent::Started("1700000000000-42".into()));
        ON_HUB.publish("1700000000000-42");
        assert_eq!(
            data(&read_until(&mut plain, "\n\n")),
            serde_json::json!({ "type": "meeting.finished", "id": "1700000000000-42" })
        );
        drop(plain);

        // One that asked for lifecycle events hears each, ids only.
        let mut lifecycle = loop {
            let mut stream = get_path(port, Some(&token), &lifecycle_path);
            let headers = read_until(&mut stream, "\r\n\r\n");
            if headers.starts_with("HTTP/1.1 200") {
                break stream;
            }
            assert!(headers.starts_with("HTTP/1.1 409"), "{headers}");
            std::thread::sleep(POLL);
        };
        let sent = [
            MeetingEvent::Starting,
            MeetingEvent::Started("1700000000000-42".into()),
            MeetingEvent::Transcribing(Some("1700000000000-42".into())),
        ];
        for event in sent {
            ON_HUB.send(event);
        }
        let mut seen = String::new();
        while seen.matches("\n\n").count() < 3 {
            seen.push_str(&read_until(&mut lifecycle, "\n\n"));
        }
        let types: Vec<_> = seen
            .split_terminator("\n\n")
            .map(|event| data(&format!("{event}\n\n")))
            .collect();
        assert_eq!(
            types,
            [
                serde_json::json!({ "type": "meeting.starting" }),
                serde_json::json!({ "type": "meeting.started", "id": "1700000000000-42" }),
                serde_json::json!({ "type": "meeting.transcribing", "id": "1700000000000-42" }),
            ]
        );
        drop(lifecycle);
        on.shutdown();
        let _ = std::fs::remove_dir_all(directory);
    }
}
