use std::io::{Read, Write};
use std::path::PathBuf;

use super::*;
use crate::desktop::events::EventLog;
use crate::local_api::{LocalApi, LocalApiOptions};
use crate::phones::Settings;

struct Fixture {
    api: LocalApi,
    store: Store,
    port: u16,
    folder: PathBuf,
}

impl Drop for Fixture {
    fn drop(&mut self) {
        self.api.shutdown();
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

fn folder() -> PathBuf {
    let mut random = [0_u8; 6];
    getrandom::fill(&mut random).unwrap();
    let name: String = random.iter().map(|byte| format!("{byte:02x}")).collect();
    let folder = std::env::temp_dir().join(format!("hex-phone-listener-{name}"));
    std::fs::create_dir_all(&folder).unwrap();
    folder
}

fn unused_port() -> u16 {
    TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

/// A local API whose phone listener listens on loopback (This computer),
/// the one network a test can bind.
fn start() -> Fixture {
    let folder = folder();
    let store = Store::at(folder.join("phones.json"));
    let port = unused_port();
    let events = EventLog::create(&folder.join("events.ndjson")).unwrap();
    let api = LocalApi::start_bound(
        None,
        Arc::new(|| super::super::HealthResponse {
            version: "test",
            api_version: API_VERSION,
        }),
        events,
        LocalApiOptions {
            phones: Some(Options::fixed(
                store.clone(),
                Settings {
                    network: PhoneNetwork::ThisComputer,
                    port,
                    url: None,
                },
            )),
            ..Default::default()
        },
        None,
    )
    .unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    while TcpStream::connect(("127.0.0.1", port)).is_err() {
        assert!(Instant::now() < deadline, "the phone listener never bound");
        thread::sleep(Duration::from_millis(20));
    }
    Fixture {
        api,
        store,
        port,
        folder,
    }
}

fn send(port: u16, request: &str) -> String {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    stream.write_all(request.as_bytes()).unwrap();
    let mut response = Vec::new();
    let _ = stream.read_to_end(&mut response);
    String::from_utf8_lossy(&response).into_owned()
}

fn get(port: u16, token: Option<&str>, path: &str) -> String {
    let authorization = token.map_or(String::new(), |token| {
        format!("Authorization: Bearer {token}\r\n")
    });
    send(
        port,
        &format!(
            "GET {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n{authorization}Connection: close\r\n\r\n"
        ),
    )
}

fn post(port: u16, token: Option<&str>, path: &str, content_type: &str, body: &str) -> String {
    let authorization = token.map_or(String::new(), |token| {
        format!("Authorization: Bearer {token}\r\n")
    });
    send(
        port,
        &format!(
            "POST {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n{authorization}Content-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        ),
    )
}

fn status(response: &str) -> u16 {
    response
        .split(' ')
        .nth(1)
        .and_then(|status| status.parse().ok())
        .unwrap_or(0)
}

fn body(response: &str) -> serde_json::Value {
    let body = response.split_once("\r\n\r\n").map_or("", |(_, body)| body);
    serde_json::from_str(body).unwrap_or(serde_json::Value::Null)
}

fn pair(fixture: &Fixture) -> String {
    let code = fixture
        .store
        .begin_pairing(crate::desktop::events::now_ms())
        .unwrap();
    let response = post(
        fixture.port,
        None,
        "/pair",
        "application/json",
        &format!(r#"{{"code":"{code}","name":"Test phone"}}"#),
    );
    assert_eq!(status(&response), 200, "{response}");
    let body = body(&response);
    assert_eq!(body["name"], "Test phone");
    assert_eq!(body["apiVersion"], API_VERSION);
    body["token"].as_str().unwrap().to_owned()
}

#[test]
fn a_paired_phone_reaches_only_the_phone_routes() {
    let fixture = start();
    let token = pair(&fixture);
    let port = fixture.port;
    assert_eq!(status(&get(port, Some(&token), "/health")), 200);
    let capabilities = get(port, Some(&token), "/capabilities");
    assert_eq!(status(&capabilities), 200);
    assert_eq!(body(&capabilities)["maxClipMs"], 30_000);
    for path in [
        "/models",
        "/profile/vitals",
        "/meetings/events",
        "/meetings/active/levels",
        "/dictations/1/levels",
    ] {
        assert_eq!(status(&get(port, Some(&token), path)), 404, "{path}");
    }
    for path in [
        "/control",
        "/dictations",
        "/dev/control",
        "/models/parakeet_v2/prepare",
    ] {
        let response = post(port, Some(&token), path, "application/json", "{}");
        assert_eq!(status(&response), 404, "{path}: {response}");
    }
}

#[test]
fn only_a_paired_phones_own_token_is_accepted() {
    let fixture = start();
    let port = fixture.port;
    let owner = fixture.api.document.token.clone();
    let token = pair(&fixture);
    assert_eq!(status(&get(port, None, "/health")), 401);
    assert_eq!(
        status(&get(port, Some(&owner), "/health")),
        401,
        "the owner's token stays off the phone listener"
    );
    let mut wrong = token.clone();
    wrong.pop();
    wrong.push(if token.ends_with('0') { '1' } else { '0' });
    assert_eq!(status(&get(port, Some(&wrong), "/health")), 401);
    let basic = send(
        port,
        &format!(
            "GET /health HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nAuthorization: Basic {token}\r\nConnection: close\r\n\r\n"
        ),
    );
    assert_eq!(status(&basic), 401);
    // The phone's token never opens the owner's API either.
    let owner_port = fixture.api.document.port;
    let on_owner = send(
        owner_port,
        &format!(
            "GET /health HTTP/1.1\r\nHost: 127.0.0.1\r\nAuthorization: Bearer {token}\r\nConnection: close\r\n\r\n"
        ),
    );
    assert_eq!(status(&on_owner), 401);
}

#[test]
fn a_revoked_phone_is_refused_on_its_next_request() {
    let fixture = start();
    let token = pair(&fixture);
    assert_eq!(status(&get(fixture.port, Some(&token), "/health")), 200);
    let id = fixture.store.read().unwrap().devices[0].id.clone();
    assert_eq!(fixture.store.revoke(Some(&id)).unwrap(), 1);
    assert_eq!(status(&get(fixture.port, Some(&token), "/health")), 401);
}

#[test]
fn the_host_must_name_the_listener_itself() {
    let fixture = start();
    let token = pair(&fixture);
    let port = fixture.port;
    for host in [
        "evil.example",
        "localhost",
        &format!("localhost:{port}"),
        "127.0.0.1:1",
        "100.100.1.2",
    ] {
        let response = send(
            port,
            &format!(
                "GET /health HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {token}\r\nConnection: close\r\n\r\n"
            ),
        );
        assert_eq!(status(&response), 403, "{host}");
        assert_eq!(body(&response)["code"], "invalid-host");
    }
    let no_host = send(
        port,
        &format!(
            "GET /health HTTP/1.1\r\nAuthorization: Bearer {token}\r\nConnection: close\r\n\r\n"
        ),
    );
    assert_eq!(status(&no_host), 403, "a request without Host is refused");
    let bare = send(
        port,
        &format!(
            "GET /health HTTP/1.1\r\nHost: 127.0.0.1\r\nAuthorization: Bearer {token}\r\nConnection: close\r\n\r\n"
        ),
    );
    assert_eq!(status(&bare), 200);
}

#[test]
fn wrong_pairing_codes_and_tokens_lock_the_sender_out() {
    let fixture = start();
    let port = fixture.port;
    let code = fixture
        .store
        .begin_pairing(crate::desktop::events::now_ms())
        .unwrap();
    let wrong = if code.starts_with('0') {
        "1111111111"
    } else {
        "0000000000"
    };
    let response = post(
        port,
        None,
        "/pair",
        "application/json",
        &format!(r#"{{"code":"{wrong}"}}"#),
    );
    assert_eq!(status(&response), 403);
    assert_eq!(body(&response)["code"], "pairing-code-wrong");
    for _ in 1..MAX_FAILURES {
        assert_eq!(status(&get(port, Some("hexp_nope"), "/health")), 401);
    }
    let locked = post(
        port,
        None,
        "/pair",
        "application/json",
        &format!(r#"{{"code":"{code}"}}"#),
    );
    assert_eq!(status(&locked), 429, "{locked}");
    assert_eq!(body(&locked)["code"], "too-many-attempts");
    assert!(fixture.store.read().unwrap().devices.is_empty());
}

#[test]
fn pairing_needs_a_code_from_hex_phones_pair() {
    let fixture = start();
    let response = post(
        fixture.port,
        None,
        "/pair",
        "application/json",
        r#"{"code":"ABCDEFGHJK"}"#,
    );
    assert_eq!(status(&response), 403);
    assert_eq!(body(&response)["code"], "pairing-not-started");
    let oversized = post(
        fixture.port,
        None,
        "/pair",
        "application/json",
        &"x".repeat(MAX_PAIR_BYTES + 1),
    );
    assert_eq!(status(&oversized), 413);
    let not_json = post(fixture.port, None, "/pair", "text/plain", "{}");
    assert_eq!(status(&not_json), 415);
}

#[test]
fn a_phones_clip_is_bounded_raw_and_never_loads_a_model() {
    let fixture = start();
    let token = pair(&fixture);
    let port = fixture.port;
    let send_wav = |path: &str, length: usize| {
        send(
            port,
            &format!(
                "POST {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nAuthorization: Bearer {token}\r\nContent-Type: audio/wav\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n"
            ),
        )
    };
    assert_eq!(
        status(&send_wav("/transcriptions", MAX_CLIP_BYTES + 1)),
        413
    );
    for asked in ["process=global", "timestamps=word", "model=parakeet_v2"] {
        assert_eq!(
            status(&send_wav(&format!("/transcriptions?{asked}"), 44)),
            400,
            "{asked}"
        );
    }
    let wrong_type = post(
        port,
        Some(&token),
        "/transcriptions",
        "application/octet-stream",
        "x",
    );
    assert_eq!(status(&wrong_type), 415);
    // No dictation engine runs in tests: the clip is refused rather than
    // loaded onto a model of the service's own.
    let response = send_wav("/transcriptions", 44);
    assert_eq!(status(&response), 503, "{response}");
    let stream = post(
        port,
        Some(&token),
        "/streams",
        "application/json",
        r#"{"sampleFormat":"s16le","sampleRate":16000}"#,
    );
    assert_eq!(status(&stream), 503, "{stream}");
}

#[test]
fn the_openai_route_takes_a_phone_token_and_a_form() {
    let fixture = start();
    let token = pair(&fixture);
    let port = fixture.port;
    let form = "--b\r\nContent-Disposition: form-data; name=\"file\"; filename=\"a.wav\"\r\n\r\nRIFF\r\n--b--\r\n";
    let path = "/v1/audio/transcriptions";
    assert_eq!(
        status(&post(
            port,
            None,
            path,
            "multipart/form-data; boundary=b",
            form
        )),
        401
    );
    let wrong_type = post(port, Some(&token), path, "audio/wav", "RIFF");
    assert_eq!(status(&wrong_type), 415);
    assert_eq!(body(&wrong_type)["error"]["code"], "unsupported_media_type");
    // No dictation engine runs in tests: refused, never loaded on a copy.
    let response = post(
        port,
        Some(&token),
        path,
        "multipart/form-data; boundary=b",
        form,
    );
    assert_eq!(status(&response), 503, "{response}");
    assert_eq!(body(&response)["error"]["type"], "server_error");
}

#[test]
fn each_phone_is_rate_limited() {
    let server = Server::new(Store::at(PathBuf::from("unused")));
    let admitted = (0..100).filter(|_| server.admit("a1b2c3d4")).count();
    assert!(
        (RATE_BURST as usize..RATE_BURST as usize + 5).contains(&admitted),
        "{admitted}"
    );
    assert!(server.admit("other"), "another phone has its own allowance");
}

#[test]
fn nothing_is_bound_outside_the_chosen_network() {
    let (sender, _pending) = mpsc::sync_channel(1);
    let shutdown = Arc::new(AtomicBool::new(false));
    for (network, address) in [
        (PhoneNetwork::Tailnet, "127.0.0.1:0"),
        (PhoneNetwork::Tailnet, "0.0.0.0:0"),
        (PhoneNetwork::LocalNetwork, "127.0.0.1:0"),
        (PhoneNetwork::LocalNetwork, "[::]:0"),
        (PhoneNetwork::ThisComputer, "0.0.0.0:0"),
    ] {
        assert!(
            listen(address.parse().unwrap(), network, sender.clone(), &shutdown).is_err(),
            "{network:?} {address}"
        );
    }
}

#[test]
fn a_peer_outside_the_network_gets_no_answer() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let port = listener.local_addr().unwrap().port();
    let (sender, pending) = mpsc::sync_channel(4);
    let stop = Arc::new(AtomicBool::new(false));
    let shutdown = AtomicBool::new(false);
    let thread_stop = stop.clone();
    let accepting = thread::spawn(move || {
        // A tailnet listener, reached from loopback.
        accept(
            &listener,
            PhoneNetwork::Tailnet,
            &sender,
            &thread_stop,
            &shutdown,
        );
    });
    let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(3)))
        .unwrap();
    let _ = stream.write_all(b"GET /health HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n");
    let mut response = Vec::new();
    let _ = stream.read_to_end(&mut response);
    assert!(response.is_empty(), "the connection is closed unanswered");
    assert!(pending.try_recv().is_err(), "it never reaches a worker");
    stop.store(true, Ordering::Release);
    accepting.join().unwrap();
}
