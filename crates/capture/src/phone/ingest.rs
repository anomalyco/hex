//! Ingest: recordings the phone sends back over Wi-Fi HTTP or a USB cable, and the
//! queue that keeps each one from arriving twice.

use super::*;

pub const DEFAULT_INGEST_PORT: u16 = 47777;

pub type IngestCallback = Arc<dyn Fn(PathBuf, ScrawlBundle, Option<String>) + Send + Sync>;

#[derive(Clone, Default)]
pub struct IngestConfig {
    pub clipboard: Option<Arc<dyn crate::handoff::Clipboard>>,
    pub route_opencode: bool,
    pub delivery_retries: bool,
    pub token_file: Option<PathBuf>,
    pub on_bundle: Option<IngestCallback>,
    /// Where bundles are built and pending deliveries retried; the default captures folder if
    /// unset.
    captures: Option<PathBuf>,
    hooks: IngestHooks,
}

impl IngestConfig {
    fn captures_dir(&self) -> PathBuf {
        self.captures
            .clone()
            .unwrap_or_else(crate::handoff::default_captures_dir)
    }

    fn expected_token(&self) -> Result<String> {
        match &self.token_file {
            Some(path) => crate::handoff::import_ingest_token_from_scrawl(path),
            None => crate::handoff::ensure_ingest_token(),
        }
    }
}

type ResolveHook = fn(Option<&str>, Option<&str>) -> Result<(String, String)>;
type BuildHook = fn(&Path, &Path, &Path) -> Result<(PathBuf, Option<ScrawlBundle>)>;

/// The steps of an ingest that reach outside the process, swappable in tests so they never
/// build real movies or post to a real OpenCode session.
#[derive(Clone, Copy)]
struct IngestHooks {
    resolve: ResolveHook,
    /// Movie, timeline, bundle directory → the built bundle.
    build: BuildHook,
    forward: crate::delivery::Forward,
}

impl Default for IngestHooks {
    fn default() -> Self {
        Self {
            resolve: crate::handoff::resolve_opencode_session,
            build: |movie, timeline, bundle_dir| {
                let (dir, bundle, _) = import(movie, Some(timeline), bundle_dir, None)?;
                Ok((dir, Some(bundle)))
            },
            forward: crate::handoff::send_bundle_to_session,
        }
    }
}

/// How long an upload waits for its bundle to be built and sent before the Mac answers
/// "processing". The phone can ask for less with `X-Scrawl-Wait` (seconds); without it the Mac
/// stays under the 30 s idle timeout of ScrawlKit builds from before the header.
const REPLY_WAIT_MAX: Duration = Duration::from_secs(45);
const REPLY_WAIT_DEFAULT: Duration = Duration::from_secs(25);
/// Over USB the phone gives up 30 s after it stopped, and the copy takes some of that.
const USB_REPLY_WAIT: Duration = Duration::from_secs(15);

mod link;
pub use link::*;

/// Starts Scrawl's background ScrawlKit ingest inside the GUI app: an HTTP server on
/// `0.0.0.0:47777` the phone uploads to, and a cabled-iPhone `devicectl` watcher for when the
/// network can't reach the Mac. Each recording becomes a `.scrawl` bundle, lands on the clipboard
/// and is queued into the OpenCode session matching the app.
pub fn start_ingest_server(ui_sender: flume::Sender<Event>) {
    start_ingest_server_with_clipboard(ui_sender, Some(Arc::new(crate::handoff::SystemClipboard)));
}

pub fn start_ingest_server_with_clipboard(
    ui_sender: flume::Sender<Event>,
    clipboard: Option<Arc<dyn crate::handoff::Clipboard>>,
) {
    start_ingest_server_for_resources(
        crate::capture::SharedResources::all(),
        ui_sender,
        clipboard,
        None,
        None,
    );
}

pub fn start_ingest_server_for_resources(
    resources: crate::capture::SharedResources,
    ui_sender: flume::Sender<Event>,
    clipboard: Option<Arc<dyn crate::handoff::Clipboard>>,
    captures: Option<PathBuf>,
    token_file: Option<PathBuf>,
) {
    if !resources.ingest_server && !resources.delivery_retries {
        return;
    }
    let route_opencode = std::env::var_os("SCRAWL_NO_OPENCODE").is_none();
    let config = IngestConfig {
        clipboard,
        route_opencode,
        delivery_retries: resources.delivery_retries && route_opencode,
        token_file,
        captures,
        on_bundle: Some(Arc::new(move |dir, bundle, status| {
            let _ = ui_sender.send(Event::IngestedBundle {
                dir,
                bundle: Box::new(bundle),
                status,
            });
        })),
        ..IngestConfig::default()
    };
    if !resources.ingest_server {
        if config.delivery_retries {
            crate::delivery::spawn_retries(config.captures_dir(), config.hooks.forward, mark_sent);
        }
        return;
    }
    if let Err(err) = config.expected_token() {
        scrawl_log(format!("ingest token setup failed: {err:#}"));
    }
    let http_cfg = config.clone();
    let _ = std::thread::Builder::new()
        .name("scrawl-ingest-http".into())
        .spawn(move || {
            if let Err(err) = serve_http(DEFAULT_INGEST_PORT, http_cfg) {
                scrawl_log(format!("ingest server: {err:#}"));
            }
        });
    spawn_usb_poller(config);
}

