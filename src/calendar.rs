//! Calendar meetings for reminders: which events count as meetings, the call
//! link in an invitation, and when each reminder is due. The EventKit bridge
//! (`calendar.swift`) is macOS-only; the model here is plain data so Settings
//! fixtures render on every OS.
//!
//! Hex asks for calendar access only when the user clicks Connect calendar,
//! reads events locally through EventKit, and makes no network request.

use std::collections::HashMap;

pub(crate) mod date;
mod join;

pub use join::join_url;

use serde::Deserialize;
use url::Url;

/// How late a reminder may still show, for a Mac that wakes after the
/// meeting started.
pub const LATE_GRACE_MS: i64 = 5 * 60 * 1_000;
/// How long a reminder stays up after its meeting starts.
pub const REMINDER_AFTER_START_MS: i64 = 60 * 1_000;
/// The shortest time a reminder stays up, for one shown late.
pub const REMINDER_MIN_MS: i64 = 30 * 1_000;
/// How far ahead Hex reads events: enough for the reminder poll and the
/// Settings list.
pub const LOOKAHEAD_MS: i64 = 48 * 60 * 60 * 1_000;
/// The most events one read returns.
pub const MAX_EVENTS: i32 = 200;
/// The meetings Settings lists.
pub const UPCOMING_SHOWN: usize = 3;

/// macOS calendar access, as EventKit reports it.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum CalendarAccess {
    #[default]
    NotDetermined,
    Restricted,
    Denied,
    FullAccess,
    /// Add-only access, which cannot read events.
    WriteOnly,
}

impl CalendarAccess {
    pub fn from_code(code: i32) -> Self {
        match code {
            0 => Self::NotDetermined,
            1 => Self::Restricted,
            3 => Self::FullAccess,
            4 => Self::WriteOnly,
            _ => Self::Denied,
        }
    }

    /// Access was refused or limited, so only System Settings can grant it.
    pub fn blocked(self) -> bool {
        matches!(self, Self::Restricted | Self::Denied | Self::WriteOnly)
    }
}

/// macOS's answer to Connect calendar.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct AccessAnswer {
    /// EventKit's completion said yes.
    pub granted: bool,
    /// EventKit's status read right after the answer. It can still say
    /// "not determined" in the process that asked, until Hex relaunches.
    pub status: CalendarAccess,
    /// The request's error, such as a missing usage description.
    pub error: Option<String>,
}

impl AccessAnswer {
    /// The access the answer leaves: a grant is full access whatever the
    /// stale status says, and a refusal without an error is a denial even
    /// while the status still says "not determined".
    pub fn access(&self) -> CalendarAccess {
        match (self.granted, self.status) {
            (true, _) | (false, CalendarAccess::FullAccess) => CalendarAccess::FullAccess,
            (false, CalendarAccess::NotDetermined) if self.error.is_some() => {
                CalendarAccess::NotDetermined
            }
            (false, CalendarAccess::NotDetermined) => CalendarAccess::Denied,
            (false, status) => status,
        }
    }
}

/// One calendar the user can include or leave out.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq)]
pub struct CalendarInfo {
    pub id: String,
    pub title: String,
    /// The account it belongs to, such as iCloud or a Google address.
    #[serde(default)]
    pub source: String,
}

/// One event occurrence as EventKit reports it.
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CalendarEvent {
    pub id: String,
    pub calendar: String,
    pub title: String,
    pub start_ms: f64,
    pub end_ms: f64,
    pub all_day: bool,
    /// Shown as free time.
    pub free: bool,
    pub cancelled: bool,
    /// The user declined the invitation.
    pub declined: bool,
    /// The user was invited and hasn't answered yet.
    #[serde(default)]
    pub pending: bool,
    /// Everyone else invited, by name.
    pub attendees: Vec<String>,
    pub location: Option<String>,
    pub notes: Option<String>,
    pub url: Option<String>,
    /// The user's own address on the event's calendar account, when the
    /// account names one.
    #[serde(default)]
    pub account: Option<String>,
}

/// A video call service Hex recognizes in an invitation.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum CallProvider {
    Zoom,
    GoogleMeet,
    Teams,
    Slack,
    Webex,
}

impl CallProvider {
    pub fn label(self) -> &'static str {
        match self {
            Self::Zoom => "Zoom",
            Self::GoogleMeet => "Google Meet",
            Self::Teams => "Microsoft Teams",
            Self::Slack => "Slack",
            Self::Webex => "Webex",
        }
    }

    /// The key the Calls sheet saves this service's answer under (Ask each
    /// time, Always record, or Don't offer).
    pub fn choice_key(self) -> Option<&'static str> {
        match self {
            Self::Zoom => Some("us.zoom.xos"),
            Self::GoogleMeet => Some("meet.google.com"),
            Self::Teams => Some("com.microsoft.teams2"),
            Self::Slack => Some("com.tinyspeck.slackmacgap"),
            Self::Webex => Some("com.webex.meetingmanager"),
        }
    }

    /// The desktop app that joins these calls, whose microphone use ends
    /// the call.
    pub fn application(self) -> Option<&'static str> {
        match self {
            Self::Zoom => Some("us.zoom.xos"),
            Self::Teams => Some("com.microsoft.teams2"),
            Self::Slack => Some("com.tinyspeck.slackmacgap"),
            Self::Webex => Some("com.webex.meetingmanager"),
            Self::GoogleMeet => None,
        }
    }

    /// Every app bundle ID and website host a detected call from this
    /// service can carry. A website matches its subdomains too.
    pub fn detection_keys(self) -> &'static [&'static str] {
        match self {
            Self::Zoom => &["us.zoom.xos", "zoom.us", "zoomgov.com"],
            Self::GoogleMeet => &["meet.google.com"],
            Self::Teams => &[
                "com.microsoft.teams2",
                "teams.microsoft.com",
                "teams.cloud.microsoft",
                "teams.live.com",
            ],
            Self::Slack => &["com.tinyspeck.slackmacgap", "app.slack.com"],
            Self::Webex => &["com.webex.meetingmanager", "webex.com"],
        }
    }

    /// The service a recorded meeting's app names: the exact label detection
    /// or a calendar reminder records (`Zoom`, `Slack huddle`), or a browser
    /// call's website host, which matches a service's host or its
    /// subdomains. `None` for any other app or website.
    pub fn from_meeting_app(app: &str) -> Option<Self> {
        const ALL: [CallProvider; 5] = [
            CallProvider::Zoom,
            CallProvider::GoogleMeet,
            CallProvider::Teams,
            CallProvider::Slack,
            CallProvider::Webex,
        ];
        let app = app.trim();
        let site = app.strip_prefix("www.").unwrap_or(app);
        ALL.into_iter().find(|provider| {
            app == provider.label()
                || (*provider == Self::Slack && (app == "Slack huddle" || app == "Slack Huddle"))
                || provider
                    .detection_keys()
                    .iter()
                    .any(|known| key_matches(site, known))
        })
    }
}

