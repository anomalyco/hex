//! Known desktop call services, browser call domains, URL path guards, and
//! provider key mappings for meeting detection.

use serde::{Deserialize, Serialize};
use url::Url;

use crate::app_settings::{KNOWN_MEETING_PROVIDERS, MORE_MEETING_PROVIDERS};

/// Websites whose pages are calls whenever a browser holds the microphone on
/// them. Google Meet and path-guarded sites are matched in [`site_call`].
/// Teams pages are the Microsoft Teams app's service, so they carry its
/// provider key rather than one of their own (see [`provider_key_for_site`]).
const CALL_SITES: &[(&str, MeetingSource)] = &[
    ("banshee.app", MeetingSource::Banshee),
    ("web.whatsapp.com", MeetingSource::WhatsApp),
    ("app.v2.gather.town", MeetingSource::Gather),
    ("app.gather.town", MeetingSource::Gather),
    ("teams.microsoft.com", MeetingSource::Teams),
    ("teams.cloud.microsoft", MeetingSource::Teams),
    ("teams.live.com", MeetingSource::Teams),
];

/// The other flat-host call websites Hex names, with the label an offer's "…"
/// saves as that site's provider. FaceTime pages have their own choice, shown
/// apart from the app's name.
const MORE_CALL_SITES: &[(&str, MeetingSource, &str)] = &[
    (
        "voice.google.com",
        MeetingSource::GoogleVoice,
        "Google Voice",
    ),
    ("messenger.com", MeetingSource::Messenger, "Messenger"),
    (
        "facetime.apple.com",
        MeetingSource::FaceTime,
        "FaceTime (web)",
    ),
    ("web.groupme.com", MeetingSource::GroupMe, "GroupMe"),
];

#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum MeetingSource {
    Manual,
    GoogleMeet,
    Banshee,
    Zoom,
    Teams,
    SlackHuddle,
    FaceTime,
    WhatsApp,
    Gather,
    Discord,
    BrowserCall,
    // Appended in order so existing generated keys stay unchanged.
    Signal,
    Telegram,
    WeChat,
    Line,
    Webex,
    Element,
    Phone,
    GoogleVoice,
    Messenger,
    GroupMe,
    Tuple,
    RingCentral,
    Dialpad,
    GoTo,
    EightByEight,
    TencentMeeting,
    VoovMeeting,
    Feishu,
    Lark,
    DingTalk,
    WeCom,
    Aircall,
    Quo,
    Mattermost,
    NextcloudTalk,
    Viber,
    KakaoTalk,
    Zalo,
    Roam,
    Whereby,
    Jitsi,
    CalVideo,
    BraveTalk,
    Daily,
    LiveKit,
    GoogleChat,
    DoxyMe,
    SimplePractice,
    BigBlueButton,
    Gong,
    CoderPad,
    Karat,
    Inline,
}

impl MeetingSource {
    pub fn label(self) -> &'static str {
        match self {
            Self::Manual => "Meeting",
            Self::GoogleMeet => "Google Meet",
            Self::Banshee => "Banshee",
            Self::Zoom => "Zoom",
            Self::Teams => "Microsoft Teams",
            Self::SlackHuddle => "Slack huddle",
            Self::FaceTime => "FaceTime",
            Self::WhatsApp => "WhatsApp",
            Self::Gather => "Gather",
            Self::Discord => "Discord",
            Self::BrowserCall => "Browser call",
            Self::Signal => "Signal",
            Self::Telegram => "Telegram",
            Self::WeChat => "WeChat",
            Self::Line => "LINE",
            Self::Webex => "Webex",
            Self::Element => "Element",
            Self::Phone => "Phone",
            Self::GoogleVoice => "Google Voice",
            Self::Messenger => "Messenger",
            Self::GroupMe => "GroupMe",
            Self::Tuple => "Tuple",
            Self::RingCentral => "RingCentral",
            Self::Dialpad => "Dialpad",
            Self::GoTo => "GoTo",
            Self::EightByEight => "8x8 Work",
            Self::TencentMeeting => "Tencent Meeting",
            Self::VoovMeeting => "VooV Meeting",
            Self::Feishu => "Feishu",
            Self::Lark => "Lark",
            Self::DingTalk => "DingTalk",
            Self::WeCom => "WeCom",
            Self::Aircall => "Aircall",
            Self::Quo => "Quo",
            Self::Mattermost => "Mattermost",
            Self::NextcloudTalk => "Nextcloud Talk",
            Self::Viber => "Viber",
            Self::KakaoTalk => "KakaoTalk",
            Self::Zalo => "Zalo",
            Self::Roam => "Roam",
            Self::Whereby => "Whereby",
            Self::Jitsi => "Jitsi Meet",
            Self::CalVideo => "Cal.com Video",
            Self::BraveTalk => "Brave Talk",
            Self::Daily => "Daily",
            Self::LiveKit => "LiveKit Meet",
            Self::GoogleChat => "Google Chat",
            Self::DoxyMe => "Doxy.me",
            Self::SimplePractice => "SimplePractice",
            Self::BigBlueButton => "BigBlueButton",
            Self::Gong => "Gong",
            Self::CoderPad => "CoderPad",
            Self::Karat => "Karat",
            Self::Inline => "Inline",
        }
    }

    pub(super) fn is_web_only(self) -> bool {
        matches!(
            self,
            Self::BrowserCall
                | Self::GoogleMeet
                | Self::Banshee
                | Self::GoogleVoice
                | Self::Messenger
                | Self::GroupMe
                | Self::Whereby
                | Self::Jitsi
                | Self::CalVideo
                | Self::BraveTalk
                | Self::Daily
                | Self::LiveKit
                | Self::GoogleChat
                | Self::DoxyMe
                | Self::SimplePractice
                | Self::BigBlueButton
                | Self::Gong
                | Self::CoderPad
                | Self::Karat
        )
    }
}

/// Whether `source` (on `site`, when on the web) needs the longer (~20 s)
/// stability threshold to avoid offering on voice notes, solo clips, or idle
/// spaces. Element Call's standalone web room (`call.element.io`) is a
/// dedicated call surface without voice messages, so it uses the short 2 s
/// threshold while Element's desktop chat app keeps 20 s. Slack's desktop app
/// holds the microphone for its audio clips too (#4166), so it keeps 20 s,
/// while a Slack web page counts only on a huddle address and keeps 2 s.
pub(super) fn requires_long_stability(source: MeetingSource, site: Option<&str>) -> bool {
    if source == MeetingSource::Element && site == Some("call.element.io") {
        return false;
    }
    if source == MeetingSource::SlackHuddle {
        return site != Some("app.slack.com");
    }
    matches!(
        source,
        MeetingSource::BrowserCall
            | MeetingSource::WhatsApp
            | MeetingSource::Gather
            | MeetingSource::Signal
            | MeetingSource::Telegram
            | MeetingSource::WeChat
            | MeetingSource::Line
            | MeetingSource::Element
            | MeetingSource::Messenger
            | MeetingSource::GroupMe
            | MeetingSource::Feishu
            | MeetingSource::Lark
            | MeetingSource::DingTalk
            | MeetingSource::WeCom
            | MeetingSource::Mattermost
            | MeetingSource::NextcloudTalk
            | MeetingSource::Viber
            | MeetingSource::KakaoTalk
            | MeetingSource::Zalo
            | MeetingSource::Roam
            | MeetingSource::GoogleChat
            | MeetingSource::Inline
    )
}