/// Runs the headless ScrawlKit ingest server (`scrawl serve`): same HTTP auth, dedupe, bundle
/// building, and OpenCode routing as the GUI app, without touching the clipboard or HUD.
pub fn run_ingest_server(port: u16, usb: bool, no_opencode: bool) -> Result<()> {
    let _ = crate::handoff::ensure_ingest_token()?;
    let route_opencode = !no_opencode && std::env::var_os("SCRAWL_NO_OPENCODE").is_none();
    let config = IngestConfig {
        clipboard: None,
        route_opencode,
        delivery_retries: route_opencode,
        on_bundle: None,
        ..IngestConfig::default()
    };
    if usb {
        spawn_usb_poller(config.clone());
    }
    serve_http(port, config)
}

fn serve_http(port: u16, config: IngestConfig) -> Result<()> {
    let addr = format!("0.0.0.0:{port}");
    let listener = std::net::TcpListener::bind(&addr)
        .with_context(|| format!("port {port} already in use"))?;
    scrawl_log(format!("ingest server listening on {addr}"));
    crate::web::set_serving();
    // Only the process that owns the port retries deliveries, so two never race over a bundle.
    if config.delivery_retries {
        crate::delivery::spawn_retries(config.captures_dir(), config.hooks.forward, mark_sent);
        if let Some(outbox) = crate::routing::router::outbox_dir() {
            crate::delivery::spawn_retries(
                outbox,
                crate::routing::router::send_prompt,
                |dir, _| {
                    let _ = std::fs::remove_dir_all(dir);
                },
            );
        }
    }
    let connections = crate::ingest_http::Connections::default();
    for stream in listener.incoming().flatten() {
        let Some(permit) = connections.acquire() else {
            drop(stream);
            continue;
        };
        let cfg = config.clone();
        let _ = std::thread::Builder::new()
            .name("scrawl-ingest-client".into())
            .spawn(move || {
                let _permit = permit;
                if let Err(err) = handle_ingest_connection(stream, &cfg) {
                    scrawl_log(format!("ingest http: {err:#}"));
                }
            });
    }
    Ok(())
}

fn spawn_usb_poller(config: IngestConfig) {
    let _ = std::thread::Builder::new()
        .name("scrawl-ingest-usb".into())
        .spawn(move || {
            loop {
                std::thread::sleep(Duration::from_millis(1500));
                let apps = crate::handoff::usb_apps();
                if apps.is_empty() {
                    continue;
                }
                // The USB registry check is instant, so `xcrun` only runs with an iPhone cabled.
                if helper::devices().map_or(true, |d| d.is_empty()) {
                    continue;
                }
                if let Err(err) = poll_usb_app_containers(&apps, &config) {
                    scrawl_log(format!("ingest usb: {err:#}"));
                }
            }
        });
}

/// Where a recording is in its ingest.
#[derive(Clone, Debug)]
enum IngestState {
    Processing,
    Done(Delivery),
}

/// Recordings taken in, by `recordedAt`, so one that arrives over both HTTP and USB (or twice
/// over HTTP, to the LAN and Tailscale addresses) is built once and every copy hears how it
/// went. A recording whose bundle failed to build is forgotten so it can be sent again.
static INGESTED: Mutex<BTreeMap<String, IngestState>> = Mutex::new(BTreeMap::new());
static INGEST_CHANGED: std::sync::Condvar = std::sync::Condvar::new();

fn ingested() -> std::sync::MutexGuard<'static, BTreeMap<String, IngestState>> {
    INGESTED
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn ingest_key(timeline: &Timeline) -> String {
    timeline
        .recorded_at
        .clone()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(crate::pipeline::make_bundle_id)
}

