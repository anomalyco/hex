//! Feature gates and lifecycle services shared by Annotate and screen
//! recording: which feature may start or steer a capture, Annotate's routing
//! and retention workers, and recording's independent staging folder.

use std::path::PathBuf;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use crate::audio::CaptureInstant;
use crate::control::ControlReply;

use super::routing;
use super::{AudioTimeline, CaptureHost, End, RETENTION_GRACE, join_by};

/// How long turning Annotate off waits for its routing worker to stop.
const ROUTE_STOP_GRACE: Duration = Duration::from_millis(250);

/// Which capture features the host may act for. Annotate and screen
/// recording share the engine and host but authorize their own commands.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(super) struct Features {
    pub(super) annotate: bool,
    pub(super) recording: bool,
}

impl Features {
    pub(super) fn current() -> Self {
        Self {
            annotate: crate::app_settings::capture_on(),
            recording: crate::app_settings::screen_recording_on(),
        }
    }

    pub(super) fn any(self) -> bool {
        self.annotate || self.recording
    }
}

/// Where screen recordings stage while they are written, independent of
/// Annotate's capture folder: `<support>/screen-recordings/.clip-staging`.
pub(super) fn recording_staging_parent(support: PathBuf) -> PathBuf {
    support.join("screen-recordings").join(".clip-staging")
}

/// Called when a recording is about to stage, so failed bundles left by an
/// earlier session can be swept even when startup saw no staging folder.
static STAGING_SWEEP_HOOK: OnceLock<fn()> = OnceLock::new();

impl CaptureHost {
    /// Updates which features may steer the host. An active capture whose
    /// feature was turned off is cancelled at once; the other feature's
    /// capture keeps running.
    pub(super) fn set_features(&mut self, features: Features, audio: &impl AudioTimeline) {
        if self.features == features {
            return;
        }
        self.features = features;
        let hud_active = self.hud_recording_active();
        let authorized = self.active.as_ref().is_some_and(|active| {
            if active.clip {
                features.recording || hud_active
            } else {
                features.annotate
            }
        });
        if self.active.is_some() && !authorized {
            let _ = self.end(CaptureInstant::now(), audio, End::Cancel);
        }
    }

    /// Starts Annotate's routing worker if it is not running.
    pub(super) fn start_routes(&mut self) -> color_eyre::Result<()> {
        if self.routes.is_some() {
            return Ok(());
        }
        let routes = routing::Routes::start(self.outcomes.clone())?;
        *self
            .route_jobs
            .lock()
            .unwrap_or_else(|error| error.into_inner()) = Some(routes.jobs());
        self.routes = Some(routes);
        Ok(())
    }

    /// Stops Annotate's routing worker; recording-only hosts never start one.
    pub(super) fn stop_routes(&mut self, deadline: Instant) {
        let Some(routes) = self.routes.take() else {
            return;
        };
        *self
            .route_jobs
            .lock()
            .unwrap_or_else(|error| error.into_inner()) = None;
        routes.stop(deadline);
    }

    /// Starts routing and retention only for Annotate, and stops them when
    /// Annotate turns off. Recording never runs either service.
    pub(super) fn sync_annotate_services(&mut self) -> color_eyre::Result<()> {
        if self.features.annotate {
            self.start_routes()?;
            if self.retention.is_none() {
                self.start_retention()?;
            }
        } else {
            self.stop_routes(Instant::now() + ROUTE_STOP_GRACE);
            if let Some((nudge, retention)) = self.retention.take() {
                drop(nudge);
                let grace = Instant::now() + RETENTION_GRACE;
                join_by(retention, grace, "capture-retention");
            }
        }
        Ok(())
    }

    pub(super) fn feature_off(what: &'static str) -> ControlReply {
        ControlReply::error("feature-off", format!("{what} is off"))
    }

    pub(super) fn require_annotate(&self) -> Result<(), ControlReply> {
        if self.features.annotate {
            Ok(())
        } else {
            Err(Self::feature_off("Annotate"))
        }
    }

    pub(super) fn require_recording(&self) -> Result<(), ControlReply> {
        if self.features.recording {
            Ok(())
        } else {
            Err(Self::feature_off("Screen recording"))
        }
    }

    /// The staging parent for screen recordings, shared by the capture host
    /// and recording cleanup.
    pub(crate) fn recording_staging_dir(support: PathBuf) -> PathBuf {
        recording_staging_parent(support)
    }

    /// Installs the shared staging sweep, called when recording begins or
    /// after delivery keeps a failed staging bundle, on every platform.
    pub(crate) fn set_recording_staging_hook(hook: fn()) {
        let _ = STAGING_SWEEP_HOOK.set(hook);
    }

    fn nudge_recording_staging_sweep() {
        if let Some(hook) = STAGING_SWEEP_HOOK.get() {
            hook();
        }
    }

    /// A fresh owner-only staging parent for screen recordings, apart from
    /// Annotate's captures folder; its `.clip-staging` leaf is bounded by
    /// the shared `capture_host::staging` sweep after failed mux/save.
    pub(super) fn clip_staging_dir(&self) -> color_eyre::Result<PathBuf> {
        Self::nudge_recording_staging_sweep();
        if let Some(dir) = &self.captures_dir {
            // Tests and dev replay isolate captures under their own temp dir.
            return Ok(dir.join(".clip-staging"));
        }
        let support = crate::app_paths::support_dir()?;
        Ok(Self::recording_staging_dir(support))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recording_cleanup_uses_the_capture_host_staging_parent() {
        let support = PathBuf::from("support");
        assert_eq!(
            CaptureHost::recording_staging_dir(support.clone()),
            recording_staging_parent(support)
        );
    }
}
