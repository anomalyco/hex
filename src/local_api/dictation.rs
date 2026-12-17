//! Running-app dictation (`/dictations`): a host starts, finishes, cancels
//! and observes a dictation the app records. The macOS recognition loop and
//! the Linux and Windows listeners drive it; without a capture loop (`hex
//! service`) the routes answer `service-capture-unavailable` and
//! `/capabilities` reports `serviceCapture: false`. A start with
//! `"partials": true` also streams the text so far (`/partials`) where the
//! listener streams the recording (`dictationPartials`); a capture pinned to
//! OpenCode Console is whole-clip, so its start is accepted but publishes no
//! partials. The 201 reply echoes the pin the capture loop resolved
//! (`backend`); this layer uses that pin to choose whether `/finish` waits on
//! the local control or without a deadline for Console.

use std::collections::{BTreeSet, HashMap, VecDeque};
use std::io::Write;
use std::net::TcpStream;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, SyncSender, TryRecvError};
use std::time::Duration;

use serde::Deserialize;

use super::{
    DEVELOPER_CONTROL_TIMEOUT, DictationAction, HttpContext, HttpResponse,
    MAX_DICTATION_SOURCE_BYTES, Streaming, body_read_response, generate_token, read_body_bounded,
    write_response, write_sse, write_sse_headers, write_stream_headers,
};
use crate::dictation::service::{
    DictationAudioChunk, DictationControl, DictationLevel, PinnedBackend,
};
use crate::transcription::engine::Partial;

/// A local capture's `/finish` control wait. A Console capture has no
/// deadline.
const DICTATION_CONTROL_TIMEOUT: Duration = Duration::from_secs(120);
/// How often an unbounded `/finish` wakes to notice shutdown. It never ends
/// the wait.
const FINISH_POLL: Duration = Duration::from_millis(100);
/// How many Console-pinned starts keep their finish unbounded. One dictation
/// records at a time; this only keeps a retry after a newer start from falling
/// back to the local wait.
const CONSOLE_FINISHES: usize = 16;
/// How many levels or partials each dictation's channel queues before its
/// owner subscribes.
const OBSERVATION_QUEUE: usize = 8;

/// Where the app's capture loop takes `/dictations` controls: the macOS
/// recognition loop's own control queue, or the Linux or Windows listener's.
#[cfg(target_os = "macos")]
pub(crate) type Control = SyncSender<crate::recognition::RecognitionControl>;
#[cfg(not(target_os = "macos"))]
pub(crate) type Control = SyncSender<DictationControl>;

pub(in crate::local_api) struct Dictations {
    control: Option<Control>,
    levels: Subscriptions<DictationLevel>,
    partials: Subscriptions<Partial>,
    /// Starts that pinned OpenCode Console, by dictation id. A Console
    /// `/finish` waits without a deadline; every other id keeps the local
    /// control wait. The capture loop owns the pin; this is the echoed value,
    /// not a second decision.
    console_finishes: Mutex<BTreeSet<u64>>,
}

impl Dictations {
    pub(in crate::local_api) fn new(control: Option<Control>) -> Self {
        Self {
            control,
            levels: Subscriptions::default(),
            partials: Subscriptions::default(),
            console_finishes: Mutex::default(),
        }
    }

    pub(in crate::local_api) fn available(&self) -> bool {
        self.control.is_some()
    }

    /// Whether a dictation started with `"partials": true` streams its text
    /// so far. The macOS recognition loop doesn't stream a client's
    /// recording, so it has none.
    pub(in crate::local_api) fn partials_available(&self) -> bool {
        self.available() && cfg!(not(target_os = "macos"))
    }

    /// Keeps a Console-pinned start's finish unbounded. A local pin is not
    /// recorded: it keeps the local control wait. The oldest Console id is
    /// forgotten once the small record is full.
    fn set_resolved(&self, id: u64, backend: PinnedBackend) {
        let mut console_finishes = self.lock_console_finishes();
        match backend {
            PinnedBackend::Console => {
                console_finishes.insert(id);
                while console_finishes.len() > CONSOLE_FINISHES {
                    console_finishes.pop_first();
                }
            }
            PinnedBackend::Local => {
                console_finishes.remove(&id);
            }
        }
    }

