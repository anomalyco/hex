//! The phone listener (Labs › Phones can dictate through this computer,
//! `docs/phones.md`): a second, separate HTTP listener for paired phones.
//!
//! - It listens only while the lab is on, on its own port, bound to each of
//!   this computer's addresses on the chosen network (`crate::phones::network`),
//!   never `0.0.0.0`; a connection from outside that network is dropped
//!   unanswered.
//! - It answers only `POST /pair`, `/health`, `/capabilities`,
//!   `POST /transcriptions`, `/streams` and OpenAI's
//!   `POST /v1/audio/transcriptions` (`super::openai`). The owner's routes (`/control`,
//!   `/dictations`, model preparation, meetings, profiling) don't exist here,
//!   and the owner's token is not accepted: each phone uses its own.
//! - `Host` must name the listener's own address or `labs.phones_url`.
//! - Repeated bad tokens or pairing codes lock the sender out for a minute,
//!   and each phone is rate-limited.
//! - Audio runs only on the model dictation holds, behind dictation
//!   (`Placement::SharedOnly`, and `/streams`' own yielding), never on a
//!   second copy, and is never saved; nothing a phone sends is logged.

use std::collections::HashMap;
use std::net::{IpAddr, SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, TrySendError};
use std::sync::{Arc, Mutex, RwLock};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime};

use serde::Deserialize;

use super::{
    ACCEPT_RETRY, API_VERSION, HttpContext, HttpRequest, HttpResponse, RequestAction,
    body_read_response, http_worker, json_post_action, read_body_bounded, streams, transcriptions,
    write_response,
};
use crate::phones::network::{self, PhoneNetwork};
use crate::phones::registry::{PairError, Registry, Store};
use crate::transcription::service::Placement;

const WORKERS: usize = 2;
const QUEUE: usize = 8;
/// How often the supervisor looks for address and setting changes.
const RESCAN: Duration = Duration::from_secs(5);
const MAX_PAIR_BYTES: usize = 512;
const PAIR_TIMEOUT: Duration = Duration::from_secs(2);
/// 30 s of 48 kHz stereo 16-bit WAV, with room for its header.
pub(super) const MAX_CLIP_BYTES: usize = 6 * 1024 * 1024;
/// Bad tokens or pairing codes from one address within a minute before it
/// is refused for a minute.
const MAX_FAILURES: u32 = 10;
const FAILURE_WINDOW: Duration = Duration::from_secs(60);
/// Requests a phone may make each second, and in a burst.
const RATE_PER_SECOND: f64 = 20.0;
const RATE_BURST: f64 = 40.0;
/// Addresses whose failures are remembered at once.
const MAX_TRACKED: usize = 1024;

/// The phone listener's routing state, shared by its workers.
pub(super) struct Server {
    store: Store,
    cache: Mutex<Cache>,
    bound: RwLock<Vec<SocketAddr>>,
    url: RwLock<Option<String>>,
    failures: Mutex<HashMap<IpAddr, Failures>>,
    buckets: Mutex<HashMap<String, Bucket>>,
}

#[derive(Default)]
struct Cache {
    stamp: Option<(SystemTime, u64)>,
    registry: Registry,
}

struct Failures {
    count: u32,
    since: Instant,
}

struct Bucket {
    tokens: f64,
    at: Instant,
}

#[derive(Deserialize)]
struct PairRequest {
    code: String,
    #[serde(default)]
    name: String,
}

impl Server {
    pub(super) fn new(store: Store) -> Self {
        Self {
            store,
            cache: Mutex::default(),
            bound: RwLock::default(),
            url: RwLock::default(),
            failures: Mutex::default(),
            buckets: Mutex::default(),
        }
    }

    fn set_bound(&self, bound: Vec<SocketAddr>, url: Option<String>) {
        *self
            .bound
            .write()
            .unwrap_or_else(|error| error.into_inner()) = bound;
        *self.url.write().unwrap_or_else(|error| error.into_inner()) = url;
    }

