//! Only an Annotate writer can publish a ready result. Never adopt old
//! folders from a shared library by name, transcript source or age.

use std::collections::{HashMap, HashSet};
use std::ffi::{OsStr, OsString};
use std::fs;
use std::io::{self, Read, Write};
#[cfg(unix)]
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex};

use scrawl_capture::bundle::{MANIFEST, manifest_name, read_manifest_bounded};
use scrawl_capture::model::ScrawlBundle;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

const READY: &str = ".hex-annotate-v1";
const DAY_MS: u64 = 86_400_000;
const MAX_MANIFEST: u64 = 16 << 20;

#[derive(Clone, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
struct Stamp {
    ready_at: u64,
    generation: [u8; 16],
    #[serde(default, skip_serializing_if = "Option::is_none")]
    binding: Option<[u8; 32]>,
}

/// Relative to the *current* configured roots; includes its path and receipt
/// binding so a settings change, move, or directory copy cannot retarget or
/// promote a row. No path is accepted from a client.
#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(crate) struct Id {
    dir: PathBuf,
    stamp: Stamp,
}

impl Id {
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    pub(crate) fn bundle(&self) -> &Path {
        &self.dir
    }

    /// An identity for the window's fixture scenes. It names no folder, so
    /// it resolves to nothing.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    pub(crate) fn fixture(ready_at: u64) -> Self {
        Self {
            dir: PathBuf::new(),
            stamp: Stamp {
                ready_at,
                generation: [0; 16],
                binding: None,
            },
        }
    }
}

fn compute_binding(
    canonical_dir: &Path,
    meta: &fs::Metadata,
    generation: &[u8; 16],
    ready_at: u64,
    bundle: &ScrawlBundle,
) -> [u8; 32] {
    let mut h = Sha256::new();
    h.update(b"hex-annotate-ready-v1\0");
    let dir_bytes = canonical_dir.as_os_str().as_encoded_bytes();
    h.update((dir_bytes.len() as u64).to_le_bytes());
    h.update(dir_bytes);
    #[cfg(unix)]
    {
        h.update(meta.dev().to_le_bytes());
        h.update(meta.ino().to_le_bytes());
    }
    #[cfg(not(unix))]
    {
        h.update(meta.len().to_le_bytes());
        let modified = meta
            .modified()
            .ok()
            .and_then(|at| at.duration_since(std::time::UNIX_EPOCH).ok())
            .map_or(0, |elapsed| elapsed.as_nanos());
        h.update(modified.to_le_bytes());
    }
    h.update(generation);
    h.update(ready_at.to_le_bytes());
    let id_bytes = bundle.id.as_bytes();
    h.update((id_bytes.len() as u64).to_le_bytes());
    h.update(id_bytes);
    h.update(bundle.created_at_ms.to_le_bytes());
    h.finalize().into()
}

fn legacy_summary_matches(dir: &Path, canonical_dir: &Path) -> bool {
    let summary = dir.join("summary.md");
    let meta = match fs::symlink_metadata(&summary) {
        Ok(meta) => meta,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return true,
        Err(_) => return false,
    };
    if !meta.is_file() {
        return false;
    }
    let Some(bytes) = read_regular(&summary, 1 << 20) else {
        return false;
    };
    let Ok(text) = std::str::from_utf8(&bytes) else {
        return false;
    };
    let Some(first) = text.lines().next() else {
        return true;
    };
    if let Some(inner) = first.strip_prefix('[').and_then(|s| s.strip_suffix(']'))
        && (inner.starts_with("hex-annotate") || inner.starts_with("scrawl"))
        && let Some((_, locator)) = inner.rsplit_once(" · ")
        && locator != "."
    {
        let recorded = Path::new(locator);
        let matches = recorded
            .canonicalize()
            .map(|c| c == canonical_dir)
            .unwrap_or_else(|_| recorded == dir || recorded == canonical_dir);
        return matches;
    }
    true
}