/// The call an invitation links to.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CallLink {
    pub provider: CallProvider,
    pub url: String,
}

/// A calendar event that counts as a meeting.
#[derive(Clone, Debug, PartialEq)]
pub struct CalendarMeeting {
    pub id: String,
    pub title: String,
    pub start_ms: i64,
    pub end_ms: i64,
    pub attendees: Vec<String>,
    pub link: Option<CallLink>,
    /// The user's address on the event's calendar account, for joining a
    /// Google Meet call in that account.
    pub account: Option<String>,
}

impl CalendarMeeting {
    /// One occurrence: a moved meeting is a new one to remind about.
    pub fn occurrence(&self) -> String {
        format!("{}@{}", self.id, self.start_ms)
    }

    /// The title, or a stand-in for an untitled event.
    pub fn display_title(&self) -> String {
        let title = self.title.trim();
        if title.is_empty() {
            "Meeting".into()
        } else {
            title.into()
        }
    }

    pub fn from_event(event: &CalendarEvent) -> Self {
        Self {
            id: event.id.clone(),
            title: event.title.trim().to_string(),
            start_ms: event.start_ms as i64,
            end_ms: event.end_ms as i64,
            attendees: event
                .attendees
                .iter()
                .map(|name| name.trim().to_string())
                .filter(|name| !name.is_empty())
                .collect(),
            link: call_link(event),
            account: event.account.clone(),
        }
    }
}

/// A meeting is an event with other people or a call link that the user
/// will attend: not all-day, declined, cancelled, or shown as free.
pub fn is_meeting(event: &CalendarEvent) -> bool {
    if event.all_day || event.declined || event.cancelled || event.free {
        return false;
    }
    if event.end_ms <= event.start_ms {
        return false;
    }
    event.attendees.iter().any(|name| !name.trim().is_empty()) || call_link(event).is_some()
}

/// The included meetings among `events`, soonest first. `skip_unanswered`
/// also leaves out invitations the user hasn't answered (Labs › Hide
/// unanswered invitations).
pub fn meetings(
    events: &[CalendarEvent],
    skip_unanswered: bool,
    includes: impl Fn(&str) -> bool,
) -> Vec<CalendarMeeting> {
    let mut meetings = events
        .iter()
        .filter(|event| includes(&event.calendar) && is_meeting(event))
        .filter(|event| !(skip_unanswered && event.pending))
        .map(CalendarMeeting::from_event)
        .collect::<Vec<_>>();
    meetings.sort_by_key(|meeting| meeting.start_ms);
    meetings.truncate(MAX_EVENTS as usize);
    meetings
}

/// The next meetings that haven't ended, for Settings.
pub fn upcoming(meetings: &[CalendarMeeting], now_ms: i64) -> Vec<CalendarMeeting> {
    meetings
        .iter()
        .filter(|meeting| meeting.end_ms > now_ms)
        .take(UPCOMING_SHOWN)
        .cloned()
        .collect()
}

/// The first video call link in the event's URL, location, or notes.
pub fn call_link(event: &CalendarEvent) -> Option<CallLink> {
    [&event.url, &event.location, &event.notes]
        .into_iter()
        .flatten()
        .find_map(|text| links(text).find_map(|url| classify(&url)))
}

/// The http(s) URLs in free text, in order.
fn links(text: &str) -> impl Iterator<Item = Url> + '_ {
    let mut rest = text;
    std::iter::from_fn(move || {
        loop {
            let start = rest
                .as_bytes()
                .windows(4)
                .position(|bytes| bytes.eq_ignore_ascii_case(b"http"))?;
            let candidate = &rest[start..];
            let end = candidate
                .find(|character: char| {
                    character.is_whitespace() || "<>\"'()[]{}|\\^`".contains(character)
                })
                .unwrap_or(candidate.len());
            let token = candidate[..end].trim_end_matches(['.', ',', ';', ':', '!', '?']);
            if !(token.starts_with("https://") || token.starts_with("http://")) {
                // A link may follow inside this token, as in `http_link:https://…`.
                rest = &candidate[4..];
                continue;
            }
            rest = &candidate[end..];
            if let Ok(url) = Url::parse(token) {
                return Some(url);
            }
        }
    })
}

fn host_is(host: &str, domain: &str) -> bool {
    host == domain
        || host
            .strip_suffix(domain)
            .is_some_and(|prefix| prefix.ends_with('.'))
}

fn classify(url: &Url) -> Option<CallLink> {
    let host = url.host_str()?.to_ascii_lowercase();
    let path = url.path().to_ascii_lowercase();
    let provider = if (host_is(&host, "zoom.us") || host_is(&host, "zoomgov.com"))
        && ["/j/", "/my/", "/w/", "/s/"]
            .iter()
            .any(|prefix| path.starts_with(prefix))
    {
        CallProvider::Zoom
    } else if host == "meet.google.com" && is_meet_path(&path) {
        CallProvider::GoogleMeet
    } else if (host_is(&host, "teams.microsoft.com")
        || host_is(&host, "teams.cloud.microsoft")
        || host_is(&host, "teams.live.com"))
        && (path.starts_with("/l/meetup-join/") || path.starts_with("/meet/"))
    {
        CallProvider::Teams
    } else if host_is(&host, "slack.com") && path.contains("/huddle") {
        CallProvider::Slack
    } else if host_is(&host, "webex.com")
        && (path.starts_with("/meet/")
            || path.starts_with("/join/")
            || path.ends_with("/j.php")
            || path.contains("/wbxmjs/joinservice/"))
    {
        CallProvider::Webex
    } else {
        return None;
    };
    Some(CallLink {
        provider,
        url: url.to_string(),
    })
}