    /// Routes one phone request; anything not listed is `404`.
    pub(super) fn route(
        self: &Arc<Self>,
        request: HttpRequest,
        context: &HttpContext,
        connection: &TcpStream,
    ) -> RequestAction {
        let respond = RequestAction::Respond;
        let Ok(peer) = connection
            .peer_addr()
            .map(|peer| network::canonical(peer.ip()))
        else {
            return respond(HttpResponse::empty(400));
        };
        let host_ok = request.host.as_deref().is_some_and(|host| {
            let bound = self.bound.read().unwrap_or_else(|error| error.into_inner());
            let url = self.url.read().unwrap_or_else(|error| error.into_inner());
            crate::phones::host_allowed(host, &bound, url.as_deref())
        });
        if !host_ok {
            return respond(HttpResponse::code(403, "invalid-host"));
        }
        if self.locked_out(peer) {
            return respond(HttpResponse::code(429, "too-many-attempts"));
        }
        let path = request.path.split('?').next().unwrap_or("/").to_owned();
        if path == "/pair" {
            if request.method != "POST" {
                return respond(HttpResponse::code(404, "not_found"));
            }
            let server = self.clone();
            return json_post_action(
                request,
                true,
                "pairing-unavailable",
                MAX_PAIR_BYTES,
                "request-too-large",
                move |content_length, body_prefix| RequestAction::PhonePair {
                    server,
                    peer,
                    content_length,
                    body_prefix,
                },
            );
        }
        let device = request
            .authorization
            .as_deref()
            .and_then(|value| value.strip_prefix("Bearer "))
            .and_then(|token| self.authenticate(token));
        let Some((id, last_used_ms)) = device else {
            self.fail(peer);
            return respond(HttpResponse::empty(401));
        };
        if !self.admit(&id) {
            return respond(HttpResponse::code(429, "rate-limited"));
        }
        self.store
            .touch(&id, last_used_ms, crate::desktop::events::now_ms());
        // Phones get raw text: no Global-mode processing or timings yet.
        if query_names(&request.path, &["process", "timestamps", "model"]) {
            return respond(HttpResponse::code(400, "invalid-request"));
        }
        match (request.method.as_str(), path.as_str()) {
            ("GET", "/health") => respond(HttpResponse::json(200, &(context.health)())),
            ("GET", "/capabilities") => respond(capabilities()),
            ("POST", "/transcriptions") => transcription_action(request, context),
            ("POST", "/v1/audio/transcriptions") => super::openai::action(request, context),
            ("POST", "/streams") => streams::create_action(request),
            _ => match streams::stream_path(&path) {
                Some((stream, action)) => {
                    let action = action.to_owned();
                    streams::route(request, stream, &action, context)
                }
                None => respond(HttpResponse::code(404, "not_found")),
            },
        }
    }

    /// The paired phone `token` belongs to, from the phone list as last
    /// saved (re-read only after the file changes).
    fn authenticate(&self, token: &str) -> Option<(String, Option<u64>)> {
        let mut cache = self.cache.lock().unwrap_or_else(|error| error.into_inner());
        let stamp = self.store.stamp();
        if stamp.is_none() || stamp != cache.stamp {
            cache.registry = match stamp {
                Some(_) => self.store.read().unwrap_or_else(|error| {
                    tracing::warn!(error = %format!("{error:#}"), "the phone list is unreadable");
                    Registry::default()
                }),
                None => Registry::default(),
            };
            cache.stamp = stamp;
        }
        cache
            .registry
            .authenticate(token)
            .map(|device| (device.id.clone(), device.last_used_ms))
    }