/// The desktop call service and default call title for `canonical_bundle`.
pub(super) fn desktop_call_app(canonical_bundle: &str) -> Option<(MeetingSource, &'static str)> {
    Some(match canonical_bundle {
        "us.zoom.xos" => (MeetingSource::Zoom, "Zoom meeting"),
        "com.microsoft.teams2" => (MeetingSource::Teams, "Microsoft Teams meeting"),
        "com.tinyspeck.slackmacgap" => (MeetingSource::SlackHuddle, "Slack huddle"),
        "com.apple.FaceTime" => (MeetingSource::FaceTime, "FaceTime call"),
        "net.whatsapp.WhatsApp" => (MeetingSource::WhatsApp, "WhatsApp call"),
        "com.gather.GatherV2" => (MeetingSource::Gather, "Gather call"),
        "com.hnc.Discord" => (MeetingSource::Discord, "Discord call"),
        "org.whispersystems.signal-desktop" => (MeetingSource::Signal, "Signal call"),
        "ru.keepcoder.Telegram" => (MeetingSource::Telegram, "Telegram call"),
        "com.tencent.xinWeChat" => (MeetingSource::WeChat, "WeChat call"),
        "jp.naver.line.mac" => (MeetingSource::Line, "LINE call"),
        "com.webex.meetingmanager" => (MeetingSource::Webex, "Webex meeting"),
        "im.riot.app" => (MeetingSource::Element, "Element call"),
        "com.apple.mobilephone" => (MeetingSource::Phone, "Phone call"),
        "app.tuple.app" => (MeetingSource::Tuple, "Tuple call"),
        "com.ringcentral.glip" => (MeetingSource::RingCentral, "RingCentral call"),
        "com.electron.dialpad" => (MeetingSource::Dialpad, "Dialpad call"),
        "com.logmein.goto" => (MeetingSource::GoTo, "GoTo meeting"),
        "com.electron.8x8---virtual-office" => (MeetingSource::EightByEight, "8x8 Work call"),
        "com.tencent.meeting" => (MeetingSource::TencentMeeting, "Tencent Meeting call"),
        "com.tencent.tencentmeeting" => (MeetingSource::VoovMeeting, "VooV Meeting call"),
        "com.electron.lark" => (MeetingSource::Feishu, "Feishu call"),
        "com.larksuite.larkApp" => (MeetingSource::Lark, "Lark call"),
        "com.alibaba.DingTalkMac" => (MeetingSource::DingTalk, "DingTalk call"),
        "com.tencent.WeWorkMac" => (MeetingSource::WeCom, "WeCom call"),
        "io.aircall.workspace" => (MeetingSource::Aircall, "Aircall call"),
        "ca.illusive.openphone" => (MeetingSource::Quo, "Quo call"),
        "Mattermost.Desktop" => (MeetingSource::Mattermost, "Mattermost call"),
        "com.nextcloud.talk.mac" => (MeetingSource::NextcloudTalk, "Nextcloud Talk call"),
        "com.viber.osx" => (MeetingSource::Viber, "Viber call"),
        "com.kakao.KakaoTalkMac" => (MeetingSource::KakaoTalk, "KakaoTalk call"),
        "com.vng.zalo" => (MeetingSource::Zalo, "Zalo call"),
        "inc.wonder.roam" => (MeetingSource::Roam, "Roam call"),
        "chat.inline.InlineMac" => (MeetingSource::Inline, "Inline call"),
        _ => return None,
    })
}

pub(super) fn known_provider_label(key: &str) -> Option<&'static str> {
    direct_provider_label(key).or_else(|| {
        let mapped = provider_key_for_site(key);
        (mapped != key)
            .then(|| direct_provider_label(mapped))
            .flatten()
    })
}

fn direct_provider_label(key: &str) -> Option<&'static str> {
    KNOWN_MEETING_PROVIDERS
        .iter()
        .find(|(known, _)| *known == key)
        .map(|(_, label)| *label)
        .or_else(|| {
            CALL_SITES
                .iter()
                .find(|(host, _)| *host == key)
                .map(|(_, source)| source.label())
        })
        .or_else(|| {
            MORE_MEETING_PROVIDERS
                .iter()
                .find(|(known, _)| *known == key)
                .map(|(_, label)| *label)
        })
        .or_else(|| {
            MORE_CALL_SITES
                .iter()
                .find(|(host, _, _)| *host == key)
                .map(|(_, _, label)| *label)
        })
        .or_else(|| is_webex_host(key).then_some(MeetingSource::Webex.label()))
}

/// The provider key a website's calls use. Web surfaces of desktop call apps
/// (Teams, Zoom, Slack huddles, Element Call, RingCentral, Dialpad, GoTo,
/// 8x8, Tencent Meeting, VooV, Feishu, Lark, DingTalk, Aircall, Quo, Roam)
/// share their desktop app's provider key so one policy covers both.
pub(crate) fn provider_key_for_site(host: &str) -> &str {
    let trimmed = host.trim_end_matches('.');
    let normalized = trimmed.strip_prefix("www.").unwrap_or(trimmed);
    if matches_ignore_case(
        normalized,
        &[
            "teams.microsoft.com",
            "teams.cloud.microsoft",
            "teams.live.com",
        ],
    ) {
        "com.microsoft.teams2"
    } else if is_zoom_host(normalized) {
        "us.zoom.xos"
    } else if normalized.eq_ignore_ascii_case("app.slack.com") {
        "com.tinyspeck.slackmacgap"
    } else if normalized.eq_ignore_ascii_case("call.element.io") {
        "im.riot.app"
    } else if matches_ignore_case(normalized, &["v.ringcentral.com", "app.ringcentral.com"]) {
        "com.ringcentral.glip"
    } else if normalized.eq_ignore_ascii_case("meetings.dialpad.com") {
        "com.electron.dialpad"
    } else if matches_ignore_case(
        normalized,
        &[
            "goto.com",
            "app.goto.com",
            "meet.goto.com",
            "global.gotomeeting.com",
        ],
    ) {
        "com.logmein.goto"
    } else if matches_ignore_case(normalized, &["work.8x8.com", "8x8.vc"]) {
        "com.electron.8x8---virtual-office"
    } else if normalized.eq_ignore_ascii_case("meeting.tencent.com") {
        "com.tencent.meeting"
    } else if normalized.eq_ignore_ascii_case("voovmeeting.com") {
        "com.tencent.tencentmeeting"
    } else if matches_ignore_case(
        normalized,
        &["feishu.cn", "vc.feishu.cn", "meetings.feishu.cn"],
    ) {
        "com.electron.lark"
    } else if is_lark_host(normalized) {
        "com.larksuite.larkApp"
    } else if normalized.eq_ignore_ascii_case("meeting.dingtalk.com") {
        "com.alibaba.DingTalkMac"
    } else if matches_ignore_case(normalized, &["workspace.aircall.io", "phone.aircall.io"]) {
        "io.aircall.workspace"
    } else if matches_ignore_case(normalized, &["my.quo.com", "my.openphone.com"]) {
        "ca.illusive.openphone"
    } else if normalized.eq_ignore_ascii_case("ro.am") {
        "inc.wonder.roam"
    } else if is_whereby_host(trimmed) {
        "whereby.com"
    } else if is_daily_room_host(trimmed) {
        "daily.co"
    } else if is_doxy_host(trimmed) {
        "doxy.me"
    } else if is_gong_app_host(trimmed) {
        "gong.io"
    } else {
        host
    }
}

/// A website host as a site key: lowercase, without `www.`, and a Webex
/// subdomain as `webex.com`, so one choice covers every Webex page.
pub(super) fn call_site_host(host: &str) -> String {
    let host = site_host(host);
    if is_webex_host(&host) {
        "webex.com".into()
    } else {
        host
    }
}

