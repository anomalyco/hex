pub(crate) mod app;
pub(crate) mod audio_control;
pub(crate) mod context;
pub(crate) mod dictation;
pub(crate) mod full_screen;
pub(crate) mod gpu_fallback;
pub(crate) mod input;
pub(crate) mod login_item;
pub(crate) mod paste;
pub(crate) mod raw_input;
pub(crate) mod rune;
pub(crate) mod vulkan;

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use clap::{Args, CommandFactory, Parser, Subcommand};
use color_eyre::Result;
use color_eyre::eyre::{WrapErr, bail};
use windows_sys::Win32::System::Console::{
    ATTACH_PARENT_PROCESS, AttachConsole, FreeConsole, GetConsoleMode, GetStdHandle,
    STD_ERROR_HANDLE, STD_HANDLE, STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, SetStdHandle,
};

use crate::audio::{AudioInput, AudioInputEvent};
use crate::desktop::events::{
    DictationPhase, EventLog, TranscriptPhase, VoiceEvent, VoiceState, now_ms,
};
use crate::transcription::local_transcriber::LocalTranscriber;
use crate::transcription::models::{TranscriptionModelId, TranscriptionSelection, validate};

const DEFAULT_MODEL: &str = "parakeet_unified_en";
const DEFAULT_LANGUAGE: &str = "en";

#[derive(Parser)]
#[command(
    name = "hex",
    version = crate::VERSION,
    long_version = option_env!("HEX_LOCAL_LONG_VERSION"),
    about = "Local Hex dictation for Windows",
    long_about = "Local Hex dictation for Windows.\n\n\
        Control commands (status, dictation, settings, model, window, …) drive the one running \
        Hex over its owner-only pipe and never launch it, except `start` and `restart`. Every \
        one takes --json for a versioned reply (docs/cli.md). Exit codes: 0 done or nothing to \
        change, 1 refused or failed, 2 usage, 3 Hex isn't running.",
    after_help = "Run `hex <command> --help` for details, or `hex settings list` for every setting."
)]
struct Cli {
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
enum Command {
    #[command(flatten)]
    Control(crate::control::cli::ControlCli),
    /// Open the native Windows application.
    App {
        /// Start the resident listener without showing the Settings window.
        #[arg(long)]
        hidden: bool,
        /// Arguments for a headless render, such as `--snap out.png --scene modes`.
        #[arg(last = true)]
        rune_args: Vec<String>,
    },
    /// Listen globally: hold the configured shortcut to dictate and release to paste.
    Listen {
        /// Select an input device by a case-insensitive name fragment.
        #[arg(long)]
        device: Option<String>,
        #[command(flatten)]
        selection: SelectionArgs,
    },
    /// Record one microphone capture and transcribe it locally.
    Record {
        /// Select an input device by a case-insensitive name fragment.
        #[arg(long)]
        device: Option<String>,
        /// Copy a successful transcript to the clipboard.
        #[arg(long)]
        copy: bool,
        #[command(flatten)]
        selection: SelectionArgs,
    },
    /// Run the headless local API service.
    #[command(hide = true)]
    Service {
        /// Run as a direct child whose stdin is owned by the host application.
        #[arg(long)]
        embedded: bool,
    },
    /// List microphone devices visible through WASAPI.
    Devices,
    /// Compare live-stream and full-clip transcription of a WAV file.
    #[command(hide = true)]
    StreamBench {
        wav: PathBuf,
        /// Feed audio this many times faster than real time.
        #[arg(long, default_value_t = 1.0)]
        speed: f64,
        #[command(flatten)]
        selection: SelectionArgs,
    },
}

#[derive(Args, Clone)]
struct SelectionArgs {
    /// Model id, for example parakeet_v3 or whisper_large_v3_turbo.
    #[arg(long, default_value = DEFAULT_MODEL)]
    model: String,
    /// BCP-47 language code supported by the model, for example en or pl.
    #[arg(long, default_value = DEFAULT_LANGUAGE)]
    language: String,
}

impl SelectionArgs {
    fn resolve(&self) -> Result<TranscriptionSelection> {
        let selection = TranscriptionSelection {
            model: self
                .model
                .parse::<TranscriptionModelId>()
                .wrap_err_with(|| format!("invalid model id: {}", self.model))?,
            language: self.language.clone(),
        };
        validate(&selection)?;
        Ok(selection)
    }
}

/// Loads DLLs only from System32 and Hex's own folder, never the current
/// folder or PATH. Another app's incompatible `dxcompiler.dll` on PATH
/// crashed Hex at its first shader compile (#587), and a DLL planted on PATH
/// must not load into Hex. Hex's own imports loaded before this, except the
/// delay-loaded vulkan-1.dll (`vulkan`); Windows, the GPU drivers, and COM
/// load theirs by full path.
pub(crate) fn restrict_dll_search() -> std::io::Result<()> {
    use windows_sys::Win32::System::LibraryLoader::{
        LOAD_LIBRARY_SEARCH_APPLICATION_DIR, LOAD_LIBRARY_SEARCH_SYSTEM32, SetDefaultDllDirectories,
    };
    // SAFETY: changes this process's DLL search order; no pointers.
    if unsafe {
        SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_SYSTEM32 | LOAD_LIBRARY_SEARCH_APPLICATION_DIR)
    } == 0
    {
        return Err(std::io::Error::last_os_error());
    }
    Ok(())
}