    /// How long this capture's `/finish` waits. None is no deadline: a
    /// Console exchange may legitimately take as long as the provider needs.
    /// A retry after a failed finish finds the record still here.
    fn finish_wait(&self, id: u64) -> Option<Duration> {
        if self.lock_console_finishes().contains(&id) {
            None
        } else {
            Some(DICTATION_CONTROL_TIMEOUT)
        }
    }

    /// Only a successful transcript releases the record. Every error (a busy
    /// `503`, a nonterminal `409`, a local `504`) keeps it, because the
    /// capture may still finish and its retry must wait the same way.
    fn finish_answered(&self, id: u64, status: u16) {
        if status == 200 {
            self.clear_resolved(id);
        }
    }

    /// A successful cancel releases the record. Every refusal, including
    /// `dictation-finishing`, keeps it: the capture may still be finishing,
    /// and its retry must wait for it.
    fn cancel_answered(&self, id: u64, status: u16) {
        if status == 204 {
            self.clear_resolved(id);
        }
    }

    /// Forgets `id` only: a newer start's record is never cleared by an older
    /// capture's late answer.
    fn clear_resolved(&self, id: u64) {
        self.lock_console_finishes().remove(&id);
    }

    fn lock_console_finishes(&self) -> std::sync::MutexGuard<'_, BTreeSet<u64>> {
        self.console_finishes
            .lock()
            .unwrap_or_else(|error| error.into_inner())
    }
}

/// Each dictation's observation channel, until its owner subscribes once.
struct Subscriptions<T>(Mutex<HashMap<u64, Subscription<T>>>);

impl<T> Default for Subscriptions<T> {
    fn default() -> Self {
        Self(Mutex::default())
    }
}

struct Subscription<T> {
    owner_token: String,
    receiver: Receiver<T>,
    /// Observations `prune` read while checking the channel, delivered
    /// first so checking never loses one.
    pending: VecDeque<T>,
}

/// One dictation's levels or partials, as its owner subscribes to them.
struct Observations<T> {
    pending: VecDeque<T>,
    receiver: Receiver<T>,
}

impl<T> Subscriptions<T> {
    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<u64, Subscription<T>>> {
        self.0.lock().unwrap_or_else(|error| error.into_inner())
    }

    fn insert(&self, id: u64, owner_token: String, receiver: Receiver<T>) {
        self.lock().insert(
            id,
            Subscription {
                owner_token,
                receiver,
                pending: VecDeque::new(),
            },
        );
    }

    /// Drops the channels of dictations that ended unobserved.
    fn prune(&self) {
        let mut subscriptions = self.lock();
        subscriptions.retain(|_, subscription| match subscription.receiver.try_recv() {
            Ok(observation) => {
                if subscription.pending.len() == OBSERVATION_QUEUE {
                    subscription.pending.pop_front();
                }
                subscription.pending.push_back(observation);
                true
            }
            Err(TryRecvError::Empty) => true,
            Err(TryRecvError::Disconnected) => false,
        });
    }

    fn remove(&self, id: u64) {
        self.lock().remove(&id);
    }

    /// The channel of dictation `id`, for its owner alone.
    fn take(&self, id: u64, owner_token: &str) -> Option<Observations<T>> {
        let mut subscriptions = self.lock();
        subscriptions
            .get(&id)
            .is_some_and(|subscription| subscription.owner_token == owner_token)
            .then(|| subscriptions.remove(&id))
            .flatten()
            .map(|subscription| Observations {
                pending: subscription.pending,
                receiver: subscription.receiver,
            })
    }
}

#[derive(Deserialize)]
struct DictationStartRequest {
    source: String,
    #[serde(default)]
    partials: bool,
}

