//! Tesseract backend for the future Linux screenshot picker.
//!
//! The PNG goes in on stdin and plain text comes back on stdout, so neither
//! the image nor the recognized text is written to disk or logged. Tesseract
//! is not bundled: [`available`] says whether one is installed, and
//! [`recognize`] explains what is missing.

use std::ffi::OsStr;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow, bail};

use crate::desktop::background_process;

/// A large screenshot can take a few seconds; past this the process is killed
/// so a wedged Tesseract cannot hold the caller's thread forever.
const TIMEOUT: Duration = Duration::from_secs(20);

/// How often the wait loop checks whether Tesseract has exited.
const POLL: Duration = Duration::from_millis(20);

const PROGRAM: &str = "tesseract";

/// Whether a local Tesseract binary was found.
pub(crate) fn available() -> bool {
    find_binary().is_some()
}

/// Recognizes English text in `png`, keeping its line breaks.
///
/// Blocks until Tesseract finishes, at most [`TIMEOUT`]. A missing Tesseract,
/// a failed run, and a timeout are errors; an image with no text is an empty
/// string.
pub(crate) fn recognize(png: &[u8]) -> Result<String> {
    let binary = find_binary().ok_or_else(|| {
        anyhow!("Tesseract isn't installed, so text in screenshots can't be recognized")
    })?;

    let mut command = background_process::command(binary);
    command.args(["stdin", "stdout"]);
    let outcome = execute(command, png, TIMEOUT)?;

    if outcome.timed_out {
        bail!("Tesseract took too long to recognize the screenshot");
    }
    if !outcome.status.success() {
        bail!(
            "Tesseract couldn't recognize the screenshot ({})",
            outcome.status
        );
    }

    output_text(&outcome.stdout)
}

/// The first Tesseract on `PATH`, then the places Tesseract installers use.
fn find_binary() -> Option<PathBuf> {
    let path = std::env::var_os("PATH");

    find_in(path.as_deref(), &standard_paths())
}

fn find_in(path: Option<&OsStr>, standard: &[PathBuf]) -> Option<PathBuf> {
    path.into_iter()
        .flat_map(|path| std::env::split_paths(path))
        .filter(|folder| folder.is_absolute())
        .map(|folder| folder.join(PROGRAM))
        .chain(standard.iter().cloned())
        .find(|candidate| executable(candidate))
}

fn executable(path: &Path) -> bool {
    let Ok(metadata) = path.metadata() else {
        return false;
    };
    if !metadata.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;

        metadata.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        true
    }
}

fn standard_paths() -> Vec<PathBuf> {
    [
        "/usr/local/bin",
        "/usr/bin",
        "/bin",
        "/snap/bin",
        "/home/linuxbrew/.linuxbrew/bin",
        "/run/current-system/sw/bin",
        "/nix/var/nix/profiles/default/bin",
    ]
    .into_iter()
    .map(|folder| Path::new(folder).join(PROGRAM))
    .collect()
}

struct Outcome {
    status: ExitStatus,
    stdout: Vec<u8>,
    timed_out: bool,
}

fn execute(mut command: Command, png: &[u8], timeout: Duration) -> Result<Outcome> {
    let program = command.get_program().to_string_lossy().into_owned();

    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .with_context(|| format!("couldn't start {program}"))?;

    let (Some(mut stdin), Some(mut stdout)) = (child.stdin.take(), child.stdout.take()) else {
        let _ = child.kill();
        let _ = child.wait();
        bail!("{program} didn't give its input and output pipes");
    };

    thread::scope(|scope| -> Result<Outcome> {
        let writer = scope.spawn(move || {
            // Tesseract may stop early; its exit status says why.
            let _ = stdin.write_all(png);
        });
        let reader = scope.spawn(move || {
            let mut text = Vec::new();

            stdout.read_to_end(&mut text).map(|_| text)
        });

        let ending = wait(&mut child, timeout)?;

        let _ = writer.join();
        let text = reader
            .join()
            .map_err(|_| anyhow!("the OCR output reader stopped unexpectedly"))?
            .with_context(|| format!("couldn't read {program}'s output"))?;

        Ok(Outcome {
            status: ending.status,
            stdout: text,
            timed_out: ending.timed_out,
        })
    })
}

struct Ending {
    status: ExitStatus,
    timed_out: bool,
}

fn wait(child: &mut Child, timeout: Duration) -> std::io::Result<Ending> {
    let deadline = Instant::now() + timeout;

    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                return Ok(Ending {
                    status,
                    timed_out: false,
                });
            }
            Ok(None) => {}
            Err(error) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(error);
            }
        }

        let now = Instant::now();
        if now >= deadline {
            let _ = child.kill();
            let status = child.wait()?;

            return Ok(Ending {
                status,
                timed_out: true,
            });
        }

        thread::sleep(POLL.min(deadline - now));
    }
}

fn output_text(bytes: &[u8]) -> Result<String> {
    let text = std::str::from_utf8(bytes).context("Tesseract returned text that isn't UTF-8")?;

    let text = text.replace("\r\n", "\n").replace('\r', "\n");

    Ok(text.trim().to_owned())
}

#[cfg(test)]
mod tests {
    use std::ffi::OsStr;
    use std::path::Path;
    use std::time::{Duration, Instant};

    use super::*;

    #[test]
    fn a_path_with_no_entries_finds_no_binary() {
        assert!(find_in(Some(OsStr::new("")), &[]).is_none());
    }

    #[test]
    fn blank_ocr_output_is_empty() {
        let text = output_text(b" \r\n\t\x0c\n").unwrap();

        assert!(text.is_empty());
    }

    #[test]
    fn line_breaks_are_kept() {
        let text = output_text(b"one\r\ntwo\nthree\rfour").unwrap();

        assert_eq!(text, "one\ntwo\nthree\nfour");
    }

    #[cfg(unix)]
    #[test]
    fn a_slow_process_is_stopped_at_the_deadline() {
        let mut command = background_process::command("sleep");
        command.arg("30");

        let started = Instant::now();

        let outcome = execute(command, b"", Duration::from_millis(100)).unwrap();

        assert!(outcome.timed_out);
        assert!(started.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn reads_english_text_from_a_screenshot() {
        if !available() {
            return;
        }
        let path =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden/rune-mac-settings-dark.png");

        let png = std::fs::read(&path).unwrap();

        let text = recognize(&png).unwrap();

        let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");

        assert!(
            flat.contains("Search settings") || flat.contains("General"),
            "expected a settings label"
        );
    }
}
