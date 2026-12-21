use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::thread;

use ureq::unversioned::resolver::DefaultResolver;
use ureq::unversioned::transport::{Connector, TcpConnector};

use super::*;

/// What the fake proxy saw: each request's head, per connection.
type Seen = Arc<Mutex<Vec<Vec<String>>>>;

/// A step of the fake proxy: the answer to one request on a connection.
#[derive(Clone, Copy)]
enum Answer {
    /// 407 offering these `Proxy-Authenticate` values, then keep or close.
    Challenge(&'static [&'static str], bool),
    /// 200 to the CONNECT, then answer one tunnelled request with "ok".
    Open,
}

/// Serves `connections`, each a list of answers in order.
fn proxy(connections: Vec<Vec<Answer>>) -> (String, Seen) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    let seen: Seen = Arc::default();
    let log = seen.clone();
    thread::spawn(move || {
        for answers in connections {
            let (stream, _) = listener.accept().unwrap();
            serve(stream, &answers, &log);
        }
    });
    (address, seen)
}

fn serve(stream: TcpStream, answers: &[Answer], seen: &Seen) {
    let mut reader = BufReader::new(stream.try_clone().unwrap());
    let mut writer = stream;
    let mut requests = Vec::new();
    for answer in answers {
        let head = read_request(&mut reader);
        requests.push(head);
        match answer {
            Answer::Challenge(offers, keep) => {
                let mut response = String::from("HTTP/1.1 407 Proxy Authentication Required\r\n");
                for offer in *offers {
                    response.push_str(&format!("Proxy-Authenticate: {offer}\r\n"));
                }
                if !keep {
                    response.push_str("Connection: close\r\n");
                }
                response.push_str("Content-Length: 6\r\n\r\ndenied");
                writer.write_all(response.as_bytes()).unwrap();
                if !keep {
                    break;
                }
            }
            Answer::Open => {
                writer
                    .write_all(b"HTTP/1.1 200 Connection established\r\n\r\n")
                    .unwrap();
                requests.push(read_request(&mut reader));
                writer
                    .write_all(
                        b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok",
                    )
                    .unwrap();
            }
        }
    }
    seen.lock().unwrap().push(requests);
}

fn read_request(reader: &mut impl BufRead) -> String {
    let mut head = String::new();
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line).unwrap() == 0 || line == "\r\n" {
            return head;
        }
        head.push_str(&line);
    }
}

/// A sign-in that sends "first", then "second" once the proxy's token
/// is "challenge"; it records each scheme it's started with.
struct Fake;

static STARTED: Mutex<Vec<(Scheme, String)>> = Mutex::new(Vec::new());

impl Handshake for Fake {
    fn step(&mut self, challenge: Option<&[u8]>) -> io::Result<Vec<u8>> {
        match challenge {
            None => Ok(b"first".to_vec()),
            Some(b"challenge") => Ok(b"second".to_vec()),
            Some(_) => Err(io::Error::other("unexpected challenge")),
        }
    }
}

fn start(scheme: Scheme, host: &str) -> io::Result<Box<dyn Handshake>> {
    STARTED.lock().unwrap().push((scheme, host.to_owned()));
    Ok(Box::new(Fake))
}

fn get(proxy: &str, enabled: fn() -> bool) -> Result<String, Error> {
    let config = ureq::Agent::config_builder()
        .proxy(Some(Proxy::new(proxy).unwrap()))
        .build();
    let connector = ().chain(SignInProxy { enabled, start }).chain(TcpConnector::default());
    let agent = ureq::Agent::with_parts(config, connector, DefaultResolver::default());
    agent
        .get("http://models.invalid/file")
        .call()?
        .body_mut()
        .read_to_string()
}

fn authorization(request: &str) -> Option<&str> {
    request
        .lines()
        .find_map(|line| line.strip_prefix("Proxy-Authorization: "))
}