fn site_host(host: &str) -> String {
    let lower = host.trim_end_matches('.').to_ascii_lowercase();
    lower.strip_prefix("www.").unwrap_or(&lower).to_owned()
}

fn is_webex_host(host: &str) -> bool {
    let lower = host.to_ascii_lowercase();
    lower == "webex.com" || lower.ends_with(".webex.com")
}

fn is_zoom_host(host: &str) -> bool {
    let lower = host.to_ascii_lowercase();
    lower == "zoom.us"
        || lower.ends_with(".zoom.us")
        || lower == "zoomgov.com"
        || lower.ends_with(".zoomgov.com")
}

fn is_lark_host(host: &str) -> bool {
    let lower = host.to_ascii_lowercase();
    lower == "larksuite.com" || lower.ends_with(".larksuite.com")
}

fn is_whereby_host(raw_host: &str) -> bool {
    let lower = raw_host.to_ascii_lowercase();
    lower == "whereby.com"
        || lower == "www.whereby.com"
        || lower.strip_suffix(".whereby.com").is_some_and(|sub| {
            !sub.is_empty() && !matches!(sub, "docs" | "support" | "blog" | "status" | "help")
        })
}

fn is_daily_room_host(raw_host: &str) -> bool {
    let lower = raw_host.to_ascii_lowercase();
    lower.strip_suffix(".daily.co").is_some_and(|sub| {
        !sub.is_empty()
            && !sub.contains('.')
            && !matches!(
                sub,
                "www" | "docs" | "dashboard" | "api" | "help" | "billing" | "status" | "blog"
            )
    })
}

fn is_doxy_host(raw_host: &str) -> bool {
    let lower = raw_host.to_ascii_lowercase();
    lower == "doxy.me"
        || lower == "www.doxy.me"
        || lower.strip_suffix(".doxy.me").is_some_and(|sub| {
            !sub.is_empty() && !matches!(sub, "help" | "helpcenter" | "status" | "blog" | "docs")
        })
}

fn is_gong_app_host(raw_host: &str) -> bool {
    raw_host
        .to_ascii_lowercase()
        .strip_suffix(".app.gong.io")
        .is_some_and(|sub| !sub.is_empty())
}

fn matches_ignore_case(value: &str, candidates: &[&str]) -> bool {
    candidates
        .iter()
        .any(|candidate| value.eq_ignore_ascii_case(candidate))
}

fn is_auth_segment(segment: Option<&&str>) -> bool {
    segment.is_some_and(|s| {
        matches!(
            s.to_ascii_lowercase().as_str(),
            "login" | "signin" | "sign-in" | "sign_in" | "signup" | "sign-up" | "auth"
        )
    })
}

fn is_jitsi_reserved_segment(segment: &str) -> bool {
    matches!(
        segment.to_ascii_lowercase().as_str(),
        "static"
            | "welcome"
            | "external_api.js"
            | "config.js"
            | "interface_config.js"
            | "http-bind"
            | "css"
            | "js"
            | "images"
            | "sounds"
            | "libs"
    )
}

fn is_zoom_web_call(segments: &[&str]) -> bool {
    if segments.len() < 3 || !segments[0].eq_ignore_ascii_case("wc") {
        return false;
    }
    if segments[1].eq_ignore_ascii_case("join") {
        return true;
    }
    !segments[1].eq_ignore_ascii_case("start")
        && (segments[2].eq_ignore_ascii_case("join") || segments[2].eq_ignore_ascii_case("start"))
}

fn is_element_call_url(url: &Url, segments: &[&str]) -> bool {
    let Some(first) = segments.first() else {
        return false;
    };
    let lower = first.to_ascii_lowercase();
    if matches!(lower.as_str(), "login" | "register" | "static" | "assets") {
        return false;
    }
    if segments.len() == 1 && lower == "room" {
        return url
            .fragment()
            .is_some_and(|frag| !frag.trim_matches('/').is_empty())
            || url
                .query_pairs()
                .any(|(key, value)| key == "roomId" && !value.is_empty());
    }
    true
}

