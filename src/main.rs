// A GUI program on Windows, so launching Hex opens no console window (#850).
// Commands run from a terminal attach to it (`windows::attach_parent_console`).
#![cfg_attr(all(target_os = "windows", not(test)), windows_subsystem = "windows")]

/// The version Hex reports: the release version, or `0.0.0-dev-local-<commit>`
/// for a build outside the Release workflow (build.rs).
const VERSION: &str = env!("HEX_BUILD_VERSION");

#[cfg(target_os = "macos")]
mod accessibility;
/// Windows reads another app's windows through UI Automation into the same
/// plain snapshot macOS's Accessibility client fills (Labs › Speaker names).
#[cfg(target_os = "windows")]
mod accessibility {
    // The snapshot and its walk are every OS's; Windows fills the snapshot
    // from UI Automation's cache instead of walking it, and has no probe.
    #[allow(dead_code)]
    pub(crate) mod tree;
    pub(crate) mod uia;
}
/// The Annotate pane's Agents section: the hex-annotate skill in coding
/// agents' folders and hex on PATH (`capture.agents`).
#[cfg(hex_capture)]
mod agent_install;
mod app_paths;
#[cfg_attr(any(target_os = "linux", target_os = "windows"), allow(dead_code))]
mod app_settings;
#[cfg(target_os = "macos")]
mod apple_intelligence;
#[cfg(target_os = "macos")]
mod apple_speech;
mod application_catalog;
#[cfg_attr(any(target_os = "linux", target_os = "windows"), allow(dead_code))]
mod audio;
#[cfg_attr(any(target_os = "linux", target_os = "windows"), allow(dead_code))]
mod calendar;
#[cfg_attr(any(target_os = "linux", target_os = "windows"), allow(dead_code))]
mod calendar_menu;
#[cfg_attr(any(target_os = "linux", target_os = "windows"), allow(dead_code))]
mod caps_lock_dictation;
#[cfg(hex_capture)]
mod capture_host;
#[cfg(hex_capture)]
mod capture_zip;
#[cfg(target_os = "macos")]
mod codesign;
mod console;
mod continuation;
#[cfg_attr(any(target_os = "linux", target_os = "windows"), allow(dead_code))]
mod control;
mod desktop;
mod dev_build;
#[cfg_attr(any(target_os = "linux", target_os = "windows"), allow(dead_code))]
mod dictation;
mod durable;
#[cfg(any(target_os = "macos", target_os = "linux", target_os = "windows"))]
mod feedback;
mod history;
#[cfg(target_os = "macos")]
mod keyboard;
#[cfg_attr(target_os = "macos", path = "keyboard_input_sources/macos.rs")]
#[cfg_attr(target_os = "windows", path = "keyboard_input_sources/windows.rs")]
#[cfg_attr(target_os = "linux", path = "keyboard_input_sources/x11.rs")]
mod keyboard_input_sources;
mod labs;
#[cfg(target_os = "linux")]
mod linux;
mod local_api;
#[cfg(target_os = "macos")]
mod macos_rune;
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
mod meeting;
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
mod microphone_activity;
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
mod middle_mouse_dictation;
mod models_dev;
mod net;
#[cfg(target_os = "macos")]
mod parakeet;
mod paste;
#[cfg_attr(any(target_os = "linux", target_os = "windows"), allow(dead_code))]
mod personal_commands;
#[cfg_attr(any(target_os = "linux", target_os = "windows"), allow(dead_code))]
mod policy;
#[cfg(target_os = "macos")]
mod recognition;
mod rune_hud;
mod rune_ui;
#[cfg(any(all(test, target_os = "linux"), all(target_os = "macos", hex_capture)))]
mod screenshot_ocr;
#[cfg(all(target_os = "macos", hex_capture))]
mod screenshots;
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
mod shortcut_pause;
#[cfg(target_os = "macos")]
mod suppression;
mod transcription;
mod translate;
mod updater;
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
mod voice_remote;
#[cfg(target_os = "windows")]
mod windows;

