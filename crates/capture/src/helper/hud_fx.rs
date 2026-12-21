//! macOS bridge to the Swift `hud-fx` compositor command.
//!
//! The compositor is video-only: audio is always laid into the delivered movie by the existing
//! mux. Scratch data lives in an owner-only directory beside the output, the timeline file and
//! partial movie stay private inside it, and the finished movie is published with a no-replace
//! hard link so an error or race never replaces an existing file. Error text is static and never
//! echoes timeline payloads or paths.

use std::ffi::OsStr;
use std::fs;
use std::io::Write;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Result, anyhow, ensure};

use super::{os, path, paths_alias, run_program_with_stop};
use crate::hud_fx::{Timeline, Visibility};

const HUD_FX_TIMEOUT: Duration = Duration::from_secs(1800);

/// Composites `clean` with `timeline` layers selected by `visibility` into a video-only MP4.
pub fn bake(
    clean: &Path,
    camera: Option<&Path>,
    timeline: &Timeline,
    visibility: Visibility,
    output: &Path,
) -> Result<()> {
    timeline.validate()?;
    ensure!(clean.is_file(), "the clean movie is not a file");
    if let Some(camera) = camera {
        ensure!(camera.is_file(), "the camera movie is not a file");
    }
    ensure!(
        fs::symlink_metadata(output).is_err(),
        "the composited output already exists"
    );
    ensure!(
        !paths_alias(output, clean),
        "the composited output cannot replace the clean movie"
    );
    if let Some(camera) = camera {
        ensure!(
            !paths_alias(output, camera),
            "the composited output cannot replace the camera movie"
        );
    }
    ensure!(
        output.file_name().is_some(),
        "the composited output has no file name"
    );
    let parent = output
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    ensure!(
        parent.is_dir(),
        "the composited output folder is not available"
    );

    let (scratch, _guard) = private_scratch(parent)?;
    let timeline_path = scratch.join("timeline.json");
    write_private_timeline(&timeline_path, timeline)?;
    let partial = scratch.join("movie.mp4");

    let helper = path()?;
    let bits = visibility.bits().to_string();
    let mut args: Vec<&OsStr> = vec![os("hud-fx"), os("--clean"), clean.as_os_str()];
    if let Some(camera) = camera {
        args.extend([os("--camera"), camera.as_os_str()]);
    }
    args.extend([
        os("--timeline"),
        timeline_path.as_os_str(),
        os("--visibility"),
        os(&bits),
        os("--output"),
        partial.as_os_str(),
    ]);
    let _: serde_json::Value = run_program_with_stop(&helper, &args, HUD_FX_TIMEOUT, None)?;

    let written = fs::symlink_metadata(&partial)
        .map_err(|_| anyhow!("the composited movie was not written"))?;
    ensure!(written.is_file(), "the composited movie was not a file");
    fs::set_permissions(&partial, fs::Permissions::from_mode(0o600))
        .map_err(|_| anyhow!("could not protect the composited movie"))?;
    fs::hard_link(&partial, output)
        .map_err(|_| anyhow!("could not publish the composited movie"))?;
    Ok(())
}

fn private_scratch(parent: &Path) -> Result<(PathBuf, ScratchDir)> {
    for _ in 0..64 {
        let directory = parent.join(format!(".hud-fx-{}", crate::pipeline::make_bundle_id()));
        let mut builder = fs::DirBuilder::new();
        builder.mode(0o700);
        match builder.create(&directory) {
            Ok(()) => {
                fs::set_permissions(&directory, fs::Permissions::from_mode(0o700))
                    .map_err(|_| anyhow!("could not protect compositor scratch"))?;
                return Ok((directory.clone(), ScratchDir(directory)));
            }
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(_) => return Err(anyhow!("could not create compositor scratch")),
        }
    }
    Err(anyhow!("could not create compositor scratch"))
}

fn write_private_timeline(path: &Path, timeline: &Timeline) -> Result<()> {
    let bytes =
        serde_json::to_vec(timeline).map_err(|_| anyhow!("could not serialize hud_fx timeline"))?;
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true).mode(0o600);
    let mut file = options
        .open(path)
        .map_err(|_| anyhow!("could not write hud_fx timeline"))?;
    file.write_all(&bytes)
        .map_err(|_| anyhow!("could not write hud_fx timeline"))?;
    fs::set_permissions(path, fs::Permissions::from_mode(0o600))
        .map_err(|_| anyhow!("could not protect hud_fx timeline"))?;
    Ok(())
}

struct ScratchDir(PathBuf);

impl Drop for ScratchDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