/// A retried delivery went through: later copies of that recording hear it was sent.
fn mark_sent(_: &Path, pending: &crate::delivery::Pending) {
    if let Some(key) = &pending.key {
        ingested().insert(
            key.clone(),
            IngestState::Done(Delivery::Sent {
                title: pending.title.clone(),
            }),
        );
        INGEST_CHANGED.notify_all();
    }
}

/// Waits up to `wait` for the recording `key` to finish.
fn wait_for_ingest(key: &str, wait: Duration) -> Outcome {
    let deadline = Instant::now() + wait;
    let mut map = ingested();
    loop {
        match map.get(key) {
            Some(IngestState::Done(delivery)) => return Outcome::Done(delivery.clone()),
            None => return Outcome::Failed("The Mac couldn't build this recording".into()),
            Some(IngestState::Processing) => {}
        }
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Outcome::Processing;
        }
        map = INGEST_CHANGED
            .wait_timeout(map, left)
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .0;
    }
}

/// Takes in a received recording whose files are in `staging` (removed when done): builds its
/// bundle and sends it to its session on a thread, and waits up to `wait` to say how that went.
/// A copy of a recording already being taken in waits for that one instead.
fn ingest_recording(
    staging: PathBuf,
    movie: PathBuf,
    timeline_path: PathBuf,
    timeline: &Timeline,
    config: &IngestConfig,
    wait: Duration,
) -> (Outcome, String) {
    let key = ingest_key(timeline);
    let (session, title) = ingest_target(timeline, config);
    let fresh = {
        let mut map = ingested();
        if map.contains_key(&key) {
            false
        } else {
            map.insert(key.clone(), IngestState::Processing);
            true
        }
    };
    if !fresh {
        let _ = std::fs::remove_dir_all(&staging);
        scrawl_log(format!(
            "ingest: {key} arrived again; waiting for the first copy"
        ));
        return (wait_for_ingest(&key, wait), title);
    }
    let (sender, receiver) = std::sync::mpsc::channel();
    let spawned = {
        let (key, title, config) = (key.clone(), title.clone(), config.clone());
        std::thread::Builder::new()
            .name("scrawl-ingest-build".into())
            .spawn(move || {
                let built = build_ingested(
                    &movie,
                    &timeline_path,
                    session.as_deref(),
                    &title,
                    &key,
                    &config,
                );
                let _ = std::fs::remove_dir_all(&staging);
                match &built {
                    Ok(delivery) => {
                        ingested().insert(key, IngestState::Done(delivery.clone()));
                    }
                    Err(err) => {
                        scrawl_log(format!("ingest: {key} failed to build ({err:#})"));
                        ingested().remove(&key);
                    }
                }
                INGEST_CHANGED.notify_all();
                let _ = sender.send(built.map_err(|err| format!("{err:#}")));
            })
    };
    if let Err(err) = spawned {
        ingested().remove(&key);
        INGEST_CHANGED.notify_all();
        return (
            Outcome::Failed(format!("Could not start the build: {err}")),
            title,
        );
    }
    let outcome = match receiver.recv_timeout(wait) {
        Ok(Ok(delivery)) => Outcome::Done(delivery),
        Ok(Err(err)) => Outcome::Failed(err),
        Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
            scrawl_log(format!(
                "ingest: {key} still building after {} s; answering \"processing\"",
                wait.as_secs()
            ));
            Outcome::Processing
        }
        Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
            Outcome::Failed("The build stopped".into())
        }
    };
    (outcome, title)
}

/// The OpenCode session a recording goes to (if one resolves) and the name the phone shows.
fn ingest_target(timeline: &Timeline, config: &IngestConfig) -> (Option<String>, String) {
    if !config.route_opencode {
        return (None, "Mac".to_owned());
    }
    let app = timeline.app.as_deref().or(timeline.bundle_id.as_deref());
    match (config.hooks.resolve)(timeline.session.as_deref(), app) {
        Ok((id, title)) => (Some(id), title),
        Err(err) => {
            scrawl_log(format!("ingest: no OpenCode session ({err:#})"));
            (None, "Mac".to_owned())
        }
    }
}

