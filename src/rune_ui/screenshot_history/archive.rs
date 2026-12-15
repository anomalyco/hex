//! Only this adapter knows the private archive API. Never fall back to the
//! mixed Captures index: legacy paths there are user-owned exports.
use super::{Listing, Shot};
use crate::history::captures;

pub(super) fn list() -> Listing {
    let settings = crate::app_settings::screenshot_settings();
    if !settings.history_enabled {
        return Listing::Disabled;
    }
    let Ok(entries) = captures::archive_list(settings.history_days) else {
        return Listing::Failed;
    };
    let mut rows: Vec<_> = entries
        .into_iter()
        .map(|entry| Shot {
            id: entry.id,
            at_ms: entry.at_ms,
            original: entry.original,
            thumbnail: entry.thumbnail,
        })
        .collect();
    rows.sort_by_key(|shot| std::cmp::Reverse(shot.at_ms));
    Listing::Ready(rows)
}

pub(super) fn original(id: u64) -> Option<std::path::PathBuf> {
    let Listing::Ready(rows) = list() else {
        return None;
    };
    rows.into_iter()
        .find(|shot| shot.id == id)
        .map(|shot| shot.original)
}

pub(super) fn remove(id: u64) -> anyhow::Result<()> {
    anyhow::ensure!(
        captures::archive_remove(id)?,
        "screenshot no longer available"
    );
    Ok(())
}
