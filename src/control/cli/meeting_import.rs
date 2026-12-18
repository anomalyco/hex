//! `hex meetings import <file>` (Labs › Import audio from the command line):
//! resolves the file and its start time here, where the relative path and
//! the person's clock make sense, then hands both to the running Hex.

use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use super::{Output, print, send};
use crate::control::{ControlCommand, ControlReply};

pub(super) fn import(
    file: &Path,
    title: Option<String>,
    started_at: Option<&str>,
    output: Output,
) -> u8 {
    match command(file, title, started_at, crate::desktop::events::now_ms()) {
        Ok(command) => send(command, output),
        Err(reply) => print(reply, output),
    }
}

/// The control command for `file`: its absolute path, and the start time
/// `--started-at` gives or, without it, the file's creation time.
fn command(
    file: &Path,
    title: Option<String>,
    started_at: Option<&str>,
    now_ms: u64,
) -> Result<ControlCommand, ControlReply> {
    let (path, metadata) = absolute(file)?;
    let started_at_ms = match started_at {
        Some(text) => Some(
            crate::meeting::query::parse_time(text, now_ms, false)
                .map_err(|error| ControlReply::error("invalid-value", format!("{error:#}")))?,
        ),
        // A file from a device whose clock runs fast must not read as a
        // start time in the future: only a typed time can be refused.
        None => created_ms(&metadata).map(|created| created.min(now_ms)),
    };
    Ok(ControlCommand::MeetingImport {
        path,
        title,
        started_at_ms,
    })
}

/// The file's full path, so the running Hex reads the same file whatever
/// folder this command ran in, with what it points to. Symlinks are left as
/// they are, so their name still titles the meeting and their extension
/// still names the format.
fn absolute(file: &Path) -> Result<(PathBuf, std::fs::Metadata), ControlReply> {
    let not_found = |error: std::io::Error| {
        ControlReply::error(
            "not-found",
            format!("couldn't read {}: {error}", file.display()),
        )
    };
    let metadata = std::fs::metadata(file).map_err(not_found)?;
    let path = std::path::absolute(file).map_err(not_found)?;
    Ok((path, metadata))
}

/// When the file was created (or, where the filesystem keeps no creation
/// time, last changed), so a recording made elsewhere lands where it was
/// made in the meetings list. `None` lets Hex use the moment of import.
fn created_ms(metadata: &std::fs::Metadata) -> Option<u64> {
    let time = metadata.created().or_else(|_| metadata.modified()).ok()?;
    u64::try_from(time.duration_since(UNIX_EPOCH).ok()?.as_millis()).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "hex-cli-meeting-import-{tag}-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn the_file_is_sent_by_its_full_path_with_the_files_time() {
        let dir = scratch("defaults");
        let file = dir.join("standup.m4a");
        std::fs::write(&file, b"audio").unwrap();
        let now = crate::desktop::events::now_ms();
        let ControlCommand::MeetingImport {
            path,
            title,
            started_at_ms,
        } = command(&file, None, None, now).unwrap()
        else {
            panic!("import must send meeting-import");
        };
        assert!(path.is_absolute());
        assert_eq!(path, std::path::absolute(&file).unwrap());
        assert_eq!(title, None);
        let started = started_at_ms.expect("the file's own time");
        assert!(
            started <= now + 1_000 && now - started < 60_000,
            "{started}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn a_symlink_keeps_its_own_name_and_extension() {
        let dir = scratch("symlink");
        let blob = dir.join("0d9c2f7e");
        std::fs::write(&blob, b"audio").unwrap();
        let link = dir.join("standup.m4a");
        std::os::unix::fs::symlink(&blob, &link).unwrap();
        let ControlCommand::MeetingImport { path, .. } = command(&link, None, None, 0).unwrap()
        else {
            panic!("import must send meeting-import");
        };
        assert_eq!(path, std::path::absolute(&link).unwrap());
        assert_eq!(path.file_name().unwrap(), "standup.m4a");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_file_time_ahead_of_this_clock_is_capped_at_now() {
        let dir = scratch("fast-clock");
        let file = dir.join("memo.m4a");
        std::fs::write(&file, b"audio").unwrap();
        // This clock reads well before the file was written.
        let now = 1_000_000;
        let ControlCommand::MeetingImport { started_at_ms, .. } =
            command(&file, None, None, now).unwrap()
        else {
            panic!("import must send meeting-import");
        };
        assert_eq!(started_at_ms, Some(now));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn started_at_and_title_are_passed_on() {
        let dir = scratch("options");
        let file = dir.join("standup.m4a");
        std::fs::write(&file, b"audio").unwrap();
        let now = 1_790_000_000_000;
        let ControlCommand::MeetingImport {
            title,
            started_at_ms,
            ..
        } = command(
            &file,
            Some("Weekly standup".into()),
            Some("1789990000000"),
            now,
        )
        .unwrap()
        else {
            panic!("import must send meeting-import");
        };
        assert_eq!(title.as_deref(), Some("Weekly standup"));
        assert_eq!(started_at_ms, Some(1_789_990_000_000));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_missing_file_or_unreadable_time_is_refused_here() {
        let dir = scratch("refused");
        let code = |reply: ControlReply| match reply {
            ControlReply::Error { code, .. } => code,
            _ => panic!("expected a refusal"),
        };
        let missing = command(&dir.join("missing.m4a"), None, None, 0).unwrap_err();
        assert_eq!(code(missing), "not-found");
        let file = dir.join("standup.m4a");
        std::fs::write(&file, b"audio").unwrap();
        let bad_time = command(&file, None, Some("next tuesday-ish"), 0).unwrap_err();
        assert_eq!(code(bad_time), "invalid-value");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