/// A meeting code such as `/abc-defg-hij`, or a nickname path; not the
/// landing or new-meeting pages.
fn is_meet_path(path: &str) -> bool {
    let path = path.trim_matches('/');
    !path.is_empty()
        && !path.contains('/')
        && !matches!(path, "landing" | "new" | "_meet")
        && path
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
}

/// What the reminder capsule should do after a poll.
#[derive(Clone, Debug, PartialEq)]
pub enum ReminderUpdate {
    Show(CalendarMeeting),
    /// The showing reminder's meeting (this occurrence) was cancelled,
    /// moved, declined, or is long past: close it.
    Withdraw(String),
}

/// Decides when each meeting's reminder shows. Times are wall-clock
/// milliseconds, so a Mac that sleeps through the lead time still reminds on
/// wake if the meeting began less than [`LATE_GRACE_MS`] ago, and a moved
/// meeting (a new start) is reminded again.
#[derive(Default)]
pub struct ReminderScheduler {
    /// Occurrences already reminded, with when they end, so each reminds once.
    reminded: HashMap<String, i64>,
    /// The reminder on screen and when its capsule closes on its own.
    showing: Option<(CalendarMeeting, i64)>,
}

/// When a reminder shown at `shown_ms` closes on its own: a minute after its
/// meeting starts, and never sooner than [`REMINDER_MIN_MS`] after showing.
pub fn reminder_until_ms(start_ms: i64, shown_ms: i64) -> i64 {
    (start_ms + REMINDER_AFTER_START_MS).max(shown_ms + REMINDER_MIN_MS)
}

impl ReminderScheduler {
    /// One reminder shows at a time: while it is up, an overlapping
    /// meeting's reminder waits until it is answered or closes.
    pub fn poll(
        &mut self,
        meetings: &[CalendarMeeting],
        now_ms: i64,
        lead_ms: i64,
    ) -> Option<ReminderUpdate> {
        // Bounded: occurrences are forgotten an hour after they end.
        self.reminded
            .retain(|_, end_ms| *end_ms + 60 * 60 * 1_000 > now_ms);
        if let Some((showing, until_ms)) = &self.showing {
            let current = meetings
                .iter()
                .any(|meeting| meeting.occurrence() == showing.occurrence());
            if !current || now_ms >= *until_ms {
                let occurrence = showing.occurrence();
                self.showing = None;
                return Some(ReminderUpdate::Withdraw(occurrence));
            }
            return None;
        }
        let due = meetings.iter().find(|meeting| {
            now_ms >= meeting.start_ms - lead_ms
                && now_ms < meeting.start_ms + LATE_GRACE_MS
                && now_ms < meeting.end_ms
                && !self.reminded.contains_key(&meeting.occurrence())
        })?;
        self.reminded.insert(due.occurrence(), due.end_ms);
        self.showing = Some((due.clone(), reminder_until_ms(due.start_ms, now_ms)));
        Some(ReminderUpdate::Show(due.clone()))
    }

    /// The user answered the reminder, or it closed.
    pub fn answered(&mut self, occurrence: &str) {
        if self
            .showing
            .as_ref()
            .is_some_and(|(showing, _)| showing.occurrence() == occurrence)
        {
            self.showing = None;
        }
    }

    /// The meeting was joined somewhere other than its reminder, such as the
    /// menu bar. Records the occurrence as already reminded so it never
    /// pops, and closes the showing reminder when it is this one, returning
    /// its occurrence so the capsule withdraws.
    pub fn joined_elsewhere(&mut self, meeting: &CalendarMeeting) -> Option<String> {
        let occurrence = meeting.occurrence();
        self.reminded.insert(occurrence.clone(), meeting.end_ms);
        if self
            .showing
            .as_ref()
            .is_some_and(|(showing, _)| showing.occurrence() == occurrence)
        {
            self.showing = None;
            Some(occurrence)
        } else {
            None
        }
    }

    /// Reminders were turned off or a recording started: forget the showing
    /// one, returning its occurrence.
    pub fn clear(&mut self) -> Option<String> {
        self.showing.take().map(|(showing, _)| showing.occurrence())
    }
}

/// How early a call may match a meeting that hasn't started.
pub const MATCH_LEAD_MS: i64 = 15 * 60 * 1_000;

/// The one meeting a call belongs to, or `None` when the calendar cannot say.
///
/// A meeting matches when it is in progress (from [`MATCH_LEAD_MS`] before its
/// start until it ends) or starts within that lead. A link naming the call's
/// own service is the strongest evidence and wins even over a meeting already
/// in progress, while a link naming another service rules its event out: a
/// Zoom call never becomes a Google Meet event. Among what remains, exactly
/// one meeting must stand out, one in progress before one still to start. Two
/// overlapping meetings with nothing to tell them apart match nothing, so a
/// recording is never titled from the wrong event.
pub fn match_active_meeting(
    meetings: &[CalendarMeeting],
    now_ms: i64,
    provider: Option<CallProvider>,
) -> Option<&CalendarMeeting> {
    let candidates = meetings
        .iter()
        .filter(|meeting| {
            // An event with no length still matches around its start.
            let end_ms = meeting.end_ms.max(meeting.start_ms + MATCH_LEAD_MS);
            meeting.start_ms - MATCH_LEAD_MS <= now_ms && now_ms <= end_ms
        })
        .collect::<Vec<_>>();
    let Some(provider) = provider else {
        return one_by_phase(&candidates, now_ms);
    };
    let linked = candidates
        .iter()
        .copied()
        .filter(|meeting| {
            meeting
                .link
                .as_ref()
                .is_some_and(|link| link.provider == provider)
        })
        .collect::<Vec<_>>();
    if !linked.is_empty() {
        return one_by_phase(&linked, now_ms);
    }
    let compatible = candidates
        .iter()
        .copied()
        .filter(|meeting| {
            meeting
                .link
                .as_ref()
                .is_none_or(|link| link.provider == provider)
        })
        .collect::<Vec<_>>();
    one_by_phase(&compatible, now_ms)
}

/// The one meeting in progress among `candidates`, else the one still to
/// start; `None` unless that is exactly one.
fn one_by_phase<'a>(
    candidates: &[&'a CalendarMeeting],
    now_ms: i64,
) -> Option<&'a CalendarMeeting> {
    let ongoing = candidates
        .iter()
        .copied()
        .filter(|meeting| meeting.start_ms <= now_ms)
        .collect::<Vec<_>>();
    let phase: &[&CalendarMeeting] = if ongoing.is_empty() {
        candidates
    } else {
        &ongoing
    };
    (phase.len() == 1).then(|| phase[0])
}

