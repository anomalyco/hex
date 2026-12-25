//! The link Hex opens to join a calendar meeting's call. With Labs › Join
//! Meet with calendar account on, a Google Meet link names the event
//! calendar's Google account as `authuser`, so a browser signed in to
//! several accounts opens the call in that one. Google doesn't document an
//! address as the value, but it is long-standing practice (MeetingBar), and
//! the index form (`authuser=1`) depends on the browser's sign-in order.

use url::Url;

use super::{CalendarMeeting, CallProvider};

/// The URL to open for a meeting's call, if it has one. `with_account`
/// adds the meeting's account to a Google Meet link; every other link, and
/// a meeting without a usable account, opens exactly as the invitation has it.
pub fn join_url(meeting: &CalendarMeeting, with_account: bool) -> Option<String> {
    let link = meeting.link.as_ref()?;
    if !with_account || link.provider != CallProvider::GoogleMeet {
        return Some(link.url.clone());
    }
    Some(with_google_account(&link.url, meeting.account.as_deref()))
}

/// `url` with `authuser` set to `account`, replacing any already there.
/// Unchanged when the account isn't a plain address or the URL doesn't parse.
fn with_google_account(url: &str, account: Option<&str>) -> String {
    let (Some(account), Ok(mut parsed)) = (account.and_then(address), Url::parse(url)) else {
        return url.to_owned();
    };
    let mut pairs: Vec<&str> = parsed
        .query()
        .unwrap_or("")
        .split('&')
        .filter(|pair| !pair.is_empty() && !is_authuser(pair))
        .collect();
    let authuser = format!("authuser={}", encode(&account));
    pairs.push(&authuser);
    let query = pairs.join("&");
    parsed.set_query(Some(&query));
    parsed.into()
}

/// A trimmed, lowercased address with one `@` and no spaces.
fn address(account: &str) -> Option<String> {
    let account = account.trim().to_lowercase();
    let (user, domain) = account.split_once('@')?;
    let plain = !user.is_empty()
        && !domain.is_empty()
        && !domain.contains('@')
        && !account.chars().any(|c| c.is_whitespace() || c.is_control());
    plain.then_some(account)
}

fn is_authuser(pair: &str) -> bool {
    let key = pair.split_once('=').map_or(pair, |(key, _)| key);
    key.eq_ignore_ascii_case("authuser")
}

/// Percent-encodes everything but unreserved characters and `@`, so `+`
/// becomes `%2B` rather than reading back as a space.
fn encode(value: &str) -> String {
    let mut encoded = String::with_capacity(value.len());
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~@".contains(&byte) {
            encoded.push(byte as char);
        } else {
            encoded.push_str(&format!("%{byte:02X}"));
        }
    }
    encoded
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::calendar::CallLink;

    fn meeting(provider: CallProvider, url: &str, account: Option<&str>) -> CalendarMeeting {
        CalendarMeeting {
            id: "e".into(),
            title: "Sync".into(),
            start_ms: 0,
            end_ms: 1,
            attendees: Vec::new(),
            link: Some(CallLink {
                provider,
                url: url.into(),
            }),
            account: account.map(str::to_owned),
        }
    }

    fn joined(url: &str, account: Option<&str>) -> String {
        join_url(&meeting(CallProvider::GoogleMeet, url, account), true).unwrap()
    }

    #[test]
    fn a_meet_link_names_the_calendar_account() {
        assert_eq!(
            joined(
                "https://meet.google.com/abc-defg-hij",
                Some(" Me@Work.example ")
            ),
            "https://meet.google.com/abc-defg-hij?authuser=me@work.example"
        );
        assert_eq!(
            joined(
                "https://meet.google.com/abc-defg-hij?hs=122&AuthUser=0#x",
                Some("me+meet@work.example")
            ),
            "https://meet.google.com/abc-defg-hij?hs=122&authuser=me%2Bmeet@work.example#x"
        );
    }

    #[test]
    fn links_open_unchanged_without_the_lab_an_account_or_google_meet() {
        let url = "https://meet.google.com/abc-defg-hij?authuser=1";
        let account = Some("me@work.example");
        let off = meeting(CallProvider::GoogleMeet, url, account);
        assert_eq!(join_url(&off, false).as_deref(), Some(url));
        for missing in [None, Some(""), Some("Work"), Some("a b@c.d"), Some("@x")] {
            assert_eq!(joined(url, missing), url);
        }
        let zoom = meeting(CallProvider::Zoom, "https://zoom.us/j/1", account);
        assert_eq!(
            join_url(&zoom, true).as_deref(),
            Some("https://zoom.us/j/1")
        );
        let mut linkless = off;
        linkless.link = None;
        assert_eq!(join_url(&linkless, true), None);
    }
}
