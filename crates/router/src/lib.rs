//! Where a capture or dictation goes among OpenCode sessions, sending it there, and taking it
//! back. Hex calls [`Router`]; the host owns the settings ([`RouterConfig`]) and the folders
//! ([`RouterDirs`]).

pub mod bundle;
pub mod config;
pub mod delivery;
pub mod env;
pub mod model;
pub mod opencode;
pub mod routing;
pub mod user_dirs;
pub mod util;

use std::sync::Arc;
use std::sync::mpsc;
use std::time::Duration;

use anyhow::{Result, anyhow};

pub use config::{
    DeliveryMode, RouterConfig, RouterDirs, parse_scrawl_config, parse_scrawl_config_with_warnings,
    router_config_from_scrawl,
};
pub use routing::jev::Action;
pub use routing::policy::{AutoSend, OfferRule, RuleKind};
pub use routing::undo::{Report as UndoReport, Sent, Undone};

use env::Env;

/// The router with a host's settings and folders. Cheap to clone; every call runs with these
/// settings, on the caller's thread and the threads it starts.
#[derive(Clone)]
pub struct Router {
    env: Arc<Env>,
}

impl Router {
    /// A router that reads this computer's OpenCode sessions and history.
    pub fn new(config: RouterConfig, dirs: RouterDirs) -> Self {
        Self {
            env: Arc::new(Env {
                config,
                dirs,
                live: true,
                ..Env::default()
            }),
        }
    }

    fn with(mut self, f: impl FnOnce(&mut Env)) -> Self {
        f(Arc::make_mut(&mut self.env));
        self
    }

    /// Where the router's log lines go (none by default).
    pub fn with_log(self, log: impl Fn(&str) + Send + Sync + 'static) -> Self {
        let log: env::Log = Arc::new(log);
        self.with(|env| env.log = Some(log))
    }

    /// The summary sent with a capture and rewritten when its destination is recorded (default:
    /// the bundle's own `summary.md`, never rewritten).
    pub fn with_summary(self, summary: env::Summary) -> Self {
        self.with(|env| env.summary = Some(summary))
    }

    /// The host's way to OpenCode (`desktop::opencode_service`). Without one the router reads
    /// this machine's registration directly.
    pub fn with_opencode(self, opencode: Arc<dyn env::OpenCode>) -> Self {
        self.with(|env| env.opencode = Some(opencode))
    }

    /// The host's outbound HTTPS client (`src/net` in Hex) for Jev gateway calls.
    pub fn with_https(self, https: env::HttpsPost) -> Self {
        self.with(|env| env.https = Some(https))
    }

    /// How an inlined WebP contact sheet becomes PNG, for models that refuse WebP images.
    pub fn with_png(self, as_png: env::AsPng) -> Self {
        self.with(|env| env.as_png = Some(as_png))
    }

    /// Whether OpenCode's history and sessions' last lines are read (on by default).
    pub fn with_live(self, live: bool) -> Self {
        self.with(|env| env.live = live)
    }

    pub fn config(&self) -> &RouterConfig {
        &self.env.config
    }

    pub fn dirs(&self) -> &RouterDirs {
        &self.env.dirs
    }

    /// Runs `f` with this router's settings, for hosts that call the modules directly.
    pub fn run<T>(&self, f: impl FnOnce() -> T) -> T {
        let _entered = env::enter(self.env.clone());
        f()
    }

    /// Makes this router what the modules use outside a call.
    pub fn install_as_fallback(&self) {
        let env = self.env.clone();
        env::set_fallback(move || env.clone());
    }

    /// Runs `f` on its own thread with this router's settings and waits up to `deadline`.
    /// Past it, `f` carries on alone and the call fails.
    fn within<T: Send + 'static>(
        &self,
        what: &str,
        deadline: Duration,
        f: impl FnOnce() -> Result<T> + Send + 'static,
    ) -> Result<T> {
        let (tx, rx) = mpsc::channel();
        let env = self.env.clone();
        std::thread::spawn(move || {
            let _entered = env::enter(env);
            let _ = tx.send(f());
        });
        match rx.recv_timeout(deadline) {
            Ok(result) => result,
            Err(_) => Err(anyhow!(
                "router {what} timed out after {} ms",
                deadline.as_millis()
            )),
        }
    }

    /// `router undo <delivery_id>`: takes a send back. Errors only for a malformed ID, a server
    /// that can't be reached, or `deadline`.
    pub fn undo(&self, delivery_id: &str, deadline: Duration) -> Result<UndoReport> {
        let id = delivery_id.to_owned();
        self.within("undo", deadline, move || routing::undo::undo(&id, deadline))
    }
}