pub fn run(shutdown: &'static AtomicBool) -> Result<()> {
    color_eyre::install()?;
    // Parse first so `--version` and `--help` exit without creating app data.
    let command = Cli::parse().command.unwrap_or(Command::App {
        hidden: false,
        rune_args: Vec::new(),
    });
    // Control and read commands talk to the running Hex or read files: no
    // log, lock, or Hex of their own.
    if let Command::Control(command) = command {
        crate::control::cli::finish(crate::control::cli::run(command, Cli::command));
    }
    // A headless render (`--snap`) draws fixtures without starting the
    // runtime or touching the data folder, and prints to the terminal that
    // ran it.
    if let Command::App { rune_args, .. } = &command
        && !rune_args.is_empty()
    {
        crate::rune_ui::render_app(rune_args.clone()).run();
        return Ok(());
    }
    let log_dir = crate::app_paths::init_process_logging(shutdown)?;
    // 2.3.1's updater installed this build into its own folder.
    if matches!(command, Command::App { .. }) && crate::updater::legacy::take_over() {
        return Ok(());
    }

    let event_path = log_dir.join("live.ndjson");
    match command {
        Command::App { hidden, .. } => {
            detach_from_console();
            leave_install_working_directory();
            crate::windows::rune::open(event_path, shutdown, hidden)
        }
        Command::Listen { device, selection } => {
            shutdown.store(false, Ordering::Relaxed);
            let _instance = crate::desktop::instance::acquire("windows-listener")?;
            crate::labs::log_launch();
            let settings = crate::app_settings::AppSettings::load()?;
            let history = crate::history::History::open_default(settings.history_retention)?;
            let config = crate::windows::dictation::WindowsDictationConfig {
                device,
                history: Some(history),
                fallback_to_default_device: false,
                ..crate::windows::dictation::WindowsDictationConfig::from_settings(&settings)
            };
            let _personal_commands = crate::personal_commands::host_needed(
                crate::personal_commands::custom_transformations_selected(
                    &settings.dictation_processing,
                ),
            )
            .then(|| {
                crate::personal_commands::PersonalCommands::start(config.transformations.clone())
            })
            .flatten();
            // Settings a foreground listener loaded stay as they are, and
            // only its shortcut drives it.
            crate::windows::dictation::run(
                &event_path,
                &selection.resolve()?,
                config,
                std::sync::mpsc::channel().1,
                shutdown,
            )
        }
        Command::Record {
            device,
            copy,
            selection,
        } => capture(
            &event_path,
            device.as_deref(),
            copy,
            &selection.resolve()?,
            shutdown,
        ),
        Command::Service { embedded } => {
            shutdown.store(false, Ordering::Relaxed);
            if !embedded {
                crate::app_settings::AppSettings::load()?;
            }
            crate::local_api::run_service(&log_dir, event_path, embedded, shutdown)
        }
        Command::Devices => {
            for device in crate::audio::input_device_names()? {
                println!("{device}");
            }
            Ok(())
        }
        Command::StreamBench {
            wav,
            speed,
            selection,
        } => stream_bench(&wav, speed, &selection.resolve()?),
        Command::Control(_) => unreachable!("handled before logging"),
    }
}

