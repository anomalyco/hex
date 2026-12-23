//! The focused window's process and web page through AT-SPI, the desktop
//! accessibility bus, on X11 and Wayland. The compositor or X server names
//! the focused window; this finds the accessible window with the same title
//! (and process, when known), then reads the address of its showing web
//! document. Firefox exposes pages whenever the accessibility bus is up;
//! Chromium browsers only with `--force-renderer-accessibility` or a
//! running screen reader. Every call is bounded, so a hung application
//! costs at most the deadline. Meeting detection reads every window of the
//! browser holding the microphone the same way (`application_windows`).

use std::collections::HashMap;
use std::time::Duration;

use url::Url;
use zbus::{Connection, OwnedObjectPath, OwnedVariant};

const REGISTRY: &str = "org.a11y.atspi.Registry";
const ROOT: &str = "/org/a11y/atspi/accessible/root";
const NULL: &str = "/org/a11y/atspi/null";
const ACCESSIBLE: &str = "org.a11y.atspi.Accessible";
const STATE_ACTIVE: u32 = 1;
const STATE_SHOWING: u32 = 25;
const ROLE_DOCUMENT_WEB: u32 = 95;
const MATCH_ALL: i32 = 1;
const MATCH_ANY: i32 = 2;
const SORT_CANONICAL: u32 = 1;
const TREE_INORDER: u32 = 2;
/// How many browser-internal documents a page search steps past.
const MAX_DOCUMENT_STEPS: usize = 8;
const COLLECTION: &str = "org.a11y.atspi.Collection";
const CALL_TIMEOUT: Duration = Duration::from_millis(150);
const DEADLINE: Duration = Duration::from_millis(400);

type Reference = (String, OwnedObjectPath);

/// An AT-SPI collection match rule: states, attributes, roles, and
/// interfaces, each with its match type, then whether to invert.
type MatchRule = (
    Vec<i32>,
    i32,
    HashMap<String, String>,
    i32,
    Vec<i32>,
    i32,
    Vec<String>,
    i32,
    bool,
);

/// What the display server reports about the focused window.
#[derive(Debug, Default)]
pub(crate) struct WindowHint {
    pub(crate) pid: Option<u32>,
    pub(crate) title: Option<String>,
}

/// The focused window as AT-SPI sees it.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct AccessibleWindow {
    pub(crate) pid: Option<u32>,
    pub(crate) url: Option<Url>,
}

/// The accessible window matching `hint`, or `None` without an
/// accessibility bus, a hint, or a match.
pub(crate) fn focused_window(hint: &WindowHint) -> Option<AccessibleWindow> {
    if hint.pid.is_none() && hint.title.is_none() {
        return None;
    }
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .ok()?;
    runtime.block_on(async {
        tokio::time::timeout(DEADLINE, read_window(hint))
            .await
            .ok()
            .flatten()
    })
}

/// The desktop accessibility bus, when one is running.
async fn accessibility_bus() -> Option<Connection> {
    let session = Connection::session().await.ok()?;
    let address: String = call(
        &session,
        "org.a11y.Bus",
        "/org/a11y/bus",
        "org.a11y.Bus",
        "GetAddress",
        &(),
    )
    .await?;
    zbus::connection::Builder::address(address.as_str())
        .build()
        .await
        .ok()
}

async fn read_window(hint: &WindowHint) -> Option<AccessibleWindow> {
    let bus = accessibility_bus().await?;
    let applications: Vec<Reference> =
        call(&bus, REGISTRY, ROOT, ACCESSIBLE, "GetChildren", &()).await?;
    let candidates = futures_util::future::join_all(
        applications
            .iter()
            .map(|(name, root)| matching_window(&bus, name, root, hint)),
    )
    .await;
    // An application can keep reporting a window active after focus moved
    // to a window it doesn't own, so activity only breaks ties.
    let window = candidates
        .iter()
        .flatten()
        .find(|window| window.active)
        .or_else(|| candidates.iter().flatten().next())?;
    let url = page_url(&bus, &window.reference).await;
    Some(AccessibleWindow {
        pid: window.pid,
        url,
    })
}

struct Candidate {
    reference: Reference,
    pid: Option<u32>,
    active: bool,
}

