//! Library discovery and cache ownership; disk reads never hold the cache lock.
use super::*;

impl Library {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self {
            root: root.into(),
            cache: Mutex::default(),
        }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Every readable meeting, newest first.
    pub fn scan(&self) -> Result<Scan> {
        let mut meetings = Vec::new();
        let mut skipped = Vec::new();
        let entries = match fs::read_dir(&self.root) {
            Ok(entries) => entries,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Ok(Scan { meetings, skipped });
            }
            Err(error) => {
                return Err(eyre!(
                    "could not read the meetings folder {}: {error}",
                    self.root.display()
                ));
            }
        };
        let mut seen = HashSet::new();
        for entry in entries.flatten() {
            let directory = entry.path();
            let Some(id) = entry.file_name().to_str().map(str::to_owned) else {
                continue;
            };
            if id.starts_with('.') || !directory.is_dir() {
                continue;
            }
            seen.insert(id.clone());
            let fingerprint = fingerprint(&directory);
            let cached = self
                .cache
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .get(&id)
                .cloned();
            if let Some((cached, meeting)) = cached
                && cached == fingerprint
            {
                meetings.push(meeting.clone());
                continue;
            }
            match load(&directory, &id, fingerprint.in_progress) {
                Ok(meeting) => {
                    let meeting = Arc::new(meeting);
                    self.cache
                        .lock()
                        .unwrap_or_else(|error| error.into_inner())
                        .insert(id, (fingerprint, meeting.clone()));
                    meetings.push(meeting);
                }
                Err(error) => {
                    self.cache
                        .lock()
                        .unwrap_or_else(|error| error.into_inner())
                        .remove(&id);
                    skipped.push(Skipped {
                        id,
                        reason: error.to_string(),
                    });
                }
            }
        }
        self.cache
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .retain(|id, _| seen.contains(id));
        // A meeting past its retention is gone even before expiry moves it.
        let retention = crate::app_settings::meeting_retention();
        let now_ms = crate::desktop::events::now_ms();
        let can_recover = crate::meeting::recovery::can_recover();
        meetings.retain(|meeting| {
            let directory = self.root.join(&meeting.id);
            crate::meeting::retention::readable(
                &meeting.manifest,
                meeting.status,
                directory.join(crate::meeting::FINAL_PENDING_FILE).exists()
                    || (can_recover
                        && crate::meeting::recovery::wants_recovery(&directory, &meeting.manifest)),
                retention,
                now_ms,
            )
        });
        meetings.sort_by_key(|meeting| std::cmp::Reverse(meeting.start_ms()));
        skipped.sort_by(|left, right| left.id.cmp(&right.id));
        Ok(Scan { meetings, skipped })
    }

    /// A meeting by exact id, or by a unique prefix of at least six characters.
    pub fn meeting(&self, id: &str) -> Result<Arc<Meeting>> {
        let id = id.trim();
        let meetings = self.scan()?.meetings;
        if let Some(meeting) = meetings.iter().find(|meeting| meeting.id == id) {
            return Ok(meeting.clone());
        }
        let matches = meetings
            .iter()
            .filter(|meeting| id.len() >= 6 && meeting.id.starts_with(id))
            .collect::<Vec<_>>();
        match matches.as_slice() {
            [meeting] => Ok((*meeting).clone()),
            [] => Err(eyre!(
                "No meeting with id {id:?}. Use list_meetings to find meeting ids."
            )),
            _ => Err(eyre!(
                "The id prefix {id:?} matches {} meetings; use the full id.",
                matches.len()
            )),
        }
    }
}
