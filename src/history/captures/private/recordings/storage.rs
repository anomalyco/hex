use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::{self, Read, Write};
use std::path::Path;

use super::super::ArchiveLimits;
use super::{
    ENTRY_MANIFEST, FOLDER, MAX_CAPTURE_ID_BYTES, MAX_FILES, MAX_INDEX_BYTES, PRESERVED,
    RecordingEntry, RecordingIdentity, RecordingSourceDraft, RecordingSourceKind, StoredFile,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum EntryDisk {
    Missing,
    Complete,
    Partial,
    Changed,
}

pub(super) fn entry_dir_id(path: &Path) -> Option<u64> {
    let id: u64 = path.file_name()?.to_str()?.parse().ok()?;
    (id > 0).then_some(id)
}

pub(super) fn read_entry_manifest(dir: &Path, id: u64) -> Option<RecordingEntry> {
    let path = dir.join(ENTRY_MANIFEST);
    let meta = fs::symlink_metadata(&path).ok()?;
    if !meta.file_type().is_file() || meta.len() > MAX_INDEX_BYTES {
        return None;
    }
    let bytes = fs::read(&path).ok()?;
    let entry: RecordingEntry = serde_json::from_slice(&bytes).ok()?;
    (entry.id == id && valid_entry(&entry)).then_some(entry)
}

pub(super) fn inspect_entry_dir(dir: &Path, files: &[StoredFile]) -> io::Result<EntryDisk> {
    let children = match fs::read_dir(dir) {
        Ok(children) => children,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(EntryDisk::Missing),
        Err(error) => return Err(error),
    };
    let expected: HashMap<&str, &StoredFile> = files
        .iter()
        .map(|file| (file.name.as_str(), file))
        .collect();
    let mut seen = HashSet::new();
    let mut changed = false;
    for child in children {
        let child = child?;
        let path = child.path();
        let name = child.file_name();
        let name = name.to_str();
        let meta = match fs::symlink_metadata(&path) {
            Ok(meta) => meta,
            Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
            Err(error) => return Err(error),
        };
        if name == Some(ENTRY_MANIFEST) {
            changed |= !meta.file_type().is_file();
            continue;
        }
        let Some(stored) = name.and_then(|name| expected.get(name)) else {
            changed = true;
            continue;
        };
        if !meta.file_type().is_file()
            || RecordingIdentity::from_meta(&meta) != stored.identity
            || meta.len() != stored.bytes
        {
            changed = true;
            continue;
        }
        seen.insert(stored.name.as_str());
    }
    if changed {
        return Ok(EntryDisk::Changed);
    }
    if files.iter().all(|file| seen.contains(file.name.as_str())) {
        Ok(EntryDisk::Complete)
    } else {
        Ok(EntryDisk::Partial)
    }
}

pub(super) fn remove_entry_dir(folder: &Path, id: u64, dir: &Path, files: &[StoredFile]) {
    match inspect_entry_dir(dir, files) {
        Ok(EntryDisk::Missing) => {}
        Ok(EntryDisk::Complete | EntryDisk::Partial) => {
            if let Err(error) = fs::remove_dir_all(dir)
                && error.kind() != io::ErrorKind::NotFound
            {
                tracing::warn!(%error, "could not remove private recording sources");
            }
        }
        Ok(EntryDisk::Changed) => quarantine_or_warn(folder, id, dir),
        Err(error) => {
            tracing::warn!(%error, "could not inspect private recording sources");
            quarantine_or_warn(folder, id, dir);
        }
    }
}

fn quarantine_or_warn(folder: &Path, id: u64, dir: &Path) {
    if let Err(error) = quarantine_entry(folder, id, dir) {
        tracing::warn!(%error, "could not quarantine changed private recording sources");
    }
}

pub(super) fn quarantine_entry(folder: &Path, id: u64, dir: &Path) -> io::Result<()> {
    let preserved = folder.join(FOLDER).join(PRESERVED);
    super::super::super::create_owner_folder(&preserved)?;
    for attempt in 0u32..100 {
        let candidate = preserved.join(if attempt == 0 {
            id.to_string()
        } else {
            format!("{id}-{attempt}")
        });
        if exists_no_follow(&candidate) {
            continue;
        }
        match fs::rename(dir, &candidate) {
            Ok(()) => return Ok(()),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        }
    }
    Err(io::Error::new(
        io::ErrorKind::AlreadyExists,
        "too many preserved private recording-source entries",
    ))
}

pub(super) fn exists_no_follow(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok()
}

pub(super) fn preflight_draft(draft: &RecordingSourceDraft, max_bytes: u64) -> io::Result<()> {
    let too_large = || {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "private recording sources exceed the history byte budget",
        )
    };
    let mut total = 0u64;
    for input in &draft.files {
        let meta = fs::symlink_metadata(&input.path)?;
        if !meta.file_type().is_file() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "recording source is not a regular file",
            ));
        }
        total = total.checked_add(meta.len()).ok_or_else(too_large)?;
        if total > max_bytes {
            return Err(too_large());
        }
    }
    Ok(())
}

pub(super) fn entry_bytes(entry: &RecordingEntry) -> u64 {
    entry
        .files
        .iter()
        .fold(0u64, |total, file| total.saturating_add(file.bytes))
}

