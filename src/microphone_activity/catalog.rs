//! Canonical application identifiers and executables for call apps and
//! browsers across macOS, Windows, and Linux.

/// Whether a canonical bundle ID is a browser Hex reads pages from.
pub(crate) fn is_browser_id(canonical_bundle_id: Option<&str>) -> bool {
    matches!(
        canonical_bundle_id,
        Some(
            "com.google.Chrome"
                | "com.brave.Browser"
                | "com.apple.Safari"
                | "org.mozilla.firefox"
                | "com.microsoft.edgemac"
                | "company.thebrowser.Browser"
                | "company.thebrowser.dia"
                | "dev.serafim.fast"
                | "com.vivaldi.Vivaldi"
                | "net.imput.helium"
                | "com.ardia.browser"
                | "app.zen-browser.zen"
                | "at.studio.AsideBrowser"
        )
    )
}

/// Linux and Windows executables (lowercase, without `.exe`) by the bundle
/// identifier of the same app on macOS.
const EXECUTABLES: &[(&str, &str)] = &[
    // Discord, its Canary and PTB builds, and Vesktop on Windows and Linux.
    ("discord", "com.hnc.Discord"),
    ("discordcanary", "com.hnc.Discord"),
    ("discordptb", "com.hnc.Discord"),
    ("discord-canary", "com.hnc.Discord"),
    ("discord-ptb", "com.hnc.Discord"),
    ("com.discordapp.discord", "com.hnc.Discord"),
    ("vesktop", "com.hnc.Discord"),
    ("dev.vencord.vesktop", "com.hnc.Discord"),
    // Gather for Windows.
    ("gather", "com.gather.GatherV2"),
    ("gatherv2", "com.gather.GatherV2"),
    // WhatsApp for Windows, before and after its WinUI rewrite.
    ("whatsapp", "net.whatsapp.WhatsApp"),
    ("whatsapp.root", "net.whatsapp.WhatsApp"),
    // The apps Hex knows beyond the common ones.
    ("signal", "org.whispersystems.signal-desktop"),
    ("signal-desktop", "org.whispersystems.signal-desktop"),
    ("telegram", "ru.keepcoder.Telegram"),
    ("telegram-desktop", "ru.keepcoder.Telegram"),
    ("element", "im.riot.app"),
    ("element-desktop", "im.riot.app"),
    ("webex", "com.webex.meetingmanager"),
    // The Webex app's multiprocess hosts on Windows (Cisco's executable list).
    ("ciscocollabhost", "com.webex.meetingmanager"),
    ("webexhost", "com.webex.meetingmanager"),
    // Tuple for Windows and Linux.
    ("tuple", "app.tuple.app"),
    ("wechat", "com.tencent.xinWeChat"),
    ("weixin", "com.tencent.xinWeChat"),
    ("line", "jp.naver.line.mac"),
    ("zoom", "us.zoom.xos"),
    ("ms-teams", "com.microsoft.teams2"),
    ("teams", "com.microsoft.teams2"),
    ("teams-for-linux", "com.microsoft.teams2"),
    ("slack", "com.tinyspeck.slackmacgap"),
    ("blood-slack", "com.tinyspeck.slackmacgap"),
    // Enterprise phone, video, and team call apps.
    ("ringcentral", "com.ringcentral.glip"),
    ("ringcentralvideo", "com.ringcentral.glip"),
    ("dialpad", "com.electron.dialpad"),
    ("goto", "com.logmein.goto"),
    ("gotomeeting", "com.logmein.goto"),
    ("g2mcomm", "com.logmein.goto"),
    ("g2mvideoconference", "com.logmein.goto"),
    ("8x8 work", "com.electron.8x8---virtual-office"),
    ("wemeetapp", "com.tencent.meeting"),
    ("wemeet", "com.tencent.meeting"),
    ("com.tencent.wemeet", "com.tencent.meeting"),
    ("voovmeetingapp", "com.tencent.tencentmeeting"),
    ("feishu", "com.electron.lark"),
    ("bytedance-feishu", "com.electron.lark"),
    ("video_conference_sdk", "com.electron.lark"),
    ("lark", "com.larksuite.larkApp"),
    ("bytedance-lark", "com.larksuite.larkApp"),
    ("dingtalk", "com.alibaba.DingTalkMac"),
    ("com.alibabainc.dingtalk", "com.alibaba.DingTalkMac"),
    ("wxwork", "com.tencent.WeWorkMac"),
    ("wxworkweb", "com.tencent.WeWorkMac"),
    ("wwlocal", "com.tencent.WeWorkMac"),
    ("aircallworkspace", "io.aircall.workspace"),
    ("aircall", "io.aircall.workspace"),
    ("mattermost", "Mattermost.Desktop"),
    ("com.mattermost.desktop", "Mattermost.Desktop"),
    ("mattermost-desktop", "Mattermost.Desktop"),
    ("mattermost-flatpak", "Mattermost.Desktop"),
    ("nextcloud talk", "com.nextcloud.talk.mac"),
    ("viber", "com.viber.osx"),
    ("com.viber.viber", "com.viber.osx"),
    ("kakaotalk", "com.kakao.KakaoTalkMac"),
    ("zalo", "com.vng.zalo"),
    ("zalocall", "com.vng.zalo"),
    // Browsers.
    ("chrome", "com.google.Chrome"),
    ("google-chrome", "com.google.Chrome"),
    ("google-chrome-stable", "com.google.Chrome"),
    ("chromium", "com.google.Chrome"),
    ("chromium-browser", "com.google.Chrome"),
    ("brave", "com.brave.Browser"),
    ("brave-browser", "com.brave.Browser"),
    ("helium", "net.imput.helium"),
    ("helium-browser", "net.imput.helium"),
    ("ardia", "com.ardia.browser"),
    ("firefox", "org.mozilla.firefox"),
    ("firefox-bin", "org.mozilla.firefox"),
    ("firefox-esr", "org.mozilla.firefox"),
    // Zen is Firefox-based. Its Flatpak and tarball launcher run `zen`, the
    // tarball's binary is `zen-bin`, and every content process keeps the same
    // executable, so the microphone's binary names the browser.
    ("zen", "app.zen-browser.zen"),
    ("zen-bin", "app.zen-browser.zen"),
    ("msedge", "com.microsoft.edgemac"),
    ("microsoft-edge", "com.microsoft.edgemac"),
    ("microsoft-edge-stable", "com.microsoft.edgemac"),
    // Vivaldi, its web apps (PWAs) included: they run in the same process.
    ("vivaldi", "com.vivaldi.Vivaldi"),
    ("vivaldi-bin", "com.vivaldi.Vivaldi"),
    ("vivaldi-stable", "com.vivaldi.Vivaldi"),
    ("vivaldi-snapshot", "com.vivaldi.Vivaldi"),
];