/// Builds the bundle for a received recording, optionally copies it to the clipboard, queues it
/// into `session` (leaving a pending delivery to retry if that fails), and notifies the GUI HUD
/// if running inside the app.
fn build_ingested(
    movie: &Path,
    timeline_path: &Path,
    session: Option<&str>,
    title: &str,
    key: &str,
    config: &IngestConfig,
) -> Result<Delivery> {
    let bundle_dir = config
        .captures_dir()
        .join(format!("{}.scrawl", crate::pipeline::make_bundle_id()));
    let (dir, bundle) = (config.hooks.build)(movie, timeline_path, &bundle_dir)?;
    if let Some(clipboard) = &config.clipboard {
        if let Some(bundle) = &bundle {
            let canonical_dir = std::fs::canonicalize(&dir).unwrap_or_else(|_| dir.clone());
            let _ = clipboard.copy_bundle(&canonical_dir, bundle);
        } else if let Ok((loaded_dir, loaded)) = crate::handoff::load_bundle(&dir) {
            let _ = clipboard.copy_bundle(&loaded_dir, &loaded);
        }
    }
    let delivery = match session {
        Some(session) if config.route_opencode => {
            crate::delivery::deliver(&dir, session, title, Some(key), config.hooks.forward)
        }
        _ => Delivery::Saved,
    };
    let status = delivery.status(if config.clipboard.is_some() {
        "Copied to clipboard"
    } else {
        "Saved bundle"
    });
    scrawl_log(format!("ingest: {} ({status})", dir.display()));
    if let (Some(on_bundle), Some(bundle)) = (&config.on_bundle, bundle) {
        on_bundle(dir, bundle, Some(status));
    }
    Ok(delivery)
}