/// The call service and canonical site key for a browser `url`, excluding
/// Google Meet (which carries title/code cleaning of its own). Non-call
/// marketing, booking, login, dashboard, and chat pages return `None`.
pub(super) fn site_call(url: &Url) -> Option<(MeetingSource, String)> {
    let raw_host = url.host_str()?.trim_end_matches('.').to_ascii_lowercase();
    let host = raw_host.strip_prefix("www.").unwrap_or(&raw_host);
    let segments: Vec<&str> = url
        .path_segments()
        .map(|parts| parts.filter(|part| !part.is_empty()).collect())
        .unwrap_or_default();

    if let Some((_, source)) = CALL_SITES.iter().find(|(known, _)| *known == host) {
        return Some((*source, host.to_owned()));
    }
    if is_webex_host(host) {
        return Some((MeetingSource::Webex, "webex.com".into()));
    }
    if let Some((_, source, _)) = MORE_CALL_SITES.iter().find(|(known, _, _)| *known == host) {
        return Some((*source, host.to_owned()));
    }

    // Zoom Web Client (`*.zoom.us/wc/*`, `*.zoomgov.com/wc/*`).
    if is_zoom_host(host) && is_zoom_web_call(&segments) {
        let site = if host == "zoomgov.com" || host.ends_with(".zoomgov.com") {
            "zoomgov.com"
        } else {
            "zoom.us"
        };
        return Some((MeetingSource::Zoom, site.into()));
    }
    // Slack Web Huddles (`app.slack.com/huddle/<team>/<channel>`).
    if host == "app.slack.com" && segments.len() >= 2 && segments[0].eq_ignore_ascii_case("huddle")
    {
        return Some((MeetingSource::SlackHuddle, "app.slack.com".into()));
    }
    // Messenger on Facebook (`facebook.com/messages/*`).
    if (host == "facebook.com" || raw_host == "m.facebook.com")
        && url.path().to_ascii_lowercase().starts_with("/messages/")
    {
        return Some((MeetingSource::Messenger, "messenger.com".into()));
    }
    // Element Call standalone web (`call.element.io`).
    if host == "call.element.io" && is_element_call_url(url, &segments) {
        return Some((MeetingSource::Element, "call.element.io".into()));
    }
    // Whereby (`whereby.com/<room>`, `*.whereby.com/<room>`).
    if is_whereby_host(&raw_host)
        && !segments.is_empty()
        && !matches!(
            segments[0].to_ascii_lowercase().as_str(),
            "information" | "login" | "signup" | "dashboard" | "account" | "user" | "org"
        )
    {
        return Some((MeetingSource::Whereby, "whereby.com".into()));
    }
    // Jitsi Meet (`meet.jit.si/<room>`).
    if host == "meet.jit.si" && !segments.is_empty() && !is_jitsi_reserved_segment(segments[0]) {
        return Some((MeetingSource::Jitsi, "meet.jit.si".into()));
    }
    // 8x8 Meet (`8x8.vc/<tenant>/<room>`) and 8x8 Work (`work.8x8.com`).
    if host == "8x8.vc" && !segments.is_empty() && !is_jitsi_reserved_segment(segments[0]) {
        return Some((MeetingSource::EightByEight, "8x8.vc".into()));
    }
    if host == "work.8x8.com" && !is_auth_segment(segments.first()) {
        return Some((MeetingSource::EightByEight, "work.8x8.com".into()));
    }
    // Cal.com Video (`app.cal.com/video/<uid>`).
    if host == "app.cal.com" && segments.len() >= 2 && segments[0].eq_ignore_ascii_case("video") {
        return Some((MeetingSource::CalVideo, "app.cal.com".into()));
    }
    // Brave Talk (`talk.brave.com/<room>`).
    if host == "talk.brave.com"
        && !segments.is_empty()
        && !matches!(
            segments[0].to_ascii_lowercase().as_str(),
            "premium" | "account" | "login" | "tokens" | "static" | "widget"
        )
    {
        return Some((MeetingSource::BraveTalk, "talk.brave.com".into()));
    }
    // Daily Prebuilt (`<tenant>.daily.co/<room>`).
    if is_daily_room_host(&raw_host) && !segments.is_empty() {
        return Some((MeetingSource::Daily, "daily.co".into()));
    }
    // LiveKit Meet (`meet.livekit.io/rooms/<room>` or `/custom`).
    if host == "meet.livekit.io"
        && ((segments.len() >= 2 && segments[0].eq_ignore_ascii_case("rooms"))
            || (segments.len() == 1 && segments[0].eq_ignore_ascii_case("custom")))
    {
        return Some((MeetingSource::LiveKit, "meet.livekit.io".into()));
    }
    // Google Chat huddles (`chat.google.com` and `mail.google.com/chat*`).
    if host == "chat.google.com"
        || (host == "mail.google.com"
            && segments
                .first()
                .is_some_and(|first| first.eq_ignore_ascii_case("chat")))
    {
        return Some((MeetingSource::GoogleChat, "chat.google.com".into()));
    }
    // Doxy.me (`doxy.me/<room>`, `<clinic>.doxy.me/<room>`).
    if is_doxy_host(&raw_host)
        && !segments.is_empty()
        && !matches!(
            segments[0].to_ascii_lowercase().as_str(),
            "v2" | "site"
                | "sign-in"
                | "signin"
                | "sign-up"
                | "signup"
                | "login"
                | "pricing"
                | "en"
                | "help"
                | "blog"
                | "patients"
                | "providers"
                | "about"
                | "enterprise"
        )
    {
        return Some((MeetingSource::DoxyMe, "doxy.me".into()));
    }
    // SimplePractice Telehealth (`video.simplepractice.com/<token>`).
    if host == "video.simplepractice.com"
        && !segments.is_empty()
        && !matches!(
            segments[0].to_ascii_lowercase().as_str(),
            "connection-test" | "error"
        )
    {
        return Some((
            MeetingSource::SimplePractice,
            "video.simplepractice.com".into(),
        ));
    }
    // Gong Dialer (`*.app.gong.io`).
    if is_gong_app_host(&raw_host)
        && !is_auth_segment(segments.first())
        && !(segments.len() >= 2
            && segments[0].eq_ignore_ascii_case("welcome")
            && segments[1].eq_ignore_ascii_case("sign-in"))
    {
        return Some((MeetingSource::Gong, "gong.io".into()));
    }
    // CoderPad Live (`app.coderpad.io/<pad>`, excluding `/screen` async tests).
    if host == "app.coderpad.io"
        && !segments.is_empty()
        && !matches!(
            segments[0].to_ascii_lowercase().as_str(),
            "screen"
                | "login"
                | "signup"
                | "auth"
                | "dashboard"
                | "pads"
                | "questions"
                | "settings"
                | "users"
        )
    {
        return Some((MeetingSource::CoderPad, "app.coderpad.io".into()));
    }
    // Karat (`app.karat.io/<session>`).
    if host == "app.karat.io"
        && !segments.is_empty()
        && !matches!(
            segments[0].to_ascii_lowercase().as_str(),
            "users" | "login" | "sign_in" | "signin" | "auth"
        )
    {
        return Some((MeetingSource::Karat, "app.karat.io".into()));
    }

    // Companion web surfaces of desktop call apps.
    companion_desktop_site_call(host, &segments)
        // BigBlueButton self-hosted HTML5 client on any institution domain.
        .or_else(|| {
            (segments.len() >= 2
                && segments[0].eq_ignore_ascii_case("html5client")
                && matches!(
                    segments[1].to_ascii_lowercase().as_str(),
                    "join" | "guestwait"
                ))
            .then(|| (MeetingSource::BigBlueButton, call_site_host(host)))
        })
}