/// A receipt belongs to the bundle (so deletion needs no index cleanup).
/// It binds identity, original package inode/path, and completion time.
/// Never rewrite an existing receipt.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) fn mark_ready(dir: &Path, ready_at: u64) -> io::Result<()> {
    let meta = fs::symlink_metadata(dir)?;
    if !meta.is_dir() {
        return Err(io::Error::other("not a package directory"));
    }
    let canonical = dir.canonicalize()?;
    let bundle =
        read_manifest_bounded(dir, MAX_MANIFEST).map_err(|e| io::Error::other(e.to_string()))?;
    let mut generation = [0; 16];
    getrandom::fill(&mut generation).map_err(|e| io::Error::other(e.to_string()))?;
    let binding = compute_binding(&canonical, &meta, &generation, ready_at, &bundle);
    let stamp = serde_json::to_vec(&Stamp {
        ready_at,
        generation,
        binding: Some(binding),
    })?;
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    options.mode(0o600);
    options.open(dir.join(READY))?.write_all(&stamp)?;
    if let Some(parent) = canonical.parent() {
        CACHE
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .roots
            .remove(parent);
    }
    Ok(())
}

const MAX_CACHED_ROOTS: usize = 16;
const MAX_CACHED_MANIFESTS: usize = 1024;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct FileStamp {
    dev: u64,
    ino: u64,
    len: u64,
    mtime: (i64, i64),
    ctime: (i64, i64),
}

impl FileStamp {
    #[cfg(unix)]
    fn from_meta(meta: &fs::Metadata) -> Self {
        Self {
            dev: meta.dev(),
            ino: meta.ino(),
            len: meta.len(),
            mtime: (meta.mtime(), meta.mtime_nsec()),
            ctime: (meta.ctime(), meta.ctime_nsec()),
        }
    }

    #[cfg(not(unix))]
    fn from_meta(meta: &fs::Metadata) -> Self {
        let stamp = |time: io::Result<std::time::SystemTime>| {
            let elapsed = time
                .ok()
                .and_then(|at| at.duration_since(std::time::UNIX_EPOCH).ok());
            match elapsed {
                Some(elapsed) => (elapsed.as_secs() as i64, i64::from(elapsed.subsec_nanos())),
                None => (0, 0),
            }
        };
        Self {
            dev: 0,
            ino: 0,
            len: meta.len(),
            mtime: stamp(meta.modified()),
            ctime: stamp(meta.created()),
        }
    }
}

#[derive(Clone)]
struct StampedEntry {
    name: OsString,
    is_hex: bool,
    stamp: Stamp,
}

#[derive(Clone)]
struct RootCache {
    root_stamp: FileStamp,
    stamped: Vec<StampedEntry>,
    unstamped: Vec<(OsString, FileStamp)>,
}

#[derive(Default)]
struct SourceCache {
    roots: HashMap<PathBuf, RootCache>,
    stamps: HashMap<PathBuf, (FileStamp, Stamp)>,
    manifests: HashMap<PathBuf, (FileStamp, Arc<ScrawlBundle>)>,
}

static CACHE: LazyLock<Mutex<SourceCache>> = LazyLock::new(|| Mutex::new(SourceCache::default()));

fn read_stamp_cached(dir: &Path) -> Option<Stamp> {
    let path = dir.join(READY);
    let meta = fs::symlink_metadata(&path).ok()?;
    if !meta.is_file() || meta.len() > 512 {
        return None;
    }
    let fstamp = FileStamp::from_meta(&meta);
    if let Some((at, stamp)) = CACHE
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .stamps
        .get(&path)
        && *at == fstamp
    {
        return Some(stamp.clone());
    }
    let stamp: Stamp = serde_json::from_slice(&read_regular(&path, 512)?).ok()?;
    let mut cache = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    if cache.stamps.len() >= MAX_CACHED_MANIFESTS * 2 {
        cache.stamps.clear();
    }
    cache.stamps.insert(path, (fstamp, stamp.clone()));
    Some(stamp)
}

fn read_manifest_cached(dir: &Path) -> Option<ScrawlBundle> {
    let name = manifest_name(dir)?;
    let path = dir.join(name);
    let meta = fs::symlink_metadata(&path).ok()?;
    if !meta.is_file() || meta.len() > MAX_MANIFEST {
        return None;
    }
    let fstamp = FileStamp::from_meta(&meta);
    if let Some((at, bundle)) = CACHE
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .manifests
        .get(&path)
        && *at == fstamp
    {
        return Some((**bundle).clone());
    }
    let bundle = read_manifest_bounded(dir, MAX_MANIFEST).ok()?;
    let mut cache = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    if cache.manifests.len() >= MAX_CACHED_MANIFESTS {
        cache.manifests.clear();
    }
    cache
        .manifests
        .insert(path, (fstamp, Arc::new(bundle.clone())));
    Some(bundle)
}

