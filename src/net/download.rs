//! Resumable downloads into a `.partial` file: one ranged request per piece,
//! so a stalled connection fails within a bounded time instead of hanging,
//! and every piece resumes where the file ends. HTTPS only.
//!
//! Pieces share one kept-alive connection per host, and grow while they
//! arrive quickly: a new connection per piece restarted TCP's slow start
//! every 8 MiB and held a fast link to about a third of its speed.

use std::fs::{File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use color_eyre::eyre::{Result, bail, eyre};

/// Bytes asked for by the first request, and by the next after a failure.
const FIRST_PIECE: u64 = 8 << 20;
/// The most asked for in one request.
const MAX_PIECE: u64 = 64 << 20;
/// How long one piece may take: a first piece slower than about 27 KB/s fails.
const PIECE_TIME: Duration = Duration::from_secs(300);
/// A piece that arrives this quickly doubles the next one, which at the same
/// speed then takes under half of `PIECE_TIME`.
const GROW_UNDER: Duration = Duration::from_secs(60);
const ATTEMPTS: u32 = 3;

/// One file to fetch.
pub struct Download<'a> {
    pub url: &'a str,
    pub user_agent: &'a str,
    /// The file's size, when known in advance; the download stops there.
    pub size: Option<u64>,
    pub canceled: Option<&'a AtomicBool>,
}

/// Fetches `download` into `partial`, appending to what it already holds.
/// `progress` hears the file's length as it grows. A failure says why in a
/// person's words (`net::unreachable`).
pub fn download(
    download: &Download<'_>,
    partial: &Path,
    mut progress: impl FnMut(u64),
) -> Result<()> {
    let canceled = || {
        download
            .canceled
            .is_some_and(|flag| flag.load(Ordering::Relaxed))
    };
    // Keep one open file handle across all ranged pieces: reopening and closing
    // `.partial` on every piece triggers Windows Defender's on-close scan
    // (IRP_MJ_CLEANUP) dozens to hundreds of times per model download.
    let mut file: Option<File> = None;
    let mut have = std::fs::metadata(partial).map_or(0, |metadata| metadata.len());
    // Hugging Face redirects every request to a signed CDN URL; later pieces
    // go there directly, and back through the original when it expires.
    let mut location = download.url.to_owned();
    let mut connection = None;
    let mut size = FIRST_PIECE;
    let mut failures = 0;
    loop {
        progress(have);
        if download.size.is_some_and(|size| have >= size) {
            if let Some(open) = file.as_ref() {
                open.sync_all()?;
            }
            return Ok(());
        }
        if canceled() {
            bail!("download canceled");
        }
        let started = Instant::now();
        match piece(
            download,
            &location,
            size,
            &mut connection,
            partial,
            &mut file,
            &mut have,
            &canceled,
            &mut progress,
        ) {
            Ok(Piece::More(final_url)) => {
                location = final_url;
                failures = 0;
                if started.elapsed() < GROW_UNDER {
                    size = (size * 2).min(MAX_PIECE);
                }
            }
            Ok(Piece::Done) => {
                if let Some(open) = file.as_ref() {
                    open.sync_all()?;
                }
                return Ok(());
            }
            Err(error) if canceled() => return Err(error),
            Err(error) => {
                failures += 1;
                tracing::warn!(%error, failures, host = %super::host(download.url), "download piece failed");
                if failures >= ATTEMPTS {
                    return Err(error);
                }
                // A signed CDN link may have expired: ask the original again,
                // on a new connection, for a first-sized piece.
                location = download.url.to_owned();
                connection = None;
                size = FIRST_PIECE;
                std::thread::sleep(Duration::from_secs(2));
            }
        }
    }
}

enum Piece {
    /// More to fetch, from this URL.
    More(String),
    /// The server sent the whole rest of the file.
    Done,
}

/// A kept-alive agent and the host it was made for, so each host keeps its
/// own proxy (`super::agent`).
type Connection = Option<(String, ureq::Agent)>;

#[allow(clippy::too_many_arguments)]
fn piece(
    download: &Download<'_>,
    url: &str,
    size: u64,
    connection: &mut Connection,
    partial: &Path,
    file_slot: &mut Option<File>,
    have: &mut u64,
    canceled: &impl Fn() -> bool,
    progress: &mut impl FnMut(u64),
) -> Result<Piece> {
    let start_offset = *have;
    let end = download
        .size
        .map_or(start_offset + size, |whole| whole.min(start_offset + size))
        .saturating_sub(1);
    let host = super::host(url);
    if connection
        .as_ref()
        .is_some_and(|(made_for, _)| *made_for != host)
    {
        *connection = None;
    }
    let (_, agent) = connection.get_or_insert_with(|| {
        let agent = super::agent(url, |config| {
            config
                .https_only(true)
                .max_redirects(10)
                .timeout_recv_response(Some(Duration::from_secs(60)))
                .timeout_recv_body(Some(PIECE_TIME))
        });
        (host, agent)
    });
    let response = agent
        .get(url)
        .header("User-Agent", download.user_agent)
        .header("Range", format!("bytes={start_offset}-{end}"))
        .call();
    let mut response = match response {
        Ok(response) => response,
        // A range past the end: the file is already whole.
        Err(ureq::Error::StatusCode(416)) if start_offset > 0 && download.size.is_none() => {
            return Ok(Piece::Done);
        }
        Err(error) => return Err(eyre!(super::unreachable(download.url, &error))),
    };
    let final_url = ureq::ResponseExt::get_uri(&response).to_string();
    let status = response.status().as_u16();
    let whole = match status {
        206 => {
            let start = response
                .headers()
                .get("content-range")
                .and_then(|value| value.to_str().ok())
                .and_then(|value| value.strip_prefix("bytes "))
                .and_then(|value| value.split_once('-'))
                .and_then(|(start, _)| start.parse::<u64>().ok());
            if start != Some(start_offset) {
                bail!("the server sent a different part of the file than asked for");
            }
            false
        }
        // No ranges: the whole file, from the start.
        200 => true,
        status => bail!(
            "{}",
            super::unreachable(download.url, &ureq::Error::StatusCode(status))
        ),
    };
    let file = match file_slot {
        Some(open) => open,
        None => file_slot.insert(
            OpenOptions::new()
                .write(true)
                .create(true)
                .truncate(false)
                .open(partial)?,
        ),
    };
    if whole {
        file.set_len(0)?;
        file.seek(SeekFrom::Start(0))?;
        *have = 0;
    } else {
        file.seek(SeekFrom::Start(*have))?;
    }
    let mut reader = response.body_mut().with_config().limit(u64::MAX).reader();
    let mut buffer = vec![0; 64 * 1024];
    let mut written = *have;
    loop {
        if canceled() {
            bail!("download canceled");
        }
        let read = reader.read(&mut buffer).map_err(|error| {
            eyre!(
                "{}",
                super::unreachable(download.url, &ureq::Error::Io(error))
            )
        })?;
        if read == 0 {
            break;
        }
        if download
            .size
            .is_some_and(|size| written + read as u64 > size)
        {
            bail!("the server sent more than the file's size");
        }
        file.write_all(&buffer[..read])?;
        written += read as u64;
        *have = written;
        progress(written);
    }
    file.flush()?;
    if whole || download.size.is_some_and(|size| written >= size) {
        return Ok(Piece::Done);
    }
    // A short piece ends the file when its size isn't known.
    if download.size.is_none() && written < end + 1 {
        return Ok(Piece::Done);
    }
    Ok(Piece::More(final_url))
}