pub(super) fn trim_to_limits(
    entries: &mut Vec<RecordingEntry>,
    limits: ArchiveLimits,
    protected: Option<u64>,
) -> Vec<RecordingEntry> {
    let mut removed = Vec::new();
    while entries.len() > limits.max_entries {
        let Some(position) = entries.iter().position(|entry| Some(entry.id) != protected) else {
            break;
        };
        removed.push(entries.remove(position));
    }
    let mut bytes = entries.iter().fold(0u64, |total, entry| {
        total.saturating_add(entry_bytes(entry))
    });
    while bytes > limits.max_bytes {
        let Some(position) = entries.iter().position(|entry| Some(entry.id) != protected) else {
            break;
        };
        let gone = entries.remove(position);
        bytes = bytes.saturating_sub(entry_bytes(&gone));
        removed.push(gone);
    }
    removed
}

pub(super) fn stage_entry(
    staging: &Path,
    id: u64,
    draft: &RecordingSourceDraft,
    max_bytes: u64,
) -> io::Result<RecordingEntry> {
    preflight_draft(draft, max_bytes)?;
    super::super::super::create_owner_folder(staging)?;
    let mut remaining = max_bytes;
    let mut stored = Vec::with_capacity(draft.files.len());
    for (index, input) in draft.files.iter().enumerate() {
        let name = stored_name(index, input.kind, &input.path);
        let path = staging.join(&name);
        let copied = copy_owner_file(&input.path, &path, remaining)?;
        let written = fs::symlink_metadata(&path)?;
        if written.len() != copied {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "recording source changed while copying",
            ));
        }
        remaining = remaining.saturating_sub(copied);
        stored.push(StoredFile {
            name,
            kind: input.kind,
            offset_ms: input.offset_ms,
            bytes: copied,
            identity: RecordingIdentity::from_meta(&written),
        });
    }
    let entry = RecordingEntry {
        id,
        capture_id: draft.capture_id.clone(),
        history_key: draft.history_key.clone(),
        at_ms: draft.at_ms,
        movie: draft.movie,
        files: stored,
    };
    let manifest = serde_json::to_vec(&entry).map_err(io::Error::other)?;
    write_new_owner_file(&staging.join(ENTRY_MANIFEST), &manifest)?;
    Ok(entry)
}

fn stored_name(index: usize, kind: RecordingSourceKind, source: &Path) -> String {
    let extension = source
        .extension()
        .and_then(|extension| extension.to_str())
        .filter(|extension| {
            !extension.is_empty()
                && extension.len() <= 8
                && extension.bytes().all(|byte| byte.is_ascii_alphanumeric())
        })
        .map(str::to_ascii_lowercase)
        .unwrap_or_else(|| kind.default_extension().to_owned());
    format!("{}-{index}.{extension}", kind.stem())
}

fn copy_owner_file(source: &Path, destination: &Path, max_bytes: u64) -> io::Result<u64> {
    let meta = fs::symlink_metadata(source)?;
    if !meta.file_type().is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "recording source is not a regular file",
        ));
    }
    let input = fs::File::open(source)?;
    let mut limited = input.take(max_bytes.saturating_add(1));
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut output = options.open(destination)?;
    super::super::super::super::restrict_to_owner(&output)?;
    let copied = io::copy(&mut limited, &mut output)?;
    if copied > max_bytes {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "private recording sources exceed the history byte budget",
        ));
    }
    output.sync_all()?;
    Ok(copied)
}

pub(super) fn write_new_owner_file(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(path)?;
    super::super::super::super::restrict_to_owner(&file)?;
    file.write_all(bytes)?;
    file.sync_all()
}

fn validate_file_layout(
    files: impl IntoIterator<Item = (RecordingSourceKind, i64)>,
) -> Result<(), &'static str> {
    let mut visuals = HashSet::new();
    for (kind, offset_ms) in files {
        if !kind.valid_offset(offset_ms) {
            return Err("private recording sources have an invalid visual offset");
        }
        if kind.is_singleton() && !visuals.insert(kind) {
            return Err("private recording sources allow one clean, camera, and effects file");
        }
    }
    Ok(())
}

pub(super) fn validate_draft(draft: &RecordingSourceDraft) -> io::Result<()> {
    let invalid = |message: &'static str| Err(io::Error::new(io::ErrorKind::InvalidInput, message));
    if draft.capture_id.trim().is_empty() || draft.capture_id.len() > MAX_CAPTURE_ID_BYTES {
        return invalid("private recording sources need a stable capture id");
    }
    if draft.history_key.trim().is_empty() || draft.history_key.len() > MAX_CAPTURE_ID_BYTES {
        return invalid("private recording sources need a durable history link");
    }
    if draft.files.is_empty() || draft.files.len() > MAX_FILES {
        return invalid("private recording sources have an invalid file count");
    }
    validate_file_layout(draft.files.iter().map(|file| (file.kind, file.offset_ms)))
        .map_err(|message| io::Error::new(io::ErrorKind::InvalidInput, message))
}

pub(super) fn valid_entry(entry: &RecordingEntry) -> bool {
    if entry.id == 0
        || entry.capture_id.trim().is_empty()
        || entry.capture_id.len() > MAX_CAPTURE_ID_BYTES
        || entry.history_key.trim().is_empty()
        || entry.history_key.len() > MAX_CAPTURE_ID_BYTES
        || entry.files.is_empty()
        || entry.files.len() > MAX_FILES
        || validate_file_layout(entry.files.iter().map(|file| (file.kind, file.offset_ms))).is_err()
    {
        return false;
    }
    let mut names = HashSet::new();
    entry.files.iter().all(|file| {
        names.insert(file.name.as_str())
            && !file.name.is_empty()
            && file.name != "."
            && file.name != ".."
            && file.name != ENTRY_MANIFEST
            && !file.name.contains(['/', '\\', '\0'])
            && file.bytes == file.identity.len
    })
}