fn scan_root(raw_root: &Path, canonical_root: &Path) -> Vec<StampedEntry> {
    let Ok(root_meta) = fs::symlink_metadata(canonical_root) else {
        return Vec::new();
    };
    if !root_meta.is_dir() {
        return Vec::new();
    }
    let root_stamp = FileStamp::from_meta(&root_meta);
    let prior = CACHE
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .roots
        .get(canonical_root)
        .cloned();
    if let Some(prev) = &prior
        && prev.root_stamp == root_stamp
        && prev.unstamped.iter().all(|(name, ustamp)| {
            fs::symlink_metadata(canonical_root.join(name))
                .ok()
                .is_some_and(|m| FileStamp::from_meta(&m) == *ustamp)
        })
    {
        return prev.stamped.clone();
    }
    let Ok(entries) = raw_root.read_dir() else {
        return Vec::new();
    };
    let mut stamped = Vec::new();
    let mut unstamped = Vec::new();
    for entry in entries.flatten() {
        let name = entry.file_name();
        let child_canon = canonical_root.join(&name);
        let Ok(dir_meta) = fs::symlink_metadata(&child_canon) else {
            continue;
        };
        if !dir_meta.is_dir() {
            continue;
        }
        let Some(mname) = manifest_name(&child_canon) else {
            unstamped.push((name, FileStamp::from_meta(&dir_meta)));
            continue;
        };
        let is_hex = mname == MANIFEST;
        match read_stamp_cached(&child_canon) {
            Some(stamp) => stamped.push(StampedEntry {
                name,
                is_hex,
                stamp,
            }),
            None => unstamped.push((name, FileStamp::from_meta(&dir_meta))),
        }
    }
    let mut cache = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    if cache.roots.len() >= MAX_CACHED_ROOTS && !cache.roots.contains_key(canonical_root) {
        cache.roots.clear();
    }
    cache.roots.insert(
        canonical_root.to_path_buf(),
        RootCache {
            root_stamp,
            stamped: stamped.clone(),
            unstamped,
        },
    );
    stamped
}

