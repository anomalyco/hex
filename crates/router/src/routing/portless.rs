//! Local dev proxies (`portless`, and Nexus's embedded copy) map `*.localhost` hosts to the
//! upstream app's port and process. A page on `myapp.localhost:1355` is served by the proxy, so
//! `lsof` on the proxy's port names the proxy (whose folder is `~` or `/`), not the app.
//! Reading the proxy's route table names the app instead.

use std::path::{Path, PathBuf};

use serde_json::Value;

use super::WebUrl;

/// One `hostname -> {port, pid}` entry of a proxy's `routes.json`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Route {
    pub hostname: String,
    pub port: u16,
    pub pid: Option<i32>,
}

/// A route matched to a live upstream: the file it came from, its entry, the process that
/// currently owns its port, and that process's folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Resolution {
    pub file: PathBuf,
    pub hostname: String,
    pub port: u16,
    pub pid: i32,
    pub directory: PathBuf,
}

/// The route tables read, in order: the one `$PORTLESS_STATE_DIR` names, then `portless`'s and
/// Nexus's defaults.
pub fn route_files() -> Vec<PathBuf> {
    let state = std::env::var_os("PORTLESS_STATE_DIR")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from);
    let home = crate::user_dirs::home_dir();
    route_files_with(state.as_deref(), home.as_deref())
}

fn route_files_with(state: Option<&Path>, home: Option<&Path>) -> Vec<PathBuf> {
    let mut files = Vec::new();
    if let Some(state) = state {
        files.push(state.join("routes.json"));
    }
    if let Some(home) = home {
        files.push(home.join(".portless/routes.json"));
        files.push(home.join(".local/state/nexus/portless/routes.json"));
    }
    files
}

/// The routes in a `routes.json`'s text. A file may hold an array of `{hostname, port, pid}`
/// entries, `{"routes": [...]}`, or a map of hostname to `{port, pid}`; anything unreadable is
/// skipped on its own.
pub fn parse_routes(text: &str) -> Vec<Route> {
    let Ok(value) = serde_json::from_str::<Value>(text) else {
        return Vec::new();
    };
    match value {
        Value::Array(entries) => entries.iter().filter_map(route_from_object).collect(),
        Value::Object(map) => match map.get("routes") {
            Some(Value::Array(entries)) => entries.iter().filter_map(route_from_object).collect(),
            _ => map
                .iter()
                .filter_map(|(hostname, entry)| route_from_parts(hostname, entry.as_object()?))
                .collect(),
        },
        _ => Vec::new(),
    }
}

fn route_from_object(entry: &Value) -> Option<Route> {
    let object = entry.as_object()?;
    let hostname = object
        .get("hostname")
        .or_else(|| object.get("host"))?
        .as_str()?;
    route_from_parts(hostname, object)
}

fn route_from_parts(hostname: &str, object: &serde_json::Map<String, Value>) -> Option<Route> {
    let hostname = hostname.trim().trim_end_matches('.').to_ascii_lowercase();
    if hostname.is_empty() {
        return None;
    }
    let port: u16 = number(object.get("port"))?
        .try_into()
        .ok()
        .filter(|p| *p != 0)?;
    let pid = number(object.get("pid"))
        .and_then(|pid| i32::try_from(pid).ok())
        .filter(|pid| *pid > 0);
    Some(Route {
        hostname,
        port,
        pid,
    })
}

fn number(value: Option<&Value>) -> Option<u64> {
    match value? {
        Value::Number(number) => number.as_u64(),
        Value::String(text) => text.trim().parse().ok(),
        _ => None,
    }
}

/// The routes in `file`; an unreadable or malformed file has none.
pub fn read_routes(file: &Path) -> Vec<Route> {
    std::fs::read_to_string(file)
        .map(|text| parse_routes(&text))
        .unwrap_or_default()
}

/// The route serving `host`: an exact hostname, a wildcard entry, or the nearest parent
/// hostname a route names (`api.myapp.localhost` -> `myapp.localhost`). Plain `localhost` and
/// IP hosts have no route.
pub fn pick<'a>(routes: &'a [Route], host: &str) -> Option<&'a Route> {
    let host = host.trim().trim_end_matches('.').to_ascii_lowercase();
    if !host.ends_with(".localhost") {
        return None;
    }
    let mut name = host.as_str();
    loop {
        if let Some(route) = exact_or_wildcard(routes, name) {
            return Some(route);
        }
        let (_, parent) = name.split_once('.')?;
        if !parent.ends_with(".localhost") {
            return None;
        }
        name = parent;
    }
}

