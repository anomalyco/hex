use super::*;

#[cfg(unix)]
type FileIdentity = (u64, u64);
#[cfg(not(unix))]
type FileIdentity = Option<std::time::SystemTime>;

fn identity(metadata: &std::fs::Metadata) -> FileIdentity {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        (metadata.dev(), metadata.ino())
    }
    #[cfg(not(unix))]
    {
        metadata.created().ok()
    }
}

/// What the Meetings pane and every copy read: the final transcript once
/// published, else the rolling one, re-read only when its file changes.
#[derive(Default)]
pub struct TranscriptReader {
    meeting_id: Option<String>,
    final_entries: Option<Arc<[TranscriptEntry]>>,
    rolling_stamp: Option<(Option<std::time::SystemTime>, u64)>,
    rolling_inode: Option<FileIdentity>,
    rolling_offset: u64,
    rolling_vec: Vec<TranscriptEntry>,
    rolling: Arc<[TranscriptEntry]>,
}

impl TranscriptReader {
    pub fn read(&mut self, id: &str) -> Result<Vec<TranscriptEntry>> {
        Ok(self.read_shared(id)?.0.to_vec())
    }

    /// Returns the shared transcript slice alongside whether its entries
    /// changed since the previous call on this reader.
    pub fn read_shared(&mut self, id: &str) -> Result<(Arc<[TranscriptEntry]>, bool)> {
        let directory = crate::meeting::root()?.join(id);
        self.read_shared_in(id, &directory)
    }

    pub(in crate::meeting) fn read_shared_in(
        &mut self,
        id: &str,
        directory: &Path,
    ) -> Result<(Arc<[TranscriptEntry]>, bool)> {
        let mut id_changed = false;
        if self.meeting_id.as_deref() != Some(id) {
            *self = Self {
                meeting_id: Some(id.into()),
                ..Self::default()
            };
            id_changed = true;
        }
        crate::meeting::recover_final_publication(directory)?;
        if crate::meeting::final_transcript_exists(directory) {
            if let Some(entries) = &self.final_entries {
                return Ok((Arc::clone(entries), id_changed));
            }
            let parsed: Vec<TranscriptEntry> =
                crate::meeting::read_ndjson(&directory.join("transcript.ndjson"))?;
            let changed = id_changed || self.rolling.as_ref() != parsed.as_slice();
            let shared: Arc<[TranscriptEntry]> = Arc::from(parsed);
            self.rolling_vec.clear();
            self.rolling = Arc::default();
            self.final_entries = Some(Arc::clone(&shared));
            return Ok((shared, changed));
        }
        let path = directory.join(ROLLING_FILE);
        let metadata = match fs::metadata(&path) {
            Ok(metadata) => metadata,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                let had_entries = !self.rolling.is_empty();
                if had_entries || self.rolling_stamp.is_some() {
                    self.rolling_stamp = None;
                    self.rolling_inode = None;
                    self.rolling_offset = 0;
                    self.rolling_vec.clear();
                    self.rolling = Arc::default();
                }
                return Ok((Arc::clone(&self.rolling), id_changed && had_entries));
            }
            Err(error) => return Err(error.into()),
        };
        let stamp = (metadata.modified().ok(), metadata.len());
        let inode = identity(&metadata);
        let unchanged = stamp.0.is_some()
            && self.rolling_stamp == Some(stamp)
            && self.rolling_inode == Some(inode);
        if unchanged {
            return Ok((Arc::clone(&self.rolling), false));
        }

        if self.rolling_inode == Some(inode)
            && self.rolling_offset > 0
            && metadata.len() >= self.rolling_offset
        {
            use std::io::{Read, Seek, SeekFrom};
            let mut file = File::open(&path)?;
            let opened = file.metadata()?;
            if identity(&opened) == inode && opened.len() >= self.rolling_offset {
                file.seek(SeekFrom::Start(self.rolling_offset))?;
                let mut tail = Vec::new();
                file.read_to_end(&mut tail)?;
                if let Some(last_nl) = tail.iter().rposition(|&b| b == b'\n') {
                    let mut appended = false;
                    for line in tail[..last_nl]
                        .split(|&b| b == b'\n')
                        .filter(|l| !l.is_empty())
                    {
                        if let RollingLine::Entry(entry) =
                            serde_json::from_slice::<RollingLine>(line)?
                        {
                            self.rolling_vec.push(entry);
                            appended = true;
                        }
                    }
                    self.rolling_offset += (last_nl + 1) as u64;
                    self.rolling_stamp = Some((opened.modified().ok(), self.rolling_offset));
                    if appended {
                        self.rolling = Arc::from(self.rolling_vec.as_slice());
                    }
                    return Ok((Arc::clone(&self.rolling), appended));
                }
                return Ok((Arc::clone(&self.rolling), false));
            }
        }

        let mut full_file = File::open(&path)?;
        let opened = full_file.metadata()?;
        let mut contents = Vec::with_capacity(opened.len() as usize);
        std::io::Read::read_to_end(&mut full_file, &mut contents)?;
        let (view, consumed) = match contents.iter().rposition(|&b| b == b'\n') {
            Some(last_nl) => {
                let parsed = contents[..last_nl]
                    .split(|&b| b == b'\n')
                    .filter(|l| !l.is_empty())
                    .map(|l| serde_json::from_slice::<RollingLine>(l).map_err(Into::into))
                    .collect::<Result<RollingView>>()?;
                (parsed, (last_nl + 1) as u64)
            }
            None => (RollingView::default(), 0),
        };
        let changed = id_changed || self.rolling.as_ref() != view.entries.as_slice();
        self.rolling_vec = view.entries;
        if changed {
            self.rolling = Arc::from(self.rolling_vec.as_slice());
        }
        self.rolling_stamp = Some((opened.modified().ok(), consumed));
        self.rolling_offset = consumed;
        self.rolling_inode = Some(identity(&opened));
        Ok((Arc::clone(&self.rolling), changed))
    }
}