pub(in crate::local_api) fn start(
    stream: &mut TcpStream,
    content_length: usize,
    mut body: Vec<u8>,
    context: &HttpContext,
) -> HttpResponse {
    if let Err(error) = read_body_bounded(
        stream,
        content_length,
        &mut body,
        &context.shutdown,
        MAX_DICTATION_SOURCE_BYTES + 32,
        DEVELOPER_CONTROL_TIMEOUT,
    ) {
        return body_read_response(error);
    }
    let Ok(request) = serde_json::from_slice::<DictationStartRequest>(&body) else {
        return HttpResponse::code(400, "invalid-request");
    };
    if request.source.trim().is_empty() || request.source.len() > MAX_DICTATION_SOURCE_BYTES {
        return HttpResponse::code(400, "invalid-source");
    }
    let Some(controls) = &context.dictations.control else {
        return HttpResponse::code(404, "service-capture-unavailable");
    };
    context.dictations.levels.prune();
    context.dictations.partials.prune();
    let owner_token = match generate_token() {
        Ok(token) => token,
        Err(error) => {
            tracing::error!(%error, "could not generate dictation owner token");
            return HttpResponse::code(500, "token-generation-failed");
        }
    };
    let (level_sender, levels) = mpsc::sync_channel(OBSERVATION_QUEUE);
    let (partial_sender, partials) = request
        .partials
        .then(|| mpsc::sync_channel(OBSERVATION_QUEUE))
        .unzip();
    let started = match call_recognition(
        controls,
        DEVELOPER_CONTROL_TIMEOUT,
        HttpResponse::code(503, "service-capture-unavailable"),
        |reply| DictationControl::Start {
            source: request.source,
            owner_token: owner_token.clone(),
            levels: level_sender,
            partials: partial_sender,
            reply,
        },
    ) {
        Ok(started) => started,
        Err(response) => return response,
    };
    // The reply and the finish record name the same resolved pin.
    let backend = started.backend.as_str();
    context.dictations.set_resolved(started.id, started.backend);
    context
        .dictations
        .levels
        .insert(started.id, owner_token.clone(), levels);
    if let Some(partials) = partials {
        context
            .dictations
            .partials
            .insert(started.id, owner_token.clone(), partials);
    }
    HttpResponse::json(
        201,
        &serde_json::json!({
            "id": started.id,
            "ownerToken": owner_token,
            "sampleRate": started.sample_rate,
            "backend": backend,
        }),
    )
}

/// Sends one control to the capture loop and waits for its typed reply.
/// A full control queue is `503 service-capture-busy`; a rejected control is
/// `409` with the loop's code; `on_timeout` covers a silent loop.
fn call_recognition<T, M: From<DictationControl>>(
    controls: &SyncSender<M>,
    timeout: Duration,
    on_timeout: HttpResponse,
    build: impl FnOnce(SyncSender<std::result::Result<T, String>>) -> DictationControl,
) -> std::result::Result<T, HttpResponse> {
    let (reply, response) = mpsc::sync_channel(1);
    if controls.try_send(M::from(build(reply))).is_err() {
        return Err(HttpResponse::code(503, "service-capture-busy"));
    }
    match response.recv_timeout(timeout) {
        Ok(Ok(value)) => Ok(value),
        Ok(Err(code)) => Err(HttpResponse::code(409, &code)),
        Err(_) => Err(on_timeout),
    }
}

/// Sends one Console finish and waits until the capture loop answers, the
/// loop stops, or Hex shuts down. There is no deadline: a slow upload or a
/// provider that reasons for minutes is allowed to finish. The poll only
/// observes shutdown; it never ends the wait.
fn call_recognition_until_answered<T, M: From<DictationControl>>(
    controls: &SyncSender<M>,
    shutdown: &AtomicBool,
    build: impl FnOnce(SyncSender<std::result::Result<T, String>>) -> DictationControl,
) -> std::result::Result<T, HttpResponse> {
    let (reply, response) = mpsc::sync_channel(1);
    if controls.try_send(M::from(build(reply))).is_err() {
        return Err(HttpResponse::code(503, "service-capture-busy"));
    }
    loop {
        if shutdown.load(Ordering::Acquire) {
            return Err(HttpResponse::code(503, "shutting-down"));
        }
        match response.recv_timeout(FINISH_POLL) {
            Ok(Ok(value)) => return Ok(value),
            Ok(Err(code)) => return Err(HttpResponse::code(409, &code)),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => {
                return Err(HttpResponse::code(503, "service-capture-unavailable"));
            }
        }
    }
}