    /// Answers `POST /pair`: a one-time code from `hex phones pair` for
    /// this phone's own token.
    pub(super) fn pair(
        &self,
        connection: &mut TcpStream,
        peer: IpAddr,
        content_length: usize,
        mut body: Vec<u8>,
        context: &HttpContext,
    ) -> HttpResponse {
        if let Err(error) = read_body_bounded(
            connection,
            content_length,
            &mut body,
            &context.shutdown,
            MAX_PAIR_BYTES,
            PAIR_TIMEOUT,
        ) {
            return body_read_response(error);
        }
        let Ok(request) = serde_json::from_slice::<PairRequest>(&body) else {
            return HttpResponse::code(400, "invalid-request");
        };
        let now = crate::desktop::events::now_ms();
        match self
            .store
            .complete_pairing(&request.code, &request.name, now)
        {
            Ok(paired) => {
                tracing::info!(phone = %paired.id, "a phone paired");
                HttpResponse::json(
                    200,
                    &serde_json::json!({
                        "token": paired.token,
                        "id": paired.id,
                        "name": paired.name,
                        "apiVersion": API_VERSION,
                    }),
                )
            }
            Err(error) => {
                if matches!(error, PairError::Wrong | PairError::NoPairing) {
                    self.fail(peer);
                }
                let status = match &error {
                    PairError::NoPairing | PairError::Wrong => 403,
                    PairError::TooManyDevices => 409,
                    PairError::Storage(report) => {
                        tracing::error!(error = %format!("{report:#}"), "could not save a phone");
                        500
                    }
                };
                HttpResponse::code(status, error.code())
            }
        }
    }

    fn locked_out(&self, peer: IpAddr) -> bool {
        let failures = self
            .failures
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        failures.get(&peer).is_some_and(|failures| {
            failures.count >= MAX_FAILURES && failures.since.elapsed() < FAILURE_WINDOW
        })
    }

    fn fail(&self, peer: IpAddr) {
        let mut failures = self
            .failures
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if failures.len() >= MAX_TRACKED {
            failures.retain(|_, failures| failures.since.elapsed() < FAILURE_WINDOW);
        }
        let entry = failures.entry(peer).or_insert_with(|| Failures {
            count: 0,
            since: Instant::now(),
        });
        if entry.since.elapsed() >= FAILURE_WINDOW {
            *entry = Failures {
                count: 0,
                since: Instant::now(),
            };
        }
        entry.count = entry.count.saturating_add(1);
        if entry.count == MAX_FAILURES {
            // Each lockout runs a full minute from the last allowed try.
            entry.since = Instant::now();
        }
    }

    /// Takes one request from `id`'s token bucket.
    fn admit(&self, id: &str) -> bool {
        let mut buckets = self
            .buckets
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let now = Instant::now();
        let bucket = buckets.entry(id.to_owned()).or_insert(Bucket {
            tokens: RATE_BURST,
            at: now,
        });
        let refill = now.duration_since(bucket.at).as_secs_f64() * RATE_PER_SECOND;
        bucket.tokens = (bucket.tokens + refill).min(RATE_BURST);
        bucket.at = now;
        if bucket.tokens < 1.0 {
            return false;
        }
        bucket.tokens -= 1.0;
        true
    }
}

/// Whether `path`'s query names any of `names`.
fn query_names(path: &str, names: &[&str]) -> bool {
    let query = path
        .split_once('?')
        .map(|(_, query)| query)
        .unwrap_or_default();
    url::form_urlencoded::parse(query.as_bytes()).any(|(name, _)| names.contains(&name.as_ref()))
}

/// What a phone needs to know: the model dictation holds, and that a clip
/// is at most 30 s (longer audio goes through `/streams`).
fn capabilities() -> HttpResponse {
    let held = crate::transcription::engine::TranscriptionEngine::shared()
        .and_then(|engine| engine.held_selection());
    HttpResponse::json(
        200,
        &serde_json::json!({
            "apiVersion": API_VERSION,
            "audioFormats": ["audio/wav"],
            "streams": held.is_some(),
            "model": held.as_ref().map(|selection| selection.model.as_str()),
            "language": held.as_ref().map(|selection| selection.language.clone()),
            "maxClipMs": crate::transcription::service::SHARED_MAX_SAMPLES / 16,
        }),
    )
}