pub(crate) fn read_regular(path: &Path, max: u64) -> Option<Vec<u8>> {
    // Refuse links and devices. O_NONBLOCK also refuses to hang on a FIFO
    // substituted between discovery and open.
    #[cfg(not(unix))]
    if !fs::symlink_metadata(path).is_ok_and(|meta| meta.file_type().is_file()) {
        return None;
    }
    let mut options = fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    let file = options.open(path).ok()?;
    let metadata = file.metadata().ok()?;
    if !metadata.is_file() || metadata.len() > max {
        return None;
    }
    let mut bytes = Vec::new();
    file.take(max + 1).read_to_end(&mut bytes).ok()?;
    (bytes.len() as u64 <= max).then_some(bytes)
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
enum Roots<'a> {
    #[cfg(test)]
    One(&'a Path),
    Many(&'a [PathBuf]),
}

pub(crate) struct Scope<'a> {
    roots: Roots<'a>,
    days: Option<u32>,
}

impl<'a> Scope<'a> {
    #[cfg(test)]
    pub(crate) fn new(root: &'a Path, days: Option<u32>) -> Self {
        Self {
            roots: Roots::One(root),
            days,
        }
    }

    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    pub(crate) fn in_roots(roots: &'a [PathBuf], days: Option<u32>) -> Self {
        Self {
            roots: Roots::Many(roots),
            days,
        }
    }

    fn canonical_roots(&self) -> Vec<(PathBuf, PathBuf)> {
        let mut seen = HashSet::new();
        let mut out = Vec::new();
        let mut visit = |root: &Path| {
            let Ok(canonical) = root.canonicalize() else {
                return;
            };
            if seen.insert(canonical.clone()) {
                out.push((root.to_path_buf(), canonical));
            }
        };
        match self.roots {
            #[cfg(test)]
            Roots::One(root) => visit(root),
            Roots::Many(roots) => {
                for root in roots {
                    visit(root);
                }
            }
        }
        out
    }

    fn within_window(&self, ready_at: u64, now: u64) -> bool {
        !self
            .days
            .is_some_and(|d| now.saturating_sub(ready_at) >= u64::from(d.max(1)) * DAY_MS)
    }

    pub(crate) fn rows(&self, limit: usize, now: u64) -> Vec<(Id, u64, String)> {
        if limit == 0 {
            return Vec::new();
        }
        let roots = self.canonical_roots();
        let allowed: HashSet<PathBuf> = roots.iter().map(|(_, c)| c.clone()).collect();
        let mut candidates = Vec::new();
        for (raw_root, canon_root) in &roots {
            for entry in scan_root(raw_root, canon_root) {
                if self.within_window(entry.stamp.ready_at, now) {
                    candidates.push((
                        entry.is_hex,
                        Id {
                            dir: raw_root.join(entry.name),
                            stamp: entry.stamp,
                        },
                    ));
                }
            }
        }
        candidates.sort_unstable_by(|(a_hex, a), (b_hex, b)| {
            b.stamp
                .ready_at
                .cmp(&a.stamp.ready_at)
                .then_with(|| (!a_hex).cmp(&(!b_hex)))
                .then_with(|| b.cmp(a))
        });
        let mut seen_manifest_ids = HashSet::new();
        candidates
            .into_iter()
            .filter_map(|(_, id)| {
                let (_, manifest) = self.resolve_in_roots(&id, now, &allowed)?;
                if !seen_manifest_ids.insert(manifest.id.clone()) {
                    return None;
                }
                let preview = [
                    Some(manifest.transcript.text.as_str()),
                    manifest.note.as_deref(),
                    manifest.target.app.as_deref(),
                ]
                .into_iter()
                .flatten()
                .map(str::trim)
                .find(|s| !s.is_empty())
                .unwrap_or("Annotate")
                .chars()
                .take(100)
                .collect();
                let ready_at = id.stamp.ready_at;
                Some((id, ready_at, preview))
            })
            .take(limit)
            .collect()
    }

    /// The picture the picker's preview shows for `bundle` in `dir`: its
    /// first keyframe, else its contact sheet. Only a plain relative name
    /// inside the bundle is followed, as `resolve` follows no other.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    pub(crate) fn picture(dir: &Path, bundle: &ScrawlBundle) -> Option<PathBuf> {
        let inside = |name: &str| {
            let path = Path::new(name);
            let plain = !name.is_empty()
                && path
                    .components()
                    .all(|part| matches!(part, Component::Normal(_)));
            let path = dir.join(path);
            (plain && fs::symlink_metadata(&path).is_ok_and(|m| m.is_file())).then_some(path)
        };
        bundle
            .keyframes
            .first()
            .and_then(|frame| inside(&frame.file))
            .or_else(|| inside(&bundle.contact_sheet))
    }

    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    pub(crate) fn resolve(&self, id: &Id, now: u64) -> Option<(PathBuf, ScrawlBundle)> {
        let allowed: HashSet<PathBuf> =
            self.canonical_roots().into_iter().map(|(_, c)| c).collect();
        self.resolve_in_roots(id, now, &allowed)
    }

    fn resolve_in_roots(
        &self,
        id: &Id,
        now: u64,
        allowed_roots: &HashSet<PathBuf>,
    ) -> Option<(PathBuf, ScrawlBundle)> {
        if !self.within_window(id.stamp.ready_at, now) {
            return None;
        }
        manifest_name(&id.dir)?;
        let dir_meta = fs::symlink_metadata(&id.dir).ok()?;
        if !dir_meta.is_dir() {
            return None;
        }
        let canonical = id.dir.canonicalize().ok()?;
        if !canonical
            .parent()
            .is_some_and(|p| allowed_roots.contains(p))
        {
            return None;
        }
        if read_stamp_cached(&id.dir).as_ref() != Some(&id.stamp) {
            return None;
        }
        let bundle = read_manifest_cached(&id.dir)?;
        match &id.stamp.binding {
            Some(expected) => {
                let actual = compute_binding(
                    &canonical,
                    &dir_meta,
                    &id.stamp.generation,
                    id.stamp.ready_at,
                    &bundle,
                );
                if &actual != expected {
                    return None;
                }
            }
            None => {
                // Pre-cutover two-field receipts were issued only for `<id>.scrawl`.
                if manifest_name(&id.dir) != Some("scrawl.json")
                    || id.dir.file_stem() != Some(OsStr::new(&bundle.id))
                    || !legacy_summary_matches(&id.dir, &canonical)
                {
                    return None;
                }
            }
        }
        if !bundle.keyframes.is_empty() {
            // The Annotate writer emits this name; never follow paths supplied
            // by an edited manifest outside the bundle.
            if bundle.contact_sheet_mime().is_none()
                || !fs::symlink_metadata(id.dir.join(&bundle.contact_sheet))
                    .ok()?
                    .is_file()
            {
                return None;
            }
        } else if bundle.transcript.text.trim().is_empty()
            && bundle.note.as_deref().is_none_or(|n| n.trim().is_empty())
            && bundle.marks.is_empty()
        {
            return None;
        }
        Some((id.dir.clone(), bundle))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ready_captures_resolve_legacy_png_and_webp_sheets() {
        let root = std::env::temp_dir().join(scrawl_capture::pipeline::make_bundle_id());
        fs::create_dir_all(&root).unwrap();
        let scope = Scope::new(&root, Some(7));
        for name in ["contact-sheet.png", "contact-sheet.webp"] {
            let dir = root.join(format!("{name}.hexannotation"));
            fs::create_dir_all(&dir).unwrap();
            let mut bundle: ScrawlBundle = serde_json::from_slice(include_bytes!(
                "../../tests/fixtures/annotations/marked-v1.json"
            ))
            .unwrap();
            bundle.contact_sheet = name.into();
            bundle.id = name.into();
            fs::write(dir.join(name), b"image fixture").unwrap();
            scrawl_capture::bundle::publish(&dir, &bundle).unwrap();
            mark_ready(&dir, 5_000).unwrap();
        }
        let rows = scope.rows(2, 6_000);
        assert_eq!(rows.len(), 2);
        for (id, _, _) in rows {
            let (dir, bundle) = scope.resolve(&id, 6_000).unwrap();
            assert_eq!(
                Scope::picture(&dir, &bundle),
                Some(dir.join(&bundle.contact_sheet))
            );
        }
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn rows_sorts_ready_stamps_before_resolving_and_caches_root_scans() {
        let root = std::env::temp_dir().join(format!(
            "hex-paste-source-scale-{}-{}",
            std::process::id(),
            crate::history::now_ms()
        ));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();

        let make_bundle = |id: &str, at: u64, text: &str| -> ScrawlBundle {
            serde_json::from_value(serde_json::json!({
                "version": 1,
                "id": id,
                "createdAtMs": at,
                "durationMs": 1000,
                "target": {
                    "mode": "display",
                    "displayId": 1,
                    "frame": { "x": 0, "y": 0, "width": 40, "height": 30, "scale": 1 }
                },
                "transcript": { "source": "hex", "text": text, "segments": [], "words": [] },
                "strokes": [],
                "marks": [],
                "events": [],
                "keyframes": [],
                "contactSheet": "contact-sheet.png"
            }))
            .unwrap()
        };
        for i in 0..100u64 {
            let dir = root.join(format!("old-{i}.hexannotation"));
            fs::create_dir_all(&dir).unwrap();
            let b = make_bundle(&format!("old-{i}"), 1_000 + i, &format!("old {i}"));
            scrawl_capture::bundle::publish(&dir, &b).unwrap();
            mark_ready(&dir, 1_000 + i).unwrap();
        }
        let newest = root.join("newest.hexannotation");
        fs::create_dir_all(&newest).unwrap();
        let b_newest = make_bundle("newest", 5_000, "latest ready capture");
        scrawl_capture::bundle::publish(&newest, &b_newest).unwrap();
        mark_ready(&newest, 5_000).unwrap();

        let scope = Scope::new(&root, Some(7));
        let first = scope.rows(1, 6_000);
        assert_eq!(first.len(), 1);
        assert_eq!(first[0].2, "latest ready capture");
        // Only the single newest bundle's manifest was parsed into the manifest cache.
        let canon_root = root.canonicalize().unwrap();
        let cached_for_root = CACHE
            .lock()
            .unwrap()
            .manifests
            .keys()
            .filter(|k| k.starts_with(&root) || k.starts_with(&canon_root))
            .count();
        assert_eq!(
            cached_for_root, 1,
            "sorting READY stamps before resolve() must parse only the top `limit` manifests"
        );

        // A second Paste Last call hits the root stamp cache and still returns the newest item.
        let second = scope.rows(1, 6_000);
        assert_eq!(second, first);

        fs::remove_dir_all(root).unwrap();
    }
}
