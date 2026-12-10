//! Which meetings a search reads (time range, one meeting, or a tag), and
//! search results as data for `hex meetings search --json`.
use super::*;

/// Whether `meeting` carries `tag`, ignoring case; any meeting does when
/// there is no tag.
pub(super) fn tagged(meeting: &Meeting, tag: Option<&str>) -> bool {
    tag.is_none_or(|tag| {
        meeting
            .manifest
            .tags
            .iter()
            .any(|have| crate::meeting::tags::same_tag(have, tag.trim()))
    })
}

/// The search's matches, best first, before any limit.
pub struct SearchMatches {
    /// How many meetings were searched.
    pub searched: usize,
    pub hits: Vec<SearchHit>,
    pub skipped: Vec<Skipped>,
}

/// One matching passage of a transcript or of a meeting's stored notes.
pub struct SearchHit {
    pub meeting: Arc<Meeting>,
    /// Where the passage starts in the recording; `None` for stored notes.
    pub offset_ms: Option<u64>,
    pub speaker: String,
    pub score: f32,
    /// The passage around its matches, which are wrapped in `**`.
    pub snippet: String,
    /// The query terms or phrases it matched.
    pub matched: Vec<String>,
}

impl Library {
    /// The scan and the meetings `query` searches.
    pub(super) fn search_scope(
        &self,
        query: &SearchQuery,
        now_ms: u64,
    ) -> Result<(Scan, Vec<Arc<Meeting>>)> {
        let scan = self.scan()?;
        let range = TimeRange::parse(query.since.as_deref(), query.until.as_deref(), now_ms)?;
        let scope = match &query.meeting_id {
            Some(id) => vec![self.meeting(id)?],
            None => scan
                .meetings
                .iter()
                .filter(|meeting| query.include_in_progress || !meeting.in_progress)
                .filter(|meeting| range.overlaps(meeting, now_ms))
                .cloned()
                .collect(),
        };
        let scope = scope
            .into_iter()
            .filter(|meeting| tagged(meeting, query.tag.as_deref()))
            .collect();
        Ok((scan, scope))
    }

    /// [`Library::search`]'s matches as data.
    pub fn search_matches(&self, query: &SearchQuery, now_ms: u64) -> Result<SearchMatches> {
        let parsed = ParsedQuery::parse(&query.query);
        if parsed.is_empty() {
            return Err(eyre!("The search query has no words."));
        }
        let (scan, scope) = self.search_scope(query, now_ms)?;
        let hits = rank(&scope, &parsed, query.fuzzy, &query.vocabulary)
            .into_iter()
            .map(|hit| {
                let passage = &hit.meeting.passages()[hit.passage];
                SearchHit {
                    offset_ms: match passage.kind {
                        PassageKind::Speech(_) => Some(passage.start_ms),
                        PassageKind::Notes => None,
                    },
                    speaker: passage.speaker().to_string(),
                    score: hit.score,
                    snippet: snippet(passage, &hit.matched),
                    matched: hit.labels,
                    meeting: hit.meeting,
                }
            })
            .collect();
        Ok(SearchMatches {
            searched: scope.len(),
            hits,
            skipped: scan.skipped,
        })
    }
}