/// `POST /transcriptions` for a phone: a WAV clip of at most 30 s on the
/// model dictation holds, never a second copy.
fn transcription_action(request: HttpRequest, context: &HttpContext) -> RequestAction {
    let respond = RequestAction::Respond;
    if !request.has_content_type("audio/wav") {
        return respond(HttpResponse::code(415, "unsupported-audio"));
    }
    let Some(content_length) = request.content_length else {
        return respond(HttpResponse::code(411, "length-required"));
    };
    if content_length > MAX_CLIP_BYTES {
        return respond(HttpResponse::code(413, "clip-too-long"));
    }
    let Some(engine) = crate::transcription::engine::TranscriptionEngine::shared() else {
        return respond(HttpResponse::code(503, "engine-unavailable"));
    };
    let Some(selection) = engine.held_selection() else {
        return respond(HttpResponse::code(503, "model-not-loaded"));
    };
    let Some(admission) = context.transcription.admit_audio() else {
        return respond(HttpResponse::code(429, "queue-full"));
    };
    RequestAction::Transcribe {
        admitted: transcriptions::Admitted {
            selection,
            admission,
            guard: None,
            timings: crate::transcription::transcript::TimestampLevel::None,
            placement: Placement::SharedOnly,
            max_bytes: MAX_CLIP_BYTES,
        },
        content_length,
        body_prefix: request.body_prefix,
    }
}

/// The phone listener of the running app's local API (`LocalApiOptions::phones`).
pub(crate) struct Options {
    store: Store,
    /// The listener's settings while it should listen; `None` while off.
    wanted: Box<dyn Fn() -> Option<crate::phones::Settings> + Send>,
}

impl Options {
    /// Listens while Labs › Phones can dictate through this computer is on,
    /// with the settings last applied.
    pub(crate) fn app() -> Option<Self> {
        Store::open()
            .inspect_err(|error| {
                tracing::warn!(error = %format!("{error:#}"), "phone listener unavailable");
            })
            .ok()
            .map(|store| Self {
                store,
                wanted: Box::new(|| crate::labs::phones().then(crate::phones::settings)),
            })
    }

    #[cfg(test)]
    pub(super) fn fixed(store: Store, settings: crate::phones::Settings) -> Self {
        Self {
            store,
            wanted: Box::new(move || Some(settings.clone())),
        }
    }
}

/// The phone listener's supervisor; stopping it closes every listener and
/// joins its workers.
pub(super) struct Supervisor {
    stop: Option<mpsc::SyncSender<()>>,
    thread: Option<JoinHandle<()>>,
}

impl Supervisor {
    /// Starts the supervisor. It binds nothing while `wanted` says off.
    pub(super) fn start(context: Arc<HttpContext>, options: Options) -> Option<Self> {
        let Options { store, wanted } = options;
        let (stop, stopped) = mpsc::sync_channel(1);
        let thread = thread::Builder::new()
            .name("phone-listener".into())
            .spawn(move || supervise(&context, Arc::new(Server::new(store)), &*wanted, &stopped))
            .inspect_err(|error| tracing::error!(%error, "could not start the phone listener"))
            .ok()?;
        Some(Self {
            stop: Some(stop),
            thread: Some(thread),
        })
    }

    pub(super) fn join(mut self) {
        drop(self.stop.take());
        if let Some(thread) = self.thread.take()
            && thread.join().is_err()
        {
            tracing::error!("phone listener panicked");
        }
    }
}

struct Listener {
    address: SocketAddr,
    network: PhoneNetwork,
    stop: Arc<AtomicBool>,
    thread: JoinHandle<()>,
}