#[cfg(target_os = "macos")]
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;

#[cfg(target_os = "macos")]
use clap::{CommandFactory, Parser};
use color_eyre::Result;
#[cfg(all(target_os = "macos", debug_assertions))]
use color_eyre::eyre::eyre;

#[cfg(target_os = "macos")]
mod cli;
#[cfg(all(target_os = "macos", debug_assertions))]
use cli::MeetingCommand;
#[cfg(target_os = "macos")]
use cli::{Cli, Command, DevCommand, TranscriptionBenchmarkBackend};

// Debug builds count the heap so `/profile/vitals` can split the footprint.
#[cfg(all(debug_assertions, target_os = "macos"))]
#[global_allocator]
static ALLOC: procwatch::alloc::Counting = procwatch::alloc::Counting::system();

static SHUTDOWN: AtomicBool = AtomicBool::new(false);
pub(crate) const DEVELOPER_FEATURES_ENABLED: bool = cfg!(debug_assertions);

#[cfg(target_os = "macos")]
fn main() -> Result<()> {
    // ggml turns on its Metal tensor-API kernels by itself on M5/M6/A19/A20
    // GPUs, and they give wrong results there: every model transcribed to
    // empty or garbled text (#1965). The simdgroup kernels earlier Macs use
    // are correct, so keep the tensor path off for every model.
    // SAFETY: Before any other thread exists to read the environment.
    unsafe { std::env::set_var("GGML_METAL_TENSOR_DISABLE", "1") };
    color_eyre::install()?;
    let cli = Cli::parse_from(mcp_alias_arguments(std::env::args_os().collect()));
    let executable_name = std::env::current_exe()
        .ok()
        .and_then(|path| path.file_stem().map(ToOwned::to_owned));
    let bundled_watcher = is_bundled_app_executable(executable_name.as_deref());
    // The app's GPU device and render pipeline start on a thread now, while
    // the rest of launch runs; its first window takes them, and Rune drops
    // them when the app opens none.
    if opens_app(cli.command.as_ref(), bundled_watcher) {
        rune::prewarm_gpu();
    }
    // Control and read commands (status, settings, history, meetings, mcp,
    // labs, …) talk to the running Hex or read files: no data folder, log,
    // lock, GUI, or permission setup of their own, so an agent may run them
    // over SSH while the app is running.
    let cli = match cli.command {
        Some(Command::Control(command)) => {
            control::cli::finish(control::cli::run(command, Cli::command))
        }
        command => Cli { command },
    };
    #[cfg(debug_assertions)]
    match &cli.command {
        Some(Command::Meeting {
            command: MeetingCommand::List,
        }) => {
            return control::transcript_cli::meetings(
                &control::transcript_cli::MeetingsCommand::List(Default::default()),
            );
        }
        Some(Command::Meeting {
            command: MeetingCommand::Show { id },
        }) => {
            return control::transcript_cli::meetings(
                &control::transcript_cli::MeetingsCommand::Show {
                    id: id.clone(),
                    md: true,
                    json: false,
                    srt: false,
                    vtt: false,
                    from: None,
                    to: None,
                    chapter: None,
                },
            );
        }
        _ => {}
    }
    if let Some(Command::Dev {
        command: DevCommand::CleanupEval(args),
    }) = &cli.command
    {
        return dictation::cleanup::cleanup_eval::run(args);
    }
    // `hex dev` commands that run here: no data folder, log, lock, or
    // settings (call-window asks the running Hex and writes one file).
    match &cli.command {
        Some(Command::Dev {
            command: DevCommand::VoiceFilter { command },
        }) => return command.run(),
        Some(Command::Dev {
            command: DevCommand::CallWindow(arguments),
        }) => return accessibility::probe::cli::run(arguments, Cli::command),
        _ => {}
    }
    // A headless render (`hex app -- --snap …`) or a live scene preview draws
    // fixtures: no data folder, log, lock, or settings, so it never touches the
    // user's Hex. An interactive preview can start workers that resolve keyboard
    // shortcuts, so publish the layout snapshot on the main thread before Rune
    // starts, as the full app does; headless renders keep their own path.
    if let Some(Command::App { rune_args, .. }) = &cli.command
        && !rune_args.is_empty()
    {
        #[cfg(target_os = "macos")]
        if !rune::tooling::Args::parse_from(rune_args.clone()).headless() {
            keyboard::initialize_layout()?;
        }
        rune_ui::render_app(rune_args.clone()).run();
        return Ok(());
    }
    let log_dir = app_paths::init_process_logging(&SHUTDOWN)?;

    let event_path = log_dir.join("live.ndjson");
    let bundled_service = executable_name.as_deref() == Some(std::ffi::OsStr::new("hex-service"));
    let command = cli.command.unwrap_or({
        if bundled_watcher {
            Command::App {
                hidden: false,
                device: None,
                rune_args: Vec::new(),
            }
        } else if bundled_service {
            Command::Service { embedded: false }
        } else {
            Command::Listen { device: None }
        }
    });
    match command {
        Command::App { hidden, device, .. } => open_app(event_path, device, hidden),
        Command::Listen { device } => {
            let _instance = desktop::instance::acquire("listener")?;
            labs::log_launch();
            let settings = app_settings::AppSettings::load()?;
            audio::hex_microphone::host_service();
            let events = desktop::events::EventLog::create(&event_path)?;
            let history = match history::History::open_default(settings.history_retention) {
                Ok(history) => Some(history),
                Err(error) => {
                    tracing::warn!(%error, "dictation history is unavailable");
                    None
                }
            };
            recognition::listen(
                events,
                device.as_deref(),
                &SHUTDOWN,
                None,
                history,
                None,
                std::sync::Arc::new(personal_commands::TransformationClient::default()),
            )
        }
        Command::Service { embedded } => {
            if !embedded {
                app_settings::AppSettings::load()?;
            }
            local_api::run_service(&log_dir, event_path, embedded, &SHUTDOWN)
        }
        Command::Control(_) => unreachable!("handled before startup"),
        Command::Dev { command } => {
            #[cfg(debug_assertions)]
            {
                use control::developer_control::{DeveloperCommand, DeveloperReply};
                let command = match command {
                    DevCommand::Dashboard => {
                        return control::dashboard::run(event_path);
                    }
                    DevCommand::Status => DeveloperCommand::Status,
                    DevCommand::Hud { state } => DeveloperCommand::Hud { state },
                    DevCommand::Show { pane } => DeveloperCommand::ShowPane { pane },
                    #[cfg(all(debug_assertions, hex_capture))]
                    DevCommand::CaptureReplay { wavs } => {
                        labs::log_launch();
                        app_settings::AppSettings::load()?;
                        let bundle = capture_host::replay(&wavs)?;
                        println!("{}", bundle.display());
                        return Ok(());
                    }
                    DevCommand::CleanupEval(_)
                    | DevCommand::VoiceFilter { .. }
                    | DevCommand::CallWindow(_) => {
                        unreachable!("handled before startup")
                    }
                };
                let reply = local_api::call_developer(&command)?;
                if let DeveloperReply::Error { code, message } = &reply {
                    return Err(eyre!("{code}: {message}"));
                }
                println!("{}", serde_json::to_string_pretty(&reply)?);
                Ok(())
            }
            #[cfg(not(debug_assertions))]
            {
                match command {
                    DevCommand::CleanupEval(_)
                    | DevCommand::VoiceFilter { .. }
                    | DevCommand::CallWindow(_) => {
                        unreachable!("handled before startup")
                    }
                }
            }
        }
        #[cfg(debug_assertions)]
        Command::Meeting {
            command: MeetingCommand::Record { title },
        } => {
            app_settings::AppSettings::load()?;
            meeting::record(
                meeting::MeetingStart {
                    title,
                    ..Default::default()
                },
                &SHUTDOWN,
                None,
                None,
            )
            .map(|_| ())
        }
        #[cfg(debug_assertions)]
        Command::Meeting {
            command: MeetingCommand::List,
        } => {
            for meeting in meeting::list()? {
                println!(
                    "{}\t{:?}\t{}ms\t{}",
                    meeting.id,
                    meeting.status,
                    meeting.duration_ms.unwrap_or_default(),
                    meeting.title
                );
            }
            Ok(())
        }
        #[cfg(debug_assertions)]
        Command::Meeting {
            command: MeetingCommand::Show { id },
        } => {
            print!("{}", meeting::show(&id)?);
            Ok(())
        }
        #[cfg(debug_assertions)]
        Command::Meeting {
            command: MeetingCommand::Probe,
        } => meeting::watcher::probe(),
        #[cfg(debug_assertions)]
        Command::Meeting {
            command: MeetingCommand::Transcribe { id },
        } => {
            app_settings::AppSettings::load()?;
            let manifest = meeting::transcribe_meeting(&id)?;
            println!("{}", meeting::display_title(&manifest));
            if let Some(path) = manifest.export_path {
                println!("{}", path.display());
            }
            if let Some(error) = manifest.export_error {
                println!("{error}");
            }
            Ok(())
        }
        #[cfg(debug_assertions)]
        Command::Meeting {
            command:
                MeetingCommand::Summarize {
                    target,
                    excerpt_chars,
                },
        } => {
            let path = PathBuf::from(&target);
            if path.is_file() {
                print!("{}", meeting::summarize_file(&path, excerpt_chars)?);
            } else {
                app_settings::AppSettings::load()?;
                let manifest = meeting::summarize(&target)?;
                println!("{}", meeting::display_title(&manifest));
                if let Some(path) = manifest.export_path {
                    println!("{}", path.display());
                }
                if let Some(error) = manifest.notes_error {
                    println!("{error}");
                }
            }
            Ok(())
        }
        #[cfg(debug_assertions)]
        Command::Meeting {
            command: MeetingCommand::Chapters { path },
        } => {
            print!("{}", meeting::chapters_file(&path)?);
            Ok(())
        }
        #[cfg(debug_assertions)]
        Command::Meeting {
            command:
                MeetingCommand::Echo {
                    directory,
                    microphone_offset_ms,
                    transcribe,
                },
        } => {
            if transcribe {
                app_settings::AppSettings::load()?;
            }
            print!(
                "{}",
                meeting::echo_report(&directory, microphone_offset_ms, transcribe)?
            );
            Ok(())
        }
        Command::BenchmarkTranscription {
            manifest,
            backend,
            model,
            warmups,
            runs,
            bias,
        } => {
            let backend = match backend {
                TranscriptionBenchmarkBackend::Onnx => transcription::benchmark::Backend::Onnx,
                TranscriptionBenchmarkBackend::TranscribeCpp => {
                    transcription::benchmark::Backend::TranscribeCpp {
                        model: match model {
                            Some(model) => model,
                            None => parakeet::default_model_path()?,
                        },
                    }
                }
            };
            transcription::benchmark::run(&manifest, warmups, runs, backend, bias)
        }
    }
}

