//! Snapshot first; serialize, fsync and sweep without the history mutex.
use super::*;
use std::io::Write;
use std::sync::Mutex;

pub(super) struct Snapshot {
    path: PathBuf,
    recordings: PathBuf,
    entries: std::sync::Arc<Vec<HistoryEntry>>,
    next_id: u64,
    revision: u64,
    #[cfg(test)]
    hook: Option<std::sync::Arc<dyn Fn() + Send + Sync>>,
}

impl Snapshot {
    fn new(store: &HistoryStore) -> Self {
        Self {
            path: store.path.clone(),
            recordings: store.recordings.clone(),
            entries: std::sync::Arc::clone(&store.entries),
            next_id: store.next_id,
            revision: store.revision,
            #[cfg(test)]
            hook: store.deferred.persist_hook.clone(),
        }
    }

    fn write(&self) -> io::Result<Option<(SystemTime, u64)>> {
        let json = serde_json::to_vec(&SavedHistory {
            version: VERSION,
            next_id: self.next_id,
            entries: &self.entries,
        })
        .map_err(io::Error::other)?;
        #[cfg(test)]
        if let Some(hook) = &self.hook {
            hook();
        }
        if let Some(parent) = self.path.parent() {
            fs::create_dir_all(parent)?;
        }
        let temporary = self.path.with_extension("json.tmp");
        let written = (|| -> io::Result<()> {
            let mut file = fs::File::create(&temporary)?;
            restrict_to_owner(&file)?;
            file.write_all(&json)?;
            file.sync_all()
        })();
        if let Err(error) =
            written.and_then(|()| crate::durable::rename_atomic(&temporary, &self.path))
        {
            let _ = fs::remove_file(&temporary);
            return Err(error);
        }
        let state = file_state(&self.path);
        let kept: std::collections::HashSet<u64> = self
            .entries
            .iter()
            .filter(|entry| entry.has_recording())
            .map(|entry| entry.id)
            .collect();
        recordings::sweep(&self.recordings, self.next_id, |id| kept.contains(&id));
        Ok(state)
    }

    fn commit(&self, store: &mut HistoryStore, state: Option<(SystemTime, u64)>) {
        store.file_state = state;
        store.disk_entries = self.entries.clone();
        // A record/delete/clear during fsync remains dirty for the next pass.
        if store.revision == self.revision {
            store.unsaved = false;
            store.prune_pending = false;
            store.prune_error_reported = false;
        }
    }
}

impl HistoryStore {
    #[cfg(test)]
    pub fn save_unsaved(&mut self) -> io::Result<()> {
        if self.unsaved {
            self.write_entries()?;
        }
        Ok(())
    }

    pub(super) fn persist(&mut self) -> io::Result<()> {
        self.touch();
        if self.defer_saves {
            self.unsaved = true;
            self.cancel_recordings();
            return Ok(());
        }
        self.write_entries()
    }

    fn write_entries(&mut self) -> io::Result<()> {
        let snapshot = Snapshot::new(self);
        let state = snapshot.write()?;
        snapshot.commit(self, state);
        Ok(())
    }
}

/// Caller owns the I/O lane through every pass, including audio and usage.
/// Never acquire that lane while holding the store mutex.
pub(super) fn save(store: &Mutex<HistoryStore>) -> io::Result<()> {
    loop {
        refresh_inner(store, true);
        super::deferred::drain(store);
        let snapshot = {
            let store = store.lock().unwrap_or_else(|e| e.into_inner());
            if !store.unsaved && !store.prune_pending && !store.deferred.pending() {
                return Ok(());
            }
            // An audio record arriving during drain must be written before
            // the JSON snapshot advertises its recording.
            if store.deferred.pending() {
                continue;
            }
            Snapshot::new(&store)
        };
        let state = snapshot.write()?;
        let mut store = store.lock().unwrap_or_else(|e| e.into_inner());
        snapshot.commit(&mut store, state);
    }
}

/// External modification detection runs outside the store lock. An in-flight
/// local edit wins over a stale disk read, just as an unsaved record did before.
pub(super) fn refresh(store: &Mutex<HistoryStore>) {
    refresh_inner(store, false);
}

fn refresh_inner(store: &Mutex<HistoryStore>, merge_local: bool) {
    let (path, revision, previous, next_id) = {
        let store = store.lock().unwrap_or_else(|e| e.into_inner());
        if !merge_local && (store.unsaved || store.prune_pending) {
            return;
        }
        (
            store.path.clone(),
            store.revision,
            store.file_state,
            store.next_id,
        )
    };
    let current = file_state(&path);
    if current == previous {
        return;
    }
    let loaded = match fs::read(&path) {
        Ok(bytes) => serde_json::from_slice::<LoadedHistory>(&bytes)
            .ok()
            .filter(|loaded| loaded.version == VERSION),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Some(LoadedHistory {
            version: VERSION,
            next_id,
            entries: Vec::new(),
        }),
        Err(_) => None,
    };
    let Some(mut loaded) = loaded else {
        tracing::warn!("could not reread the changed history");
        return;
    };
    loaded.entries.sort_by_key(|entry| entry.id);
    let mut store = store.lock().unwrap_or_else(|e| e.into_inner());
    if !merge_local && (store.unsaved || store.prune_pending || store.revision != revision) {
        return;
    }
    store.next_id = store.next_id.max(loaded.next_id).max(
        loaded
            .entries
            .iter()
            .map(|entry| entry.id.saturating_add(1))
            .max()
            .unwrap_or(1),
    );
    let shared = std::sync::Arc::new(loaded.entries);
    if store.unsaved || store.prune_pending {
        let entries = merge_entries(&store.disk_entries, &store.entries, &shared);
        if entries != *store.entries {
            store.entries = std::sync::Arc::new(entries);
            store.cancel_recordings();
            store.touch();
        }
    } else {
        store.entries = std::sync::Arc::clone(&shared);
        store.touch();
    }
    store.disk_entries = shared;
    store.file_state = current;
}

/// Rebase only local changes onto the external snapshot. In particular a
/// freshly queued dictation must not resurrect an externally deleted entry.
/// Conflicting edits keep the local edit, as the previous read-then-write did.
fn merge_entries(
    base: &[HistoryEntry],
    local: &[HistoryEntry],
    external: &[HistoryEntry],
) -> Vec<HistoryEntry> {
    use std::collections::BTreeMap;
    let base: BTreeMap<_, _> = base.iter().map(|entry| (entry.id, entry)).collect();
    let local: BTreeMap<_, _> = local.iter().map(|entry| (entry.id, entry)).collect();
    let mut merged: BTreeMap<_, _> = external.iter().map(|entry| (entry.id, entry)).collect();
    for (id, before) in &base {
        if !local.contains_key(id) {
            merged.remove(id);
        } else if local.get(id) != Some(before) {
            merged.insert(*id, local[id]);
        }
    }
    for (id, entry) in local {
        if !base.contains_key(&id) {
            merged.insert(id, entry);
        }
    }
    merged.into_values().cloned().collect()
}