fn supervise(
    context: &Arc<HttpContext>,
    server: Arc<Server>,
    wanted: &dyn Fn() -> Option<crate::phones::Settings>,
    stopped: &mpsc::Receiver<()>,
) {
    let (connections, pending) = mpsc::sync_channel::<TcpStream>(QUEUE);
    let pending = Arc::new(Mutex::new(pending));
    let workers: Vec<_> = (0..WORKERS)
        .filter_map(|index| {
            let pending = pending.clone();
            let context = context.clone();
            let server = server.clone();
            thread::Builder::new()
                .name(format!("phone-http-{index}"))
                .spawn(move || {
                    http_worker(pending, context, |request, context, connection| {
                        server.route(request, context, connection)
                    });
                })
                .ok()
        })
        .collect();
    let mut listeners: Vec<Listener> = Vec::new();
    let mut failed: Vec<SocketAddr> = Vec::new();
    loop {
        let settings = wanted();
        let network = settings.as_ref().map(|settings| settings.network);
        let port = settings
            .as_ref()
            .map_or(crate::phones::DEFAULT_PORT, |settings| {
                match settings.port {
                    0 => crate::phones::DEFAULT_PORT,
                    port => port,
                }
            });
        let addresses: Vec<SocketAddr> = network
            .map(network::addresses)
            .unwrap_or_default()
            .into_iter()
            .map(|ip| SocketAddr::new(ip, port))
            .collect();
        let (keep, close): (Vec<_>, Vec<_>) = listeners.drain(..).partition(|listener| {
            Some(listener.network) == network && addresses.contains(&listener.address)
        });
        listeners = keep;
        close_listeners(close);
        if let Some(network) = network {
            for address in &addresses {
                if listeners
                    .iter()
                    .any(|listener| listener.address == *address)
                {
                    continue;
                }
                match listen(*address, network, connections.clone(), &context.shutdown) {
                    Ok(listener) => {
                        failed.retain(|other| other != address);
                        tracing::info!(network = network.name(), port, "phone listener started");
                        listeners.push(listener);
                    }
                    Err(error) if !failed.contains(address) => {
                        failed.push(*address);
                        tracing::warn!(%error, network = network.name(), port, "phone listener could not bind");
                    }
                    Err(_) => {}
                }
            }
        }
        server.set_bound(
            listeners.iter().map(|listener| listener.address).collect(),
            settings.and_then(|settings| settings.url),
        );
        if context.shutdown.load(Ordering::Acquire) {
            break;
        }
        match stopped.recv_timeout(RESCAN) {
            Err(RecvTimeoutError::Timeout) => {}
            Ok(()) | Err(RecvTimeoutError::Disconnected) => break,
        }
    }
    close_listeners(listeners);
    drop(connections);
    for worker in workers {
        if worker.join().is_err() {
            tracing::error!("phone listener worker panicked");
        }
    }
}

fn close_listeners(listeners: Vec<Listener>) {
    for listener in &listeners {
        listener.stop.store(true, Ordering::Release);
    }
    for listener in listeners {
        if listener.thread.join().is_err() {
            tracing::error!("phone listener accept loop panicked");
        }
    }
}

/// Binds `address` and accepts connections from `network`'s peers into
/// `connections` until `stop` or `shutdown`.
fn listen(
    address: SocketAddr,
    network: PhoneNetwork,
    connections: mpsc::SyncSender<TcpStream>,
    shutdown: &Arc<AtomicBool>,
) -> std::io::Result<Listener> {
    if !network::bindable(network, address.ip()) {
        return Err(std::io::Error::other(
            "refusing to bind outside the phone network",
        ));
    }
    let listener = TcpListener::bind(address)?;
    listener.set_nonblocking(true)?;
    let stop = Arc::new(AtomicBool::new(false));
    let thread_stop = stop.clone();
    let shutdown = shutdown.clone();
    let thread = thread::Builder::new()
        .name("phone-accept".into())
        .spawn(move || accept(&listener, network, &connections, &thread_stop, &shutdown))?;
    Ok(Listener {
        address,
        network,
        stop,
        thread,
    })
}

fn accept(
    listener: &TcpListener,
    network: PhoneNetwork,
    connections: &mpsc::SyncSender<TcpStream>,
    stop: &AtomicBool,
    shutdown: &AtomicBool,
) {
    while !stop.load(Ordering::Acquire) && !shutdown.load(Ordering::Acquire) {
        match listener.accept() {
            // A peer outside the chosen network gets no answer at all.
            Ok((_, peer)) if !network::peer_allowed(network, peer.ip()) => {}
            Ok((stream, _)) => match connections.try_send(stream) {
                Ok(()) => {}
                Err(TrySendError::Full(mut stream)) => {
                    let _ = write_response(&mut stream, HttpResponse::empty(503));
                }
                Err(TrySendError::Disconnected(_)) => return,
            },
            // Bounded waits, so a stop is seen within a second without a
            // wake connection to an address that may be gone.
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                #[cfg(unix)]
                super::wait_for_connection(listener, super::ACCEPT_WAIT);
                #[cfg(windows)]
                super::wait_for_connection(listener, None);
            }
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
            Err(error) => {
                tracing::debug!(%error, "phone listener accept failed");
                thread::sleep(ACCEPT_RETRY);
            }
        }
    }
}

#[cfg(test)]
#[path = "phones_tests.rs"]
mod tests;
