//! Argument schema, separate from process startup and dispatch.
use crate::{accessibility, control, dev_build, dictation};
use clap::{Parser, Subcommand, ValueEnum};
use std::path::PathBuf;

#[cfg(target_os = "macos")]
#[derive(Parser)]
#[command(
    name = "hex",
    version = crate::VERSION,
    long_version = option_env!("HEX_LOCAL_LONG_VERSION"),
    about = "Local, observable voice control",
    long_about = "Local, observable voice control.\n\n\
        Control commands (status, dictation, meetings record, settings, model, window, …) drive \
        the one running Hex over its owner-only local API and never launch it, except `start` \
        and `restart`. Every one takes --json for a versioned reply (docs/cli.md). Exit codes: \
        0 done or nothing to change, 1 refused or failed, 2 usage, 3 Hex isn't running.",
    after_help = "Run `hex <command> --help` for details, or `hex settings list` for every setting."
)]
pub(super) struct Cli {
    #[command(subcommand)]
    pub(super) command: Option<Command>,
}

#[cfg(target_os = "macos")]
#[derive(Subcommand)]
pub(super) enum Command {
    #[command(flatten)]
    Control(control::cli::ControlCli),
    /// Run the desktop app with local dictation.
    App {
        /// Start in the menu bar without opening the window.
        #[arg(long)]
        hidden: bool,
        /// Capture from this microphone instead of the saved one or the system default.
        #[arg(long)]
        device: Option<String>,
        /// Arguments for a headless render, such as `--snap out.png --scene modes`.
        #[arg(last = true)]
        rune_args: Vec<String>,
    },
    /// Listen and transcribe until interrupted.
    Listen {
        /// Capture from this microphone instead of the saved one or the system default.
        #[arg(long)]
        device: Option<String>,
    },
    /// Run the headless local API service.
    #[command(hide = true)]
    Service {
        /// Run as a direct child whose stdin is owned by the host application.
        #[arg(long)]
        embedded: bool,
    },
    /// Inspect and control the running desktop app or offline audio tools.
    Dev {
        #[command(subcommand)]
        command: DevCommand,
    },
    #[cfg(debug_assertions)]
    /// Record, transcribe, and browse local meetings.
    Meeting {
        #[command(subcommand)]
        command: MeetingCommand,
    },
    /// Measure the local transcription runtime against a fixed WAV corpus.
    #[command(hide = true)]
    BenchmarkTranscription {
        /// JSON manifest containing audio paths and reference transcripts.
        manifest: PathBuf,
        /// Runtime to measure.
        #[arg(long, value_enum, default_value = "transcribe-cpp")]
        backend: TranscriptionBenchmarkBackend,
        /// Override the default GGUF model path for the transcribe.cpp backend.
        #[arg(long)]
        model: Option<PathBuf>,
        /// Full-corpus passes discarded before measurement.
        #[arg(long, default_value_t = 1)]
        warmups: usize,
        /// Full-corpus measured passes.
        #[arg(long, default_value_t = 7)]
        runs: usize,
        /// Hear with the manifest's scoring vocabulary (Parakeet's bias, the
        /// "sounds like" and sound-alike passes) at Normal boost, instead of
        /// none.
        #[arg(long)]
        bias: bool,
    },
}

#[cfg(target_os = "macos")]
#[derive(Clone, Copy, ValueEnum)]
pub(super) enum TranscriptionBenchmarkBackend {
    Onnx,
    TranscribeCpp,
}

#[cfg(target_os = "macos")]
#[derive(Subcommand)]
pub(super) enum DevCommand {
    /// Evaluate a local cleanup checkpoint from NDJSON without starting the app.
    CleanupEval(dictation::cleanup::cleanup_eval::Args),
    #[cfg(debug_assertions)]
    /// Inspect the running app and window state.
    Status,
    #[cfg(debug_assertions)]
    /// Show the developer recognition dashboard.
    Dashboard,
    #[cfg(debug_assertions)]
    /// Drive a deterministic HUD state.
    Hud {
        #[arg(value_enum)]
        state: control::developer_control::DeveloperHudState,
    },
    #[cfg(debug_assertions)]
    /// Open the app and select a pane.
    Show {
        #[arg(value_enum)]
        pane: control::developer_control::DeveloperPane,
    },
    #[cfg(all(debug_assertions, hex_capture))]
    /// Run a capture headlessly, feeding WAV files in place of the
    /// microphone, and write its bundle (needs the `capture` experiment).
    CaptureReplay {
        /// WAV files, joined with 300 ms of silence.
        #[arg(required = true)]
        wavs: Vec<PathBuf>,
    },
    /// Render offline audio through the Hex Microphone voice filter.
    VoiceFilter {
        #[command(subcommand)]
        command: control::developer_control::VoiceFilterCommand,
    },
    /// Read a call app's windows through Accessibility and report what is there.
    #[command(
        name = "call-window",
        long_about = accessibility::probe::cli::ABOUT,
        hide = !dev_build::is_dev_build()
    )]
    CallWindow(accessibility::probe::cli::Args),
}

#[cfg(debug_assertions)]
#[cfg(target_os = "macos")]
#[derive(Subcommand)]
pub(super) enum MeetingCommand {
    /// Record microphone and system audio until Ctrl-C.
    Record {
        /// Human-readable meeting title.
        #[arg(long)]
        title: Option<String>,
    },
    /// List recorded meetings.
    List,
    /// Print one meeting transcript.
    Show { id: String },
    /// Print applications currently using microphone input.
    Probe,
    /// Transcribe a meeting's recorded WAV tracks and publish its transcript.
    Transcribe { id: String },
    /// Write an Apple Intelligence title and summary for a meeting id, or
    /// time the provisional title and the final title and summary for a
    /// transcript Markdown file without saving them.
    Summarize {
        target: String,
        /// Override the excerpt character budget (file targets only).
        #[arg(long)]
        excerpt_chars: Option<usize>,
    },
    /// Run live chapter passes and the boundary pass over a transcript
    /// Markdown file as a recording would, with timings, without saving.
    Chapters { path: PathBuf },
    /// Replay a meeting folder's tracks and report which microphone lines
    /// echo suppression keeps.
    Echo {
        directory: PathBuf,
        /// Microphone start after the system track, when the manifest has
        /// no arrival times.
        #[arg(long)]
        microphone_offset_ms: Option<u64>,
        /// Also transcribe both tracks with the selected model.
        #[arg(long)]
        transcribe: bool,
    },
}