fn exact_or_wildcard<'a>(routes: &'a [Route], host: &str) -> Option<&'a Route> {
    routes
        .iter()
        .find(|route| route.hostname == host)
        .or_else(|| {
            routes.iter().find(|route| {
                let suffix = route
                    .hostname
                    .strip_prefix("*.")
                    .or_else(|| route.hostname.strip_prefix('.'));
                suffix.is_some_and(|suffix| {
                    host.len() > suffix.len()
                        && host.ends_with(suffix)
                        && host.as_bytes()[host.len() - suffix.len() - 1] == b'.'
                })
            })
        })
}

/// The process to trust for `route`: its own `pid` only while that process owns the port;
/// otherwise the port's current listener. A dead or recycled `pid` from a stale file is never
/// trusted, and `None` means nothing listens there.
pub fn trust(route: &Route, listeners: &[i32]) -> Option<i32> {
    if route.pid.is_some_and(|pid| listeners.contains(&pid)) {
        return route.pid;
    }
    listeners.first().copied()
}

/// The route and live upstream serving `url`, read from `files`. `listeners` gives the PIDs
/// listening on a port; `cwd` gives a PID's working folder. Split out so tests never run
/// `lsof`.
pub fn resolve_in(
    url: &WebUrl,
    files: &[PathBuf],
    listeners: impl Fn(u16) -> Vec<i32>,
    cwd: impl Fn(i32) -> Option<PathBuf>,
) -> Option<Resolution> {
    if !url.host.ends_with(".localhost") {
        return None;
    }
    for file in files {
        let routes = read_routes(file);
        let Some(route) = pick(&routes, &url.host) else {
            continue;
        };
        // The first table naming this host is the one the proxy writes; a stale entry there
        // means the app is gone, not that another location knows better.
        let pid = trust(route, &listeners(route.port))?;
        let directory = cwd(pid).filter(|dir| dir != Path::new("/"))?;
        return Some(Resolution {
            file: file.clone(),
            hostname: route.hostname.clone(),
            port: route.port,
            pid,
            directory,
        });
    }
    None
}

/// The route and live upstream serving `url`, when it is a `*.localhost` page.
pub fn resolve(url: &WebUrl) -> Option<Resolution> {
    resolve_in(url, &route_files(), listener_pids, listener_cwd)
}

/// The working folder of the app behind `url`'s `*.localhost` proxy route.
pub fn directory(url: &WebUrl) -> Option<PathBuf> {
    resolve(url).map(|resolution| resolution.directory)
}

fn listener_pids(port: u16) -> Vec<i32> {
    super::lsof(&["-nP", &format!("-iTCP:{port}"), "-sTCP:LISTEN", "-Fp"])
        .map(|text| super::parse_lsof_pids(&text))
        .unwrap_or_default()
}

