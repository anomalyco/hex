//! `hex start` and `hex restart`'s relaunch on every OS: the only commands
//! that open Hex. Everything else in the CLI talks to a Hex already running.

#[cfg(not(target_os = "macos"))]
use super::running;
use super::{ControlReply, Output, print};

/// Only an absent discovery permits a launch. An incompatible or unreadable
/// discovery is a refusal, including while waiting after a successful spawn.
fn observed_start(
    found: color_eyre::Result<crate::local_api::Discovered>,
    launched: bool,
) -> Option<ControlReply> {
    use crate::local_api::Discovered;
    match found {
        Ok(Discovered::Absent) => None,
        Ok(Discovered::Live(_)) if launched => Some(ControlReply::done("Started Hex")),
        Ok(Discovered::Live(_)) => Some(ControlReply::unchanged("Hex is already running")),
        Err(error) => Some(ControlReply::error("failed", error.to_string())),
    }
}

/// How long `hex start` keeps watching for a Hex to answer after a launch
/// that can't become one has exited.
#[cfg(not(target_os = "macos"))]
const START_GRACE: std::time::Duration = std::time::Duration::from_secs(2);

/// What `hex start` says when Hex runs but hasn't answered yet.
#[cfg(not(target_os = "macos"))]
const STILL_STARTING: &str = "Started Hex; it isn't answering yet (it may be loading its model)";

