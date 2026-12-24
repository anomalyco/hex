use dirs as _;

pub use scrawl_router::{
    AutoSend, OfferRule, Router, RouterConfig, RouterDirs, RuleKind, UndoReport, Undone, bundle,
    config, delivery, env, model, opencode, router_config_from_scrawl, routing,
};

pub mod agent_context;
pub(crate) mod annotated_context;
pub mod audio;
pub mod autocrop;
pub mod ax;
pub mod capture;
pub mod contact_sheet;
pub mod handoff;
#[cfg_attr(target_os = "windows", path = "win/helper.rs")]
#[cfg_attr(target_os = "linux", path = "linux/helper.rs")]
pub mod helper;
pub mod hosted_input;
pub mod hud_fx;
pub mod keyframes;
#[cfg(target_os = "linux")]
pub mod linux;
pub mod log;
pub mod permissions;
pub mod phone;
pub mod pipeline;
pub mod recover;
pub mod render;
pub mod retention;
pub mod scale;
pub mod screens;
pub mod sketch;
pub mod slim_zip;
pub mod speech_model;
pub mod transcribe;
#[cfg(target_os = "windows")]
pub mod win;
pub mod window_log;
pub use window_log as windows;
pub mod zoom;

pub use handoff::{
    EngineConfig, enable_scrawl_host_defaults, engine_config_from_scrawl, parse_scrawl_config,
};
pub use log::{Sink, enable_file_log, scrawl_log, set_sink, set_sink_if_unset, start_metric};

/// Optional single host overlay window ID (non-zero) explicitly allowed in
/// capture even when own overlays are otherwise excluded (e.g. annotating Hex's
/// screenshot editor).
pub static ALLOWED_OWN_WINDOW: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// Allows or clears a single host overlay window in recordings.
pub fn set_allowed_own_window(window: Option<u32>) {
    ALLOWED_OWN_WINDOW.store(window.unwrap_or(0), std::sync::atomic::Ordering::Release);
}