/// The application's top-level window matching `hint`, if any.
async fn matching_window(
    bus: &Connection,
    name: &str,
    root: &OwnedObjectPath,
    hint: &WindowHint,
) -> Option<Candidate> {
    let pid = process_id(bus, name).await;
    if hint.pid.is_some() && pid != hint.pid {
        return None;
    }
    let windows: Vec<Reference> =
        call(bus, name, root.as_str(), ACCESSIBLE, "GetChildren", &()).await?;
    let mut matched = None;
    for (window_name, window) in windows {
        if window.as_str() == NULL {
            continue;
        }
        if let Some(title) = &hint.title
            && accessible_name(bus, &window_name, &window).await.as_deref() != Some(title.as_str())
        {
            continue;
        }
        let states: Vec<u32> = call(
            bus,
            &window_name,
            window.as_str(),
            ACCESSIBLE,
            "GetState",
            &(),
        )
        .await
        .unwrap_or_default();
        let candidate = Candidate {
            reference: (window_name, window),
            pid,
            active: has_state(&states, STATE_ACTIVE),
        };
        if candidate.active {
            return Some(candidate);
        }
        matched.get_or_insert(candidate);
    }
    matched
}

async fn process_id(bus: &Connection, name: &str) -> Option<u32> {
    call(
        bus,
        "org.freedesktop.DBus",
        "/org/freedesktop/DBus",
        "org.freedesktop.DBus",
        "GetConnectionUnixProcessID",
        &(name,),
    )
    .await
}

async fn accessible_name(bus: &Connection, name: &str, path: &OwnedObjectPath) -> Option<String> {
    let value: OwnedVariant = call(
        bus,
        name,
        path.as_str(),
        "org.freedesktop.DBus.Properties",
        "Get",
        &(ACCESSIBLE, "Name"),
    )
    .await?;
    <&str>::try_from(&value).ok().map(str::to_owned)
}

/// The first showing web document's http(s) address.
async fn page_url(bus: &Connection, window: &Reference) -> Option<Url> {
    first_web_page(bus, window).await.map(|(_, url)| url)
}

/// The window's first showing web document with an http(s) address, and
/// that address. Each search asks for one document, so the bridge stops at
/// the first match and never walks a page's own content; a browser-internal
/// document before the page (a `chrome://` panel, `about:blank`) is stepped
/// past, at most [`MAX_DOCUMENT_STEPS`] times. macOS and Windows likewise stop
/// at the first web area.
async fn first_web_page(bus: &Connection, window: &Reference) -> Option<(Reference, Url)> {
    let (name, path) = window;
    let mut found: Vec<Reference> = call(
        bus,
        name,
        path.as_str(),
        COLLECTION,
        "GetMatches",
        &(document_rule(), SORT_CANONICAL, 1_i32, true),
    )
    .await?;
    for _ in 0..MAX_DOCUMENT_STEPS {
        let document = found.into_iter().next()?;
        if let Some(url) = document_url(bus, &document).await {
            return Some((document, url));
        }
        found = call(
            bus,
            name,
            path.as_str(),
            COLLECTION,
            "GetMatchesFrom",
            &(
                &document.1,
                document_rule(),
                SORT_CANONICAL,
                TREE_INORDER,
                1_i32,
                true,
            ),
        )
        .await?;
    }
    None
}

async fn document_url(bus: &Connection, (name, document): &Reference) -> Option<Url> {
    let attributes: HashMap<String, String> = call(
        bus,
        name,
        document.as_str(),
        "org.a11y.atspi.Document",
        "GetAttributes",
        &(),
    )
    .await?;
    web_url(&attributes)
}

/// One window an application shows: its title, and its first web page's
/// address and title.
#[derive(Debug, Default)]
pub(crate) struct WindowPages {
    pub(crate) title: Option<String>,
    pub(crate) page: Option<(Url, Option<String>)>,
}

/// How long one meeting read waits for the accessibility bus in all.
const MEETING_DEADLINE: Duration = Duration::from_secs(2);
/// How many windows one meeting read searches: a browser with more open
/// windows rarely has its call in the rest.
const MAX_MEETING_WINDOWS: usize = 6;

/// The windows of every application on the accessibility bus whose process
/// `owns` accepts, active then showing windows first, for meeting detection:
/// a call often runs in a window behind another app, and GNOME and KDE name
/// no focused window, so windows are found by process rather than by focus.
/// The windows are read one at a time, since the browser answers its bus
/// requests one at a time; those read before the deadline are kept. Empty
/// without an accessibility bus.
pub(crate) fn application_windows(owns: impl Fn(u32) -> bool) -> Vec<WindowPages> {
    let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    else {
        return Vec::new();
    };
    let mut windows = Vec::new();
    runtime.block_on(async {
        let _ = tokio::time::timeout(
            MEETING_DEADLINE,
            read_application_windows(&owns, &mut windows),
        )
        .await;
    });
    windows
}

