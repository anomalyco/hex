import AVFAudio
import Foundation

extension DictationController {
    /// Keep mic warm's default follows the keyboard (`KeyboardBridge.warmDuration`): read again
    /// as Hex comes back and as the keyboard opens it. Where it becomes Off, an idle warm
    /// session ends.
    func refreshWarmDuration() {
        guard !OnboardingFixture.isSnapshot else { return }
        let current = keyboardBridge.warmDuration
        guard current != warmDuration else { return }
        warmDuration = current
        if current == .off, keyboardSessionEnabled, phase == .ready {
            endWarmSession()
        }
    }

    func automaticallyKeepsMicWarm(isSnapshot: Bool = OnboardingFixture.isSnapshot) -> Bool {
        hasActiveScene && !isSnapshot && isModelReady && !MeetingMicrophoneHold.isHeld
            && keyboardBridge.hasExplicitWarmDuration && !suppressedAutomaticWarmUntilForeground
            && audio.recordPermission == .granted
    }

    func automaticallyWarmIfNeeded(isSnapshot: Bool = OnboardingFixture.isSnapshot) {
        guard automaticallyKeepsMicWarm(isSnapshot: isSnapshot), phase == .ready, !warmSession.isWarm,
              pendingHandoff == nil else { return }
        do {
            try audio.startKeepalive()
            enableWarmSessionBookkeeping()
            startKeyboardSessionLoop()
            publishKeyboardSnapshot()
        } catch {
            audio.deactivateSession()
        }
    }

    /// The user's Turn off, distinct from expiry, interruption and failed keepalive teardown.
    func turnOffWarmSession() {
        suppressedAutomaticWarmUntilForeground = true
        endWarmSession()
    }

    /// Always visible: users can choose seamless keyboard audio with the orange mic indicator.
    var showsKeepMicWarm: Bool { true }
}