/// `hex start` on macOS: `open`s the Hex.app this `hex` belongs to, then
/// waits until it answers.
#[cfg(target_os = "macos")]
pub(super) fn start(output: Output) -> u8 {
    use std::time::{Duration, Instant};

    if let Some(reply) = observed_start(crate::local_api::discover(), false) {
        return print(reply, output);
    }
    let arguments = open_arguments(
        installed_bundle().as_deref(),
        crate::app_paths::is_macos_test_build(),
        std::env::vars_os(),
    );
    match std::process::Command::new("/usr/bin/open")
        .args(arguments)
        .status()
    {
        Ok(status) if status.success() => {}
        Ok(_) | Err(_) => {
            return print(
                ControlReply::error("failed", "couldn't open Hex.app; is it installed?"),
                output,
            );
        }
    }
    let started = Instant::now();
    while started.elapsed() < Duration::from_secs(20) {
        if let Some(reply) = observed_start(crate::local_api::discover(), true) {
            return print(reply, output);
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    print(
        ControlReply::done("Opened Hex; it isn't answering yet (setup may be waiting)"),
        output,
    )
}

/// `hex start` on Linux and Windows: a detached `hex app --hidden`, which
/// forwards to the running Hex, starts its systemd unit, or becomes Hex,
/// then waits until it answers.
#[cfg(not(target_os = "macos"))]
pub(super) fn start(output: Output) -> u8 {
    print(start_reply(), output)
}

/// After a restart's quit on Linux and Windows: waits for the old Hex to
/// go, then starts the new one. A Linux unit restarts by itself.
#[cfg(not(target_os = "macos"))]
pub(super) fn reopen_after_restart(old: Option<crate::local_api::ExitWatch>) -> ControlReply {
    use std::time::{Duration, Instant};

    #[cfg(target_os = "linux")]
    if crate::linux::service::supervised() {
        return ControlReply::done("Restarting Hex");
    }
    // The watch was taken while the old Hex still ran, before it got the
    // quit, so it can only be about that process. The local API was the wrong
    // signal: on Windows its discovery file goes first, then the tray, and
    // the instance event last, at process exit; on Linux the service lock is
    // released before that file. A successor launched into any of it exited
    // at once because another Hex still held what it needed.
    let gone = match old {
        Some(process) => process.wait(Duration::from_secs(30)),
        None => {
            let started = Instant::now();
            while running() && started.elapsed() <= Duration::from_secs(30) {
                std::thread::sleep(Duration::from_millis(200));
            }
            !running()
        }
    };
    if !gone {
        return ControlReply::error(
            "failed",
            "Hex is still finishing its work; run `hex start` once it quits",
        );
    }
    start_reply()
}

#[cfg(not(target_os = "macos"))]
fn start_reply() -> ControlReply {
    use std::time::{Duration, Instant};

    if let Some(reply) = observed_start(crate::local_api::discover(), false) {
        return reply;
    }
    #[cfg(target_os = "linux")]
    if crate::linux::service::instance_answers() {
        return super::older_hex();
    }
    let executable = match std::env::current_exe() {
        Ok(executable) => executable,
        Err(error) => return ControlReply::error("failed", format!("couldn't find hex: {error}")),
    };
    let mut command = std::process::Command::new(executable);
    command
        .args(["app", "--hidden"])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    #[cfg(target_os = "linux")]
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    // A Windows `hex app` from a 2.3.1 install's layout starts the managed
    // copy and exits instead of becoming Hex, so its exit is a start in
    // progress. Asked before the spawn, because that is the launch it
    // describes.
    #[cfg(target_os = "windows")]
    let legacy_handoff = crate::updater::legacy::will_take_over();
    #[cfg(not(target_os = "windows"))]
    let legacy_handoff = false;
    #[cfg(target_os = "windows")]
    keep_standard_handles_from_hex();
    #[cfg(target_os = "windows")]
    let spawned = spawn_outside_job(&mut command);
    #[cfg(not(target_os = "windows"))]
    let spawned = command.spawn();
    let mut child = match spawned {
        Ok(child) => child,
        Err(error) => {
            return ControlReply::error("failed", format!("couldn't start Hex: {error}"));
        }
    };
    let started = Instant::now();
    let mut exited = None;
    let mut give_up_at = started + Duration::from_secs(20);
    // A `hex app` that exits is not proof that Hex failed: on Linux it
    // forwards to the systemd unit and exits once the forward is accepted,
    // and on Windows a 2.3.1 install starts the managed copy and exits. So
    // keep watching for a Hex to answer after the exit; only a launch that
    // can't become one gives up, and it gets a short grace first so the
    // successor of a Hex still finishing its drain is seen if it does arrive.
    loop {
        if let Some(reply) = observed_start(crate::local_api::discover(), true) {
            return reply;
        }
        if exited.is_none()
            && let Ok(Some(status)) = child.try_wait()
        {
            exited = Some(status);
            if !forwards_to_hex(status, legacy_handoff) {
                // Keep watching for the short grace, but never past the
                // ordinary wait.
                give_up_at = (Instant::now() + START_GRACE).min(started + Duration::from_secs(20));
            }
        }
        if Instant::now() >= give_up_at {
            break;
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    match exited {
        // The Hex such a launch starts may only be starting; answer as the
        // ordinary wait does rather than calling the handoff a failure.
        Some(status) if forwards_to_hex(status, legacy_handoff) => {
            ControlReply::done(STILL_STARTING)
        }
        // A successful launch that yielded found another Hex holding the
        // instance; a failed one never became Hex at all.
        Some(status) if status.success() => ControlReply::error(
            "failed",
            "Hex started and exited right away; another Hex is probably still shutting \
             down, so run `hex start` again",
        ),
        Some(status) => ControlReply::error(
            "failed",
            format!(
                "Hex exited right away ({status}); see process.log, then run `hex start` again"
            ),
        ),
        None => ControlReply::done(STILL_STARTING),
    }
}

/// Windows hands a child every inheritable handle its parent holds, not only
/// the standard ones it was given. This `hex`'s standard handles are
/// inheritable when a shell started `hex.exe` with a pipe, or are the
/// inheritable copies `hex.com` gives it (`hex.com` keeps its own originals
/// from crossing over). Left so, the resident Hex would hold the caller's
/// pipe open for as long as it runs, and a shell, `| head`, or `timeout`
/// reading it would wait for Hex to quit. Hex gets NUL for all three, so
/// none of them is needed past this process.
#[cfg(target_os = "windows")]
fn keep_standard_handles_from_hex() {
    use windows_sys::Win32::Foundation::{
        HANDLE_FLAG_INHERIT, INVALID_HANDLE_VALUE, SetHandleInformation,
    };
    use windows_sys::Win32::System::Console::{
        GetStdHandle, STD_ERROR_HANDLE, STD_INPUT_HANDLE, STD_OUTPUT_HANDLE,
    };
    for id in [STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, STD_ERROR_HANDLE] {
        // SAFETY: reads this process's standard handle and clears only its
        // inherit flag; the handle stays open and usable here.
        unsafe {
            let handle = GetStdHandle(id);
            if !handle.is_null() && handle != INVALID_HANDLE_VALUE {
                SetHandleInformation(handle, HANDLE_FLAG_INHERIT, 0);
            }
        }
    }
}

/// Spawns Hex outside the caller's job, so a terminal or `timeout` that ends
/// its job when it closes doesn't take the resident Hex with it. A job that
/// forbids breaking away refuses the spawn; Hex then starts inside it.
#[cfg(target_os = "windows")]
fn spawn_outside_job(command: &mut std::process::Command) -> std::io::Result<std::process::Child> {
    use std::os::windows::process::CommandExt;
    // DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP: no console, and Ctrl-C
    // in this terminal doesn't reach it.
    const DETACHED: u32 = 0x0000_0008 | 0x0000_0200;
    const CREATE_BREAKAWAY_FROM_JOB: u32 = 0x0100_0000;
    // What CreateProcess fails with in a job that forbids breaking away.
    const ERROR_ACCESS_DENIED: i32 = 5;
    command.creation_flags(DETACHED | CREATE_BREAKAWAY_FROM_JOB);
    match command.spawn() {
        Err(error) if error.raw_os_error() == Some(ERROR_ACCESS_DENIED) => {
            command.creation_flags(DETACHED);
            command.spawn()
        }
        spawned => spawned,
    }
}

/// Whether a `hex app` that exited successfully can still become the Hex the
/// caller waited for: on Linux it forwards to the systemd unit (a 2.3.1
/// install replaces that process instead, so it never returns), and on
/// Windows a 2.3.1 install starts the managed copy in the background and
/// exits.
#[cfg(not(target_os = "macos"))]
fn forwards_to_hex(status: std::process::ExitStatus, legacy_handoff: bool) -> bool {
    status.success() && (cfg!(target_os = "linux") || legacy_handoff)
}

/// `open` arguments for `hex start`: the caller's `HEX_*` environment, then
/// the Hex.app this `hex` belongs to, or the installed app by bundle id.
#[cfg(target_os = "macos")]
fn open_arguments(
    bundle: Option<&std::path::Path>,
    test_build: bool,
    vars: impl IntoIterator<Item = (std::ffi::OsString, std::ffi::OsString)>,
) -> Vec<std::ffi::OsString> {
    let mut arguments = crate::desktop::onboarding::open_env_arguments(vars);
    match bundle {
        Some(bundle) => arguments.push(bundle.into()),
        None => arguments.extend([
            "-b".into(),
            if test_build {
                "anomaly.hex.test"
            } else {
                "anomaly.hex"
            }
            .into(),
        ]),
    }
    arguments
}

/// The Hex.app this `hex` belongs to, when it runs from (or links into) one.
#[cfg(target_os = "macos")]
fn installed_bundle() -> Option<std::path::PathBuf> {
    let executable = std::fs::canonicalize(std::env::current_exe().ok()?).ok()?;
    executable
        .ancestors()
        .nth(3)
        .filter(|path| path.extension().is_some_and(|extension| extension == "app"))
        .map(ToOwned::to_owned)
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::open_arguments;

    #[test]
    fn start_forwards_the_callers_hex_environment() {
        let vars = || {
            [
                ("HOME", "/Users/alex"),
                ("HEX_RETAIN_DICTATION_AUDIO", "1"),
                ("HEX_ENABLE_LLM", "1"),
            ]
            .map(|(key, value)| (key.into(), value.into()))
        };
        let strings = |arguments: Vec<std::ffi::OsString>| {
            arguments
                .into_iter()
                .map(|argument| argument.into_string().unwrap())
                .collect::<Vec<_>>()
        };
        let env = [
            "--env",
            "HEX_ENABLE_LLM=1",
            "--env",
            "HEX_RETAIN_DICTATION_AUDIO=1",
        ];
        let bundle = std::path::Path::new("/Applications/Hex.app");
        assert_eq!(
            strings(open_arguments(Some(bundle), false, vars())),
            [&env[..], &["/Applications/Hex.app"]].concat()
        );
        assert_eq!(
            strings(open_arguments(None, false, vars())),
            [&env[..], &["-b", "anomaly.hex"]].concat()
        );
        assert_eq!(
            strings(open_arguments(None, true, [])),
            ["-b", "anomaly.hex.test"]
        );
    }
}

#[cfg(test)]
mod discovery_tests {
    use super::*;
    use crate::local_api::Discovered;

    #[test]
    fn start_only_launches_for_absent_discovery() {
        assert!(observed_start(Ok(Discovered::Absent), false).is_none());
        for reason in [
            "the running Hex speaks another local API version; update Hex or quit it",
            "the running Hex's local API token is malformed; restart Hex",
            "couldn't read discovery file",
        ] {
            for launched in [false, true] {
                let reply = observed_start(Err(color_eyre::eyre::eyre!(reason)), launched);
                assert_eq!(reply, Some(ControlReply::error("failed", reason)));
            }
        }
    }
}