fn listener_cwd(pid: i32) -> Option<PathBuf> {
    super::lsof(&["-a", "-p", &pid.to_string(), "-d", "cwd", "-Fn"])
        .and_then(|text| super::parse_lsof_cwd(&text))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "hex-portless-{name}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn url(host: &str, port: u16) -> WebUrl {
        WebUrl {
            scheme: "http".into(),
            host: host.into(),
            port,
        }
    }

    #[test]
    fn routes_parse_as_an_array_a_routes_object_or_a_map() {
        let array = r#"[{"hostname":"myapp.localhost","port":4312,"pid":48210}]"#;
        let object = r#"{"routes":[{"hostname":"myapp.localhost","port":"4312","pid":48210}]}"#;
        let map = r#"{"myapp.localhost":{"port":4312,"pid":48210}}"#;
        let expected = Route {
            hostname: "myapp.localhost".into(),
            port: 4312,
            pid: Some(48210),
        };
        for text in [array, object, map] {
            assert_eq!(parse_routes(text), vec![expected.clone()], "{text}");
        }
        assert_eq!(parse_routes("not json"), Vec::new());
        assert_eq!(
            parse_routes(r#"[{"hostname":"myapp.localhost"}]"#),
            Vec::new()
        );
        assert_eq!(parse_routes(r#"[{"port":4312}]"#), Vec::new());
    }

    #[test]
    fn a_hostname_matches_exactly_then_its_parent_and_wildcards() {
        let routes = vec![
            Route {
                hostname: "myapp.localhost".into(),
                port: 4312,
                pid: Some(1),
            },
            Route {
                hostname: "*.team.localhost".into(),
                port: 4400,
                pid: Some(2),
            },
        ];
        assert_eq!(
            pick(&routes, "myapp.localhost").map(|route| route.port),
            Some(4312)
        );
        assert_eq!(
            pick(&routes, "api.myapp.localhost").map(|route| route.port),
            Some(4312)
        );
        assert_eq!(
            pick(&routes, "design.team.localhost").map(|route| route.port),
            Some(4400)
        );
        assert_eq!(pick(&routes, "myapp.localhost.example.com"), None);
        assert_eq!(pick(&routes, "localhost"), None);
        assert_eq!(pick(&routes, "127.0.0.1"), None);
    }

    #[test]
    fn a_stale_pid_is_never_trusted_over_the_ports_listener() {
        let route = Route {
            hostname: "myapp.localhost".into(),
            port: 4312,
            pid: Some(48210),
        };
        assert_eq!(trust(&route, &[48210]), Some(48210));
        // The file's PID is gone and a different process owns the port now.
        assert_eq!(trust(&route, &[999]), Some(999));
        // Nothing listens: the route is stale.
        assert_eq!(trust(&route, &[]), None);
        let unowned = Route { pid: None, ..route };
        assert_eq!(trust(&unowned, &[42]), Some(42));
    }

    #[test]
    fn a_fixture_route_file_resolves_the_apps_folder() {
        let dir = temp("resolve");
        let file = dir.join("routes.json");
        std::fs::write(
            &file,
            r#"[{"hostname":"myapp.localhost","port":4312,"pid":48210}]"#,
        )
        .unwrap();
        let app = dir.join("myapp");
        let resolved = resolve_in(
            &url("myapp.localhost", 1355),
            std::slice::from_ref(&file),
            |port| (port == 4312).then_some(48210).into_iter().collect(),
            |_| Some(app.clone()),
        )
        .expect("the fixture route resolves");
        assert_eq!(resolved.file, file);
        assert_eq!((resolved.port, resolved.pid), (4312, 48210));
        assert_eq!(resolved.directory, app);

        // The proxy's own port has nothing listening upstream.
        assert_eq!(
            resolve_in(
                &url("myapp.localhost", 1355),
                std::slice::from_ref(&file),
                |_| Vec::new(),
                |_| Some(app.clone())
            ),
            None
        );
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_recycled_pid_resolves_through_the_ports_current_listener() {
        let dir = temp("recycled");
        let file = dir.join("routes.json");
        std::fs::write(
            &file,
            r#"[{"hostname":"myapp.localhost","port":4312,"pid":111}]"#,
        )
        .unwrap();
        let current = dir.join("current");
        let resolved = resolve_in(
            &url("myapp.localhost", 1355),
            std::slice::from_ref(&file),
            |_| vec![222],
            |pid| (pid == 222).then(|| current.clone()),
        )
        .expect("the current listener resolves");
        assert_eq!(resolved.pid, 222);
        assert_eq!(resolved.directory, current);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_malformed_file_is_skipped_for_the_next_one() {
        let dir = temp("malformed");
        let broken = dir.join("broken.json");
        let good = dir.join("good.json");
        std::fs::write(&broken, r#"[{"hostname":"#).unwrap();
        std::fs::write(
            &good,
            r#"[{"hostname":"myapp.localhost","port":4312,"pid":9}]"#,
        )
        .unwrap();
        let app = dir.join("app");
        let resolved = resolve_in(
            &url("myapp.localhost", 1355),
            &[broken, good.clone()],
            |_| vec![9],
            |_| Some(app.clone()),
        )
        .expect("the good file resolves");
        assert_eq!(resolved.file, good);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn the_state_dir_comes_first_then_portless_and_nexus() {
        let state = Path::new("/state");
        let home = Path::new("/home/kit");
        assert_eq!(
            route_files_with(Some(state), Some(home)),
            vec![
                PathBuf::from("/state/routes.json"),
                PathBuf::from("/home/kit/.portless/routes.json"),
                PathBuf::from("/home/kit/.local/state/nexus/portless/routes.json"),
            ]
        );
    }
}