fn companion_desktop_site_call(host: &str, segments: &[&str]) -> Option<(MeetingSource, String)> {
    if host == "v.ringcentral.com"
        && segments.len() >= 2
        && segments[0].eq_ignore_ascii_case("join")
    {
        return Some((MeetingSource::RingCentral, "v.ringcentral.com".into()));
    }
    if host == "app.ringcentral.com" && !is_auth_segment(segments.first()) {
        return Some((MeetingSource::RingCentral, "app.ringcentral.com".into()));
    }
    if host == "meetings.dialpad.com"
        && !segments.is_empty()
        && !matches!(
            segments[0].to_ascii_lowercase().as_str(),
            "login" | "signup" | "settings"
        )
    {
        return Some((MeetingSource::Dialpad, "meetings.dialpad.com".into()));
    }
    if (host == "app.goto.com" && !is_auth_segment(segments.first()))
        || (host == "meet.goto.com" && !segments.is_empty())
        || (host == "global.gotomeeting.com"
            && segments.len() >= 2
            && segments[0].eq_ignore_ascii_case("join"))
    {
        return Some((MeetingSource::GoTo, "goto.com".into()));
    }
    if host == "meeting.tencent.com"
        && segments.len() >= 2
        && matches!(segments[0].to_ascii_lowercase().as_str(), "j" | "dm")
    {
        return Some((MeetingSource::TencentMeeting, "meeting.tencent.com".into()));
    }
    if host == "voovmeeting.com" && segments.len() >= 2 && segments[0].eq_ignore_ascii_case("dm") {
        return Some((MeetingSource::VoovMeeting, "voovmeeting.com".into()));
    }
    if host == "vc.feishu.cn" && segments.len() >= 2 && segments[0].eq_ignore_ascii_case("j") {
        return Some((MeetingSource::Feishu, "vc.feishu.cn".into()));
    }
    if host == "meetings.feishu.cn" && !segments.is_empty() {
        return Some((MeetingSource::Feishu, "meetings.feishu.cn".into()));
    }
    if (host == "meetings.larksuite.com" && !segments.is_empty())
        || (is_lark_host(host) && segments.len() >= 2 && segments[0].eq_ignore_ascii_case("j"))
    {
        return Some((MeetingSource::Lark, "larksuite.com".into()));
    }
    if host == "meeting.dingtalk.com"
        && segments.len() >= 2
        && segments[0].eq_ignore_ascii_case("app")
        && segments[1].eq_ignore_ascii_case("room")
    {
        return Some((MeetingSource::DingTalk, "meeting.dingtalk.com".into()));
    }
    if matches!(host, "workspace.aircall.io" | "phone.aircall.io")
        && !is_auth_segment(segments.first())
    {
        return Some((MeetingSource::Aircall, host.to_owned()));
    }
    if matches!(host, "my.quo.com" | "my.openphone.com") && !is_auth_segment(segments.first()) {
        return Some((MeetingSource::Quo, host.to_owned()));
    }
    if host == "ro.am"
        && !segments.first().is_some_and(|s| {
            matches!(
                s.to_ascii_lowercase().as_str(),
                "pricing" | "download" | "about" | "security" | "blog" | "login" | "signin"
            )
        })
    {
        return Some((MeetingSource::Roam, "ro.am".into()));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::super::{
        BROWSER_STABLE_FOR, MeetingPolicy, STABLE_FOR, candidate_from_context,
        candidate_from_microphone, names_call,
    };
    use super::*;
    use crate::app_settings::MeetingProviderChoice;
    use crate::dictation::context::ContextSnapshot;
    use crate::microphone_activity::ActiveMicrophoneApplication;

    fn brave() -> ActiveMicrophoneApplication {
        ActiveMicrophoneApplication {
            pid: 42,
            bundle_id: "com.brave.Browser".into(),
            name: "Brave Browser".into(),
        }
    }

    fn browser_context(url: &str) -> ContextSnapshot {
        ContextSnapshot {
            application: Some("Brave Browser".into()),
            browser_url: Some(Url::parse(url).unwrap()),
            window_title: Some("Call".into()),
            ..Default::default()
        }
    }

    #[test]
    fn tier1_desktop_apps_detect_with_expected_provider_title_and_stability() {
        for (bundle_id, source, canonical, label, call_title, stability) in [
            (
                "com.ringcentral.glip",
                MeetingSource::RingCentral,
                "com.ringcentral.glip",
                "RingCentral",
                "RingCentral call",
                STABLE_FOR,
            ),
            (
                "RingCentralVideo.exe",
                MeetingSource::RingCentral,
                "com.ringcentral.glip",
                "RingCentral",
                "RingCentral call",
                STABLE_FOR,
            ),
            (
                "com.electron.dialpad",
                MeetingSource::Dialpad,
                "com.electron.dialpad",
                "Dialpad",
                "Dialpad call",
                STABLE_FOR,
            ),
            (
                "dialpad.exe",
                MeetingSource::Dialpad,
                "com.electron.dialpad",
                "Dialpad",
                "Dialpad call",
                STABLE_FOR,
            ),
            (
                "com.logmein.goto",
                MeetingSource::GoTo,
                "com.logmein.goto",
                "GoTo",
                "GoTo meeting",
                STABLE_FOR,
            ),
            (
                "com.logmein.GoToMeeting",
                MeetingSource::GoTo,
                "com.logmein.goto",
                "GoTo",
                "GoTo meeting",
                STABLE_FOR,
            ),
            (
                "g2mcomm.exe",
                MeetingSource::GoTo,
                "com.logmein.goto",
                "GoTo",
                "GoTo meeting",
                STABLE_FOR,
            ),
            (
                "com.electron.8x8---virtual-office",
                MeetingSource::EightByEight,
                "com.electron.8x8---virtual-office",
                "8x8 Work",
                "8x8 Work call",
                STABLE_FOR,
            ),
            (
                "8x8 Work.exe",
                MeetingSource::EightByEight,
                "com.electron.8x8---virtual-office",
                "8x8 Work",
                "8x8 Work call",
                STABLE_FOR,
            ),
            (
                "com.tencent.meeting",
                MeetingSource::TencentMeeting,
                "com.tencent.meeting",
                "Tencent Meeting",
                "Tencent Meeting call",
                STABLE_FOR,
            ),
            (
                "wemeetapp",
                MeetingSource::TencentMeeting,
                "com.tencent.meeting",
                "Tencent Meeting",
                "Tencent Meeting call",
                STABLE_FOR,
            ),
            (
                "com.tencent.wemeet",
                MeetingSource::TencentMeeting,
                "com.tencent.meeting",
                "Tencent Meeting",
                "Tencent Meeting call",
                STABLE_FOR,
            ),
            (
                "com.tencent.tencentmeeting",
                MeetingSource::VoovMeeting,
                "com.tencent.tencentmeeting",
                "VooV Meeting",
                "VooV Meeting call",
                STABLE_FOR,
            ),
            (
                "voovmeetingapp.exe",
                MeetingSource::VoovMeeting,
                "com.tencent.tencentmeeting",
                "VooV Meeting",
                "VooV Meeting call",
                STABLE_FOR,
            ),
            (
                "com.electron.lark",
                MeetingSource::Feishu,
                "com.electron.lark",
                "Feishu",
                "Feishu call",
                BROWSER_STABLE_FOR,
            ),
            (
                "com.bytedance.lark.helper",
                MeetingSource::Feishu,
                "com.electron.lark",
                "Feishu",
                "Feishu call",
                BROWSER_STABLE_FOR,
            ),
            (
                "bytedance-feishu",
                MeetingSource::Feishu,
                "com.electron.lark",
                "Feishu",
                "Feishu call",
                BROWSER_STABLE_FOR,
            ),
            (
                "video_conference_sdk.exe",
                MeetingSource::Feishu,
                "com.electron.lark",
                "Feishu",
                "Feishu call",
                BROWSER_STABLE_FOR,
            ),
            (
                "com.larksuite.larkApp",
                MeetingSource::Lark,
                "com.larksuite.larkApp",
                "Lark",
                "Lark call",
                BROWSER_STABLE_FOR,
            ),
            (
                "com.larksuite.macos.lark",
                MeetingSource::Lark,
                "com.larksuite.larkApp",
                "Lark",
                "Lark call",
                BROWSER_STABLE_FOR,
            ),
            (
                "bytedance-lark",
                MeetingSource::Lark,
                "com.larksuite.larkApp",
                "Lark",
                "Lark call",
                BROWSER_STABLE_FOR,
            ),
            (
                "com.alibaba.DingTalkMac",
                MeetingSource::DingTalk,
                "com.alibaba.DingTalkMac",
                "DingTalk",
                "DingTalk call",
                BROWSER_STABLE_FOR,
            ),
            (
                "com.alibaba.DingTalk-Helper",
                MeetingSource::DingTalk,
                "com.alibaba.DingTalkMac",
                "DingTalk",
                "DingTalk call",
                BROWSER_STABLE_FOR,
            ),
            (
                "5ZSL2CJU2T.com.dingtalk.mac",
                MeetingSource::DingTalk,
                "com.alibaba.DingTalkMac",
                "DingTalk",
                "DingTalk call",
                BROWSER_STABLE_FOR,
            ),
            (
                "com.alibabainc.dingtalk",
                MeetingSource::DingTalk,
                "com.alibaba.DingTalkMac",
                "DingTalk",
                "DingTalk call",
                BROWSER_STABLE_FOR,
            ),
            (
                "com.tencent.WeWorkMac",
                MeetingSource::WeCom,
                "com.tencent.WeWorkMac",
                "WeCom",
                "WeCom call",
                BROWSER_STABLE_FOR,
            ),
            (
                "WXWork.exe",
                MeetingSource::WeCom,
                "com.tencent.WeWorkMac",
                "WeCom",
                "WeCom call",
                BROWSER_STABLE_FOR,
            ),
            (
                "wwlocal",
                MeetingSource::WeCom,
                "com.tencent.WeWorkMac",
                "WeCom",
                "WeCom call",
                BROWSER_STABLE_FOR,
            ),
            (
                "io.aircall.workspace",
                MeetingSource::Aircall,
                "io.aircall.workspace",
                "Aircall",
                "Aircall call",
                STABLE_FOR,
            ),
            (
                "io.aircall.phone",
                MeetingSource::Aircall,
                "io.aircall.workspace",
                "Aircall",
                "Aircall call",
                STABLE_FOR,
            ),
            (
                "AircallWorkspace.exe",
                MeetingSource::Aircall,
                "io.aircall.workspace",
                "Aircall",
                "Aircall call",
                STABLE_FOR,
            ),
            (
                "ca.illusive.openphone",
                MeetingSource::Quo,
                "ca.illusive.openphone",
                "Quo",
                "Quo call",
                STABLE_FOR,
            ),
            (
                "Mattermost.Desktop",
                MeetingSource::Mattermost,
                "Mattermost.Desktop",
                "Mattermost",
                "Mattermost call",
                BROWSER_STABLE_FOR,
            ),
            (
                "com.Mattermost.Desktop",
                MeetingSource::Mattermost,
                "Mattermost.Desktop",
                "Mattermost",
                "Mattermost call",
                BROWSER_STABLE_FOR,
            ),
            (
                "mattermost-flatpak",
                MeetingSource::Mattermost,
                "Mattermost.Desktop",
                "Mattermost",
                "Mattermost call",
                BROWSER_STABLE_FOR,
            ),
            (
                "com.nextcloud.talk.mac",
                MeetingSource::NextcloudTalk,
                "com.nextcloud.talk.mac",
                "Nextcloud Talk",
                "Nextcloud Talk call",
                BROWSER_STABLE_FOR,
            ),
            (
                "Nextcloud Talk.exe",
                MeetingSource::NextcloudTalk,
                "com.nextcloud.talk.mac",
                "Nextcloud Talk",
                "Nextcloud Talk call",
                BROWSER_STABLE_FOR,
            ),
            (
                "com.viber.osx",
                MeetingSource::Viber,
                "com.viber.osx",
                "Viber",
                "Viber call",
                BROWSER_STABLE_FOR,
            ),
            (
                "com.viber.Viber",
                MeetingSource::Viber,
                "com.viber.osx",
                "Viber",
                "Viber call",
                BROWSER_STABLE_FOR,
            ),
            (
                "com.kakao.KakaoTalkMac",
                MeetingSource::KakaoTalk,
                "com.kakao.KakaoTalkMac",
                "KakaoTalk",
                "KakaoTalk call",
                BROWSER_STABLE_FOR,
            ),
            (
                "KakaoTalk.exe",
                MeetingSource::KakaoTalk,
                "com.kakao.KakaoTalkMac",
                "KakaoTalk",
                "KakaoTalk call",
                BROWSER_STABLE_FOR,
            ),
            (
                "com.vng.zalo",
                MeetingSource::Zalo,
                "com.vng.zalo",
                "Zalo",
                "Zalo call",
                BROWSER_STABLE_FOR,
            ),
            (
                "ZaloCall.exe",
                MeetingSource::Zalo,
                "com.vng.zalo",
                "Zalo",
                "Zalo call",
                BROWSER_STABLE_FOR,
            ),
            (
                "inc.wonder.roam",
                MeetingSource::Roam,
                "inc.wonder.roam",
                "Roam",
                "Roam call",
                BROWSER_STABLE_FOR,
            ),
            (
                "chat.inline.InlineMac",
                MeetingSource::Inline,
                "chat.inline.InlineMac",
                "Inline",
                "Inline call",
                BROWSER_STABLE_FOR,
            ),
        ] {
            let app = ActiveMicrophoneApplication {
                pid: 77,
                bundle_id: bundle_id.into(),
                name: label.into(),
            };
            let call = candidate_from_microphone(&app, &ContextSnapshot::default())
                .unwrap_or_else(|| panic!("{bundle_id} should be detected"));
            assert_eq!(call.source, source, "{bundle_id}");
            assert_eq!(call.application.as_deref(), Some(canonical), "{bundle_id}");
            assert_eq!(call.title, call_title, "{bundle_id}");
            assert_eq!(call.required_stability(), stability, "{bundle_id}");
            assert!(!call.on_web(), "{bundle_id}");
            let provider = call.provider().unwrap();
            assert_eq!(provider.key, canonical, "{bundle_id}");
            assert_eq!(provider.label, label, "{bundle_id}");
            assert_eq!(
                call.offer_title(),
                format!("{label} call detected"),
                "{bundle_id}"
            );
            assert_eq!(known_provider_label(canonical), Some(label), "{bundle_id}");
        }
    }

    #[test]
    fn tier1_browser_call_domains_and_companion_sites_detect_and_unify_providers() {
        for (url, source, provider_key, provider_label, stability) in [
            // 1. Zoom Web Client (*.zoom.us/wc/*, *.zoomgov.com/wc/*)
            (
                "https://app.zoom.us/wc/91234567890/join",
                MeetingSource::Zoom,
                "us.zoom.xos",
                "Zoom",
                STABLE_FOR,
            ),
            (
                "https://acme.zoom.us/wc/91234567890/start",
                MeetingSource::Zoom,
                "us.zoom.xos",
                "Zoom",
                STABLE_FOR,
            ),
            (
                "https://us02web.zoom.us/wc/join/91234567890?pwd=abc",
                MeetingSource::Zoom,
                "us.zoom.xos",
                "Zoom",
                STABLE_FOR,
            ),
            (
                "https://agency.zoomgov.com/wc/91234567890/join",
                MeetingSource::Zoom,
                "us.zoom.xos",
                "Zoom",
                STABLE_FOR,
            ),
            // 2. Slack Web Huddles (app.slack.com/huddle/*)
            (
                "https://app.slack.com/huddle/T12345/C67890",
                MeetingSource::SlackHuddle,
                "com.tinyspeck.slackmacgap",
                "Slack huddles",
                STABLE_FOR,
            ),
            // 3. Messenger on Facebook (facebook.com/messages/*)
            (
                "https://www.facebook.com/messages/t/123456789",
                MeetingSource::Messenger,
                "messenger.com",
                "Messenger",
                BROWSER_STABLE_FOR,
            ),
            (
                "https://facebook.com/messages/e2ee/t/987654321",
                MeetingSource::Messenger,
                "messenger.com",
                "Messenger",
                BROWSER_STABLE_FOR,
            ),
            // 4. Element Call standalone web (call.element.io, 2 s vs desktop 20 s)
            (
                "https://call.element.io/room/design-sync",
                MeetingSource::Element,
                "im.riot.app",
                "Element",
                STABLE_FOR,
            ),
            (
                "https://call.element.io/room/#!standup:example.org",
                MeetingSource::Element,
                "im.riot.app",
                "Element",
                STABLE_FOR,
            ),
            (
                "https://call.element.io/standup-room",
                MeetingSource::Element,
                "im.riot.app",
                "Element",
                STABLE_FOR,
            ),
            // 5. Whereby
            (
                "https://whereby.com/design-review",
                MeetingSource::Whereby,
                "whereby.com",
                "Whereby",
                STABLE_FOR,
            ),
            (
                "https://acme.whereby.com/team-sync",
                MeetingSource::Whereby,
                "whereby.com",
                "Whereby",
                STABLE_FOR,
            ),
            // 6. Jitsi Meet
            (
                "https://meet.jit.si/WeeklyArchitectureSync",
                MeetingSource::Jitsi,
                "meet.jit.si",
                "Jitsi Meet",
                STABLE_FOR,
            ),
            // 7. 8x8 Meet & 8x8 Work
            (
                "https://8x8.vc/acme/weekly-standup",
                MeetingSource::EightByEight,
                "com.electron.8x8---virtual-office",
                "8x8 Work",
                STABLE_FOR,
            ),
            (
                "https://work.8x8.com/meetings",
                MeetingSource::EightByEight,
                "com.electron.8x8---virtual-office",
                "8x8 Work",
                STABLE_FOR,
            ),
            // 8. Cal.com Video
            (
                "https://app.cal.com/video/abc-123-uid",
                MeetingSource::CalVideo,
                "app.cal.com",
                "Cal.com Video",
                STABLE_FOR,
            ),
            // 9. Brave Talk
            (
                "https://talk.brave.com/E7QPlygwBC2ATEHk",
                MeetingSource::BraveTalk,
                "talk.brave.com",
                "Brave Talk",
                STABLE_FOR,
            ),
            // 10. Daily Prebuilt
            (
                "https://acme.daily.co/standup",
                MeetingSource::Daily,
                "daily.co",
                "Daily",
                STABLE_FOR,
            ),
            // 11. LiveKit Meet
            (
                "https://meet.livekit.io/rooms/team-sync",
                MeetingSource::LiveKit,
                "meet.livekit.io",
                "LiveKit Meet",
                STABLE_FOR,
            ),
            (
                "https://meet.livekit.io/custom?liveKitUrl=wss://example.com",
                MeetingSource::LiveKit,
                "meet.livekit.io",
                "LiveKit Meet",
                STABLE_FOR,
            ),
            // 12. Google Chat Huddles
            (
                "https://chat.google.com/u/0/app/chat/abc",
                MeetingSource::GoogleChat,
                "chat.google.com",
                "Google Chat",
                BROWSER_STABLE_FOR,
            ),
            (
                "https://mail.google.com/chat/u/0/#chat/space/AAA",
                MeetingSource::GoogleChat,
                "chat.google.com",
                "Google Chat",
                BROWSER_STABLE_FOR,
            ),
            // 13. Doxy.me
            (
                "https://doxy.me/drsmith",
                MeetingSource::DoxyMe,
                "doxy.me",
                "Doxy.me",
                STABLE_FOR,
            ),
            (
                "https://clinic.doxy.me/drsmith",
                MeetingSource::DoxyMe,
                "doxy.me",
                "Doxy.me",
                STABLE_FOR,
            ),
            // 14. SimplePractice
            (
                "https://video.simplepractice.com/appt-9b4004efa3717059",
                MeetingSource::SimplePractice,
                "video.simplepractice.com",
                "SimplePractice",
                STABLE_FOR,
            ),
            // 15. BigBlueButton (hostname provider key)
            (
                "https://bbb.university.edu/html5client/join?sessionToken=abc123",
                MeetingSource::BigBlueButton,
                "bbb.university.edu",
                "bbb.university.edu",
                STABLE_FOR,
            ),
            (
                "https://test.bigbluebutton.org/html5client/guestWait?sessionToken=abc123",
                MeetingSource::BigBlueButton,
                "test.bigbluebutton.org",
                "test.bigbluebutton.org",
                STABLE_FOR,
            ),
            // 16. Gong Dialer
            (
                "https://us-1234.app.gong.io/call/dialer-session",
                MeetingSource::Gong,
                "gong.io",
                "Gong",
                STABLE_FOR,
            ),
            // 17. CoderPad Live
            (
                "https://app.coderpad.io/PK2X9M7Q",
                MeetingSource::CoderPad,
                "app.coderpad.io",
                "CoderPad",
                STABLE_FOR,
            ),
            // 18. Karat
            (
                "https://app.karat.io/interviews/98765",
                MeetingSource::Karat,
                "app.karat.io",
                "Karat",
                STABLE_FOR,
            ),
            // Companion web hosts for Tier 1 desktop apps
            (
                "https://v.ringcentral.com/join/123456789",
                MeetingSource::RingCentral,
                "com.ringcentral.glip",
                "RingCentral",
                STABLE_FOR,
            ),
            (
                "https://app.ringcentral.com/phone",
                MeetingSource::RingCentral,
                "com.ringcentral.glip",
                "RingCentral",
                STABLE_FOR,
            ),
            (
                "https://meetings.dialpad.com/room/product-sync",
                MeetingSource::Dialpad,
                "com.electron.dialpad",
                "Dialpad",
                STABLE_FOR,
            ),
            (
                "https://app.goto.com/meeting/123456",
                MeetingSource::GoTo,
                "com.logmein.goto",
                "GoTo",
                STABLE_FOR,
            ),
            (
                "https://meet.goto.com/123456789",
                MeetingSource::GoTo,
                "com.logmein.goto",
                "GoTo",
                STABLE_FOR,
            ),
            (
                "https://global.gotomeeting.com/join/123456789",
                MeetingSource::GoTo,
                "com.logmein.goto",
                "GoTo",
                STABLE_FOR,
            ),
            (
                "https://meeting.tencent.com/j/12345678901",
                MeetingSource::TencentMeeting,
                "com.tencent.meeting",
                "Tencent Meeting",
                STABLE_FOR,
            ),
            (
                "https://meeting.tencent.com/dm/AbCdEf",
                MeetingSource::TencentMeeting,
                "com.tencent.meeting",
                "Tencent Meeting",
                STABLE_FOR,
            ),
            (
                "https://voovmeeting.com/dm/AbCdEf",
                MeetingSource::VoovMeeting,
                "com.tencent.tencentmeeting",
                "VooV Meeting",
                STABLE_FOR,
            ),
            (
                "https://vc.feishu.cn/j/123456789",
                MeetingSource::Feishu,
                "com.electron.lark",
                "Feishu",
                BROWSER_STABLE_FOR,
            ),
            (
                "https://meetings.feishu.cn/s/abc123",
                MeetingSource::Feishu,
                "com.electron.lark",
                "Feishu",
                BROWSER_STABLE_FOR,
            ),
            (
                "https://vc-sg.larksuite.com/j/123456789",
                MeetingSource::Lark,
                "com.larksuite.larkApp",
                "Lark",
                BROWSER_STABLE_FOR,
            ),
            (
                "https://meetings.larksuite.com/s/abc123",
                MeetingSource::Lark,
                "com.larksuite.larkApp",
                "Lark",
                BROWSER_STABLE_FOR,
            ),
            (
                "https://meeting.dingtalk.com/app/room?linkId=abc",
                MeetingSource::DingTalk,
                "com.alibaba.DingTalkMac",
                "DingTalk",
                BROWSER_STABLE_FOR,
            ),
            (
                "https://workspace.aircall.io/calls",
                MeetingSource::Aircall,
                "io.aircall.workspace",
                "Aircall",
                STABLE_FOR,
            ),
            (
                "https://phone.aircall.io/",
                MeetingSource::Aircall,
                "io.aircall.workspace",
                "Aircall",
                STABLE_FOR,
            ),
            (
                "https://my.quo.com/inbox",
                MeetingSource::Quo,
                "ca.illusive.openphone",
                "Quo",
                STABLE_FOR,
            ),
            (
                "https://my.openphone.com/inbox",
                MeetingSource::Quo,
                "ca.illusive.openphone",
                "Quo",
                STABLE_FOR,
            ),
            (
                "https://ro.am/hq",
                MeetingSource::Roam,
                "inc.wonder.roam",
                "Roam",
                BROWSER_STABLE_FOR,
            ),
        ] {
            let parsed = Url::parse(url).unwrap();
            assert!(names_call(&parsed), "{url} must name a call");
            let cx = browser_context(url);
            assert!(candidate_from_context(&cx).is_some(), "{url}");
            let call = candidate_from_microphone(&brave(), &cx).unwrap();
            assert_eq!(call.source, source, "{url}");
            assert_eq!(call.required_stability(), stability, "{url}");
            assert!(call.on_web(), "{url}");
            let provider = call.provider().unwrap();
            assert_eq!(provider.key, provider_key, "{url}");
            assert_eq!(provider.label, provider_label, "{url}");

            let always = [MeetingProviderChoice {
                key: provider_key.into(),
                label: provider_label.into(),
                policy: MeetingPolicy::AlwaysRecord,
            }];
            assert_eq!(
                call.policy(&always, MeetingPolicy::Ask),
                MeetingPolicy::AlwaysRecord,
                "{url} follows {provider_key}"
            );
        }
    }

    #[test]
    fn non_call_browser_paths_and_excluded_sites_never_trigger_named_call_detection() {
        for url in [
            // Zoom marketing, launcher, and Web App home
            "https://zoom.us/",
            "https://zoom.us/pricing",
            "https://zoom.us/j/91234567890",
            "https://app.zoom.us/wc",
            "https://app.zoom.us/wc/",
            "https://app.zoom.us/wc/home",
            "https://app.zoom.us/wc/join",
            "https://agency.zoomgov.com/j/91234567890",
            // Slack chat, clips, and marketing
            "https://slack.com/",
            "https://slack.com/pricing",
            "https://app.slack.com/",
            "https://app.slack.com/client/T12345/C67890",
            "https://app.slack.com/huddle",
            "https://app.slack.com/huddle/",
            // Facebook feed, reels, groups
            "https://www.facebook.com/",
            "https://www.facebook.com/watch",
            "https://www.facebook.com/groups/12345",
            "https://facebook.com/messages_settings",
            // Element chat & Element Call landing
            "https://app.element.io/#/room/!abc:example.org",
            "https://call.element.io/",
            "https://call.element.io/room",
            "https://call.element.io/room/",
            // Whereby marketing, auth & docs
            "https://whereby.com/",
            "https://whereby.com/information/meetings/pricing",
            "https://whereby.com/login",
            "https://whereby.com/signup",
            "https://whereby.com/dashboard",
            "https://whereby.com/account",
            "https://docs.whereby.com/getting-started",
            // Jitsi & 8x8 root / static
            "https://meet.jit.si/",
            "https://meet.jit.si/welcome",
            "https://meet.jit.si/static/dialInInfo.html",
            "https://8x8.vc/",
            "https://8x8.vc/static/close.html",
            "https://www.8x8.com/products",
            // Cal.com scheduling, docs & booking links
            "https://cal.com/",
            "https://cal.com/docs",
            "https://app.cal.com/",
            "https://app.cal.com/bookings/upcoming",
            "https://app.cal.com/ada/30min",
            "https://app.cal.com/video",
            "https://app.cal.com/video/",
            // Brave Talk non-room paths
            "https://brave.com/talk/",
            "https://talk.brave.com/",
            "https://talk.brave.com/premium",
            "https://talk.brave.com/account",
            "https://talk.brave.com/login",
            // Daily marketing, docs, dashboard & root
            "https://www.daily.co/",
            "https://www.daily.co/pricing",
            "https://docs.daily.co/reference",
            "https://dashboard.daily.co/rooms",
            "https://api.daily.co/v1/rooms",
            "https://help.daily.co/en",
            "https://acme.daily.co/",
            // LiveKit marketing & root
            "https://livekit.io/",
            "https://meet.livekit.io/",
            "https://meet.livekit.io/rooms",
            "https://meet.livekit.io/rooms/",
            // Gmail inbox (non-Chat)
            "https://mail.google.com/",
            "https://mail.google.com/mail/u/0/#inbox",
            // Doxy.me dashboard, sign-in, marketing & help
            "https://doxy.me/",
            "https://doxy.me/pricing",
            "https://doxy.me/sign-in",
            "https://doxy.me/v2/sign-in/",
            "https://doxy.me/site/terms-of-service",
            "https://help.doxy.me/en/articles/123",
            "https://clinic.doxy.me/",
            // SimplePractice connection test & marketing
            "https://www.simplepractice.com/pricing",
            "https://video.simplepractice.com/",
            "https://video.simplepractice.com/connection-test",
            "https://video.simplepractice.com/error/expired",
            // BigBlueButton check & root
            "https://bbb.university.edu/",
            "https://bbb.university.edu/html5client/check",
            // Gong marketing & sign-in
            "https://www.gong.io/pricing",
            "https://app.gong.io/",
            "https://us-1234.app.gong.io/welcome/sign-in",
            "https://us-1234.app.gong.io/login",
            // CoderPad Screen async assessments, dashboard & auth
            "https://coderpad.io/pricing",
            "https://app.coderpad.io/",
            "https://app.coderpad.io/screen",
            "https://app.coderpad.io/screen/take-home-123",
            "https://app.coderpad.io/auth/hydra_oauth2",
            "https://app.coderpad.io/dashboard",
            // Karat sign-in & marketing
            "https://karat.com/",
            "https://app.karat.io/",
            "https://app.karat.io/users/sign_in",
            // Companion desktop marketing/join-form roots
            "https://v.ringcentral.com/",
            "https://www.ringcentral.com/office/plansandpricing.html",
            "https://dialpad.com/pricing",
            "https://meetings.dialpad.com/",
            "https://meetings.dialpad.com/login",
            "https://www.goto.com/meeting",
            "https://meet.goto.com/",
            "https://global.gotomeeting.com/",
            "https://meeting.tencent.com/",
            "https://voovmeeting.com/",
            "https://www.feishu.cn/",
            "https://vc.feishu.cn/",
            "https://vc.feishu.cn/j",
            "https://www.larksuite.com/",
            "https://open.larksuite.com/document/home",
            "https://vc-sg.larksuite.com/j",
            "https://meeting.dingtalk.com/",
            "https://aircall.io/pricing/",
            "https://www.quo.com/pricing",
            "https://ro.am/pricing",
            // Excluded solo-mic & sunset web apps
            "https://www.loom.com/record/123",
            "https://riverside.fm/studio/podcast",
            "https://streamyard.com/abc123",
            "https://studio.restream.io/",
            "https://chatgpt.com/",
            "https://claude.ai/new",
            "https://docs.google.com/document/d/123/edit",
            "https://app.codesignal.com/assessment/123",
            "https://app.hirevue.com/interview/123",
            "https://web.skype.com/",
            "https://app.chime.aws/meetings/123",
            "https://around.co/r/123",
            "https://app.butter.us/room",
            "https://bluejeans.com/123",
            "https://fuze.com/meeting",
        ] {
            let parsed = Url::parse(url).unwrap();
            assert!(!names_call(&parsed), "{url} must NOT name a call");
            let cx = browser_context(url);
            assert!(
                candidate_from_context(&cx).is_none(),
                "{url} must NOT match candidate_from_context"
            );
            // Even if a browser holds the microphone on a non-call page, it
            // stays a generic 20 s BrowserCall and never inherits Zoom/Slack's
            // AlwaysRecord policy.
            let fallback = candidate_from_microphone(&brave(), &cx).unwrap();
            assert_eq!(fallback.source, MeetingSource::BrowserCall, "{url}");
            assert_eq!(fallback.required_stability(), BROWSER_STABLE_FOR, "{url}");
            let desktop_always = [
                MeetingProviderChoice {
                    key: "us.zoom.xos".into(),
                    label: "Zoom".into(),
                    policy: MeetingPolicy::AlwaysRecord,
                },
                MeetingProviderChoice {
                    key: "com.tinyspeck.slackmacgap".into(),
                    label: "Slack huddles".into(),
                    policy: MeetingPolicy::AlwaysRecord,
                },
            ];
            assert_eq!(
                fallback.policy(&desktop_always, MeetingPolicy::Ask),
                MeetingPolicy::Ask,
                "{url} must not inherit desktop AlwaysRecord"
            );
        }
    }
}