pub(crate) fn canonical_bundle_id_for(bundle_id: &str, name: Option<&str>) -> Option<&'static str> {
    let bundle = bundle_id.to_ascii_lowercase();
    let executable = bundle.strip_suffix(".exe").unwrap_or(&bundle);
    if let Some((_, canonical)) = EXECUTABLES.iter().find(|(known, _)| *known == executable) {
        return Some(canonical);
    }
    if bundle == "com.apple.webkit.gpu" {
        return name
            .is_some_and(|name| name.to_ascii_lowercase().starts_with("safari"))
            .then_some("com.apple.Safari");
    }
    [
        ("us.zoom.xos", "us.zoom.xos"),
        ("us.zoom.cpthost", "us.zoom.xos"),
        ("us.zoom.caphost", "us.zoom.xos"),
        ("us.zoom.aomhost", "us.zoom.xos"),
        ("us.zoom.zoomcefhelper", "us.zoom.xos"),
        ("us.zoom.zccimeetinghost", "us.zoom.xos"),
        ("us.zoom.zoomphone", "us.zoom.xos"),
        ("us.zoom.zoomhybridconf", "us.zoom.xos"),
        ("com.microsoft.teams2", "com.microsoft.teams2"),
        ("com.microsoft.teams", "com.microsoft.teams2"),
        ("com.tinyspeck.slackmacgap", "com.tinyspeck.slackmacgap"),
        ("anomaly.blood-slack", "com.tinyspeck.slackmacgap"),
        ("com.apple.facetime", "com.apple.FaceTime"),
        // The native (Catalyst) app, and the older Electron one.
        ("net.whatsapp.whatsapp", "net.whatsapp.WhatsApp"),
        ("desktop.whatsapp", "net.whatsapp.WhatsApp"),
        // Gather V2 and its Electron helpers, and Gather V1.
        ("com.gather.gatherv2", "com.gather.GatherV2"),
        ("com.gather.gather", "com.gather.GatherV2"),
        // Discord, its helpers, its Canary and PTB builds, and Vesktop.
        ("com.hnc.discord", "com.hnc.Discord"),
        ("com.hnc.discordcanary", "com.hnc.Discord"),
        ("com.hnc.discordptb", "com.hnc.Discord"),
        ("dev.vencord.vesktop", "com.hnc.Discord"),
        // The apps Hex knows beyond the common ones, their Electron helpers and
        // alternative bundle IDs included.
        (
            "org.whispersystems.signal-desktop",
            "org.whispersystems.signal-desktop",
        ),
        ("ru.keepcoder.telegram", "ru.keepcoder.Telegram"),
        ("com.tdesktop.telegram", "ru.keepcoder.Telegram"),
        ("org.telegram.desktop", "ru.keepcoder.Telegram"),
        ("com.tencent.xinwechat", "com.tencent.xinWeChat"),
        ("jp.naver.line.mac", "jp.naver.line.mac"),
        ("com.webex.meetingmanager", "com.webex.meetingmanager"),
        ("com.cisco.webexmeetingsapp", "com.webex.meetingmanager"),
        // The current Webex app uses Spark's bundle id, helpers included.
        ("cisco-systems.spark", "com.webex.meetingmanager"),
        ("im.riot.app", "im.riot.app"),
        ("com.apple.mobilephone", "com.apple.mobilephone"),
        // Tuple and its helpers: the Sidekick and Triggers apps, and the
        // log, webcam and window XPC services, all under `app.tuple`.
        ("app.tuple", "app.tuple.app"),
        // Enterprise phone, video, and messaging call apps. Vendor prefixes
        // (`com.electron`, `com.tencent`, `com.alibaba`, `com.bytedance`,
        // `com.vng`, `com.roam`) are never matched bare.
        ("com.ringcentral.glip", "com.ringcentral.glip"),
        ("com.electron.dialpad", "com.electron.dialpad"),
        ("com.logmein.goto", "com.logmein.goto"),
        ("com.logmein.gotomeeting", "com.logmein.goto"),
        (
            "com.electron.8x8---virtual-office",
            "com.electron.8x8---virtual-office",
        ),
        ("com.tencent.meeting", "com.tencent.meeting"),
        ("com.tencent.tencentmeeting", "com.tencent.tencentmeeting"),
        ("com.electron.lark", "com.electron.lark"),
        ("com.bytedance.lark", "com.electron.lark"),
        ("com.larksuite.larkapp", "com.larksuite.larkApp"),
        ("com.larksuite.macos.lark", "com.larksuite.larkApp"),
        ("com.alibaba.dingtalkmac", "com.alibaba.DingTalkMac"),
        ("com.alibaba.dingtalk-helper", "com.alibaba.DingTalkMac"),
        ("com.dingtalk.mac", "com.alibaba.DingTalkMac"),
        ("5zsl2cju2t.com.dingtalk.mac", "com.alibaba.DingTalkMac"),
        ("com.tencent.weworkmac", "com.tencent.WeWorkMac"),
        ("com.tencent.wework-helper", "com.tencent.WeWorkMac"),
        ("io.aircall", "io.aircall.workspace"),
        ("ca.illusive.openphone", "ca.illusive.openphone"),
        ("mattermost.desktop", "Mattermost.Desktop"),
        ("com.nextcloud.talk.mac", "com.nextcloud.talk.mac"),
        ("com.viber.osx", "com.viber.osx"),
        ("com.kakao.kakaotalkmac", "com.kakao.KakaoTalkMac"),
        ("com.vng.zalo", "com.vng.zalo"),
        ("inc.wonder.roam", "inc.wonder.roam"),
        ("chat.inline.inlinemac", "chat.inline.InlineMac"),
        // Browsers.
        ("com.google.chrome", "com.google.Chrome"),
        ("at.studio.asidebrowser", "at.studio.AsideBrowser"),
        ("com.brave.browser", "com.brave.Browser"),
        ("com.apple.safari", "com.apple.Safari"),
        ("org.mozilla.firefox", "org.mozilla.firefox"),
        ("org.mozilla.plugincontainer", "org.mozilla.firefox"),
        ("com.microsoft.edgemac", "com.microsoft.edgemac"),
        ("company.thebrowser.browser", "company.thebrowser.Browser"),
        // Dia, also by The Browser Company; Arc's prefix does not cover it.
        ("company.thebrowser.dia", "company.thebrowser.dia"),
        // Yab: its embedded Chromium app (`dev.serafim.fast.core`, YabCore)
        // and helpers hold the microphone; the main app owns the tabs.
        ("dev.serafim.fast", "dev.serafim.fast"),
        ("com.vivaldi.vivaldi", "com.vivaldi.Vivaldi"),
        ("net.imput.helium", "net.imput.helium"),
        // Ardia's Chromium audio service reports `com.ardia.browser.helper`.
        ("com.ardia.browser", "com.ardia.browser"),
        // Zen is Firefox-based: its main process and its helpers, which are
        // `app.zen-browser.*` rather than `org.mozilla.*`.
        ("app.zen-browser", "app.zen-browser.zen"),
    ]
    .iter()
    .find_map(|(prefix, canonical)| {
        bundle
            .strip_prefix(prefix)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with('.'))
            .then_some(*canonical)
    })
}

