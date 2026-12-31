import Foundation

extension DictationController {
    // MARK: - Keyboard Launch

    func handleKeyboardLaunch(_ request: KeyboardLaunchRequest) {
        if request.opensPage {
            return
        }
        // Whatever made the keyboard open Hex, it isn't dictating by itself: the warm default is back.
        keyboardBridge.noteKeyboardOpenedHex()
        refreshWarmDuration()
        // A language picked in the keyboard: prepare it before the handoff records.
        followDictationLanguageSetting()
        handoffNotice = nil

        let currentTime = now()
        if request.isHandoffExpired(at: currentTime) {
            handoffNotice = String(localized: "Timed out")
            pendingHandoff = PendingKeyboardHandoff(
                jobID: nil,
                style: style,
                requestedAt: currentTime
            )
            fulfillPendingHandoffOrPrepare()
            return
        }

        switch request {
        case .setup, .translationSettings, .pasteSettings, .keyboardSettings, .home:
            break

        case .startSession:
            pendingHandoff = PendingKeyboardHandoff(
                jobID: nil,
                style: style,
                requestedAt: currentTime
            )
            fulfillPendingHandoffOrPrepare()

        case .startRecording(let jobID, _, let requestedStyle):
            guard !jobID.isEmpty, jobID != lastHandledLaunchJobID else { return }
            lastHandledLaunchJobID = jobID
            if let requestedStyle {
                setStyle(requestedStyle)
            }
            pendingHandoff = PendingKeyboardHandoff(
                jobID: jobID,
                style: requestedStyle ?? style,
                requestedAt: currentTime
            )
            fulfillPendingHandoffOrPrepare()
        }
    }

    func fulfillPendingHandoffOrPrepare() {
        guard let handoff = pendingHandoff else { return }

        if now() - handoff.requestedAt > KeyboardLaunchRequest.handoffWindow {
            handoffNotice = String(localized: "Timed out")
            pendingHandoff = PendingKeyboardHandoff(
                jobID: nil,
                style: handoff.style,
                requestedAt: now()
            )
        }

        switch phase {
        case .modelRequired:
            prepareModel()
        case .failed:
            if isModelReady {
                transition(capture: .idle)
                activateWarmSessionAndRunHandoff()
            } else {
                prepareModel()
            }
        case .ready:
            activateWarmSessionAndRunHandoff()
        case .preparingModel, .requestingPermission, .recording, .transcribing:
            break
        }
    }

    func resumePendingHandoffIfReady() {
        guard pendingHandoff != nil else { return }
        fulfillPendingHandoffOrPrepare()
    }

    func requestWarmSession() {
        guard !MeetingMicrophoneHold.isHeld else { return }
        pendingHandoff = PendingKeyboardHandoff(
            jobID: nil,
            style: style,
            requestedAt: now()
        )
        fulfillPendingHandoffOrPrepare()
    }

    func activateWarmSessionAndRunHandoff() {
        guard phase == .ready else { return }
        let handoff = pendingHandoff
        pendingHandoff = nil
        guard !MeetingMicrophoneHold.isHeld else {
            // Says why there is no dictation now, and leaves the meeting's audio session alone.
            if let jobID = handoff?.jobID { startRecording(keyboardJobID: jobID) }
            return
        }

        // If a one-shot recording was requested (`warmDuration == .off` and a jobID is present),
        // go straight into recording and release the mic as soon as capture finishes.
        if warmDuration == .off, let jobID = handoff?.jobID {
            let expired = handoff.map { now() - $0.requestedAt > KeyboardLaunchRequest.handoffWindow } ?? false
            if !expired {
                startRecording(
                    keyboardJobID: jobID,
                    styleOverride: handoff?.style,
                    copyToPasteboard: false
                )
                // The keyboard finishes what it handed off: without the loop its Done and
                // Cancel went unread and the recording ran to its 60 s limit.
                startKeyboardSessionLoop()
            } else {
                handoffNotice = String(localized: "Timed out")
            }
            return
        }

        if warmSession.isWarm, audio.isKeepaliveRunning {
            refreshWarmExpiry()
            if let jobID = handoff?.jobID {
                let expired = handoff.map { now() - $0.requestedAt > KeyboardLaunchRequest.handoffWindow } ?? false
                if !expired {
                    startRecording(
                        keyboardJobID: jobID,
                        styleOverride: handoff?.style,
                        copyToPasteboard: false
                    )
                    return
                } else {
                    handoffNotice = String(localized: "Timed out")
                }
            }
            return
        }

        jobGeneration &+= 1
        let requestGen = jobGeneration
        transition(capture: .opening(generation: requestGen, keyboardJobID: nil))
        setKeyboardMessage(nil)

        Task {
            let granted = await audio.requestPermission()
            guard self.jobGeneration == requestGen else { return }
            guard granted else {
                self.pendingHandoff = nil
                transition(capture: .failed(
                    message: TimedMessage(
                        text: String(localized: "Allow microphone access in Settings to dictate."),
                        at: now()
                    ),
                    retryableWithModelReady: false
                ))
                publishKeyboardSnapshot()
                return
            }

            // If we also have a fresh recording job, begin capture directly so we don't bounce keepalive -> recorder!
            if let jobID = handoff?.jobID,
               let requestedAt = handoff?.requestedAt,
               self.now() - requestedAt <= KeyboardLaunchRequest.handoffWindow {
                self.enableWarmSessionBookkeeping()
                self.transition(capture: .idle)
                self.startKeyboardSessionLoop()
                self.startRecording(
                    keyboardJobID: jobID,
                    styleOverride: handoff?.style,
                    copyToPasteboard: false
                )
                return
            }

            if let jobID = handoff?.jobID, !jobID.isEmpty {
                self.handoffNotice = String(localized: "Timed out")
            }

            do {
                try audio.startKeepalive()
                enableWarmSessionBookkeeping(preservingInterruptionSuspension: false)
                transition(capture: .idle)
                startKeyboardSessionLoop()
                publishKeyboardSnapshot()
                resumePendingHandoffIfReady()
            } catch {
                self.pendingHandoff = nil
                audio.deactivateSession()
                transition(capture: .failed(
                    message: TimedMessage(
                        text: UserFacingError.message(for: error, context: .microphone),
                        at: now()
                    ),
                    retryableWithModelReady: false
                ))
                publishKeyboardSnapshot()
            }
        }
    }

    func enableWarmSessionBookkeeping(preservingInterruptionSuspension: Bool = true) {
        let seconds = warmDuration.seconds ?? (15 * 60)
        let suspended = preservingInterruptionSuspension && warmSession.isSuspendedOnInterruption
        setWarmSession(.warm(expiresAt: now() + seconds, suspendedOnInterruption: suspended), remaining: seconds)
    }

    func refreshWarmExpiry() {
        guard warmSession.isWarm, let seconds = warmDuration.seconds else { return }
        setWarmSession(warmSession.refreshing(expiresAt: now() + seconds), remaining: seconds)
    }
}