#[cfg(target_os = "macos")]
fn open_app(event_path: PathBuf, device: Option<String>, hidden: bool) -> Result<()> {
    let _instance = desktop::instance::acquire("listener")?;
    labs::log_launch();
    audio::hex_microphone::host_service();
    macos_rune::run(
        &SHUTDOWN,
        meeting::watcher::ListenerConfig { event_path, device },
        hidden,
    )
}

/// A copy installed as `hex-meetings-mcp` only serves meetings: its
/// arguments are those of `hex mcp`, and it never falls back to listening.
#[cfg(target_os = "macos")]
fn mcp_alias_arguments(mut arguments: Vec<std::ffi::OsString>) -> Vec<std::ffi::OsString> {
    let alias = arguments
        .first()
        .and_then(|program| std::path::Path::new(program).file_stem())
        .is_some_and(|stem| stem == "hex-meetings-mcp");
    if alias && arguments.get(1).is_none_or(|argument| argument != "mcp") {
        arguments.insert(1, "mcp".into());
    }
    arguments
}

#[cfg(target_os = "macos")]
fn is_bundled_app_executable(name: Option<&std::ffi::OsStr>) -> bool {
    name.is_some_and(|name| name == "hex")
}

/// Whether this launch runs the app: `hex app` without `--hidden` or Rune's
/// own (headless) flags, or the bundled executable with no command. A
/// menu-bar-only or login launch counts too, though it opens no window and
/// Rune drops the prewarmed GPU: whether the window opens depends on
/// settings, which may load only after the keyboard layout
/// (`macos_rune::run`).
#[cfg(target_os = "macos")]
fn opens_app(command: Option<&Command>, bundled_watcher: bool) -> bool {
    match command {
        Some(Command::App {
            hidden, rune_args, ..
        }) => !hidden && rune_args.is_empty(),
        None => bundled_watcher,
        Some(_) => false,
    }
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::{Cli, Command, is_bundled_app_executable, mcp_alias_arguments, opens_app};
    use crate::control::cli::ControlCli;
    use clap::Parser;

    #[test]
    fn the_meetings_mcp_alias_always_serves_meetings() {
        let parse = |arguments: &[&str]| {
            Cli::parse_from(mcp_alias_arguments(
                arguments.iter().map(Into::into).collect(),
            ))
            .command
        };
        assert!(matches!(
            parse(&["/Users/alex/.local/bin/hex-meetings-mcp"]),
            Some(Command::Control(ControlCli::Mcp { meetings_dir: None }))
        ));
        assert!(matches!(
            parse(&["hex-meetings-mcp", "--meetings-dir", "/tmp/mirror"]),
            Some(Command::Control(ControlCli::Mcp { meetings_dir: Some(directory) })) if directory.ends_with("mirror")
        ));
        assert!(matches!(
            parse(&["hex-meetings-mcp", "mcp"]),
            Some(Command::Control(ControlCli::Mcp { .. }))
        ));
        assert!(parse(&["hex"]).is_none());
    }

    #[cfg(debug_assertions)]
    #[test]
    fn developer_show_accepts_every_developer_pane_spelling() {
        use super::DevCommand;
        use crate::control::developer_control::DeveloperPane;

        for (pane, expected) in [
            ("hud-lab", DeveloperPane::HudLab),
            ("history", DeveloperPane::History),
        ] {
            let cli = Cli::try_parse_from(["hex", "dev", "show", pane]).unwrap();
            let Some(Command::Dev {
                command: DevCommand::Show { pane },
            }) = cli.command
            else {
                panic!("expected dev show command");
            };
            assert_eq!(pane, expected);
        }
        assert!(Cli::try_parse_from(["hex", "dev", "show", "hudlab"]).is_err());
        assert!(Cli::try_parse_from(["hex", "dev", "hud", "recording"]).is_ok());
    }

    #[test]
    fn the_cli_prints_completion_scripts() {
        use clap::CommandFactory;
        use clap_complete::Shell;

        for shell in [Shell::Bash, Shell::Zsh, Shell::Fish] {
            let mut script = Vec::new();
            clap_complete::generate(shell, &mut Cli::command(), "hex", &mut script);
            let script = String::from_utf8(script).expect("a completion script is UTF-8");
            assert!(
                script.contains("dictation"),
                "{shell:?} script has no dictation"
            );
            assert!(
                script.contains("listen"),
                "{shell:?} script has no macOS-only listen command"
            );
        }
    }

    #[test]
    fn control_commands_parse_beside_the_read_commands() {
        use crate::control::cli::CommandsCommand;
        use crate::control::transcript_cli;
        use clap::CommandFactory;

        Cli::command().debug_assert();
        let parse = |arguments: &[&str]| Cli::try_parse_from(arguments).map(|cli| cli.command);
        #[cfg(hex_capture)]
        {
            assert!(matches!(
                parse(&["hex", "capture", "stop", "--json"]),
                Ok(Some(Command::Control(ControlCli::Annotate { command: crate::control::cli::CaptureCommand::Stop { output } }))) if output.json
            ));
            assert!(matches!(
                parse(&["hex", "capture", "send", "latest", "--to", "ses_1"]),
                Ok(Some(Command::Control(ControlCli::Annotate {
                    command: crate::control::cli::CaptureCommand::Send { capture, to: Some(to), .. }
                }))) if capture == "latest" && to == "ses_1"
            ));
            assert!(matches!(
                parse(&["hex", "capture", "send", "latest", "--always"]),
                Ok(Some(Command::Control(ControlCli::Annotate {
                    command: crate::control::cli::CaptureCommand::Send {
                        to: None,
                        always: true,
                        ..
                    }
                })))
            ));
            assert!(parse(&["hex", "capture", "route", "latest", "--explain"]).is_ok());
        }
        assert!(matches!(
            parse(&["hex", "status", "--json"]),
            Ok(Some(Command::Control(ControlCli::Status { output }))) if output.json
        ));
        assert!(matches!(
            parse(&["hex", "dictation", "toggle"]),
            Ok(Some(Command::Control(ControlCli::Dictation { .. })))
        ));
        assert!(matches!(
            parse(&[
                "hex",
                "settings",
                "set",
                "release_microphone_while_idle",
                "on"
            ]),
            Ok(Some(Command::Control(ControlCli::Settings { .. })))
        ));
        assert!(matches!(
            parse(&["hex", "window", "show", "history"]),
            Ok(Some(Command::Control(ControlCli::Window { .. })))
        ));
        for verb in ["reset", "restart"] {
            assert!(matches!(
                parse(&["hex", "onboarding", verb]),
                Ok(Some(Command::Control(ControlCli::Onboarding { .. })))
            ));
        }
        assert!(matches!(
            parse(&["hex", "history", "clear", "--yes"]),
            Ok(Some(Command::Control(ControlCli::History(
                transcript_cli::HistoryArgs {
                    action: Some(transcript_cli::HistoryAction::Clear { yes: true, .. }),
                    ..
                }
            ))))
        ));
        assert!(matches!(
            parse(&["hex", "history", "--json"]),
            Ok(Some(Command::Control(ControlCli::History(
                transcript_cli::HistoryArgs { action: None, .. }
            ))))
        ));
        assert!(parse(&["hex", "history", "--limit", "5", "clear", "--yes"]).is_err());
        assert!(matches!(
            parse(&["hex", "meetings", "record", "--title", "Design sync"]),
            Ok(Some(Command::Control(ControlCli::Meetings {
                command: transcript_cli::MeetingsCommand::Record { title: Some(_), .. }
            })))
        ));
        assert!(matches!(
            parse(&["hex", "commands", "check"]),
            Ok(Some(Command::Control(ControlCli::Commands {
                command: CommandsCommand::Check
            })))
        ));
        assert!(parse(&["hex", "meetings", "cancel"]).is_err());
        assert!(matches!(
            parse(&[
                "hex",
                "vocabulary",
                "add",
                "cappuccino",
                "--sounds-like",
                "capuchin,cap a chino"
            ]),
            Ok(Some(Command::Control(ControlCli::Vocabulary {
                command: crate::control::cli::VocabularyCommand::Add {
                    sounds_like: Some(_),
                    ..
                }
            })))
        ));
        assert!(matches!(
            parse(&["hex", "vocabulary", "list", "--json"]),
            Ok(Some(Command::Control(ControlCli::Vocabulary {
                command: crate::control::cli::VocabularyCommand::List { output }
            }))) if output.json
        ));
        assert!(parse(&["hex", "vocabulary", "remove"]).is_err());
    }

    #[test]
    fn labs_parse_as_a_read_command() {
        use super::labs::LabsCommand;

        assert!(matches!(
            Cli::try_parse_from(["hex", "labs", "on", "live-text"]).map(|cli| cli.command),
            Ok(Some(Command::Control(ControlCli::Labs {
                command: Some(LabsCommand::On { feature })
            }))) if feature == "live-text"
        ));
        assert!(matches!(
            Cli::try_parse_from(["hex", "labs"]).map(|cli| cli.command),
            Ok(Some(Command::Control(ControlCli::Labs { command: None })))
        ));
        assert!(Cli::try_parse_from(["hex", "labs", "off"]).is_err());
        #[cfg(target_os = "macos")]
        assert!(matches!(
            Cli::try_parse_from(["hex", "labs", "link", "live-text"]).map(|cli| cli.command),
            Ok(Some(Command::Control(ControlCli::Labs {
                command: Some(LabsCommand::Link { feature })
            }))) if feature == "live-text"
        ));
        assert!(matches!(
            Cli::try_parse_from(["hex", "experiments", "enable", "live-text"])
                .map(|cli| cli.command),
            Ok(Some(Command::Control(ControlCli::Experiments { .. })))
        ));
    }

    #[test]
    fn the_packaged_executable_launches_the_app() {
        assert!(is_bundled_app_executable(Some("hex".as_ref())));
        assert!(!is_bundled_app_executable(Some("hex-service".as_ref())));
    }

    #[test]
    fn only_app_launches_prewarm_the_gpu() {
        let opens = |arguments: &[&str]| {
            let arguments = mcp_alias_arguments(arguments.iter().map(Into::into).collect());
            let bundled =
                is_bundled_app_executable(std::path::Path::new(&arguments[0]).file_stem());
            opens_app(Cli::parse_from(arguments).command.as_ref(), bundled)
        };
        assert!(opens(&["hex"]));
        assert!(opens(&["/Applications/Hex.app/Contents/MacOS/hex"]));
        assert!(opens(&["hex", "app"]));
        assert!(opens(&["hex", "app", "--device", "MacBook Pro Microphone"]));
        assert!(!opens(&["hex", "app", "--", "--snap", "/tmp/a.png"]));
        assert!(!opens(&["hex", "app", "--hidden"]));
        assert!(!opens(&["hex-service"]));
        assert!(!opens(&["hex-meetings-mcp"]));
        for command in [
            &["status"][..],
            &["quit"],
            &["mcp"],
            &["history"],
            &["listen"],
            &["meetings", "list"],
            &["settings", "list"],
            &["capture", "status"],
            &["dev", "dashboard"],
        ] {
            let arguments = [&["hex"][..], command].concat();
            assert!(!opens(&arguments), "{command:?}");
        }
    }
}