/// Whether a detected call's app bundle ID or website host is `known`.
pub fn key_matches(key: &str, known: &str) -> bool {
    let key = key.to_ascii_lowercase();
    key == known || host_is(&key, known)
}

/// Whole minutes until `start_ms`, rounded up; zero once it has started.
pub fn minutes_until(start_ms: i64, now_ms: i64) -> i64 {
    ((start_ms - now_ms).max(0) + 59_999) / 60_000
}

/// What Settings shows of the calendar.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CalendarSnapshot {
    pub access: CalendarAccess,
    pub calendars: Vec<CalendarInfo>,
    /// The next included meetings, read only once connected.
    pub upcoming: Vec<CalendarMeeting>,
    pub error: Option<String>,
}

/// Milliseconds since the Unix epoch. Reminders use the wall clock, which
/// keeps counting while the Mac sleeps.
pub fn wall_clock_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_millis() as i64)
        .unwrap_or_default()
}

pub use native::*;

#[cfg(target_os = "macos")]
mod native {
    use std::ffi::{CStr, c_char};

    use color_eyre::eyre::{Result, eyre};

    use super::{
        AccessAnswer, CalendarAccess, CalendarEvent, CalendarInfo, CalendarMeeting,
        CalendarSnapshot, LATE_GRACE_MS, LOOKAHEAD_MS,
    };
    use crate::app_settings::CalendarSettings;

    unsafe extern "C" {
        fn hex_calendar_authorization() -> i32;
        fn hex_calendar_request_access(granted: *mut bool, error: *mut *mut c_char) -> i32;
        fn hex_calendar_change_count() -> u64;
        fn hex_calendar_calendars() -> *mut c_char;
        fn hex_calendar_events(from_ms: f64, to_ms: f64, limit: i32) -> *mut c_char;
        fn hex_calendar_free_string(string: *mut c_char);
    }

    pub fn access() -> CalendarAccess {
        // SAFETY: An EventKit status query without arguments.
        CalendarAccess::from_code(unsafe { hex_calendar_authorization() })
    }

    /// Shows the macOS prompt when access was never decided. Blocks until
    /// the user answers, so call it off the main thread.
    pub fn request_access() -> AccessAnswer {
        let mut granted = false;
        let mut error: *mut c_char = std::ptr::null_mut();
        // SAFETY: Blocks on EventKit's completion handler and writes both
        // out-pointers, which outlive the call.
        let status = CalendarAccess::from_code(unsafe {
            hex_calendar_request_access(&mut granted, &mut error)
        });
        let error = (!error.is_null()).then(|| {
            // SAFETY: The bridge returned a valid C string it allocated.
            let message = unsafe { CStr::from_ptr(error) }
                .to_string_lossy()
                .into_owned();
            // SAFETY: Freed once, by the allocator that made it.
            unsafe { hex_calendar_free_string(error) };
            message
        });
        AccessAnswer {
            granted,
            status,
            error,
        }
    }

    /// Bumps whenever the calendar database changes.
    pub fn change_count() -> u64 {
        // SAFETY: Reads a counter the bridge's notification observer bumps.
        unsafe { hex_calendar_change_count() }
    }

    pub fn calendars() -> Result<Vec<CalendarInfo>> {
        // SAFETY: Returns an owned, NUL-terminated JSON string or null.
        decode(unsafe { hex_calendar_calendars() })
    }

    pub fn events(from_ms: i64, to_ms: i64) -> Result<Vec<CalendarEvent>> {
        // SAFETY: Returns an owned, NUL-terminated JSON string or null.
        decode(unsafe { hex_calendar_events(from_ms as f64, to_ms as f64, super::MAX_EVENTS) })
    }

    /// The included meetings from a little before now through the lookahead:
    /// one bounded EventKit read. Call it off the main and audio threads.
    pub fn read_meetings(settings: &CalendarSettings, now_ms: i64) -> Result<Vec<CalendarMeeting>> {
        let events = events(now_ms - LATE_GRACE_MS, now_ms + LOOKAHEAD_MS)?;
        let skip_unanswered = crate::labs::hide_unanswered_invites();
        Ok(super::meetings(&events, skip_unanswered, |calendar| {
            settings.includes(calendar)
        }))
    }

    /// Access, the calendars, and the next meetings, for Settings. Reads
    /// events only once the user connected a calendar.
    pub fn snapshot(settings: &CalendarSettings, now_ms: i64) -> CalendarSnapshot {
        let access = access();
        let mut snapshot = CalendarSnapshot {
            access,
            ..CalendarSnapshot::default()
        };
        if access != CalendarAccess::FullAccess || !settings.connected {
            return snapshot;
        }
        let read = calendars().and_then(|calendars| {
            let meetings = read_meetings(settings, now_ms)?;
            Ok((calendars, super::upcoming(&meetings, now_ms)))
        });
        match read {
            Ok((calendars, upcoming)) => {
                snapshot.calendars = calendars;
                snapshot.upcoming = upcoming;
            }
            Err(error) => snapshot.error = Some(format!("{error:#}")),
        }
        snapshot
    }

    fn decode<T: serde::de::DeserializeOwned>(string: *mut c_char) -> Result<T> {
        if string.is_null() {
            return Err(eyre!("calendar access is not granted"));
        }
        // SAFETY: The bridge returned a valid C string it allocated.
        let json = unsafe { CStr::from_ptr(string) }.to_bytes().to_vec();
        // SAFETY: Freed once, by the allocator that made it.
        unsafe { hex_calendar_free_string(string) };
        Ok(serde_json::from_slice(&json)?)
    }

    pub fn open_privacy_settings() {
        super::open_in_background(
            "/usr/bin/open",
            "x-apple.systempreferences:com.apple.preference.security?Privacy_Calendars",
        );
    }

    /// Opens a meeting's call link in its app or the browser.
    pub fn open_link(url: &str) {
        super::open_in_background("/usr/bin/open", url);
    }
}

/// Linux and Windows read no calendar: reminders stay off there (Settings
/// has no Connect calendar), and only call links open.
#[cfg(not(target_os = "macos"))]
mod native {
    use color_eyre::eyre::Result;

    use super::CalendarMeeting;
    use crate::app_settings::CalendarSettings;

    pub fn change_count() -> u64 {
        0
    }

