import SwiftUI
import UIKit

@main
struct HEXMobileApp: App {
    @Environment(\.scenePhase) private var scenePhase
    @State private var dictation = DictationController.shared
    @State private var openedFromKeyboard = Self.initialOpenedFromKeyboard
    @State private var showSetup = SettingsSnapshotFixture.showsSetupSheet
    @State private var openPage: SettingsPage?
    @State private var meetings = Self.meetingsController
    /// Counts the keyboard's Open Hex taps from the Hex key menu: each one shows Home.
    @State private var homeRequests = 0

    init() {
        TypingLogSettings().turnOffOnce()
        #if DEBUG
        FullKeyboardSettings().applyLaunchArguments()
        TypingLogSettings().applyLaunchArguments()
        HinglishSettings().applyLaunchArguments()
        GreeklishSettings().applyLaunchArguments()
        TwoLanguageDictationSettings().applyLaunchArguments()
        ShowWhatGoesInSettings().applyLaunchArguments()
        ParakeetLiveWordsSettings().applyLaunchArguments()
        VoiceIsolationSettings().applyLaunchArguments()
        WhileDictatingAudioSettings().applyLaunchArguments()
        MultilingualParakeetSettings().applyLaunchArguments()
        KeyboardParakeetSettings().applyLaunchArguments()
        MeetingSettings().applyLaunchArguments()
        SettingsSnapshotFixture.applyDefaults()
        #endif
        KeyboardParakeetSettings().forgetUnavailableWithoutReason()
        HexInbox.sweep()
    }

    private static var meetingsController: MeetingsController {
        #if DEBUG
        if let scene = MeetingsFixture.controller {
            scene.go(to: MeetingsFixture.path)
            return scene
        }
        #endif
        return .shared
    }

    private static var initialOpenedFromKeyboard: Bool {
        #if DEBUG
        let args = ProcessInfo.processInfo.arguments
        guard let idx = args.firstIndex(of: "--snap-state"), idx + 1 < args.count else {
            return false
        }
        return args[idx + 1].hasPrefix("handoff-")
        #else
        return false
        #endif
    }

    #if DEBUG
    @ViewBuilder
    private var debugSnapshotView: some View {
        if let keyboardScene = KeyboardSnapshotStage.requestedScene {
            KeyboardSnapshotStage(scene: keyboardScene)
        } else if let fullKeyboardScene = FullKeyboardSnapshotStage.requestedScene {
            FullKeyboardSnapshotStage(scene: fullKeyboardScene)
        } else if let experimentsScene = ExperimentsSnapshotStage.requestedScene {
            ExperimentsSnapshotStage(scene: experimentsScene)
        } else if let hostedScene = HostedKeyboardConversationStage.requestedScene {
            HostedKeyboardConversationStage(scene: hostedScene, dictation: dictation)
        }
    }

    private static var hasDebugSnapshotScene: Bool {
        KeyboardSnapshotStage.requestedScene != nil
            || FullKeyboardSnapshotStage.requestedScene != nil
            || ExperimentsSnapshotStage.requestedScene != nil
            || HostedKeyboardConversationStage.requestedScene != nil
    }
    #endif

    var body: some Scene {
        WindowGroup {
            if ProcessInfo.processInfo.environment["XCTestConfigurationFilePath"] != nil {
                Color.clear
            } else {
                #if DEBUG
                if Self.hasDebugSnapshotScene {
                    debugSnapshotView
                } else {
                    mainWindowContent
                }
                #else
                mainWindowContent
                #endif
            }
        }
    }

    @ViewBuilder
    private var mainWindowContent: some View {
        #if HEX_RESEARCH
        TypingLabView()
        #else
        ContentView(
            dictation: dictation,
            openedFromKeyboard: $openedFromKeyboard,
            showSetup: $showSetup,
            openPage: $openPage,
            homeRequests: homeRequests,
            meetings: meetings
        )
        #if DEBUG
        .overlay { MeetingsDemoTouch() }
        .task { await MeetingsDirector.shared.play(meetings) }
        #endif
        .onOpenURL { url in
            // What's new waits for an open that no link asked for.
            WhatsNew.openedByLink = true
            // A Hex words file from AirDrop, Files or Open in Hex: its review sheet.
            if HexInbox.open(url) { return }
            // The meeting's Live Activity.
            if url.scheme == HexMeetingActivityAttributes.url.scheme,
               url.host() == HexMeetingActivityAttributes.url.host() {
                guard MeetingSettings().isEnabled || meetings.activeID != nil else { return }
                openedFromKeyboard = false
                meetings.open()
                meetings.openFromLink()
                return
            }
            guard let request = KeyboardLaunchRequest(url: url) else { return }
            if case .setup = request {
                openedFromKeyboard = false
                showSetup = true
            } else if case .translationSettings = request {
                openedFromKeyboard = false
                openPage = .dictation
            } else if case .keyboardSettings = request {
                openedFromKeyboard = false
                openPage = .keyboard
            } else if case .home = request {
                openedFromKeyboard = false
                showSetup = false
                homeRequests += 1
            } else if case .pasteSettings = request {
                openedFromKeyboard = false
                openPage = .keyboard
                if let settingsURL = URL(string: UIApplication.openSettingsURLString) {
                    UIApplication.shared.open(settingsURL)
                }
            } else {
                openedFromKeyboard = true
            }
            dictation.handleKeyboardLaunch(request)
        }
        .onChange(of: scenePhase, initial: true) { _, phase in
            if phase == .background {
                // The next open counts as plain again unless a link comes with it.
                WhatsNew.openedByLink = false
                openedFromKeyboard = false
                meetings.saveNow()
                dictation.appMovedToBackground()
            } else if phase == .active {
                // Labs › Meetings: gives back what a crash left, and tries the sync folder again.
                if MeetingSettings().isEnabled {
                    meetings.open()
                    meetings.syncAll()
                } else if meetings.activeID == nil {
                    meetings.endStaleActivity()
                }
                dictation.endStaleLiveActivities()
                dictation.appBecameActive()
                // Settings › Dictation › Speech model in keyboard: picks its download up.
                dictation.startKeyboardParakeetDownloadIfWanted()
                // Settings › Labs › Smart context autocorrect: downloads its model on Wi-Fi.
                TypingLMDownload.shared.startAutomaticallyIfNeeded()
                // Settings › Labs › 14-language speech model: downloads on Wi-Fi when opted in.
                CohereNanoDownload.shared.startAutomaticallyIfNeeded()
            }
        }
        #endif
    }
}