#[cfg(target_os = "linux")]
fn main() -> Result<()> {
    #[cfg(target_arch = "x86_64")]
    transcription::cpu_floor::require();
    // Opening ALSA's default device loads libpipewire into this process, and
    // its realtime module asks the desktop portal for a realtime budget and
    // then limits this process's realtime CPU time to it; the portal caches
    // that budget once at its own startup and can report zero, which makes
    // the kernel kill Hex. Hex never takes realtime scheduling through the
    // portal or rtkit.
    // SAFETY: Before any other thread exists to read the environment.
    unsafe { std::env::set_var("DISABLE_RTKIT", "1") };
    if let Some(result) = dictation::cleanup::cleanup_eval::try_run() {
        return result;
    }
    linux::input::route::mark_streams();
    linux::run(&SHUTDOWN)
}

#[cfg(target_os = "windows")]
fn main() -> Result<()> {
    // DLL search hardening first: the CPU check's message box loads DLLs.
    let dll_search = windows::restrict_dll_search();
    // Then, before anything prints, join the terminal that ran `hex`.
    windows::attach_parent_console();
    if let Err(error) = dll_search {
        eprintln!("hex: SetDefaultDllDirectories failed: {error}");
    }
    if let Some(result) = dictation::cleanup::cleanup_eval::try_run() {
        return result;
    }
    windows::vulkan::check();
    windows::gpu_fallback::choose();
    #[cfg(target_arch = "x86_64")]
    transcription::cpu_floor::require();
    windows::run(&SHUTDOWN)
}

#[cfg(test)]
mod code_shape_tests;