/// The bundle ID prefix of Safari's installed web apps ("Add to Dock"),
/// `com.apple.Safari.WebApp.<UUID>`.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) const SAFARI_WEB_APP_PREFIX: &str = "com.apple.Safari.WebApp.";

/// The bundle ID of the Safari web app a WebKit GPU process named `name`
/// plays for, among the running web apps by (bundle ID, name): a web app's
/// GPU process takes the app's name ("Twitch Graphics and Media"), so the
/// longest web app name followed by a space wins. A process no web app names,
/// like Mail's, belongs to none (#4063).
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) fn safari_web_app_for<'a>(
    name: &str,
    web_apps: &'a [(String, String)],
) -> Option<&'a str> {
    web_apps
        .iter()
        .filter(|(_, app)| {
            !app.is_empty()
                && name
                    .strip_prefix(app.as_str())
                    .is_some_and(|rest| rest.starts_with(' '))
        })
        .max_by_key(|(_, app)| app.len())
        .map(|(bundle_id, _)| bundle_id.as_str())
}

pub(crate) fn canonical_application_name(canonical_bundle_id: &str) -> Option<&'static str> {
    match canonical_bundle_id {
        "us.zoom.xos" => Some("zoom.us"),
        "com.microsoft.teams2" => Some("Microsoft Teams"),
        "com.tinyspeck.slackmacgap" => Some("Slack"),
        "com.apple.FaceTime" => Some("FaceTime"),
        "net.whatsapp.WhatsApp" => Some("WhatsApp"),
        "com.gather.GatherV2" => Some("Gather"),
        "com.hnc.Discord" => Some("Discord"),
        "org.whispersystems.signal-desktop" => Some("Signal"),
        "ru.keepcoder.Telegram" => Some("Telegram"),
        "com.tencent.xinWeChat" => Some("WeChat"),
        "jp.naver.line.mac" => Some("LINE"),
        "com.webex.meetingmanager" => Some("Webex"),
        "im.riot.app" => Some("Element"),
        "com.apple.mobilephone" => Some("Phone"),
        "app.tuple.app" => Some("Tuple"),
        "com.ringcentral.glip" => Some("RingCentral"),
        "com.electron.dialpad" => Some("Dialpad"),
        "com.logmein.goto" => Some("GoTo"),
        "com.electron.8x8---virtual-office" => Some("8x8 Work"),
        "com.tencent.meeting" => Some("Tencent Meeting"),
        "com.tencent.tencentmeeting" => Some("VooV Meeting"),
        "com.electron.lark" => Some("Feishu"),
        "com.larksuite.larkApp" => Some("Lark"),
        "com.alibaba.DingTalkMac" => Some("DingTalk"),
        "com.tencent.WeWorkMac" => Some("WeCom"),
        "io.aircall.workspace" => Some("Aircall"),
        "ca.illusive.openphone" => Some("Quo"),
        "Mattermost.Desktop" => Some("Mattermost"),
        "com.nextcloud.talk.mac" => Some("Nextcloud Talk"),
        "com.viber.osx" => Some("Viber"),
        "com.kakao.KakaoTalkMac" => Some("KakaoTalk"),
        "com.vng.zalo" => Some("Zalo"),
        "inc.wonder.roam" => Some("Roam"),
        "chat.inline.InlineMac" => Some("Inline"),
        "at.studio.AsideBrowser" => Some("Aside"),
        "com.google.Chrome" => Some("Google Chrome"),
        "com.brave.Browser" => Some("Brave Browser"),
        "com.apple.Safari" => Some("Safari"),
        "org.mozilla.firefox" => Some("Firefox"),
        "com.microsoft.edgemac" => Some("Microsoft Edge"),
        "company.thebrowser.Browser" => Some("Arc"),
        "company.thebrowser.dia" => Some("Dia"),
        "dev.serafim.fast" => Some("Yab"),
        "com.vivaldi.Vivaldi" => Some("Vivaldi"),
        "net.imput.helium" => Some("Helium"),
        "com.ardia.browser" => Some("Ardia"),
        "app.zen-browser.zen" => Some("Zen"),
        _ => None,
    }
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(super) fn is_helper_bundle_id(bundle_id: &str) -> bool {
    let lower = bundle_id.to_ascii_lowercase();
    lower.ends_with(".helper")
        || lower.contains(".helper.")
        || lower.ends_with("-helper")
        || lower.contains("-helper.")
        || lower.ends_with("_helper")
        || lower.contains("_helper.")
        || matches!(
            lower.as_str(),
            "com.apple.webkit.gpu"
                | "us.zoom.cpthost"
                | "us.zoom.caphost"
                | "us.zoom.aomhost"
                | "us.zoom.zoomcefhelper"
                | "us.zoom.zccimeetinghost"
                | "org.mozilla.plugincontainer"
                | "app.zen-browser.plugincontainer"
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tier1_call_apps_canonicalize_across_macos_windows_and_linux() {
        for (expected, name, variants) in [
            (
                "com.ringcentral.glip",
                "RingCentral",
                &[
                    "com.ringcentral.glip",
                    "com.ringcentral.glip.helper",
                    "com.ringcentral.glip.helper.Renderer",
                    "RingCentral.exe",
                    "RingCentralVideo.exe",
                    "ringcentral",
                    "ringcentralvideo",
                ][..],
            ),
            (
                "com.electron.dialpad",
                "Dialpad",
                &[
                    "com.electron.dialpad",
                    "com.electron.dialpad.helper",
                    "dialpad.exe",
                    "Dialpad.exe",
                    "dialpad",
                ],
            ),
            (
                "com.logmein.goto",
                "GoTo",
                &[
                    "com.logmein.goto",
                    "com.logmein.goto.helper",
                    "com.logmein.GoToMeeting",
                    "GoTo.exe",
                    "GoToMeeting.exe",
                    "g2mcomm.exe",
                    "g2mvideoconference.exe",
                    "goto",
                    "g2mcomm",
                ],
            ),
            (
                "com.electron.8x8---virtual-office",
                "8x8 Work",
                &[
                    "com.electron.8x8---virtual-office",
                    "com.electron.8x8---virtual-office.helper",
                    "8x8 Work.exe",
                    "8x8 work",
                ],
            ),
            (
                "com.tencent.meeting",
                "Tencent Meeting",
                &[
                    "com.tencent.meeting",
                    "com.tencent.meeting.services.wmexternal",
                    "wemeetapp.exe",
                    "wemeetapp",
                    "wemeet",
                    "com.tencent.wemeet",
                ],
            ),
            (
                "com.tencent.tencentmeeting",
                "VooV Meeting",
                &[
                    "com.tencent.tencentmeeting",
                    "com.tencent.tencentmeeting.helper",
                    "voovmeetingapp.exe",
                    "voovmeetingapp",
                ],
            ),
            (
                "com.electron.lark",
                "Feishu",
                &[
                    "com.electron.lark",
                    "com.electron.lark.helper",
                    "com.bytedance.lark",
                    "com.bytedance.lark.helper",
                    "com.bytedance.lark.helper.Renderer",
                    "Feishu.exe",
                    "video_conference_sdk.exe",
                    "feishu",
                    "bytedance-feishu",
                ],
            ),
            (
                "com.larksuite.larkApp",
                "Lark",
                &[
                    "com.larksuite.larkApp",
                    "com.larksuite.larkApp.helper",
                    "com.larksuite.larkApp.iron",
                    "com.larksuite.macos.lark",
                    "Lark.exe",
                    "lark",
                    "bytedance-lark",
                ],
            ),
            (
                "com.alibaba.DingTalkMac",
                "DingTalk",
                &[
                    "com.alibaba.DingTalkMac",
                    "com.alibaba.DingTalk-Helper",
                    "com.dingtalk.mac",
                    "5ZSL2CJU2T.com.dingtalk.mac",
                    "DingTalk.exe",
                    "dingtalk",
                    "com.alibabainc.dingtalk",
                ],
            ),
            (
                "com.tencent.WeWorkMac",
                "WeCom",
                &[
                    "com.tencent.WeWorkMac",
                    "com.tencent.WeWorkMac.IPCHelper",
                    "com.tencent.WeWork-Helper",
                    "WXWork.exe",
                    "WXWorkWeb.exe",
                    "wxwork",
                    "wxworkweb",
                    "wwlocal",
                ],
            ),
            (
                "io.aircall.workspace",
                "Aircall",
                &[
                    "io.aircall.workspace",
                    "io.aircall.workspace.helper",
                    "io.aircall.phone",
                    "io.aircall.phone.helper",
                    "AircallWorkspace.exe",
                    "Aircall.exe",
                    "aircallworkspace",
                    "aircall",
                ],
            ),
            (
                "ca.illusive.openphone",
                "Quo",
                &["ca.illusive.openphone", "ca.illusive.openphone.helper"],
            ),
            (
                "Mattermost.Desktop",
                "Mattermost",
                &[
                    "Mattermost.Desktop",
                    "Mattermost.Desktop.helper",
                    "Mattermost.exe",
                    "mattermost",
                    "com.Mattermost.Desktop",
                    "mattermost-desktop",
                    "mattermost-flatpak",
                ],
            ),
            (
                "com.nextcloud.talk.mac",
                "Nextcloud Talk",
                &[
                    "com.nextcloud.talk.mac",
                    "com.nextcloud.talk.mac.helper",
                    "Nextcloud Talk.exe",
                    "nextcloud talk",
                ],
            ),
            (
                "com.viber.osx",
                "Viber",
                &[
                    "com.viber.osx",
                    "com.viber.osx.macvibershare",
                    "Viber.exe",
                    "viber",
                    "com.viber.Viber",
                ],
            ),
            (
                "com.kakao.KakaoTalkMac",
                "KakaoTalk",
                &["com.kakao.KakaoTalkMac", "KakaoTalk.exe", "kakaotalk"],
            ),
            (
                "com.vng.zalo",
                "Zalo",
                &[
                    "com.vng.zalo",
                    "com.vng.zalo.helper",
                    "Zalo.exe",
                    "ZaloCall.exe",
                    "zalo",
                    "zalocall",
                ],
            ),
            (
                "inc.wonder.roam",
                "Roam",
                &["inc.wonder.roam", "inc.wonder.roam.helper"],
            ),
            (
                "chat.inline.InlineMac",
                "Inline",
                &["chat.inline.InlineMac"],
            ),
        ] {
            assert_eq!(canonical_application_name(expected), Some(name));
            assert!(!is_browser_id(Some(expected)));
            for variant in variants {
                assert_eq!(
                    canonical_bundle_id_for(variant, None),
                    Some(expected),
                    "{variant} -> {expected}"
                );
            }
        }
        // Existing Webex and Discord parity helpers.
        assert_eq!(
            canonical_bundle_id_for("webexhost.exe", None),
            Some("com.webex.meetingmanager")
        );
        for vesktop in [
            "dev.vencord.vesktop",
            "dev.vencord.vesktop.helper",
            "vesktop",
            "Vesktop.exe",
        ] {
            assert_eq!(
                canonical_bundle_id_for(vesktop, None),
                Some("com.hnc.Discord"),
                "{vesktop}"
            );
        }
        for blood_slack in [
            "anomaly.blood-slack",
            "anomaly.blood-slack.helper",
            "blood-slack",
            "blood-slack.exe",
        ] {
            assert_eq!(
                canonical_bundle_id_for(blood_slack, None),
                Some("com.tinyspeck.slackmacgap"),
                "{blood_slack}"
            );
        }
    }

    #[test]
    fn safari_web_app_gpu_processes_belong_to_their_web_app() {
        let web_apps = [
            (
                "com.apple.Safari.WebApp.A".to_string(),
                "Twitch".to_string(),
            ),
            (
                "com.apple.Safari.WebApp.B".to_string(),
                "Twitch Studio".to_string(),
            ),
            (
                "com.apple.Safari.WebApp.C".to_string(),
                "YouTube".to_string(),
            ),
        ];
        assert_eq!(
            safari_web_app_for("Twitch Graphics and Media", &web_apps),
            Some("com.apple.Safari.WebApp.A")
        );
        assert_eq!(
            safari_web_app_for("Twitch Studio Graphics and Media", &web_apps),
            Some("com.apple.Safari.WebApp.B")
        );
        assert_eq!(
            safari_web_app_for("YouTube Graphics and Media", &web_apps),
            Some("com.apple.Safari.WebApp.C")
        );
        for other in [
            "Mail Graphics and Media",
            "Safari Graphics and Media",
            "Twitchy Graphics and Media",
            "Twitch",
        ] {
            assert_eq!(safari_web_app_for(other, &web_apps), None, "{other}");
        }
        assert_eq!(safari_web_app_for("Twitch Graphics and Media", &[]), None);
        // A web app is Safari's.
        assert_eq!(
            canonical_bundle_id_for("com.apple.Safari.WebApp.A", None),
            Some("com.apple.Safari")
        );
    }

    #[test]
    fn hyphenated_and_underscored_helpers_are_recognized_as_helpers() {
        for helper in [
            "com.alibaba.DingTalk-Helper",
            "com.tencent.WeWork-Helper",
            "ch.threema.threema-desktop-helper",
            "com.bytedance.lark.helper",
            "com.bytedance.lark.helper.Renderer",
            "com.example.audio_helper",
        ] {
            assert!(is_helper_bundle_id(helper), "{helper}");
        }
        for app in [
            "com.alibaba.DingTalkMac",
            "com.tencent.WeWorkMac",
            "com.electron.8x8---virtual-office",
            "app.tuple.app-Triggers",
        ] {
            assert!(!is_helper_bundle_id(app), "{app}");
        }
    }

    #[test]
    fn solo_mic_sunset_and_same_vendor_apps_are_never_canonicalized() {
        for excluded in [
            // Virtual audio routers & noise cancellers
            "ai.krisp.krispMac",
            "krisp",
            "Krisp.exe",
            "com.rogueamoeba.Loopback",
            "com.rogueamoeba.audiohijack",
            "com.rogueamoeba.soundsource",
            "com.elgato.WaveLink",
            "WaveLink.exe",
            "com.reincubate.macos.cam",
            "app.mmhmm.hybrid",
            "com.all-turtles.mmhmm",
            "NVIDIA Broadcast.exe",
            "voicemeeter.exe",
            "SteelSeriesSonar.exe",
            // Screen & async video recorders
            "com.loom.desktop",
            "Loom.exe",
            "com.timpler.screenstudio",
            "com.obsproject.obs-studio",
            "obs",
            "obs64.exe",
            "com.apple.QuickTimePlayerX",
            "pl.maketheweb.cleanshotx",
            "so.cap.desktop",
            "com.cap.desktop",
            "com.techsmith.camtasia2024",
            "net.telestream.screenflow9",
            // DAWs, podcast editors & voice recorders
            "com.apple.VoiceMemos",
            "org.audacityteam.audacity",
            "org.audacityteam.audacity4",
            "audacity",
            "Audacity.exe",
            "com.descript.beachcube",
            "Descript.exe",
            "com.apple.garageband10",
            "com.apple.logic10",
            "com.ableton.live",
            "com.cockos.reaper",
            "RVS-Riverside.fm-Mac",
            // Dictation, AI voice assistants, IDEs, game launchers & non-call chat
            "com.superduper.superwhisper",
            "com.electron.wispr-flow",
            "com.goodsnooze.MacWhisper",
            "com.prakashjoshipax.VoiceInk",
            "com.openai.chat",
            "com.openai.codex",
            "com.anthropic.claudefordesktop",
            "com.microsoft.VSCode",
            "code",
            "Code.exe",
            "com.todesktop.230313mzl4w4u92",
            "Cursor.exe",
            "dev.zed.Zed",
            "dev.zed.Zed-Preview",
            "zed",
            "com.valvesoftware.steam",
            "steam",
            "steam.exe",
            "GameBar.exe",
            "tv.parsec.www",
            "com.automattic.beeper.desktop",
            "org.zulip.zulip-electron",
            // Vendor prefix & generic updater/runtime traps
            "com.roam-research.desktop-app",
            "com.tencent.qqmusic",
            "com.tencent.qqlive",
            "com.alibaba.Alipay",
            "com.bytedance.capcut",
            "com.electron.other",
            "com.vng.zalopay",
            "com.ringcentral.RingCentral---Click2Call",
            "update",
            "Update.exe",
            "electron",
            "electron.exe",
            // Sunset / retired services
            "com.skype.skype",
            "Skype.exe",
            "com.amazon.Amazon-Chime",
            "org.coscreen.CoScreen",
            "com.facebook.archon",
            "llc.gumbs.multi",
            "com.electron.guilded",
            "us.zoom.ringcentral",
        ] {
            assert_eq!(
                canonical_bundle_id_for(excluded, None),
                None,
                "{excluded} must never match a call app"
            );
        }
    }
}