/// Answers a `/dictations/{id}` request, or admits a levels, partials,
/// audio stream, or an unbounded Console finish and returns its streaming for
/// its own thread.
pub(in crate::local_api) fn handle(
    stream: &mut TcpStream,
    id: u64,
    owner_token: String,
    action: DictationAction,
    context: &HttpContext,
) -> Option<Streaming> {
    let Some(controls) = &context.dictations.control else {
        let _ = write_response(
            stream,
            HttpResponse::code(404, "service-capture-unavailable"),
        );
        return None;
    };
    let response = match action {
        DictationAction::Levels => match context.dictations.levels.take(id, &owner_token) {
            Some(levels) => {
                return Some(Box::new(
                    move |stream: &mut TcpStream, context: &HttpContext| {
                        stream_observations(stream, levels, context, level_event);
                    },
                ));
            }
            None => HttpResponse::code(404, "dictation-not-found"),
        },
        DictationAction::Partials => match context.dictations.partials.take(id, &owner_token) {
            Some(partials) => {
                return Some(Box::new(
                    move |stream: &mut TcpStream, context: &HttpContext| {
                        stream_observations(stream, partials, context, partial_event);
                    },
                ));
            }
            None => HttpResponse::code(404, "dictation-not-found"),
        },
        DictationAction::Audio => match attach_dictation_audio(id, owner_token, controls) {
            Ok(chunks) => {
                return Some(Box::new(
                    move |stream: &mut TcpStream, context: &HttpContext| {
                        stream_dictation_audio(stream, chunks, context);
                    },
                ));
            }
            Err(response) => response,
        },
        DictationAction::Finish => {
            let wait = context.dictations.finish_wait(id);
            if wait.is_none() {
                // A Console finish has no deadline. Answer it on its own
                // admitted thread so the shared HTTP workers keep serving
                // /health and /heartbeat while the provider works.
                return Some(Box::new(
                    move |stream: &mut TcpStream, context: &HttpContext| {
                        let response = dictation_finish(id, owner_token, context, None);
                        if let Err(error) = write_response(stream, response) {
                            tracing::debug!(%error, "dictation client disconnected");
                        }
                    },
                ));
            }
            dictation_finish(id, owner_token, context, wait)
        }
        DictationAction::Cancel => dictation_cancel(id, owner_token, controls, context),
        DictationAction::Heartbeat => dictation_heartbeat(id, owner_token, controls),
    };
    if let Err(error) = write_response(stream, response) {
        tracing::debug!(%error, "dictation client disconnected");
    }
    None
}

fn dictation_finish(
    id: u64,
    owner_token: String,
    context: &HttpContext,
    wait: Option<Duration>,
) -> HttpResponse {
    let Some(controls) = &context.dictations.control else {
        return HttpResponse::code(404, "service-capture-unavailable");
    };
    let response = match wait {
        Some(timeout) => call_recognition(
            controls,
            timeout,
            HttpResponse::code(504, "dictation-timeout"),
            |reply| DictationControl::Finish {
                id,
                owner_token,
                reply,
            },
        ),
        None => call_recognition_until_answered(controls, &context.shutdown, |reply| {
            DictationControl::Finish {
                id,
                owner_token,
                reply,
            }
        }),
    };
    let response = match response {
        Ok(result) => HttpResponse::json(
            200,
            &serde_json::json!({
                "transcript": result.transcript,
                "durationMs": result.duration_ms,
            }),
        ),
        Err(response) => response,
    };
    context.dictations.finish_answered(id, response.status);
    response
}

fn dictation_cancel(
    id: u64,
    owner_token: String,
    controls: &Control,
    context: &HttpContext,
) -> HttpResponse {
    let response = match call_recognition(
        controls,
        DEVELOPER_CONTROL_TIMEOUT,
        HttpResponse::code(503, "service-capture-unavailable"),
        |reply| DictationControl::Cancel {
            id,
            owner_token,
            reply,
        },
    ) {
        Ok(()) => {
            context.dictations.levels.remove(id);
            context.dictations.partials.remove(id);
            HttpResponse::empty(204)
        }
        Err(response) => response,
    };
    context.dictations.cancel_answered(id, response.status);
    response
}

fn dictation_heartbeat(id: u64, owner_token: String, controls: &Control) -> HttpResponse {
    match call_recognition(
        controls,
        DEVELOPER_CONTROL_TIMEOUT,
        HttpResponse::code(503, "service-capture-unavailable"),
        |reply| DictationControl::Heartbeat {
            id,
            owner_token,
            reply,
        },
    ) {
        Ok(()) => HttpResponse::empty(204),
        Err(response) => response,
    }
}

fn level_event(level: DictationLevel) -> serde_json::Value {
    serde_json::json!({ "rmsDb": level.rms_db, "peakDb": level.peak_db })
}

