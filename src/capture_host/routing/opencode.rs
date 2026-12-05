//! Host-side OpenCode service transport and outbound HTTPS hook for Annotate's
//! router across macOS, Linux, and Windows.
//!
//! Routes all local OpenCode traffic through [`crate::desktop::opencode_service`]
//! (`service.json` + `service-<channel>.json` discovery, owner-only `0600` check,
//! loopback validation, `/api/info` PID confirmation, chunked HTTP decoding, and
//! WSL preference on Windows when `Labs › OpenCode in WSL` is on) and all Jev
//! gateway HTTPS POSTs through [`crate::net`].

use std::io::Read as _;
use std::path::Path;
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

use scrawl_capture::env::{HttpsReply, OpenCode, Reply};

use crate::desktop::opencode_service;

/// How long naming a capture folder may spend finding the WSL service on Windows.
#[cfg(target_os = "windows")]
const DIRECTORY_DEADLINE: Duration = Duration::from_secs(3);

/// Maximum Jev gateway response body read into memory.
const MAX_HTTPS_RESPONSE_BYTES: u64 = 512 * 1024;

/// Local OpenCode transport backed by [`crate::desktop::opencode_service`] on
/// every desktop OS.
pub(super) struct Local;

impl OpenCode for Local {
    fn request(
        &self,
        method: &str,
        path: &str,
        body: Option<&[u8]>,
        timeout: Duration,
    ) -> Option<anyhow::Result<Reply>> {
        let started = Instant::now();
        let cancelled = AtomicBool::new(false);
        let service = match opencode_service::find_cancellable(timeout, &cancelled) {
            Ok(service) => service,
            Err(missing) => {
                return Some(Err(anyhow::anyhow!(request_error(missing.message()))));
            }
        };
        let remaining = timeout.saturating_sub(started.elapsed());
        if remaining.is_zero() {
            return Some(Err(anyhow::anyhow!("OpenCode didn't answer in time")));
        }
        Some(
            service
                .request(method, path, body, None, remaining, &cancelled)
                .map(|response| Reply {
                    status: response.status,
                    body: response.body,
                })
                .map_err(|error| anyhow::anyhow!(request_error(&format!("{error:#}")))),
        )
    }

    fn directory(&self, host: &Path) -> Option<String> {
        #[cfg(target_os = "windows")]
        {
            if !crate::labs::opencode_in_wsl() {
                return None;
            }
            let service =
                opencode_service::find_cancellable(DIRECTORY_DEADLINE, &AtomicBool::new(false))
                    .ok()?;
            if !service.is_wsl() {
                return None;
            }
            service.wsl_directory(host)
        }
        #[cfg(not(target_os = "windows"))]
        {
            let _ = host;
            None
        }
    }
}

/// Outbound HTTPS POST for Jev gateway requests through Hex's [`crate::net`]
/// client (platform TLS verifier + OS proxy configuration).
pub(super) fn https_post(
    url: &str,
    bearer_key: &str,
    user_agent: &str,
    body: &[u8],
    timeout: Duration,
) -> anyhow::Result<HttpsReply> {
    let agent = crate::net::agent(url, |config| {
        config
            .timeout_global(Some(timeout))
            .timeout_connect(Some(timeout.min(Duration::from_secs(10))))
            .http_status_as_error(false)
    });
    let mut response = agent
        .post(url)
        .header("Authorization", &format!("Bearer {bearer_key}"))
        .header("Content-Type", "application/json")
        .header("User-Agent", user_agent)
        .send(body)
        .map_err(|error| anyhow::anyhow!("{}", crate::net::unreachable(url, &error)))?;
    let status = response.status().as_u16();
    let retry_after = response
        .headers()
        .get("retry-after")
        .and_then(|value| value.to_str().ok())
        .and_then(|raw| raw.trim().parse::<u64>().ok())
        .map(Duration::from_secs);
    let mut text = String::new();
    response
        .body_mut()
        .as_reader()
        .take(MAX_HTTPS_RESPONSE_BYTES)
        .read_to_string(&mut text)?;
    Ok(HttpsReply {
        status,
        retry_after,
        body: text,
    })
}

/// A failed `opencode_service` lookup or request, in the words the capture
/// capsule already classifies: a timeout, or a request dropped after the
/// connection was made, is the router's "didn't answer in time"; anything that
/// couldn't be reached starts with "Could not reach server" like the router's
/// own request errors.
fn request_error(error: &str) -> String {
    let error = error.trim();
    if error.contains("didn't answer in time")
        || error.contains("exceeded")
        || error.contains("was cancelled")
        || error.contains("could not read OpenCode")
        || error.contains("could not send OpenCode")
    {
        "OpenCode didn't answer in time".to_owned()
    } else if error.contains("Could not reach server")
        || error.contains("answered more than")
        || error.contains("returned invalid HTTP")
        || error.starts_with("Update OpenCode")
    {
        error.to_owned()
    } else {
        format!("Could not reach server: {error}")
    }
}

#[cfg(test)]
mod tests {
    use crate::capture_host::routing::send::{send_why, unreachable_why};

    use super::request_error;

    #[test]
    fn a_service_request_failure_reads_as_the_capsule_expects() {
        let path = "/api/session";
        for (raw, sent, unreachable) in [
            (
                format!("OpenCode {path} exceeded 5 seconds"),
                "OpenCode didn't answer",
                "didn't answer in time",
            ),
            (
                "OpenCode isn't running".to_owned(),
                "OpenCode isn't running",
                "it isn't running",
            ),
            (
                format!("could not send OpenCode {path}: Connection reset by peer"),
                "OpenCode didn't answer",
                "didn't answer in time",
            ),
            (
                format!("could not read OpenCode {path}: Connection reset by peer"),
                "OpenCode didn't answer",
                "didn't answer in time",
            ),
            (
                format!("could not reach OpenCode {path}: Connection refused (os error 10061)"),
                "OpenCode isn't running",
                "it isn't running",
            ),
        ] {
            let mapped = request_error(&raw);
            assert_eq!(send_why(&mapped, false), sent, "{raw}");
            assert_eq!(unreachable_why(&mapped), unreachable, "{raw}");
        }
        for answered in [
            "OpenCode /api/session returned invalid HTTP",
            "OpenCode /api/session answered more than 16 MiB",
            "Update OpenCode 2 from https://opencode.ai/v2/install",
        ] {
            assert_eq!(request_error(answered), answered, "{answered}");
        }
    }
}