#[test]
fn signs_in_over_one_connection_when_the_proxy_asks() {
    let challenge = format!("Negotiate {}", encode(b"challenge"));
    let challenge: &'static str = Box::leak(challenge.into_boxed_str());
    let offers: &'static [&'static str] = Box::leak(vec![challenge].into_boxed_slice());
    let (address, seen) = proxy(vec![vec![
        Answer::Challenge(&["Basic realm=\"corp\"", "NTLM, Negotiate"], true),
        Answer::Challenge(offers, true),
        Answer::Open,
    ]]);
    assert_eq!(get(&address, || true).unwrap(), "ok");

    let seen = seen.lock().unwrap();
    let requests = &seen[0];
    assert!(requests[0].starts_with("CONNECT models.invalid:80 HTTP/1.1"));
    assert_eq!(authorization(&requests[0]), None, "asks first");
    let first = format!("Negotiate {}", encode(b"first"));
    let second = format!("Negotiate {}", encode(b"second"));
    assert_eq!(authorization(&requests[1]), Some(first.as_str()));
    assert_eq!(authorization(&requests[2]), Some(second.as_str()));
    assert!(requests[3].starts_with("GET /file"));
    assert_eq!(
        authorization(&requests[3]),
        None,
        "never sent to the destination"
    );
    assert!(
        STARTED
            .lock()
            .unwrap()
            .contains(&(Scheme::Negotiate, "127.0.0.1".into()))
    );
}

#[test]
fn reconnects_when_the_first_answer_closes() {
    let (address, seen) = proxy(vec![
        vec![Answer::Challenge(&["NTLM"], false)],
        vec![Answer::Open],
    ]);
    assert_eq!(get(&address, || true).unwrap(), "ok");

    let seen = seen.lock().unwrap();
    let ntlm = format!("NTLM {}", encode(b"first"));
    assert_eq!(authorization(&seen[1][0]), Some(ntlm.as_str()));
}

#[test]
fn a_refused_account_fails_naming_the_proxy_refusal() {
    let (address, _) = proxy(vec![vec![
        Answer::Challenge(&["Negotiate"], true),
        Answer::Challenge(&["Negotiate"], true),
    ]]);
    let error = get(&address, || true).unwrap_err();
    assert!(
        matches!(&error, Error::ConnectProxyFailed(why) if why.contains("turned down")),
        "{error}"
    );
}

#[test]
fn with_the_lab_off_a_407_fails_without_signing_in() {
    let (address, seen) = proxy(vec![vec![Answer::Challenge(&["Negotiate"], true)]]);
    let error = get(&address, || false).unwrap_err();
    assert!(matches!(error, Error::ConnectProxyFailed(_)), "{error}");
    // The proxy thread records once the client hangs up.
    for _ in 0..100 {
        if !seen.lock().unwrap().is_empty() {
            break;
        }
        thread::sleep(std::time::Duration::from_millis(10));
    }
    assert_eq!(authorization(&seen.lock().unwrap()[0][0]), None);
}

#[test]
fn base64_round_trips() {
    for bytes in [&b""[..], b"f", b"fo", b"foo", b"foob", &[0, 255, 128, 7, 9]] {
        assert_eq!(decode(&encode(bytes)).unwrap(), bytes);
    }
    assert_eq!(encode(b"foobar"), "Zm9vYmFy");
    assert_eq!(decode("TlRMTVNTUAAB"), Some(b"NTLMSSP\0\x01".to_vec()));
    assert_eq!(decode("not base64!"), None);
}

#[test]
fn reads_challenges_and_keep_alive() {
    let head = Head::parse(
        b"HTTP/1.0 407 x\r\nProxy-Authenticate: negotiate YWI=\r\nProxy-Connection: keep-alive",
    )
    .unwrap();
    assert_eq!(
        head.challenges(),
        vec![(Scheme::Negotiate, Some(b"ab".to_vec()))]
    );
    assert!(head.keeps_alive());
    let head = Head::parse(b"HTTP/1.1 407 x\r\nConnection: close").unwrap();
    assert!(!head.keeps_alive());
}