fn http_json(stream: &mut std::net::TcpStream, status: &str, body: &serde_json::Value) {
    let body = body.to_string();
    let response = format!(
        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    let _ = stream.write_all(response.as_bytes());
    let _ = stream.flush();
}

fn http_unauthorized(stream: &mut std::net::TcpStream) {
    use std::io::Read as _;
    let response = b"HTTP/1.1 401 Unauthorized\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
    let _ = stream.write_all(response);
    let _ = stream.flush();
    let _ = stream.shutdown(std::net::Shutdown::Write);
    let _ = stream.set_read_timeout(Some(Duration::from_millis(50)));
    let mut discard = [0_u8; 4096];
    for _ in 0..16 {
        match stream.read(&mut discard) {
            Ok(0) | Err(_) => break,
            Ok(_) => {}
        }
    }
}

fn handle_ingest_connection(stream: std::net::TcpStream, config: &IngestConfig) -> Result<()> {
    let expected_token = config.expected_token()?;
    handle_ingest_connection_with_token(stream, &expected_token, config)
}

fn handle_ingest_connection_with_token(
    mut stream: std::net::TcpStream,
    expected_token: &str,
    config: &IngestConfig,
) -> Result<()> {
    use std::io::Read;
    let _ = stream.set_read_timeout(Some(Duration::from_secs(30)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(10)));

    let Some(header) =
        crate::ingest_http::read_header(&mut stream, crate::ingest_http::HEADER_TIMEOUT)?
    else {
        return Ok(());
    };
    // The dev-page SDK's routes check their own access (loopback pages, or the token).
    if crate::web::handle(&mut stream, &header, expected_token)? {
        return Ok(());
    }
    let authorized =
        bearer_token(&header).is_some_and(|provided| constant_time_eq(provided, expected_token));
    if !authorized {
        http_unauthorized(&mut stream);
        return Ok(());
    }

    let first_line = header.lines().next().unwrap_or("");
    if first_line.starts_with("GET ") {
        http_json(&mut stream, "200 OK", &serde_json::json!({ "ok": true }));
        return Ok(());
    }
    ensure!(
        first_line.starts_with("POST /ingest"),
        "Unsupported route: {first_line}"
    );
    let content_len: usize = header
        .lines()
        .find_map(|line| {
            let (k, v) = line.split_once(':')?;
            k.trim()
                .eq_ignore_ascii_case("content-length")
                .then(|| v.trim().parse().ok())
                .flatten()
        })
        .context("Missing Content-Length")?;
    ensure!(
        content_len > 4 && content_len <= 250 * 1024 * 1024,
        "Invalid payload length"
    );
    let mut payload = vec![0_u8; content_len];
    stream.read_exact(&mut payload)?;

    let json_len = u32::from_be_bytes([payload[0], payload[1], payload[2], payload[3]]) as usize;
    ensure!(4 + json_len < payload.len(), "Invalid framed payload");
    let json_bytes = &payload[4..4 + json_len];
    let timeline: Timeline = serde_json::from_slice(json_bytes).unwrap_or_default();
    let staging = std::env::temp_dir().join(format!(
        "scrawl-ingest-{}",
        crate::pipeline::make_bundle_id()
    ));
    std::fs::create_dir_all(&staging)?;
    let timeline_path = staging.join("timeline.json");
    let movie_path = staging.join("recording.mp4");
    std::fs::write(&timeline_path, json_bytes)?;
    std::fs::write(&movie_path, &payload[4 + json_len..])?;
    drop(payload);

    // Answer once the bundle is built and sent (or the wait runs out), so the phone says what
    // actually happened.
    let (outcome, title) = ingest_recording(
        staging,
        movie_path,
        timeline_path,
        &timeline,
        config,
        reply_wait(&header),
    );
    let body = crate::delivery::reply_json(&outcome, &title);
    let status = if matches!(outcome, Outcome::Failed(_)) {
        "500 Internal Server Error"
    } else {
        "200 OK"
    };
    scrawl_log(format!("ingest http: replied {status}"));
    http_json(&mut stream, status, &body);
    let _ = stream.shutdown(std::net::Shutdown::Both);
    Ok(())
}

/// How long the phone will wait for the answer: `X-Scrawl-Wait` seconds, at most
/// `REPLY_WAIT_MAX`.
fn reply_wait(header: &str) -> Duration {
    header
        .lines()
        .skip(1)
        .find_map(|line| {
            let (k, v) = line.split_once(':')?;
            k.trim()
                .eq_ignore_ascii_case("x-scrawl-wait")
                .then(|| v.trim().parse::<u64>().ok())
                .flatten()
        })
        .map_or(REPLY_WAIT_DEFAULT, |secs| {
            Duration::from_secs(secs).min(REPLY_WAIT_MAX)
        })
}

fn devicectl_copy(
    udid: &str,
    bundle_id: &str,
    direction: &str,
    source: &str,
    destination: &str,
) -> bool {
    Command::new("xcrun")
        .args([
            "devicectl",
            "device",
            "copy",
            direction,
            "--device",
            udid,
            "--domain-type",
            "appDataContainer",
            "--domain-identifier",
            bundle_id,
            "--source",
            source,
            "--destination",
            destination,
        ])
        .output()
        .is_ok_and(|o| o.status.success())
}

/// Cabled recordings whose bundle failed to build: how many times, and when to try again.
static USB_FAILURES: Mutex<BTreeMap<String, (u32, Instant)>> = Mutex::new(BTreeMap::new());

fn usb_backing_off(key: &str) -> bool {
    USB_FAILURES
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .get(key)
        .is_some_and(|&(_, next)| Instant::now() < next)
}

/// Notes a failed build and returns how long until the next try (1 min doubling to 30 min).
fn usb_failed(key: &str) -> Duration {
    let mut failures = USB_FAILURES
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let count = failures.get(key).map_or(1, |&(n, _)| n + 1);
    let wait = Duration::from_secs((60_u64 << (count - 1).min(5)).min(30 * 60));
    failures.insert(key.to_owned(), (count, Instant::now() + wait));
    wait
}

/// Takes in recordings the phone marked `.ready` but has no `.sent` for (in `Documents/Scrawl` or
/// the legacy `Documents/Tether` directory). Once the bundle is built and sent (or 15 s pass),
/// writes back `.delivery` (the same JSON an HTTP upload gets) and then `.sent` (the session's
/// name, all that ScrawlKit builds before `.delivery` read).
fn poll_usb_app_containers(apps: &[String], config: &IngestConfig) -> Result<()> {
    if apps.is_empty() {
        return Ok(());
    }
    let list = Command::new("xcrun")
        .args(["devicectl", "list", "devices"])
        .output()?;
    let list = String::from_utf8_lossy(&list.stdout);
    let Some(udid) = list.lines().find_map(|line| {
        (line.contains("physical")
            && line.contains("available (paired)")
            && !line.contains("unavailable")
            && line.contains("iPhone"))
        .then(|| {
            line.split_whitespace()
                .find(|tok| {
                    tok.len() >= 20 && tok.chars().all(|c| c.is_ascii_hexdigit() || c == '-')
                })
                .map(str::to_owned)
        })
        .flatten()
    }) else {
        return Ok(());
    };

    for bundle_id in apps {
        for subdir in ["Documents/Scrawl", "Documents/Tether"] {
            let files = Command::new("xcrun")
                .args([
                    "devicectl",
                    "device",
                    "info",
                    "files",
                    "--device",
                    &udid,
                    "--domain-type",
                    "appDataContainer",
                    "--domain-identifier",
                    bundle_id,
                    "--subdirectory",
                    subdir,
                ])
                .output()?;
            if !files.status.success() {
                continue;
            }
            let files = String::from_utf8_lossy(&files.stdout);
            let names: Vec<&str> = files
                .lines()
                .filter_map(|l| l.split_whitespace().next())
                .collect();
            for stem in names.iter().filter_map(|n| n.strip_suffix(".ready")) {
                if names.contains(&format!("{stem}.sent").as_str()) {
                    continue;
                }
                let retry_key = format!("{bundle_id}/{subdir}/{stem}");
                if usb_backing_off(&retry_key) {
                    continue;
                }
                let staging = std::env::temp_dir()
                    .join(format!("scrawl-usb-{}", crate::pipeline::make_bundle_id()));
                std::fs::create_dir_all(&staging)?;
                let local_json = staging.join(format!("{stem}.json"));
                let local_mp4 = staging.join(format!("{stem}.mp4"));
                let remote = |ext: &str| format!("{subdir}/{stem}.{ext}");
                if !devicectl_copy(
                    &udid,
                    bundle_id,
                    "from",
                    &remote("json"),
                    &local_json.to_string_lossy(),
                ) {
                    let _ = std::fs::remove_dir_all(&staging);
                    continue;
                }
                let timeline: Timeline = std::fs::read(&local_json)
                    .ok()
                    .and_then(|b| serde_json::from_slice(&b).ok())
                    .unwrap_or_default();
                if !devicectl_copy(
                    &udid,
                    bundle_id,
                    "from",
                    &remote("mp4"),
                    &local_mp4.to_string_lossy(),
                ) {
                    let _ = std::fs::remove_dir_all(&staging);
                    continue;
                }
                let (outcome, title) = ingest_recording(
                    staging,
                    local_mp4,
                    local_json,
                    &timeline,
                    config,
                    USB_REPLY_WAIT,
                );
                if let Outcome::Failed(err) = &outcome {
                    // No `.sent`: the phone keeps `.ready`, and this is tried again later.
                    let wait = usb_failed(&retry_key);
                    scrawl_log(format!(
                        "ingest usb {stem}: {err}; trying again in {} s",
                        wait.as_secs()
                    ));
                    continue;
                }
                USB_FAILURES
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .remove(&retry_key);
                // `.delivery` (the HTTP reply) goes first: ScrawlKit reads it once `.sent`
                // appears. Builds from before it only read `.sent`, the session's name.
                let replies = std::env::temp_dir()
                    .join(format!("scrawl-usb-{}", crate::pipeline::make_bundle_id()));
                std::fs::create_dir_all(&replies)?;
                let delivery = replies.join(format!("{stem}.delivery"));
                let sent = replies.join(format!("{stem}.sent"));
                std::fs::write(
                    &delivery,
                    crate::delivery::reply_json(&outcome, &title).to_string(),
                )?;
                std::fs::write(&sent, title.as_bytes())?;
                devicectl_copy(
                    &udid,
                    bundle_id,
                    "to",
                    &delivery.to_string_lossy(),
                    &remote("delivery"),
                );
                devicectl_copy(
                    &udid,
                    bundle_id,
                    "to",
                    &sent.to_string_lossy(),
                    &remote("sent"),
                );
                scrawl_log(format!("ingest usb {stem}: replied {outcome:?}"));
                let _ = std::fs::remove_dir_all(&replies);
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn send_raw_http_request(request: &[u8], expected_token: &str) -> String {
        use std::io::Read as _;
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let tok = expected_token.to_owned();
        let server = std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let cfg = IngestConfig::default();
            let _ = handle_ingest_connection_with_token(stream, &tok, &cfg);
        });
        let mut client = std::net::TcpStream::connect(addr).unwrap();
        client.write_all(request).unwrap();
        client.flush().unwrap();
        let mut resp = String::new();
        client.read_to_string(&mut resp).unwrap();
        server.join().unwrap();
        resp
    }

    #[test]
    fn ingest_rejects_missing_or_wrong_tokens_with_401_and_accepts_valid_token() {
        let secret = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

        // 1. Health without token -> 401 with empty body
        let no_auth =
            send_raw_http_request(b"GET /health HTTP/1.1\r\nHost: localhost\r\n\r\n", secret);
        assert!(no_auth.starts_with("HTTP/1.1 401 Unauthorized\r\n"));
        assert!(no_auth.ends_with("\r\n\r\n"));

        // 2. Health with wrong token -> 401 with empty body
        let wrong_auth = send_raw_http_request(
            b"GET /health HTTP/1.1\r\nAuthorization: Bearer wrongtoken\r\n\r\n",
            secret,
        );
        assert!(wrong_auth.starts_with("HTTP/1.1 401 Unauthorized\r\n"));
        assert!(wrong_auth.ends_with("\r\n\r\n"));

        // 3. POST /ingest with wrong token -> 401 with empty body (no sessionTitle leaked)
        let wrong_post = send_raw_http_request(
            b"POST /ingest HTTP/1.1\r\nAuthorization: Bearer wrongtoken\r\nContent-Length: 10\r\n\r\n0123456789",
            secret,
        );
        assert!(wrong_post.starts_with("HTTP/1.1 401 Unauthorized\r\n"));
        assert!(!wrong_post.contains("sessionTitle"));
        assert!(wrong_post.ends_with("\r\n\r\n"));

        // 4. Health with valid token -> 200 OK
        let valid_health = send_raw_http_request(
            format!("GET /health HTTP/1.1\r\nAuthorization: Bearer {secret}\r\n\r\n").as_bytes(),
            secret,
        );
        assert!(valid_health.starts_with("HTTP/1.1 200 OK\r\n"));
        assert!(valid_health.contains(r#"{"ok":true}"#));
    }

    const SECRET: &str = "feedface0123456789abcdef0123456789abcdef0123456789abcdef01234567";

    /// Builds nothing real: the movie's bytes say how the build goes.
    fn fake_build(
        movie: &Path,
        _timeline: &Path,
        bundle_dir: &Path,
    ) -> Result<(PathBuf, Option<ScrawlBundle>)> {
        let bytes = std::fs::read(movie)?;
        if bytes == b"slow" {
            std::thread::sleep(Duration::from_millis(800));
        }
        ensure!(bytes != b"bad", "no video track");
        std::fs::create_dir_all(bundle_dir)?;
        Ok((bundle_dir.to_owned(), None))
    }

    /// Never reaches OpenCode: `ses_down` fails like an unreachable server.
    fn fake_forward(_: &Path, session: &str) -> Result<()> {
        ensure!(
            session != "ses_down",
            "OpenCode API failed: connection refused"
        );
        Ok(())
    }

    fn fake_resolve(session: Option<&str>, _app: Option<&str>) -> Result<(String, String)> {
        Ok((session.unwrap_or("ses_up").to_owned(), "UP DOWN".to_owned()))
    }

    fn test_config(captures: &Path, route_opencode: bool) -> IngestConfig {
        IngestConfig {
            route_opencode,
            captures: Some(captures.to_owned()),
            hooks: IngestHooks {
                resolve: fake_resolve,
                build: fake_build,
                forward: fake_forward,
            },
            ..IngestConfig::default()
        }
    }

    /// Uploads one framed recording; returns the status line and the JSON body.
    fn post_ingest(
        config: &IngestConfig,
        timeline: serde_json::Value,
        movie: &[u8],
        wait: Option<u64>,
    ) -> (String, serde_json::Value) {
        use std::io::Read as _;
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let cfg = config.clone();
        let server = std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            handle_ingest_connection_with_token(stream, SECRET, &cfg).unwrap();
        });
        let json = timeline.to_string();
        let mut payload = (json.len() as u32).to_be_bytes().to_vec();
        payload.extend_from_slice(json.as_bytes());
        payload.extend_from_slice(movie);
        let wait = wait.map_or(String::new(), |s| format!("X-Scrawl-Wait: {s}\r\n"));
        let mut request = format!(
            "POST /ingest HTTP/1.1\r\nAuthorization: Bearer {SECRET}\r\n{wait}Content-Length: {}\r\n\r\n",
            payload.len()
        )
        .into_bytes();
        request.extend_from_slice(&payload);
        let mut client = std::net::TcpStream::connect(addr).unwrap();
        client.write_all(&request).unwrap();
        let mut response = String::new();
        client.read_to_string(&mut response).unwrap();
        server.join().unwrap();
        let (head, body) = response.split_once("\r\n\r\n").unwrap();
        (
            head.lines().next().unwrap().to_owned(),
            serde_json::from_str(body).unwrap(),
        )
    }

    fn temp_captures() -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "scrawl-ingest-test-{}",
            crate::pipeline::make_bundle_id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn bundles(captures: &Path) -> Vec<PathBuf> {
        std::fs::read_dir(captures)
            .unwrap()
            .map(|e| e.unwrap().path())
            .collect()
    }

    #[test]
    fn ingest_answers_saved_when_routing_is_off() {
        let captures = temp_captures();
        let (status, body) = post_ingest(
            &test_config(&captures, false),
            serde_json::json!({"recordedAt": "2026-10-18T10:00:00Z-saved"}),
            b"movie",
            None,
        );
        assert_eq!(status, "HTTP/1.1 200 OK");
        assert_eq!(
            body,
            serde_json::json!({"ok": true, "delivered": false, "state": "saved", "sessionTitle": "Mac"})
        );
        assert_eq!(bundles(&captures).len(), 1);
        std::fs::remove_dir_all(captures).unwrap();
    }

    #[test]
    fn ingest_answers_sent_only_after_opencode_took_it() {
        let captures = temp_captures();
        let (status, body) = post_ingest(
            &test_config(&captures, true),
            serde_json::json!({"recordedAt": "2026-10-18T10:00:00Z-sent", "session": "ses_up"}),
            b"movie",
            None,
        );
        assert_eq!(status, "HTTP/1.1 200 OK");
        assert_eq!(
            body,
            serde_json::json!({"ok": true, "delivered": true, "state": "sent", "sessionTitle": "UP DOWN"})
        );
        std::fs::remove_dir_all(captures).unwrap();
    }

    #[test]
    fn a_failed_forward_is_queued_on_the_mac_and_retried() {
        let captures = temp_captures();
        let config = test_config(&captures, true);
        let timeline =
            serde_json::json!({"recordedAt": "2026-10-18T10:00:00Z-queued", "session": "ses_down"});
        let (status, body) = post_ingest(&config, timeline.clone(), b"movie", None);
        assert_eq!(status, "HTTP/1.1 200 OK");
        assert_eq!(body["delivered"], false);
        assert_eq!(body["state"], "queued");
        assert_eq!(body["sessionTitle"], "UP DOWN");
        assert_eq!(body["error"], "OpenCode API failed: connection refused");
        let bundle = bundles(&captures).pop().unwrap();
        let pending: crate::delivery::Pending =
            serde_json::from_slice(&std::fs::read(bundle.join(crate::delivery::PENDING)).unwrap())
                .unwrap();
        assert_eq!(pending.session, "ses_down");
        assert_eq!(pending.attempts, 1);

        // OpenCode is back (the session answers now): the Mac's retry goes through.
        let report = crate::delivery::retry_due(&captures, u64::MAX / 2, |dir, _| {
            fake_forward(dir, "ses_up")
        });
        assert_eq!(report.sent.len(), 1);
        assert!(!bundle.join(crate::delivery::PENDING).exists());
        for (dir, pending) in &report.sent {
            mark_sent(dir, pending);
        }
        // The phone sending it again (a lost reply) hears it was sent, and nothing is rebuilt.
        let (_, again) = post_ingest(&config, timeline, b"movie", None);
        assert_eq!(again["state"], "sent");
        assert_eq!(bundles(&captures).len(), 1);
        std::fs::remove_dir_all(captures).unwrap();
    }

    #[test]
    fn a_failed_build_answers_500_and_the_upload_can_be_sent_again() {
        let captures = temp_captures();
        let config = test_config(&captures, true);
        let timeline = serde_json::json!({"recordedAt": "2026-10-18T10:00:00Z-bad"});
        let (status, body) = post_ingest(&config, timeline.clone(), b"bad", None);
        assert_eq!(status, "HTTP/1.1 500 Internal Server Error");
        assert_eq!(body["ok"], false);
        assert_eq!(body["error"], "no video track");
        let (status, body) = post_ingest(&config, timeline, b"movie", None);
        assert_eq!(status, "HTTP/1.1 200 OK");
        assert_eq!(body["state"], "sent");
        std::fs::remove_dir_all(captures).unwrap();
    }

    #[test]
    fn a_slow_build_answers_processing_and_a_copy_waits_for_the_real_outcome() {
        let captures = temp_captures();
        let config = test_config(&captures, true);
        let timeline = serde_json::json!({"recordedAt": "2026-10-18T10:00:00Z-slow"});
        let (status, body) = post_ingest(&config, timeline.clone(), b"slow", Some(0));
        assert_eq!(status, "HTTP/1.1 200 OK");
        assert_eq!(
            body,
            serde_json::json!({"ok": true, "delivered": false, "state": "processing", "sessionTitle": "UP DOWN"})
        );
        // The same recording over the other address waits for the first build.
        let (_, body) = post_ingest(&config, timeline, b"slow", Some(10));
        assert_eq!(body["state"], "sent");
        assert_eq!(bundles(&captures).len(), 1);
        std::fs::remove_dir_all(captures).unwrap();
    }

    #[test]
    fn reply_wait_reads_the_phones_header_and_caps_it() {
        assert_eq!(reply_wait("POST /ingest HTTP/1.1\r\n"), REPLY_WAIT_DEFAULT);
        assert_eq!(
            reply_wait("POST /ingest HTTP/1.1\r\nx-scrawl-wait: 10\r\n"),
            Duration::from_secs(10)
        );
        assert_eq!(
            reply_wait("POST /ingest HTTP/1.1\r\nX-Scrawl-Wait: 600\r\n"),
            REPLY_WAIT_MAX
        );
    }
}