fn partial_event(partial: Partial) -> serde_json::Value {
    serde_json::json!({ "stable": partial.stable, "tentative": partial.tentative })
}

/// Streams one dictation's levels or partials as server-sent events until
/// the dictation ends.
fn stream_observations<T>(
    stream: &mut TcpStream,
    observations: Observations<T>,
    context: &HttpContext,
    event: impl Fn(T) -> serde_json::Value,
) {
    if write_sse_headers(stream).is_err() {
        return;
    }
    for observation in observations.pending {
        if write_sse(stream, &event(observation)).is_err() {
            return;
        }
    }
    while !context.shutdown.load(Ordering::Acquire) {
        match observations
            .receiver
            .recv_timeout(Duration::from_millis(100))
        {
            Ok(observation) => {
                if write_sse(stream, &event(observation)).is_err() {
                    break;
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }
}

/// Subscribes to one dictation's recording; the capture loop's refusal is
/// the response.
fn attach_dictation_audio(
    id: u64,
    owner_token: String,
    controls: &Control,
) -> std::result::Result<Receiver<DictationAudioChunk>, HttpResponse> {
    let (audio, chunks) = mpsc::sync_channel(4);
    call_recognition(
        controls,
        DEVELOPER_CONTROL_TIMEOUT,
        HttpResponse::code(503, "service-capture-unavailable"),
        |reply| DictationControl::AttachAudio {
            id,
            owner_token,
            audio,
            reply,
        },
    )?;
    Ok(chunks)
}

fn stream_dictation_audio(
    stream: &mut TcpStream,
    chunks: Receiver<DictationAudioChunk>,
    context: &HttpContext,
) {
    if write_stream_headers(stream, "application/octet-stream").is_err() {
        return;
    }
    while !context.shutdown.load(Ordering::Acquire) {
        match chunks.recv_timeout(Duration::from_millis(100)) {
            Ok(chunk) => {
                let mut bytes = Vec::with_capacity(chunk.samples.len() * size_of::<f32>());
                for sample in chunk.samples {
                    bytes.extend_from_slice(&sample.to_le_bytes());
                }
                if stream.write_all(&bytes).is_err() || stream.flush().is_err() {
                    break;
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pruning_keeps_observations_queued_for_a_dictation_still_running() {
        let subscriptions = Subscriptions::default();
        let (sender, receiver) = mpsc::sync_channel(OBSERVATION_QUEUE);
        subscriptions.insert(1, "owner".to_owned(), receiver);
        sender.send(1).unwrap();
        sender.send(2).unwrap();
        subscriptions.prune();
        subscriptions.prune();
        sender.send(3).unwrap();

        let observations = subscriptions.take(1, "owner").unwrap();
        let mut seen: Vec<_> = observations.pending.into_iter().collect();
        seen.extend(observations.receiver.try_iter());
        assert_eq!(seen, [1, 2, 3]);
    }

    #[test]
    fn pruning_drops_dictations_that_ended_unobserved() {
        let subscriptions = Subscriptions::<u8>::default();
        let (sender, receiver) = mpsc::sync_channel(OBSERVATION_QUEUE);
        subscriptions.insert(1, "owner".to_owned(), receiver);
        drop(sender);
        subscriptions.prune();
        assert!(subscriptions.take(1, "owner").is_none());
    }

    #[test]
    fn a_console_pin_waits_without_a_deadline_and_local_keeps_the_short_wait() {
        let dictations = Dictations::new(None);
        dictations.set_resolved(3, PinnedBackend::Console);
        assert_eq!(dictations.finish_wait(3), None);
        assert_eq!(
            dictations.finish_wait(4),
            Some(DICTATION_CONTROL_TIMEOUT),
            "an unknown dictation keeps the local wait"
        );
        dictations.set_resolved(5, PinnedBackend::Local);
        assert_eq!(
            dictations.finish_wait(5),
            Some(DICTATION_CONTROL_TIMEOUT),
            "a local pin keeps the local wait"
        );
        assert_eq!(
            PinnedBackend::Local.as_str(),
            "local",
            "the start reply names a local pin"
        );
        assert_eq!(
            PinnedBackend::Console.as_str(),
            "console",
            "the start reply names a Console pin"
        );
    }

    #[test]
    fn the_console_finish_stays_unbounded_through_errors_and_releases_on_a_transcript() {
        let dictations = Dictations::new(None);
        dictations.set_resolved(3, PinnedBackend::Console);
        assert_eq!(dictations.finish_wait(3), None);
        assert_eq!(
            dictations.finish_wait(4),
            Some(DICTATION_CONTROL_TIMEOUT),
            "another dictation's record never selects this wait"
        );

        for status in [503, 409, 504] {
            dictations.finish_answered(3, status);
            assert_eq!(
                dictations.finish_wait(3),
                None,
                "a retried {status} finish stays unbounded"
            );
        }
        dictations.finish_answered(3, 200);
        assert_eq!(dictations.finish_wait(3), Some(DICTATION_CONTROL_TIMEOUT));
    }

    #[test]
    fn a_newer_start_never_makes_an_older_console_finish_local() {
        let dictations = Dictations::new(None);
        dictations.set_resolved(1, PinnedBackend::Console);
        dictations.set_resolved(2, PinnedBackend::Local);
        dictations.set_resolved(3, PinnedBackend::Console);

        assert_eq!(
            dictations.finish_wait(1),
            None,
            "a newer local start must not shorten an older Console finish"
        );
        assert_eq!(dictations.finish_wait(2), Some(DICTATION_CONTROL_TIMEOUT));
        dictations.finish_answered(2, 200);
        assert_eq!(dictations.finish_wait(3), None);
        dictations.cancel_answered(3, 409);
        assert_eq!(
            dictations.finish_wait(3),
            None,
            "a refused cancel leaves the capture finishing"
        );
        dictations.cancel_answered(3, 204);
        assert_eq!(
            dictations.finish_wait(3),
            Some(DICTATION_CONTROL_TIMEOUT),
            "a successful cancel releases the record"
        );
        assert_eq!(
            dictations.finish_wait(1),
            None,
            "clearing 3 never clears an earlier Console finish"
        );
    }

    fn finish_control(
        controls: &mpsc::SyncSender<DictationControl>,
        shutdown: &AtomicBool,
    ) -> std::result::Result<crate::dictation::service::ProgrammaticDictationResult, HttpResponse>
    {
        call_recognition_until_answered(controls, shutdown, |reply| DictationControl::Finish {
            id: 7,
            owner_token: "owner".into(),
            reply,
        })
    }

    #[test]
    fn a_console_finish_waits_past_every_control_timeout_until_it_answers() {
        let (controls, calls) = mpsc::sync_channel(1);
        let shutdown = AtomicBool::new(false);
        let waiter = std::thread::spawn(move || finish_control(&controls, &shutdown));
        let DictationControl::Finish { reply, .. } = calls.recv().unwrap() else {
            panic!("expected a finish control");
        };
        std::thread::sleep(Duration::from_millis(250));
        reply
            .send(Ok(crate::dictation::service::ProgrammaticDictationResult {
                transcript: "words".into(),
                duration_ms: 1,
            }))
            .unwrap();
        let transcript = match waiter.join().unwrap() {
            Ok(result) => result.transcript,
            Err(response) => panic!("unexpected HTTP {}", response.status),
        };
        assert_eq!(transcript, "words");
    }

    #[test]
    fn a_console_finish_returns_when_hex_shuts_down() {
        let (controls, calls) = mpsc::sync_channel(1);
        let shutdown = std::sync::Arc::new(AtomicBool::new(false));
        let waiter = {
            let shutdown = shutdown.clone();
            std::thread::spawn(move || finish_control(&controls, shutdown.as_ref()))
        };
        let _control = calls.recv().unwrap();
        shutdown.store(true, Ordering::Release);
        let response = waiter.join().unwrap().unwrap_err();
        assert_eq!(response.status, 503);
    }

    #[test]
    fn a_console_finish_returns_when_the_capture_loop_stops() {
        let (controls, calls) = mpsc::sync_channel(1);
        let shutdown = AtomicBool::new(false);
        let waiter = std::thread::spawn(move || finish_control(&controls, &shutdown));
        let DictationControl::Finish { reply, .. } = calls.recv().unwrap() else {
            panic!("expected a finish control");
        };
        drop(reply);
        let response = waiter.join().unwrap().unwrap_err();
        assert_eq!(response.status, 503);
    }
}