async fn read_application_windows(owns: &dyn Fn(u32) -> bool, read: &mut Vec<WindowPages>) {
    let Some(bus) = accessibility_bus().await else {
        return;
    };
    let Some(applications) =
        call::<_, Vec<Reference>>(&bus, REGISTRY, ROOT, ACCESSIBLE, "GetChildren", &()).await
    else {
        return;
    };
    let pids =
        futures_util::future::join_all(applications.iter().map(|(name, _)| process_id(&bus, name)))
            .await;
    let mut windows: Vec<(bool, bool, Reference)> = Vec::new();
    for ((name, root), pid) in applications.iter().zip(pids) {
        if !pid.is_some_and(owns) {
            continue;
        }
        let children: Vec<Reference> =
            call(&bus, name, root.as_str(), ACCESSIBLE, "GetChildren", &())
                .await
                .unwrap_or_default();
        for (window_name, window) in children {
            if window.as_str() == NULL {
                continue;
            }
            let states: Vec<u32> = call(
                &bus,
                &window_name,
                window.as_str(),
                ACCESSIBLE,
                "GetState",
                &(),
            )
            .await
            .unwrap_or_default();
            windows.push((
                has_state(&states, STATE_ACTIVE),
                has_state(&states, STATE_SHOWING),
                (window_name, window),
            ));
        }
    }
    windows.sort_by_key(|(active, showing, _)| (!*active, !*showing));
    windows.truncate(MAX_MEETING_WINDOWS);
    for (_, _, window) in &windows {
        read.push(window_pages(&bus, window).await);
    }
}

async fn window_pages(bus: &Connection, window: &Reference) -> WindowPages {
    let title = accessible_name(bus, &window.0, &window.1).await;
    let page = match first_web_page(bus, window).await {
        Some((document, url)) => {
            let title = accessible_name(bus, &document.0, &document.1).await;
            Some((url, title))
        }
        None => None,
    };
    WindowPages { title, page }
}

fn document_rule() -> MatchRule {
    (
        bitset::<2>(STATE_SHOWING),
        MATCH_ALL,
        HashMap::new(),
        MATCH_ALL,
        bitset::<4>(ROLE_DOCUMENT_WEB),
        MATCH_ANY,
        Vec::new(),
        MATCH_ALL,
        false,
    )
}

/// AT-SPI's bit-array encoding of one member across `WORDS` 32-bit words.
fn bitset<const WORDS: usize>(member: u32) -> Vec<i32> {
    let mut words = vec![0_i32; WORDS];
    words[(member / 32) as usize] = (1_u32 << (member % 32)).cast_signed();
    words
}

fn has_state(states: &[u32], state: u32) -> bool {
    states
        .get((state / 32) as usize)
        .is_some_and(|word| word & (1 << (state % 32)) != 0)
}

/// The page address from a document's `DocURL` (Firefox) or `URI`
/// (Chromium) attribute; browser-internal pages have none.
fn web_url(attributes: &HashMap<String, String>) -> Option<Url> {
    ["DocURL", "URI"]
        .iter()
        .filter_map(|key| attributes.get(*key))
        .filter_map(|value| Url::parse(value.trim()).ok())
        .find(|url| matches!(url.scheme(), "http" | "https") && url.host_str().is_some())
}

async fn call<B, R>(
    bus: &Connection,
    destination: &str,
    path: &str,
    interface: &str,
    method: &str,
    body: &B,
) -> Option<R>
where
    B: serde::Serialize + zbus::Type,
    R: for<'d> serde::Deserialize<'d> + zbus::Type,
{
    let call = bus.call_method(Some(destination), path, Some(interface), method, body);
    let reply = tokio::time::timeout(CALL_TIMEOUT, call).await.ok()?.ok()?;
    reply.body().deserialize().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sets_encode_as_atspi_bit_arrays() {
        assert_eq!(bitset::<2>(STATE_SHOWING), vec![1 << 25, 0]);
        assert_eq!(bitset::<4>(ROLE_DOCUMENT_WEB), vec![0, 0, i32::MIN, 0]);
        assert!(has_state(&[1 << STATE_ACTIVE, 0], STATE_ACTIVE));
        assert!(!has_state(&[1 << STATE_SHOWING], STATE_ACTIVE));
        assert!(!has_state(&[], STATE_ACTIVE));
    }

    #[test]
    fn only_web_addresses_count() {
        let attributes = |pairs: &[(&str, &str)]| -> HashMap<String, String> {
            pairs
                .iter()
                .map(|(key, value)| ((*key).into(), (*value).into()))
                .collect()
        };
        assert_eq!(
            web_url(&attributes(&[("URI", "https://example.com/a")])).map(String::from),
            Some("https://example.com/a".into())
        );
        assert_eq!(
            web_url(&attributes(&[
                ("DocURL", "https://x.com/home"),
                ("URI", "https://example.com/")
            ]))
            .map(String::from),
            Some("https://x.com/home".into())
        );
        assert_eq!(
            web_url(&attributes(&[(
                "URI",
                "chrome://omnibox-popup.top-chrome/"
            )])),
            None
        );
        assert_eq!(web_url(&attributes(&[("DocURL", "about:blank")])), None);
    }
}