/// hex.exe is a GUI program, so Windows gives it no console of its own and
/// an Explorer, Start menu, or login launch shows no terminal window. Run
/// from a terminal, usually through `hex.com` (crates/console), which waits
/// for it, it joins its parent's console, so Ctrl+C reaches it, and points
/// any standard handle it wasn't given there, so commands, `--help`, and
/// startup errors print. Handles it was given (hex.com's, a pipe, a file,
/// NUL) stay.
pub(crate) fn attach_parent_console() {
    use windows_sys::Win32::Foundation::{GENERIC_READ, GENERIC_WRITE, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::Storage::FileSystem::{
        CreateFileW, FILE_SHARE_READ, FILE_SHARE_WRITE, FILE_TYPE_UNKNOWN, GetFileType,
        OPEN_EXISTING,
    };
    let missing = |id: STD_HANDLE| {
        // SAFETY: reads this process's standard handle and its type.
        let handle = unsafe { GetStdHandle(id) };
        handle.is_null()
            || handle == INVALID_HANDLE_VALUE
            || unsafe { GetFileType(handle) } == FILE_TYPE_UNKNOWN
    };
    let missing: Vec<_> = [STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, STD_ERROR_HANDLE]
        .into_iter()
        .filter(|&id| missing(id))
        .collect();
    // Clear any inherited CTRL_C_IGNORE from a parent spawned with
    // CREATE_NEW_PROCESS_GROUP so Ctrl+C reaches foreground CLI commands.
    // SAFETY: restores the default console Ctrl+C handler for this process.
    unsafe {
        windows_sys::Win32::System::Console::SetConsoleCtrlHandler(None, 0);
    }
    // SAFETY: no pointers; fails when the parent has no console.
    if unsafe { AttachConsole(ATTACH_PARENT_PROCESS) } == 0 {
        return;
    }
    for id in missing {
        let device = if id == STD_INPUT_HANDLE {
            "CONIN$"
        } else {
            "CONOUT$"
        };
        let name: Vec<u16> = device.encode_utf16().chain([0]).collect();
        // SAFETY: `name` is a NUL-terminated UTF-16 string that outlives the call.
        let handle = unsafe {
            CreateFileW(
                name.as_ptr(),
                GENERIC_READ | GENERIC_WRITE,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                std::ptr::null(),
                OPEN_EXISTING,
                0,
                std::ptr::null_mut(),
            )
        };
        if handle != INVALID_HANDLE_VALUE {
            // SAFETY: hands the console handle to this process's standard slot.
            unsafe { SetStdHandle(id, handle) };
        }
    }
}

fn detach_from_console() {
    // The native app leaves the terminal it joined (`attach_parent_console`)
    // once startup errors have had their chance to print there: it outlives
    // that terminal, whose shell has already moved on.
    // FreeConsole leaves the standard handles holding closed console handle
    // values that Windows soon reuses for unrelated objects, so a later print
    // panics (a read-only file) or writes into whatever file took the value.
    // Null handles make std discard the output; redirected handles are kept.
    unsafe {
        let console_handles: Vec<_> = [STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, STD_ERROR_HANDLE]
            .into_iter()
            .map(|id| (id, GetStdHandle(id)))
            .filter(|&(_, handle)| {
                let mut mode = 0;
                GetConsoleMode(handle, &mut mode) != 0
            })
            .collect();
        // Clear std handle slots before freeing the console; condrv closes the
        // console handles during FreeConsole(), so calling CloseHandle after
        // FreeConsole() risks STATUS_INVALID_HANDLE or closing a reused handle.
        for &(id, _) in &console_handles {
            SetStdHandle(id, std::ptr::null_mut());
        }
        FreeConsole();
    }
}

/// Moves the long-lived GUI process's working directory out of its install
/// folder (`versions\<version>`) so self-updates can prune old version
/// directories without hitting `ERROR_SHARING_VIOLATION`.
fn leave_install_working_directory() {
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    let Some(exe_dir) = exe.parent() else {
        return;
    };
    let Ok(cwd) = std::env::current_dir() else {
        return;
    };
    if cwd.starts_with(exe_dir)
        && let Some(target) = crate::app_paths::data_dir()
    {
        let _ = std::fs::create_dir_all(&target);
        let _ = std::env::set_current_dir(target);
    }
}

/// Feeds the clip to a live stream as capture would, holding back the last
/// 200 ms as the release tail, then measures each path's release latency.
fn stream_bench(wav: &Path, speed: f64, selection: &TranscriptionSelection) -> Result<()> {
    let samples = crate::transcription::local_transcriber::read_wav_for_parakeet(wav)?;
    let audio_ms = samples.len() / 16;
    let mut transcriber = LocalTranscriber::load(selection)?;
    // A warm app has already run inputs of this size; exclude first-run setup.
    transcriber.transcribe(&samples)?;
    let started = Instant::now();
    let offline = transcriber.transcribe(&samples)?;
    let offline_ms = started.elapsed().as_millis();

    let engine = crate::transcription::engine::TranscriptionEngine::start(transcriber)?;
    let mut stream = engine
        .begin_ignoring_head(0)
        .ok_or_else(|| color_eyre::eyre::eyre!("this model cannot stream on this device"))?;
    let held = samples.len().saturating_sub(3_200);
    let feeding = Instant::now();
    for (index, block) in samples[..held].chunks(2_560).enumerate() {
        let due = Duration::from_secs_f64(index as f64 * 0.16 / speed.max(0.01));
        std::thread::sleep(due.saturating_sub(feeding.elapsed()));
        stream.feed(block);
    }
    // The release tail arrives 200 ms after the key goes up.
    std::thread::sleep(Duration::from_secs_f64(0.2 / speed.max(0.01)));
    let streamed = engine
        .finish(Some(stream), None, samples)?
        .wait()
        .map_err(|error| color_eyre::eyre::eyre!(error))?;

    let differences = word_differences(&offline, &streamed.text);
    println!("audio_ms\t{audio_ms}");
    println!("offline_ms\t{offline_ms}");
    println!(
        "release_ms\t{} ({})",
        streamed.finish_ms,
        streamed.source.label()
    );
    println!(
        "word_differences\t{differences} of {}",
        offline.split_whitespace().count()
    );
    println!("offline\t{}", offline.trim());
    println!("stream\t{}", streamed.text);
    Ok(())
}

/// Word-level edit distance, ignoring case and punctuation.
fn word_differences(left: &str, right: &str) -> usize {
    let words = |text: &str| {
        text.split_whitespace()
            .map(|word| {
                word.chars()
                    .filter(|character| character.is_alphanumeric())
                    .flat_map(char::to_lowercase)
                    .collect::<String>()
            })
            .filter(|word| !word.is_empty())
            .collect::<Vec<_>>()
    };
    let (left, right) = (words(left), words(right));
    let mut previous = (0..=right.len()).collect::<Vec<_>>();
    for (index, left_word) in left.iter().enumerate() {
        let mut current = vec![index + 1];
        for (offset, right_word) in right.iter().enumerate() {
            let substitution = previous[offset] + usize::from(left_word != right_word);
            current.push(
                substitution
                    .min(previous[offset + 1] + 1)
                    .min(current[offset] + 1),
            );
        }
        previous = current;
    }
    previous[right.len()]
}

fn capture(
    event_path: &Path,
    device: Option<&str>,
    copy: bool,
    selection: &TranscriptionSelection,
    shutdown: &AtomicBool,
) -> Result<()> {
    shutdown.store(false, Ordering::Relaxed);
    let _instance = crate::desktop::instance::acquire("windows-capture")?;
    let mut transcriber = LocalTranscriber::load(selection)?;
    let input = match device {
        Some(name) => AudioInput::open_matching(name)?,
        None => AudioInput::open_system_default()?,
    };
    let sample_rate = input.sample_rate;
    let device_name = input.device_name.clone();
    let events = EventLog::create(event_path)?;

    wait_for_enter(&format!(
        "Ready on {device_name}. Press Enter to start recording."
    ))?;
    if shutdown.load(Ordering::Relaxed) {
        return Ok(());
    }

    events.emit(&VoiceEvent::SessionStarted {
        timestamp_ms: now_ms(),
    })?;
    emit_state(&events, VoiceState::Dictating, &device_name)?;
    events.dictation(DictationPhase::Started, "")?;

    let stopped = Arc::new(AtomicBool::new(false));
    let reader_stopped = stopped.clone();
    std::thread::Builder::new()
        .name("windows-capture-console".into())
        .spawn(move || {
            let mut line = String::new();
            let _ = std::io::stdin().read_line(&mut line);
            reader_stopped.store(true, Ordering::Release);
        })?;
    println!("Recording. Press Enter to stop; Ctrl-C cancels.");

    let mut samples = Vec::new();
    while !stopped.load(Ordering::Acquire) && !shutdown.load(Ordering::Relaxed) {
        match input.recv_timeout(Duration::from_millis(50)) {
            AudioInputEvent::Chunk { samples: chunk, .. } => samples.extend(chunk),
            AudioInputEvent::Timeout => {}
            AudioInputEvent::StreamFailed(error) => {
                let error = format!("microphone stream stopped: {error}");
                fail_capture(&events, &device_name, &error)?;
                bail!(error);
            }
            AudioInputEvent::StreamReconfigured => {
                let error = "microphone reconfigured".to_owned();
                fail_capture(&events, &device_name, &error)?;
                bail!(error);
            }
        }
    }
    drop(input);

    if shutdown.load(Ordering::Relaxed) {
        events.dictation(DictationPhase::Cancelled, "")?;
        emit_state(&events, VoiceState::Stopping, &device_name)?;
        println!("Capture canceled.");
        return Ok(());
    }

    let audio_ms = samples.len() as u64 * 1_000 / u64::from(sample_rate);
    if audio_ms < crate::dictation::MINIMUM_HOLD_DURATION.as_millis() as u64 {
        events.dictation(DictationPhase::Discarded, "")?;
        emit_state(&events, VoiceState::Stopping, &device_name)?;
        println!(
            "Capture shorter than {} ms; discarded.",
            crate::dictation::MINIMUM_HOLD_DURATION.as_millis()
        );
        return Ok(());
    }

    emit_state(&events, VoiceState::Transcribing, &device_name)?;
    events.dictation(DictationPhase::Transcribing, "")?;
    let started = Instant::now();
    let samples = crate::dictation::resample_for_parakeet(&samples, sample_rate);
    let text = match transcriber.transcribe_clip(samples) {
        Ok(text) => text.trim().to_string(),
        Err(error) => {
            fail_capture(&events, &device_name, &format!("{error:#}"))?;
            return Err(error);
        }
    };
    if text.is_empty() {
        fail_capture(&events, &device_name, "transcription was empty")?;
        bail!("transcription was empty");
    }
    let latency_ms = started.elapsed().as_millis().min(u128::from(u32::MAX)) as u32;
    events.emit(&VoiceEvent::Transcript {
        timestamp_ms: now_ms(),
        phase: TranscriptPhase::Completed,
        latency_ms,
        text: text.clone(),
    })?;

    if copy {
        let copy_result = arboard::Clipboard::new()
            .wrap_err("could not open the Windows clipboard")
            .and_then(|mut clipboard| {
                clipboard
                    .set_text(text.clone())
                    .wrap_err("could not copy the transcript")
            });
        if let Err(error) = copy_result {
            fail_capture(&events, &device_name, &format!("{error:#}"))?;
            return Err(error);
        }
    }
    emit_state(&events, VoiceState::Stopping, &device_name)?;
    events.flush()?;
    tracing::info!(
        audio_ms,
        latency_ms,
        copied = copy,
        "completed Windows capture"
    );
    println!("{text}");
    if copy {
        eprintln!("Copied to clipboard.");
    }
    Ok(())
}

fn wait_for_enter(message: &str) -> Result<()> {
    print!("{message}");
    std::io::stdout().flush()?;
    let mut line = String::new();
    std::io::stdin().read_line(&mut line)?;
    Ok(())
}

fn emit_state(events: &EventLog, state: VoiceState, device: &str) -> Result<()> {
    events.emit(&VoiceEvent::State {
        timestamp_ms: now_ms(),
        state,
        device: device.into(),
    })?;
    Ok(())
}

fn fail_capture(events: &EventLog, device: &str, error: &str) -> Result<()> {
    events.dictation(DictationPhase::Failed(error.into()), "")?;
    emit_state(events, VoiceState::Stopping, device)
}

#[cfg(test)]
mod tests {
    use super::*;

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
                script.contains("stream-bench"),
                "{shell:?} script has no Windows-only stream-bench command"
            );
        }
    }

    #[test]
    fn polish_selection_uses_the_multilingual_parakeet_model() {
        let selection = SelectionArgs {
            model: "parakeet_v3".into(),
            language: "pl".into(),
        }
        .resolve()
        .unwrap();

        assert_eq!(selection.model, TranscriptionModelId::ParakeetV3);
        assert_eq!(selection.language, "pl");
    }

    #[test]
    fn word_differences_ignore_case_and_punctuation() {
        assert_eq!(word_differences("Hello, world.", "hello world"), 0);
        assert_eq!(word_differences("a b c", "a x c d"), 2);
        assert_eq!(word_differences("", "one two"), 2);
    }

    #[test]
    fn incompatible_model_and_language_are_rejected() {
        let result = SelectionArgs {
            model: DEFAULT_MODEL.into(),
            language: "pl".into(),
        }
        .resolve();

        assert!(result.is_err());
    }
}