    pub fn read_meetings(
        _settings: &CalendarSettings,
        _now_ms: i64,
    ) -> Result<Vec<CalendarMeeting>> {
        Ok(Vec::new())
    }

    /// Opens a meeting's call link in its app or the browser.
    pub fn open_link(url: &str) {
        #[cfg(target_os = "linux")]
        super::open_in_background("xdg-open", url);
        #[cfg(target_os = "windows")]
        super::open_in_background("explorer.exe", url);
    }
}

/// Reap launchers off the UI thread, including ones that wait for a browser.
fn open_in_background(program: &'static str, argument: &str) {
    let argument = argument.to_owned();
    if let Err(error) = std::thread::Builder::new()
        .name("calendar-open".into())
        .spawn(move || {
            if let Err(error) = crate::desktop::background_process::command(program)
                .arg(argument)
                .status()
            {
                tracing::warn!(%error, "could not open the calendar link");
            }
        })
    {
        tracing::warn!(%error, "could not start the calendar launcher");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MINUTE: i64 = 60_000;

    fn answer(granted: bool, status: CalendarAccess, error: Option<&str>) -> AccessAnswer {
        AccessAnswer {
            granted,
            status,
            error: error.map(Into::into),
        }
    }

    #[test]
    fn a_grant_is_full_access_even_while_the_status_is_stale() {
        use CalendarAccess::*;
        assert_eq!(answer(true, NotDetermined, None).access(), FullAccess);
        assert_eq!(answer(true, FullAccess, None).access(), FullAccess);
    }

    #[test]
    fn a_refusal_is_a_denial_unless_the_request_failed() {
        use CalendarAccess::*;
        assert_eq!(answer(false, NotDetermined, None).access(), Denied);
        assert_eq!(answer(false, Denied, None).access(), Denied);
        assert_eq!(answer(false, Restricted, None).access(), Restricted);
        assert_eq!(answer(false, WriteOnly, None).access(), WriteOnly);
        assert_eq!(
            answer(false, NotDetermined, Some("no usage description")).access(),
            NotDetermined
        );
        assert!(answer(false, NotDetermined, None).access().blocked());
    }

    fn event(title: &str) -> CalendarEvent {
        CalendarEvent {
            id: format!("{title}-id"),
            calendar: "work".into(),
            title: title.into(),
            start_ms: (100 * MINUTE) as f64,
            end_ms: (130 * MINUTE) as f64,
            attendees: vec!["Ana Ruiz".into()],
            ..CalendarEvent::default()
        }
    }

    fn meeting(id: &str, start_minute: i64) -> CalendarMeeting {
        CalendarMeeting {
            id: id.into(),
            title: id.into(),
            start_ms: start_minute * MINUTE,
            end_ms: (start_minute + 30) * MINUTE,
            attendees: vec!["Ana Ruiz".into()],
            link: None,
            account: None,
        }
    }

    #[test]
    fn meetings_need_other_people_or_a_call_link() {
        assert!(is_meeting(&event("Sync")));
        let mut solo = event("Focus time");
        solo.attendees.clear();
        assert!(!is_meeting(&solo));
        solo.notes = Some("Join: https://meet.google.com/abc-defg-hij".into());
        assert!(is_meeting(&solo));
        let mut blank = event("Blank");
        blank.attendees = vec!["  ".into()];
        assert!(!is_meeting(&blank));
    }

    #[test]
    fn all_day_declined_free_and_cancelled_events_are_skipped() {
        for skip in [
            |event: &mut CalendarEvent| event.all_day = true,
            |event: &mut CalendarEvent| event.declined = true,
            |event: &mut CalendarEvent| event.free = true,
            |event: &mut CalendarEvent| event.cancelled = true,
            |event: &mut CalendarEvent| event.end_ms = event.start_ms,
        ] {
            let mut skipped = event("Sync");
            skip(&mut skipped);
            assert!(!is_meeting(&skipped), "{skipped:?}");
        }
    }

    #[test]
    fn unanswered_invitations_are_skipped_only_when_asked() {
        let mut unanswered = event("Invite");
        unanswered.pending = true;
        let answered = event("Sync");
        let ids = |skip| {
            meetings(&[unanswered.clone(), answered.clone()], skip, |_| true)
                .into_iter()
                .map(|meeting| meeting.title)
                .collect::<Vec<_>>()
        };
        assert_eq!(ids(false), ["Invite", "Sync"]);
        assert_eq!(ids(true), ["Sync"]);
    }

    #[test]
    fn events_without_a_pending_field_still_decode() {
        let event: CalendarEvent = serde_json::from_str(
            r#"{"id":"a","calendar":"c","title":"t","startMs":0,"endMs":1,"allDay":false,"free":false,"cancelled":false,"declined":false,"attendees":[]}"#,
        )
        .unwrap();
        assert!(!event.pending);
    }

    #[test]
    fn excluded_calendars_are_left_out_and_meetings_sort_by_start() {
        let mut later = event("Later");
        later.start_ms += (60 * MINUTE) as f64;
        later.end_ms += (60 * MINUTE) as f64;
        let mut personal = event("Dentist");
        personal.calendar = "personal".into();
        let found = meetings(&[later, event("Sooner"), personal], false, |calendar| {
            calendar != "personal"
        });
        let titles = found
            .iter()
            .map(|meeting| meeting.title.as_str())
            .collect::<Vec<_>>();
        assert_eq!(titles, ["Sooner", "Later"]);
    }

    fn link_in(field: &str, text: &str) -> Option<CallLink> {
        let mut event = event("Sync");
        match field {
            "url" => event.url = Some(text.into()),
            "location" => event.location = Some(text.into()),
            _ => event.notes = Some(text.into()),
        }
        call_link(&event)
    }

    #[test]
    fn call_links_are_found_in_the_url_location_or_notes() {
        let cases = [
            (
                "url",
                "https://us02web.zoom.us/j/81234567890?pwd=abc",
                CallProvider::Zoom,
            ),
            (
                "location",
                "Zoom: https://zoom.us/my/alex.",
                CallProvider::Zoom,
            ),
            (
                "notes",
                "Join with Google Meet: https://meet.google.com/abc-defg-hij\nOr dial +1 555",
                CallProvider::GoogleMeet,
            ),
            (
                "location",
                "https://meet.google.com/abc-defg-hij",
                CallProvider::GoogleMeet,
            ),
            (
                "notes",
                "Microsoft Teams meeting\nJoin: <https://teams.microsoft.com/l/meetup-join/19%3ameeting_abc%40thread.v2/0?context=%7b%7d>",
                CallProvider::Teams,
            ),
            (
                "notes",
                "https://teams.live.com/meet/9312345",
                CallProvider::Teams,
            ),
            (
                "notes",
                "https://teams.cloud.microsoft/meet/93123456",
                CallProvider::Teams,
            ),
            (
                "url",
                "https://app.slack.com/huddle/T012AB3C4/C012AB3C4",
                CallProvider::Slack,
            ),
            (
                "notes",
                "(https://acme.webex.com/meet/alex)",
                CallProvider::Webex,
            ),
            (
                "location",
                "https://acme.webex.com/acme/j.php?MTID=m123",
                CallProvider::Webex,
            ),
        ];
        for (field, text, provider) in cases {
            let link = link_in(field, text).unwrap_or_else(|| panic!("no link in {text}"));
            assert_eq!(link.provider, provider, "{text}");
            assert!(
                !link.url.ends_with('.') && !link.url.ends_with('>'),
                "{}",
                link.url
            );
        }
        let teams = link_in("notes", "Join: <https://teams.microsoft.com/l/meetup-join/19%3ameeting_abc%40thread.v2/0?context=%7b%7d>").unwrap();
        assert!(
            teams
                .url
                .starts_with("https://teams.microsoft.com/l/meetup-join/19%3ameeting_abc")
        );
    }

    #[test]
    fn other_links_and_lookalikes_are_not_calls() {
        for text in [
            "https://meet.google.com/landing",
            "https://zoom.us/pricing",
            "https://notzoom.us/j/123",
            "https://zoom.us.evil.example/j/123",
            "https://docs.google.com/document/d/abc",
            "Room 4B",
            "zoom.us/j/123 without a scheme",
            "httpx://zoom.us/j/1",
        ] {
            assert_eq!(link_in("notes", text), None, "{text}");
        }
    }

    #[test]
    fn a_link_after_a_bare_http_in_the_same_word_is_found() {
        let link = link_in("notes", "http_link:https://zoom.us/j/123").unwrap();
        assert_eq!(link.provider, CallProvider::Zoom);
        assert_eq!(link.url, "https://zoom.us/j/123");
    }

    #[test]
    fn the_url_field_wins_over_the_notes() {
        let mut event = event("Sync");
        event.notes = Some("https://zoom.us/j/1".into());
        event.url = Some("https://meet.google.com/abc-defg-hij".into());
        assert_eq!(
            call_link(&event).unwrap().provider,
            CallProvider::GoogleMeet
        );
    }

    #[test]
    fn a_reminder_shows_once_at_the_lead_time() {
        let mut scheduler = ReminderScheduler::default();
        let meetings = [meeting("sync", 100)];
        assert_eq!(scheduler.poll(&meetings, 98 * MINUTE, MINUTE), None);
        assert_eq!(
            scheduler.poll(&meetings, 99 * MINUTE, MINUTE),
            Some(ReminderUpdate::Show(meetings[0].clone()))
        );
        assert_eq!(scheduler.poll(&meetings, 99 * MINUTE + 500, MINUTE), None);
        scheduler.answered(&meetings[0].occurrence());
        assert_eq!(scheduler.poll(&meetings, 100 * MINUTE, MINUTE), None);
    }

    #[test]
    fn joining_elsewhere_before_the_lead_time_never_reminds() {
        let mut scheduler = ReminderScheduler::default();
        let meetings = [meeting("sync", 100)];
        assert_eq!(scheduler.joined_elsewhere(&meetings[0]), None);
        // The occurrence was joined already: its lead time, start, and late
        // grace never show a reminder.
        assert_eq!(scheduler.poll(&meetings, 99 * MINUTE, MINUTE), None);
        assert_eq!(scheduler.poll(&meetings, 100 * MINUTE, MINUTE), None);
        assert_eq!(scheduler.poll(&meetings, 104 * MINUTE, MINUTE), None);
        // A moved meeting is a new occurrence, which may remind again.
        let moved = [meeting("sync", 110)];
        assert!(matches!(
            scheduler.poll(&moved, 109 * MINUTE, MINUTE),
            Some(ReminderUpdate::Show(_))
        ));
    }

    #[test]
    fn joining_elsewhere_while_showing_withdraws_it_for_good() {
        let mut scheduler = ReminderScheduler::default();
        let meetings = [meeting("sync", 100)];
        assert!(matches!(
            scheduler.poll(&meetings, 99 * MINUTE, MINUTE),
            Some(ReminderUpdate::Show(_))
        ));
        assert_eq!(
            scheduler.joined_elsewhere(&meetings[0]),
            Some(meetings[0].occurrence())
        );
        // Nothing shows, and the answered occurrence never comes back.
        assert_eq!(scheduler.poll(&meetings, 99 * MINUTE + 500, MINUTE), None);
    }

    #[test]
    fn at_start_reminds_when_the_meeting_begins() {
        let mut scheduler = ReminderScheduler::default();
        let meetings = [meeting("sync", 100)];
        assert_eq!(scheduler.poll(&meetings, 100 * MINUTE - 1, 0), None);
        assert!(matches!(
            scheduler.poll(&meetings, 100 * MINUTE, 0),
            Some(ReminderUpdate::Show(_))
        ));
    }

    #[test]
    fn waking_shortly_after_the_start_still_reminds_but_not_much_later() {
        let meetings = [meeting("sync", 100)];
        let mut woke_soon = ReminderScheduler::default();
        assert_eq!(woke_soon.poll(&meetings, 90 * MINUTE, MINUTE), None);
        // Asleep through the lead time and the start.
        assert!(matches!(
            woke_soon.poll(&meetings, 103 * MINUTE, MINUTE),
            Some(ReminderUpdate::Show(_))
        ));
        let mut woke_late = ReminderScheduler::default();
        assert_eq!(woke_late.poll(&meetings, 90 * MINUTE, MINUTE), None);
        assert_eq!(woke_late.poll(&meetings, 106 * MINUTE, MINUTE), None);
    }

    #[test]
    fn a_showing_reminder_closes_when_its_meeting_is_cancelled_or_long_started() {
        let mut scheduler = ReminderScheduler::default();
        let meetings = vec![meeting("sync", 100)];
        assert!(matches!(
            scheduler.poll(&meetings, 99 * MINUTE, MINUTE),
            Some(ReminderUpdate::Show(_))
        ));
        // Cancelled: the filter drops it from the list.
        assert_eq!(
            scheduler.poll(&[], 99 * MINUTE + 1_000, MINUTE),
            Some(ReminderUpdate::Withdraw("sync@6000000".into()))
        );
        assert_eq!(scheduler.poll(&meetings, 99 * MINUTE + 2_000, MINUTE), None);

        // Unanswered, it closes a minute after the start, with the capsule.
        let mut expiring = ReminderScheduler::default();
        expiring.poll(&meetings, 99 * MINUTE, MINUTE);
        assert_eq!(expiring.poll(&meetings, 101 * MINUTE - 1, MINUTE), None);
        assert_eq!(
            expiring.poll(&meetings, 101 * MINUTE, MINUTE),
            Some(ReminderUpdate::Withdraw("sync@6000000".into()))
        );
    }

    #[test]
    fn an_overlapping_meeting_waits_for_the_showing_reminder() {
        let mut scheduler = ReminderScheduler::default();
        let meetings = vec![meeting("first", 100), meeting("second", 100)];
        assert!(matches!(
            scheduler.poll(&meetings, 99 * MINUTE, MINUTE),
            Some(ReminderUpdate::Show(shown)) if shown.id == "first"
        ));
        // The second is due too, but never replaces the first on screen.
        for second in 1..=119 {
            assert_eq!(
                scheduler.poll(&meetings, 99 * MINUTE + second * 1_000, MINUTE),
                None
            );
        }
        assert_eq!(
            scheduler.poll(&meetings, 101 * MINUTE, MINUTE),
            Some(ReminderUpdate::Withdraw("first@6000000".into()))
        );
        assert!(matches!(
            scheduler.poll(&meetings, 101 * MINUTE + 1_000, MINUTE),
            Some(ReminderUpdate::Show(shown)) if shown.id == "second"
        ));

        // Answering the first shows the second right away.
        let mut answering = ReminderScheduler::default();
        answering.poll(&meetings, 99 * MINUTE, MINUTE);
        answering.answered("first@6000000");
        assert!(matches!(
            answering.poll(&meetings, 99 * MINUTE + 1_000, MINUTE),
            Some(ReminderUpdate::Show(shown)) if shown.id == "second"
        ));
    }

    #[test]
    fn a_late_reminder_stays_up_at_least_half_a_minute() {
        assert_eq!(reminder_until_ms(100 * MINUTE, 99 * MINUTE), 101 * MINUTE);
        assert_eq!(
            reminder_until_ms(100 * MINUTE, 104 * MINUTE),
            104 * MINUTE + 30_000
        );
    }

    #[test]
    fn a_moved_meeting_is_reminded_at_its_new_time() {
        let mut scheduler = ReminderScheduler::default();
        let original = vec![meeting("sync", 100)];
        assert!(matches!(
            scheduler.poll(&original, 99 * MINUTE, MINUTE),
            Some(ReminderUpdate::Show(_))
        ));
        let moved = vec![meeting("sync", 160)];
        assert_eq!(
            scheduler.poll(&moved, 99 * MINUTE + 500, MINUTE),
            Some(ReminderUpdate::Withdraw(original[0].occurrence()))
        );
        assert_eq!(scheduler.poll(&moved, 120 * MINUTE, MINUTE), None);
        assert_eq!(
            scheduler.poll(&moved, 159 * MINUTE, MINUTE),
            Some(ReminderUpdate::Show(moved[0].clone()))
        );
    }

    #[test]
    fn back_to_back_meetings_each_remind() {
        let mut scheduler = ReminderScheduler::default();
        let meetings = vec![meeting("first", 100), meeting("second", 130)];
        assert!(matches!(
            scheduler.poll(&meetings, 99 * MINUTE, MINUTE),
            Some(ReminderUpdate::Show(shown)) if shown.id == "first"
        ));
        scheduler.answered("first@6000000");
        assert!(matches!(
            scheduler.poll(&meetings, 129 * MINUTE, MINUTE),
            Some(ReminderUpdate::Show(shown)) if shown.id == "second"
        ));
    }

    #[test]
    fn reminded_occurrences_are_forgotten_after_they_end() {
        let mut scheduler = ReminderScheduler::default();
        let meetings = vec![meeting("sync", 100)];
        scheduler.poll(&meetings, 99 * MINUTE, MINUTE);
        scheduler.answered(&meetings[0].occurrence());
        scheduler.poll(&[], 400 * MINUTE, MINUTE);
        assert!(scheduler.reminded.is_empty());
    }

    #[test]
    fn turning_reminders_off_withdraws_the_showing_one() {
        let mut scheduler = ReminderScheduler::default();
        let meetings = vec![meeting("sync", 100)];
        scheduler.poll(&meetings, 99 * MINUTE, MINUTE);
        assert_eq!(scheduler.clear(), Some(meetings[0].occurrence()));
        assert_eq!(scheduler.clear(), None);
        // Already reminded: turning them back on doesn't show it again.
        assert_eq!(scheduler.poll(&meetings, 99 * MINUTE + 500, MINUTE), None);
    }

    #[test]
    fn minutes_until_rounds_up_and_stops_at_the_start() {
        assert_eq!(minutes_until(100 * MINUTE, 99 * MINUTE), 1);
        assert_eq!(minutes_until(100 * MINUTE, 99 * MINUTE + 1), 1);
        assert_eq!(minutes_until(100 * MINUTE, 95 * MINUTE - 1), 6);
        assert_eq!(minutes_until(100 * MINUTE, 100 * MINUTE), 0);
        assert_eq!(minutes_until(100 * MINUTE, 103 * MINUTE), 0);
    }

    #[test]
    fn a_recorded_meeting_app_names_its_service_exactly() {
        use crate::meeting::detection::MeetingSource;
        for (app, provider) in [
            (MeetingSource::Zoom.label(), CallProvider::Zoom),
            (MeetingSource::GoogleMeet.label(), CallProvider::GoogleMeet),
            (MeetingSource::Teams.label(), CallProvider::Teams),
            (MeetingSource::SlackHuddle.label(), CallProvider::Slack),
            ("Slack", CallProvider::Slack),
            ("Webex", CallProvider::Webex),
            ("us.zoom.xos", CallProvider::Zoom),
            ("zoom.us", CallProvider::Zoom),
            ("us02web.zoom.us", CallProvider::Zoom),
            ("www.zoom.us", CallProvider::Zoom),
            ("meet.google.com", CallProvider::GoogleMeet),
            ("teams.microsoft.com", CallProvider::Teams),
            ("teams.cloud.microsoft", CallProvider::Teams),
            ("app.slack.com", CallProvider::Slack),
            ("acme.webex.com", CallProvider::Webex),
        ] {
            assert_eq!(CallProvider::from_meeting_app(app), Some(provider), "{app}");
        }
        for app in [
            MeetingSource::FaceTime.label(),
            MeetingSource::Discord.label(),
            MeetingSource::WhatsApp.label(),
            "zoominfo.com",
            "notzoom.us",
            "zoom.us.example.com",
            "livestreams.example",
            "Zoom Rooms",
            "Teams",
            "google.com",
            "Google Chrome",
            "",
        ] {
            assert_eq!(CallProvider::from_meeting_app(app), None, "{app}");
        }
    }

    fn linked(id: &str, start_minute: i64, provider: CallProvider) -> CalendarMeeting {
        let mut meeting = meeting(id, start_minute);
        meeting.link = Some(CallLink {
            provider,
            url: "https://example.test/call".into(),
        });
        meeting
    }

    fn matched(
        meetings: &[CalendarMeeting],
        now_ms: i64,
        provider: Option<CallProvider>,
    ) -> Option<String> {
        match_active_meeting(meetings, now_ms, provider).map(|meeting| meeting.id.clone())
    }

    #[test]
    fn a_call_matches_the_one_meeting_its_link_names() {
        let meetings = [
            meeting("no-link", 100),
            linked("zoom", 100, CallProvider::Zoom),
            linked("meet", 100, CallProvider::GoogleMeet),
        ];
        assert_eq!(
            matched(&meetings, 101 * MINUTE, Some(CallProvider::Zoom)).as_deref(),
            Some("zoom")
        );
        assert_eq!(
            matched(&meetings, 101 * MINUTE, Some(CallProvider::GoogleMeet)).as_deref(),
            Some("meet")
        );
        // Without a provider the overlap is ambiguous, never a guess.
        assert_eq!(matched(&meetings, 101 * MINUTE, None), None);
    }

    #[test]
    fn a_link_wins_even_when_another_meeting_is_already_under_way() {
        let meetings = [
            meeting("in-person", 90),
            linked("zoom", 105, CallProvider::Zoom),
        ];
        assert_eq!(
            matched(&meetings, 100 * MINUTE, Some(CallProvider::Zoom)).as_deref(),
            Some("zoom")
        );
    }

    #[test]
    fn one_active_or_starting_meeting_matches_without_a_provider() {
        let meetings = [meeting("sync", 100)];
        // In progress.
        assert_eq!(
            matched(&meetings, 100 * MINUTE, None).as_deref(),
            Some("sync")
        );
        assert_eq!(
            matched(&meetings, 129 * MINUTE, None).as_deref(),
            Some("sync")
        );
        // About to start, up to the fifteen-minute lead.
        assert_eq!(
            matched(&meetings, 90 * MINUTE, None).as_deref(),
            Some("sync")
        );
        assert_eq!(
            matched(&meetings, 85 * MINUTE, None).as_deref(),
            Some("sync")
        );
        assert_eq!(matched(&meetings, 85 * MINUTE - 1, None), None);
        // Ended: an old meeting never titles a new call.
        assert_eq!(matched(&meetings, 130 * MINUTE + 1, None), None);
    }

    #[test]
    fn a_meeting_linked_to_another_service_never_matches() {
        let meetings = [linked("meet", 100, CallProvider::GoogleMeet)];
        assert_eq!(
            matched(&meetings, 101 * MINUTE, Some(CallProvider::Zoom)),
            None
        );
        // Two meetings of another service are still nothing to a Zoom call.
        let meetings = [
            linked("meet-a", 100, CallProvider::GoogleMeet),
            linked("meet-b", 100, CallProvider::GoogleMeet),
        ];
        assert_eq!(
            matched(&meetings, 101 * MINUTE, Some(CallProvider::Zoom)),
            None
        );
    }

    #[test]
    fn a_linkless_meeting_matches_a_call_only_when_nothing_contradicts_it() {
        // The Zoom call's own event isn't in the calendar read: the one
        // unlinked meeting is all there is, so it may name the call.
        let meetings = [meeting("workshop", 100)];
        assert_eq!(
            matched(&meetings, 101 * MINUTE, Some(CallProvider::Zoom)).as_deref(),
            Some("workshop")
        );
        // A Google Meet event rules itself out; the unlinked one remains.
        let meetings = [
            linked("meet", 100, CallProvider::GoogleMeet),
            meeting("workshop", 100),
        ];
        assert_eq!(
            matched(&meetings, 101 * MINUTE, Some(CallProvider::Zoom)).as_deref(),
            Some("workshop")
        );
    }

    #[test]
    fn two_overlapping_meetings_leave_an_unlinked_call_unmatched() {
        let meetings = [meeting("design", 100), meeting("standup", 100)];
        assert_eq!(matched(&meetings, 101 * MINUTE, None), None);
        // Nor does a provider with no matching link pick one of them.
        assert_eq!(
            matched(&meetings, 101 * MINUTE, Some(CallProvider::Teams)),
            None
        );
    }

    #[test]
    fn a_meeting_in_progress_wins_over_one_starting_soon() {
        let meetings = [meeting("now", 95), meeting("next", 110)];
        assert_eq!(
            matched(&meetings, 100 * MINUTE, None).as_deref(),
            Some("now")
        );
        // Two in progress at once are still ambiguous.
        let meetings = [
            meeting("now-a", 95),
            meeting("now-b", 95),
            meeting("next", 110),
        ];
        assert_eq!(matched(&meetings, 100 * MINUTE, None), None);
    }

    #[test]
    fn excluded_calendars_never_match_a_call() {
        let mut personal = event("Personal sync");
        personal.calendar = "personal".into();
        personal.url = Some("https://zoom.us/j/81234567890".into());
        let included = meetings(&[personal], false, |calendar| calendar != "personal");
        assert!(included.is_empty());
        assert_eq!(
            matched(&included, 101 * MINUTE, Some(CallProvider::Zoom)),
            None
        );
    }
}
