import AVFAudio
import Foundation
import os
import Speech
import UIKit
import WebKit

/// Experiment: record and transcribe inside the keyboard extension, so dictation
/// needs no Hex app process. Each step is logged to the App Group container
/// (`keyboard-capture-probe.log`) to measure permission and memory limits.
@MainActor
final class KeyboardLocalDictation {
    /// The job being captured or transcribed, shared with its transcription task: whether the
    /// keyboard hid before it finished (its text is then held in the App Group for the next
    /// keyboard, `KeyboardHeldDictation`) and the field it was started in.
    private final class Job {
        let id: String
        let document: UUID?
        var preferences: DictationPipeline.Preferences
        var interrupted = false
        /// The finished recording's file name and length, once it stopped.
        var recording: (fileName: String, seconds: TimeInterval)?
        /// Where the recording stopped when the keyboard closed during it.
        var stoppedAfter: TimeInterval?
        /// Whether the preview showed words for this dictation when it stopped, which Labs ›
        /// Show what goes in needs to hold the text it inserts (`ShowWhatGoesInSettings`).
        var previewShown = false

        init(id: String, document: UUID?, preferences: DictationPipeline.Preferences) {
            self.id = id
            self.document = document
            self.preferences = preferences
        }
    }

    /// The open PCM writer and optional live preview stream created once WebKit's `.started` arrives.
    @MainActor
    private struct AudioSink {
        var pcmFile: KeyboardPCMFile
        var live: KeyboardLiveDictation?
        /// Audio since a possible send (`holdForSend`), at most `KeyboardLiveTyping.sendConfirmation` of it.
        var sendHeld: [Data]?

        mutating func append(_ data: Data) {
            if sendHeld != nil {
                sendHeld?.append(data)
            } else {
                pcmFile.append(data)
                live?.append(data)
            }
        }

        mutating func stopLive() {
            live?.stop()
            live = nil
        }

        mutating func discard() {
            stopLive()
            pcmFile.cancel()
            try? FileManager.default.removeItem(at: pcmFile.url)
        }
    }

    /// Startup and streaming resources for one active capture. Holding `AudioSink` inside
    /// `.awaitingFirstAudio` and `.streaming` makes `.recording` without a PCM file unrepresentable
    /// and replaces `startPending`, `pcmFile`, `live`, `sendHeld`, and `timeline`.
    @MainActor
    private enum CaptureResources {
        case awaitingAudioSession(timeline: CaptureTimeline)
        case awaitingPage(timeline: CaptureTimeline)
        case awaitingFirstAudio(sink: AudioSink, timeline: CaptureTimeline)
        case streaming(sink: AudioSink, audioStartedAt: TimeInterval)

        var isStreaming: Bool {
            if case .streaming = self { return true }
            return false
        }

        mutating func discard() {
            switch self {
            case .awaitingFirstAudio(var sink, _), .streaming(var sink, _):
                sink.discard()
            case .awaitingAudioSession, .awaitingPage:
                break
            }
        }

        func sendMemoryWarning() {
            switch self {
            case .awaitingFirstAudio(let sink, _), .streaming(let sink, _):
                sink.live?.memoryWarning()
            case .awaitingAudioSession, .awaitingPage:
                break
            }
        }
    }

    @MainActor
    private struct CapturingState {
        let job: Job
        let requestedAt: TimeInterval
        var watch: KeyboardCaptureWatch
        var resources: CaptureResources
        var loudness: Float = -62
        var stopRequested = false
    }

    @MainActor
    private enum ArmedState {
        case capturing(CapturingState)
        /// A failure while armed, shown only if the touch is kept: a slide to the menu drops it.
        case failed(job: Job, requestedAt: TimeInterval, message: String, detail: String?)

        var job: Job {
            switch self {
            case .capturing(let state): state.job
            case .failed(let job, _, _, _): job
            }
        }

        var requestedAt: TimeInterval {
            switch self {
            case .capturing(let state): state.requestedAt
            case .failed(_, let requestedAt, _, _): requestedAt
            }
        }
    }

    @MainActor
    private enum Session {
        case idle
        case armed(ArmedState)
        case active(CapturingState)
        case transcribing(job: Job, startedAt: TimeInterval, task: Task<Void, Never>?)
        case finished(job: Job, result: KeyboardResult)
        case failed(message: String, until: TimeInterval)

        var phase: KeyboardLocalCapturePhase {
            switch self {
            case .idle:
                return .idle
            case .armed(.capturing(let state)):
                return .armed(jobID: state.job.id, failed: false)
            case .armed(.failed(let job, _, _, _)):
                return .armed(jobID: job.id, failed: true)
            case .active(let state):
                switch state.resources {
                case .awaitingAudioSession, .awaitingPage, .awaitingFirstAudio:
                    return .starting(jobID: state.job.id)
                case .streaming(_, let audioStartedAt):
                    return .recording(jobID: state.job.id, startedAt: audioStartedAt)
                }
            case .transcribing(let job, _, _):
                return .transcribing(jobID: job.id)
            case .finished(let job, let result):
                return .finished(jobID: job.id, result: result)
            case .failed(let message, let until):
                return .failed(message: message, until: until)
            }
        }

        var job: Job? {
            switch self {
            case .armed(let armed): armed.job
            case .active(let state): state.job
            case .transcribing(let job, _, _), .finished(let job, _): job
            case .idle, .failed: nil
            }
        }

        var loudness: Float {
            switch self {
            case .armed(.capturing(let state)), .active(let state): state.loudness
            default: -62
            }
        }

        var isHoldingAudioSession: Bool {
            switch self {
            case .armed(.capturing), .active: true
            default: false
            }
        }
    }

    private static var activeAudioHolders: Set<Int> = []
    private static var pendingOtherAudioResume = false
    static let pendingStopGrace: TimeInterval = 0.75

    private var session: Session = .idle
    private var phase: KeyboardLocalCapturePhase { session.phase }

    private func setSession(_ next: Session) {
        let oldPhase = session.phase
        if next.isHoldingAudioSession && !session.isHoldingAudioSession {
            Self.releaseGeneration &+= 1
            Self.warmDucking.end()
        }
        session = next
        if next.isHoldingAudioSession {
            Self.activeAudioHolders.insert(ownerID)
        } else {
            Self.activeAudioHolders.remove(ownerID)
        }
        let newPhase = next.phase
        if case .idle = newPhase {
            liveText?.end()
        } else if case .failed = newPhase {
            liveText?.end()
        }
        if newPhase.visibleStage != oldPhase.visibleStage {
            onPhaseChange?()
        }
    }

    /// Fired when the visible dictation stage changes (e.g. starting -> recording on first audio),
    /// so the keyboard refreshes on the same frame without waiting for the next poll tick.
    var onPhaseChange: (() -> Void)?
    /// The page found WebKit's microphone or audio gone (Lockdown Mode,`KeyboardCaptureAvailability`):
    /// the keyboard says why a dictation can't start, with Open Hex, and hands it to Hex after.
    var onCaptureUnavailable: (() -> Void)?
    /// The words so far while recording (`KeyboardLiveDictation`), for the keyboard to show.
    var liveText: LiveDictationText?
    /// One capture web view shared across presentations in this extension process: making a new
    /// `WKWebView` on every presentation and leaving it attached to the old `KeyboardInputView`
    /// kept every dismissed keyboard's view hierarchy alive through WebKit's layout and observer
    /// references. Detached from its host view whenever a keyboard hides or deallocates.
    private static var sharedCapture: KeyboardWebCapture?
    private static var ownership = KeyboardCaptureOwnership()
    private static var dedicatedCaptures: [Int: KeyboardWebCapture] = [:]
    private static var lastOwnerID = 0
    private let ownerID: Int = {
        KeyboardLocalDictation.lastOwnerID += 1
        return KeyboardLocalDictation.lastOwnerID
    }()
    private var capture: KeyboardWebCapture?
    /// Another app played audio as this capture began, which WebKit's capture interrupts.
    private var otherAudioAtStart = false
    /// After a capture ends, long enough for WebKit to have let its audio session go.
    static let resumeOtherAudioDelay: TimeInterval = 0.15
    private static var releaseGeneration = 0
    private static let warmDucking = KeyboardWarmDucking()
    private var keyboardHiding = false
    private static let audioSessionQueue = KeyboardWarmDucking.audioSessionQueue

    func syncWarmDucking(snapshot: KeyboardSnapshot, eligible: Bool, now: TimeInterval) {
        let generation = Self.warmDucking.generation
        Self.warmDucking.sync(owner: ownerID, snapshot: snapshot, eligible: eligible,
                             coldCaptureActive: !Self.activeAudioHolders.isEmpty, now: now,
                             behavior: WhileDictatingAudioSettings().behavior)
        if generation != Self.warmDucking.generation { Self.releaseGeneration &+= 1 }
    }

    func endWarmDucking() { Self.warmDucking.end(owner: ownerID) }


    /// Keyboard dictation sets this process's audio session to record (WebKit captures for
    /// it), and iOS mutes a recording session's haptics by default: key haptics stay on. Runs
    /// asynchronously on `audioSessionQueue` whenever called (and `microphone(for:)` re-applies
    /// it after setting `.playAndRecord`) so it never blocks the main thread while iOS waits
    /// for the first frame.
    static func allowHapticsWhileRecording() {
        audioSessionQueue.async {
            try? AVAudioSession.sharedInstance().setAllowHapticsAndSystemSoundsDuringRecording(true)
        }
    }
    /// A touch-down capture neither kept nor dropped by then is dropped, so a lost touch never
    /// leaves the microphone open. A hold keeps it at 0.35 s.
    static let armedTimeout: TimeInterval = 3
    /// Learn how I type's dictation fixes, read when a dictation starts; empty while off.
    var corrections: () -> [DictationCorrection] = { [] }
    /// The field the keyboard is in, read when a dictation starts.
    var currentDocument: () -> UUID? = { nil }

    /// Updates the active job's style when the user cycles style on the recording panel.
    func updateActiveStyle(_ style: DictationStyle) {
        session.job?.preferences.style = style
    }

    static var isSupported: Bool {
        if #available(iOS 26.0, *) { return true }
        return false
    }

    /// Memory left below iOS's limit for this keyboard that the first dictation needs to start:
    /// the capture web view, its page and WebKit's first use (7–11 MB in the simulator with
    /// the recording screen), the Metal scope's device and pipeline (about 3.5 MB of GPU
    /// memory the simulator doesn't count) and drawables, with margin. iOS ends a keyboard
    /// that passes its limit, which varies by model (testers' 4 GB iPhones hit it), and
    /// switches to the system keyboard; short of this, Dictate opens Hex instead.
    static let startHeadroomNeeded = 32 * 1_048_576
    /// Later dictations reuse the loaded web view, so only the capture and recording screen
    /// start (1–5 MB in the simulator on the dictation bar; up to 8 MB on the full keyboard,
    /// which rebuilds its recording strip and briefly peaks leaving it).
    static let restartHeadroomNeeded = 24 * 1_048_576

    /// Whether in-keyboard dictation can start without passing the memory limit. Where iOS
    /// doesn't say (0, the simulator), it can.
    deinit {
        let id = ownerID
        Task { @MainActor in KeyboardLocalDictation.ownerDidDeinit(id) }
    }

    var hasMemoryToStart: Bool {
        let headroom = os_proc_available_memory()
        let warm = (capture ?? Self.sharedCapture) != nil
        return headroom == 0 || headroom >= (warm ? Self.restartHeadroomNeeded : Self.startHeadroomNeeded)
    }

    var isActive: Bool { phase.isActive }

    /// The capture for `jobID` is the one running: armed, starting, or recording.
    private func isCapturing(_ jobID: String) -> Bool { phase.isCapturing(jobID) }

    func snapshot(now: TimeInterval) -> KeyboardSnapshot? {
        if case .failed(_, let until) = session, until <= now {
            setSession(.idle)
            return nil
        }
        return phase.snapshot(now: now, loudnessDB: session.loudness)
    }

    func markDelivered(resultID: String) {
        if case .finished(_, let result) = session, result.id == resultID {
            setSession(.idle)
        }
    }

    /// Makes the capture web view and loads its page before the first dictation, so the Hex
    /// key only has the microphone left to open. Nothing here asks for the microphone or the
    /// audio session, so no orange dot shows until a dictation starts. Skipped while short of
    /// the memory a first dictation needs (it would open Hex instead) and without the
    /// microphone allowed (it would fail).
    func prepare(in host: UIView) {
        keyboardHiding = false
        if capture?.isTornDown == true { capture = nil }
        if Self.sharedCapture?.isTornDown == true { Self.sharedCapture = nil }
        if Self.pendingOtherAudioResume { releaseAudioSession() }
        guard Self.isSupported, capture == nil, !isActive, Self.ownership.canAcquire(by: ownerID) else { return }
        let headroom = os_proc_available_memory()
        let needed = Self.sharedCapture == nil ? Self.startHeadroomNeeded : Self.restartHeadroomNeeded
        guard headroom == 0 || headroom >= needed else { return }
        guard Self.microphoneAllowed else { return }
        if let reused = Self.sharedCapture {
            Self.ownership.acquireIdle(by: ownerID)
            reused.attach(to: host)
            listenWhileIdle(reused)
            capture = reused
            return
        }
        let started = Date()
        let created = KeyboardWebCapture(host: host)
        Self.sharedCapture = created
        Self.ownership.acquireIdle(by: ownerID)
        capture = created
        listenWhileIdle(created)
        KeyboardProbeLog.shared.write("capture prepared in \(Int(Date().timeIntervalSince(started) * 1000)) ms \(KeyboardProbeLog.memory())")
    }

    private func acquireCaptureForStart(in host: UIView) -> KeyboardWebCapture? {
        keyboardHiding = false
        if capture?.isTornDown == true { capture = nil }
        if Self.sharedCapture?.isTornDown == true { Self.sharedCapture = nil }
        if let own = capture, own !== Self.sharedCapture {
            own.attach(to: host)
            return own
        }
        if Self.ownership.canAcquire(by: ownerID) {
            let shared = Self.sharedCapture ?? KeyboardWebCapture(host: host)
            shared.attach(to: host)
            Self.sharedCapture = shared
            Self.ownership.beginCapture(by: ownerID)
            capture = shared
            return shared
        }
        // Cap secondary dedicated WKWebViews to 1 and enforce start headroom so duplicate VCs
        // cannot trigger a 60 MB extension jetsam.
        let headroom = os_proc_available_memory()
        guard Self.dedicatedCaptures.isEmpty,
              headroom == 0 || headroom >= Self.startHeadroomNeeded else {
            return nil
        }
        let dedicated = KeyboardWebCapture(host: host)
        capture = dedicated
        Self.dedicatedCaptures[ownerID] = dedicated
        return dedicated
    }

    private func endCaptureOwnership() {
        if capture === Self.sharedCapture {
            Self.ownership.endCapture(by: ownerID)
        }
    }

    private func stopAndListenWhileIdleIfOwned() {
        if let capture, capture !== Self.sharedCapture || Self.ownership.owner == ownerID {
            listenWhileIdle(capture)
            capture.stop(discardPendingBuffer: true)
        }
    }

    /// Detaches the capture web view when this keyboard hides, only if this keyboard still owns
    /// the shared capture (or nobody does). When a newer keyboard already took ownership, this
    /// keyboard drops only its own pointer.
    private func parkCapture() {
        guard let current = capture else { return }
        capture = nil
        guard current === Self.sharedCapture else {
            Self.dedicatedCaptures.removeValue(forKey: ownerID)
            current.tearDown()
            return
        }
        guard Self.ownership.park(by: ownerID) else { return }
        current.detach()
        Self.listenWhileParked(current)
    }

    private static func ownerDidDeinit(_ id: Int) {
        warmDucking.end(owner: id)
        activeAudioHolders.remove(id)
        if let dedicated = dedicatedCaptures.removeValue(forKey: id) {
            dedicated.stop(discardPendingBuffer: true)
            dedicated.tearDown()
        }
        guard ownership.ownerDidDeinit(id), let capture = sharedCapture else { return }
        capture.stop()
        capture.detach()
        listenWhileParked(capture)
    }

    func handleMemoryWarning() {
        switch session {
        case .armed(.capturing(let state)), .active(let state):
            state.resources.sendMemoryWarning()
        default:
            break
        }
        KeyboardParakeet.shared.handleMemoryWarning()
        KeyboardCohereNano.shared.handleMemoryWarning()
        // Evict WebKit whenever microphone capture has already finished (including .transcribing!).
        guard !session.isHoldingAudioSession else { return }
        let current = capture
        capture = nil
        if let current, current !== Self.sharedCapture {
            Self.dedicatedCaptures.removeValue(forKey: ownerID)
            current.tearDown()
        }
        for (id, dedicated) in Self.dedicatedCaptures where !Self.activeAudioHolders.contains(id) {
            Self.dedicatedCaptures.removeValue(forKey: id)
            dedicated.tearDown()
        }
        guard Self.ownership.evictForMemoryWarning(by: ownerID) else { return }
        let evicted = Self.sharedCapture
        Self.sharedCapture = nil
        evicted?.tearDown()
    }

    /// The page between dictations: a prepared page loading, or one whose content process
    /// ends, which the next start replaces.
    private func listenWhileIdle(_ capture: KeyboardWebCapture) {
        capture.onEvent = { [weak self, weak capture] event in
            guard let self, let capture else { return }
            self.handleIdle(event, capture: capture)
        }
    }

    private static func listenWhileParked(_ capture: KeyboardWebCapture) {
        capture.onEvent = { [weak capture] event in
            guard let capture else { return }
            switch event {
            case .loaded:
                let ms = Int((Date().timeIntervalSince1970 - capture.createdAt) * 1000)
                KeyboardProbeLog.shared.write("capture page loaded in \(ms) ms \(KeyboardProbeLog.memory())")
            case .processTerminated:
                if sharedCapture === capture, ownership.dropTerminated(by: nil) {
                    sharedCapture = nil
                    Task { @MainActor in capture.tearDown() }
                }
            case .started:
                capture.stop()
            default:
                break
            }
        }
    }

    private func handleIdle(_ event: KeyboardWebCapture.Event, capture: KeyboardWebCapture) {
        switch event {
        case .loaded:
            let ms = Int((Date().timeIntervalSince1970 - capture.createdAt) * 1000)
            KeyboardProbeLog.shared.write("capture page loaded in \(ms) ms \(KeyboardProbeLog.memory())")
        case .processTerminated:
            if capture === self.capture || capture === Self.sharedCapture { dropEndedCapture() }
        case .started:
            // A dropped start that got its microphone anyway: close it.
            capture.stop()
        default:
            break
        }
    }

    /// The web view's content process ended: the next start makes a new one, and this one
    /// leaves the keyboard's view once WebKit's callback has returned.
    private func dropEndedCapture() {
        let current = capture
        capture = nil
        if let current, current !== Self.sharedCapture {
            Self.dedicatedCaptures.removeValue(forKey: ownerID)
            Task { @MainActor in current.tearDown() }
            return
        }
        guard Self.ownership.dropTerminated(by: ownerID) else { return }
        let ended = Self.sharedCapture
        Self.sharedCapture = nil
        Task { @MainActor in ended?.tearDown() }
    }

    /// The keyboard extension itself may not record (audiomxd: "it is an extension and
    /// doesn't have entitlements to record audio"), so capture runs in WebKit's media
    /// process through getUserMedia, attributed to Hex's microphone permission.
    /// The page asks for Settings › Microphone's input by name (`microphone(for:)`): left to
    /// itself, WebKit takes the input of the route already playing, the iPhone's microphone
    /// while a car or headphones play over A2DP, whatever the setting.
    /// WebKit's capture session doesn't mix: other apps' video and music pause while it
    /// records, and `releaseAudioSession` asks them to resume afterwards.
    /// `pressedAt` is the Hex key's touch-down (wall clock), where the start's timeline begins.
    /// A capture armed at touch-down becomes this dictation.
    func start(in host: UIView, microphone: MicrophoneChoice, pressedAt: TimeInterval? = nil) {
        if case .armed = session {
            keepArmed()
            return
        }
        guard !isActive else { return }
        begin(in: host, microphone: microphone, pressedAt: pressedAt, armed: false)
    }

    /// The touch became a slide (the style menu) or was cancelled: the touch-down capture
    /// stops, its audio is deleted, and nothing is transcribed.
    func discard(reason: String = "slide or cancelled touch") {
        guard case .armed(let armed) = session else { return }
        let startedAt = armed.requestedAt
        if case .capturing(var state) = armed {
            state.resources.discard()
        }
        endCaptureOwnership()
        stopAndListenWhileIdleIfOwned()
        setSession(.idle)
        releaseAudioSession()
        KeyboardProbeLog.shared.write("touch-down capture discarded after \(Int((Date().timeIntervalSince1970 - startedAt) * 1000)) ms (\(reason))")
    }

    private func keepArmed() {
        guard case .armed(let armed) = session else { return }
        switch armed {
        case .failed(_, _, let message, let detail):
            endCaptureOwnership()
            releaseAudioSession()
            KeyboardProbeLog.shared.write("FAILED: \(detail ?? message) \(KeyboardProbeLog.memory())")
            setSession(.failed(message: message, until: Date().timeIntervalSince1970 + 6))
        case .capturing(let state):
            setSession(.active(state))
            let liveLabel = state.resources.isStreaming ? "already live" : "waiting for first audio"
            KeyboardProbeLog.shared.write("touch-down capture kept after \(Int((Date().timeIntervalSince1970 - state.requestedAt) * 1000)) ms (\(liveLabel))")
        }
    }

    /// This process keeps the permission it read when it started, so a keyboard opened before
    /// Hex was allowed the microphone (onboarding's practice field) still reads it as not
    /// allowed: Hex's own reading counts too. WebKit still checks (NotAllowedError).
    private static var microphoneAllowed: Bool {
        AVAudioApplication.shared.recordPermission == .granted || KeyboardBridge().appMicrophoneAllowed
    }

    /// Opens the microphone for a new job, armed (touch-down) or recording; nil when it can't.
    @discardableResult
    private func begin(in host: UIView, microphone: MicrophoneChoice, pressedAt: TimeInterval?, armed: Bool) -> String? {
        let log = KeyboardProbeLog.shared
        guard !MeetingMicrophoneLease.isActive() else {
            log.write("start(web\(armed ? ", touch-down" : "")): blocked by active meeting")
            setSession(.failed(message: MeetingMicrophoneLease.message, until: Date().timeIntervalSince1970 + 6))
            return nil
        }
        let appAllowed = KeyboardBridge().appMicrophoneAllowed
        guard Self.microphoneAllowed else {
            log.write("start(web\(armed ? ", touch-down" : "")): mic=\(Self.describe(AVAudioApplication.shared.recordPermission)) app=no")
            fail("Allow the microphone in Hex first")
            return nil
        }
        let jobID = UUID().uuidString
        let requestedAt = Date()
        let requestedTime = requestedAt.timeIntervalSince1970
        let preferences = DictationPipeline.Preferences.current(
            style: KeyboardBridge().style,
            corrections: corrections()
        )
        let job = Job(id: jobID, document: currentDocument(), preferences: preferences)
        let timeline = CaptureTimeline(
            pressedAt: min(pressedAt ?? requestedTime, requestedTime),
            requestedAt: requestedTime
        )
        let state = CapturingState(
            job: job,
            requestedAt: requestedTime,
            watch: KeyboardCaptureWatch(startedAt: requestedTime),
            resources: .awaitingAudioSession(timeline: timeline)
        )
        guard let capture = acquireCaptureForStart(in: host) else {
            fail(UserFacingError.Context.microphone.fallback, detail: "No memory or slot for secondary capture web view")
            return nil
        }
        setSession(armed ? .armed(.capturing(state)) : .active(state))
        capture.onEvent = { [weak self] event in
            self?.handle(event, jobID: jobID, requestedAt: requestedAt)
        }
        let voiceIsolationEnabled = VoiceIsolationSettings().isEnabled
        let label = armed ? ", touch-down" : ""
        Self.audioSessionQueue.async { [weak self, weak capture] in
            log.write("start(web\(label)): mic=\(Self.describe(AVAudioApplication.shared.recordPermission)) app=\(appAllowed ? "granted" : "no") speech=\(Self.describe(SFSpeechRecognizer.authorizationStatus())) \(KeyboardProbeLog.memory())")
            let otherAudio = AVAudioSession.sharedInstance().isOtherAudioPlaying
            let input = Self.microphone(for: microphone, voiceIsolation: voiceIsolationEnabled)
            DispatchQueue.main.async {
                MainActor.assumeIsolated {
                    guard let self, let capture, self.capture === capture,
                          self.advanceFromAudioSession(jobID: jobID) else { return }
                    self.otherAudioAtStart = self.otherAudioAtStart || otherAudio
                    capture.start(
                        microphone: input?.name,
                        builtInFallback: microphone != .bluetooth,
                        voiceIsolation: voiceIsolationEnabled
                    )
                }
            }
        }
        return jobID
    }

    private func advanceFromAudioSession(jobID: String) -> Bool {
        switch session {
        case .armed(.capturing(var state)) where state.job.id == jobID:
            guard case .awaitingAudioSession(let timeline) = state.resources else { return false }
            state.resources = .awaitingPage(timeline: timeline)
            setSession(.armed(.capturing(state)))
            return true
        case .active(var state) where state.job.id == jobID:
            guard case .awaitingAudioSession(let timeline) = state.resources else { return false }
            state.resources = .awaitingPage(timeline: timeline)
            setSession(.active(state))
            return true
        default:
            return false
        }
    }

    /// Asks the video or music the capture interrupted to resume (`InterruptedAudio`), once
    /// WebKit has let its session go and unless another capture has started.
    private func releaseAudioSession() {
        Self.pendingOtherAudioResume = Self.pendingOtherAudioResume || otherAudioAtStart
        otherAudioAtStart = false
        guard Self.pendingOtherAudioResume else { return }
        Self.releaseGeneration &+= 1
        let generation = Self.releaseGeneration
        let settle = keyboardHiding ? 0.06 : Self.resumeOtherAudioDelay
        let restore = {
            DispatchQueue.main.asyncAfter(deadline: .now() + settle) {
                guard Self.releaseGeneration == generation, Self.activeAudioHolders.isEmpty,
                      !Self.warmDucking.isActive,
                      Self.pendingOtherAudioResume else { return }
                Self.pendingOtherAudioResume = false
                Self.audioSessionQueue.async {
                    do {
                        try InterruptedAudio.restoreAfterWebCapture(
                            AVAudioSession.sharedInstance(), playingAtStart: true
                        )
                    } catch {
                        let ns = error as NSError
                        KeyboardProbeLog.shared.write("restoring other audio failed: \(ns.domain) \(ns.code)")
                        DispatchQueue.main.async { Self.pendingOtherAudioResume = true }
                    }
                }
            }
        }
        if keyboardHiding {
            // The extension may be suspended before WebKit answers. Stop tracks without
            // flushing and give the GPU a short settle, retaining recovery for next prepare.
            capture?.stop(discardPendingBuffer: true)
            restore()
        } else if let capture {
            capture.afterStopped(restore)
        } else {
            restore()
        }
    }

    nonisolated private static func microphone(for choice: MicrophoneChoice, voiceIsolation: Bool) -> Microphone? {
        let session = AVAudioSession.sharedInstance()
        let allowingBluetooth = choice.allowsBluetooth
        do {
            do {
                try session.setCategory(
                    .playAndRecord,
                    mode: MicrophoneRoute.mode(allowingBluetooth: allowingBluetooth, voiceIsolation: voiceIsolation),
                    options: MicrophoneRoute.categoryOptions(allowingBluetooth: allowingBluetooth, voiceIsolation: voiceIsolation)
                )
            } catch where MicrophoneRoute.usesHighQualityBluetooth(allowingBluetooth: allowingBluetooth, voiceIsolation: voiceIsolation) {
                try session.setCategory(
                    .playAndRecord,
                    mode: MicrophoneRoute.mode(allowingBluetooth: allowingBluetooth, voiceIsolation: false, highQualityAvailable: false),
                    options: MicrophoneRoute.categoryOptions(allowingBluetooth: allowingBluetooth, voiceIsolation: false, highQualityAvailable: false)
                )
            }
            try? session.setAllowHapticsAndSystemSoundsDuringRecording(true)
            let inputs = session.microphones
            let input = MicrophoneRoute.capture(choice, from: inputs)
            try? session.prefer(input)
            let listed = inputs.map { "\($0.name) (\($0.port.rawValue))" }.joined(separator: ", ")
            KeyboardProbeLog.shared.write("microphone \(choice.rawValue): \(input?.name ?? "none") of [\(listed)]")
            return input
        } catch {
            KeyboardProbeLog.shared.write("microphone \(choice.rawValue) unknown: \(describe(error))")
            return nil
        }
    }

    private func mutateCapturing(jobID: String, _ body: (inout CapturingState) -> Void) -> Bool {
        switch session {
        case .armed(.capturing(var state)) where state.job.id == jobID:
            body(&state)
            setSession(.armed(.capturing(state)))
            return true
        case .active(var state) where state.job.id == jobID:
            body(&state)
            setSession(.active(state))
            return true
        default:
            return false
        }
    }

    private func handle(_ event: KeyboardWebCapture.Event, jobID: String, requestedAt: Date) {
        let log = KeyboardProbeLog.shared
        switch event {
        case .started(let sampleRate, let bufferFrames, let device, let steps):
            log.write("web capture started in \(Int(Date().timeIntervalSince(requestedAt) * 1000)) ms at \(Int(sampleRate)) Hz (-> \(Int(KeyboardPCMFile.targetSampleRate)) Hz) from \(device) \(KeyboardProbeLog.memory())")
            var openError: Error?
            var accepted = false
            let matched = mutateCapturing(jobID: jobID) { state in
                guard case .awaitingPage(var timeline) = state.resources else { return }
                accepted = true
                if let capture {
                    timeline.noteStarted(capture: capture, steps: steps, sampleRate: sampleRate, bufferFrames: bufferFrames)
                }
                do {
                    let url = FileManager.default.temporaryDirectory.appendingPathComponent("keyboard-\(jobID).wav")
                    let pcmFile = try KeyboardPCMFile(url: url, inputSampleRate: sampleRate)
                    let live = KeyboardLiveDictation.start(sampleRate: sampleRate, text: liveText)
                    state.resources = .awaitingFirstAudio(
                        sink: AudioSink(pcmFile: pcmFile, live: live),
                        timeline: timeline
                    )
                } catch {
                    openError = error
                }
            }
            guard matched, accepted else {
                // Done came before the microphone did, or a stale page started: nothing to record.
                capture?.stop()
                return
            }
            if let openError {
                capture?.stop(discardPendingBuffer: true)
                fail(UserFacingError.Context.microphone.fallback, detail: "Could not create audio file: \(Self.describe(openError))")
            }
        case .samples(let data, let peak):
            guard !data.isEmpty else { return }
            let now = Date().timeIntervalSince1970
            var stopAfterFirstChunk = false
            _ = mutateCapturing(jobID: jobID) { state in
                state.watch.heardAudio(at: now)
                state.loudness = peak > 0 ? max(-62, 20 * log10(peak)) : -62
                switch state.resources {
                case .awaitingFirstAudio(var sink, let timeline):
                    log.write("\(timeline.firstBuffer(at: now)) \(KeyboardProbeLog.memory())")
                    sink.append(data)
                    state.resources = .streaming(sink: sink, audioStartedAt: now)
                    stopAfterFirstChunk = state.stopRequested
                case .streaming(var sink, let audioStartedAt):
                    sink.append(data)
                    state.resources = .streaming(sink: sink, audioStartedAt: audioStartedAt)
                case .awaitingAudioSession, .awaitingPage:
                    break
                }
            }
            if stopAfterFirstChunk {
                capture?.stop()
            }
        case .state(let pageState):
            let now = Date().timeIntervalSince1970
            _ = mutateCapturing(jobID: jobID) { state in
                let into = String(format: "%.1f", pageState.at - requestedAt.timeIntervalSince1970)
                log.write("page \(pageState.cause) at +\(into) s: \(pageState.summary)")
                switch state.watch.page(pageState, at: now) {
                case .interrupted:
                    log.write("capture interrupted: waiting up to \(Int(KeyboardJobWatchdog.captureInterruption)) s for it to come back")
                case .resumed(let after):
                    log.write("capture back after \(String(format: "%.1f", after)) s: the same dictation goes on")
                case nil:
                    break
                }
            }
        case .stopped:
            finishRecording(jobID: jobID)
        case .failed(let message):
            guard isCapturing(jobID) else { return }
            capture?.stop(discardPendingBuffer: true)
            fail(
                message.hasPrefix("NotAllowedError") ? "Allow the microphone in Hex first" : UserFacingError.Context.microphone.fallback,
                detail: "Web capture: \(message)"
            )
        case .processTerminated:
            // The next start needs a new web view; this one leaves the keyboard's view too,
            // instead of staying behind with its page.
            dropEndedCapture()
            // Only a capture loses anything: a later dictation's page may end while idle.
            guard isCapturing(jobID) else {
                KeyboardProbeLog.shared.write("capture process ended while idle")
                return
            }
            fail(UserFacingError.Context.microphone.fallback, detail: "WebKit capture process ended")
        case .loaded:
            break
        case .capability(let capability):
            // The page just loaded, so this is the one probe per keyboard (and the first tap's
            // answer, as the page loads before it). Lockdown Mode's missing microphone is kept
            // for the next tap and the next keyboard; nothing else changes.
            let known = KeyboardCaptureAvailability()
            let wasUnavailable = known.isUnavailable
            known.record(capability)
            guard capability.isUnavailable, !wasUnavailable else { return }
            KeyboardProbeLog.shared.write("web capture unavailable: mic=\(capability.hasGetUserMedia) audio=\(capability.hasAudioContext)")
            onCaptureUnavailable?()
        }
    }

    func cancel() {
        switch session {
        case .armed(.capturing(var state)), .active(var state):
            state.resources.discard()
        case .transcribing(_, _, let task):
            task?.cancel()
        default:
            break
        }
        endCaptureOwnership()
        stopAndListenWhileIdleIfOwned()
        setSession(.idle)
        releaseAudioSession()
        KeyboardProbeLog.shared.write("cancelled")
    }

    func stop() {
        guard case .active(var state) = session else { return }
        switch state.resources {
        case .awaitingAudioSession, .awaitingPage, .awaitingFirstAudio:
            guard !state.stopRequested else { return }
            state.stopRequested = true
            let jobID = state.job.id
            setSession(.active(state))
            // Give cold WebKit capture a brief grace window to deliver its buffered PTT speech
            // before stopping; if nothing arrives in time, surface clear feedback instead of a silent drop.
            DispatchQueue.main.asyncAfter(deadline: .now() + Self.pendingStopGrace) { [weak self] in
                guard let self, case .active(let current) = self.session,
                      current.job.id == jobID, !current.resources.isStreaming else { return }
                self.stopAndListenWhileIdleIfOwned()
                self.fail(
                    String(localized: "Hold a little longer to talk"),
                    detail: "push-to-talk released before audio arrived",
                    duration: 3
                )
            }
        case .streaming:
            capture?.stop()
        }
    }

    private func stopUnstartedCapture(reason: String) {
        if case .active(var state) = session {
            state.resources.discard()
        }
        stopAndListenWhileIdleIfOwned()
        endQuietly(reason)
    }

    /// Type as I speak's field just read empty with its words in it: the audio from here is held
    /// until it is sure (`KeyboardLiveTyping.sendConfirmation`), then goes to a new dictation
    /// (a send) or on into this one, so the cut is where the field first read empty.
    func holdForSend() {
        guard case .active(var state) = session,
              case .streaming(var sink, let startedAt) = state.resources,
              sink.sendHeld == nil else { return }
        sink.sendHeld = []
        state.resources = .streaming(sink: sink, audioStartedAt: startedAt)
        setSession(.active(state))
    }

    func releaseSend(sent: Bool) {
        guard case .active(var state) = session,
              case .streaming(var sink, var startedAt) = state.resources,
              let held = sink.sendHeld else { return }
        sink.sendHeld = nil
        let ms = Int(Double(held.reduce(0) { $0 + $1.count } / 2) / sink.pcmFile.inputSampleRate * 1000)
        KeyboardProbeLog.shared.write("\(sent ? "a send" : "not a send"): \(held.count) chunks (\(ms) ms) held since the field read empty go to the \(sent ? "new" : "same") dictation")
        if sent {
            guard let refreshed = startAfresh(sink: &sink, startedAt: startedAt) else { return }
            startedAt = refreshed
        }
        for chunk in held {
            sink.append(chunk)
        }
        state.resources = .streaming(sink: sink, audioStartedAt: startedAt)
        setSession(.active(state))
    }

    /// Type as I speak's words were sent: the dictation so far is over and its audio goes, and
    /// the same capture goes on as a new dictation with its own file, live words, final text and
    /// length (`KeyboardParakeetBudget.longestAudio`). Every chunk the page sends lands in
    /// exactly one dictation's file, so none is lost or transcribed twice.
    private func startAfresh(sink: inout AudioSink, startedAt: TimeInterval) -> TimeInterval? {
        let old = sink.pcmFile
        let frames = old.close()
        try? FileManager.default.removeItem(at: old.url)
        sink.stopLive()
        if let text = liveText, text.transcript != nil {
            text.begin(showsPreview: text.showsPreview, typesIntoField: text.typesIntoField)
        }
        do {
            sink.pcmFile = try KeyboardPCMFile(url: old.url, inputSampleRate: old.inputSampleRate)
        } catch {
            capture?.stop()
            fail(UserFacingError.Context.microphone.fallback, detail: "Could not create audio file: \(Self.describe(error))")
            return nil
        }
        sink.live = KeyboardLiveDictation.start(sampleRate: old.inputSampleRate, text: liveText)
        let restartedAt = Date().timeIntervalSince1970
        KeyboardProbeLog.shared.write("sent after \(String(format: "%.1f", restartedAt - startedAt)) s, frames=\(frames): a new dictation from the next chunk \(KeyboardProbeLog.memory())")
        return restartedAt
    }

    /// The keyboard is going away mid-dictation (dismissed, or another app came forward).
    /// A touch still deciding is dropped; a recording stops and keeps what was said, without
    /// waiting for the page (WebKit may not answer once the keyboard is gone); and the job's
    /// text is held for the next keyboard instead of being lost with this one.
    func keyboardWillHide() {
        endWarmDucking()
        keyboardHiding = true
        switch session {
        case .armed:
            discard(reason: "keyboard hidden")
        case .active(let state):
            if state.resources.isStreaming {
                state.job.interrupted = true
                KeyboardProbeLog.shared.write("keyboard hidden while recording: finishing with what was said")
                stopAndListenWhileIdleIfOwned()
                finishRecording(jobID: state.job.id)
            } else {
                stopUnstartedCapture(reason: "keyboard hidden before audio arrived")
            }
        case .transcribing(let job, _, _):
            if !job.interrupted {
                job.interrupted = true
                KeyboardProbeLog.shared.write("keyboard hidden while transcribing: holding its text for the next keyboard")
                Self.leaveRecording(of: job)
            }
        case .finished(let job, let result):
            // Shown but not yet inserted: the next keyboard inserts it.
            Self.hold(resultID: result.id, text: result.transcript, heard: result.heard, document: job.document)
            setSession(.idle)
        case .idle, .failed:
            break
        }
        releaseAudioSession()
        parkCapture()
    }

    /// Self-heal, on every poll while the keyboard shows: a capture that went quiet finishes
    /// with what it heard, and a transcription that never returns is given up, so the
    /// keyboard never stays in recording or transcribing with nothing behind it.
    func healIfStalled(now: TimeInterval) {
        #if targetEnvironment(simulator)
        runSimulatorScript()
        #endif
        switch session {
        case .active(let state) where state.watch.isStalled(now: now):
            if state.resources.isStreaming {
                if let since = state.watch.interruptedSince {
                    KeyboardProbeLog.shared.write("capture interrupted for \(Int(now - since)) s: finishing with what it heard")
                } else {
                    KeyboardProbeLog.shared.write("capture silent for \(Int(now - state.watch.lastAudio)) s: finishing with what it heard")
                }
                if let capture {
                    listenWhileIdle(capture)
                    capture.stop()
                }
                finishRecording(jobID: state.job.id)
            } else {
                KeyboardProbeLog.shared.write("capture timed out after \(Int(now - state.watch.lastAudio)) s before first audio")
                stopAndListenWhileIdleIfOwned()
                fail(UserFacingError.Context.microphone.fallback, detail: "capture timed out before first audio")
            }
        case .transcribing(_, let startedAt, let task) where KeyboardJobWatchdog.isStalled(.transcribing, lastProgress: startedAt, now: now):
            KeyboardProbeLog.shared.write("transcription stuck for \(Int(now - startedAt)) s: giving up")
            task?.cancel()
            setSession(.idle)
        case .idle:
            recoverLeftRecording(now: now)
        default:
            break
        }
    }

    /// A recording an earlier keyboard closed during and never transcribed (iOS ended it while
    /// the screen was locked): transcribe it now and hold its text, as that keyboard would have.
    private func recoverLeftRecording(now: TimeInterval) {
        guard #available(iOS 26.0, *), let record = KeyboardInterruptedRecording.load(),
              !Self.transcribingJobs.contains(record.jobID) else { return }
        guard !record.isExpired(at: now), FileManager.default.fileExists(atPath: record.url.path) else {
            KeyboardInterruptedRecording.clear(jobID: record.jobID)
            return
        }
        Self.transcribingJobs.insert(record.jobID)
        let preferences = DictationPipeline.Preferences.current(style: KeyboardBridge().style, corrections: corrections())
        KeyboardProbeLog.shared.write("transcribing a recording an earlier keyboard left: \(String(format: "%.1f", record.seconds)) s")
        Task {
            defer {
                Self.transcribingJobs.remove(record.jobID)
                KeyboardInterruptedRecording.clear(jobID: record.jobID)
            }
            do {
                let (heard, language, _) = try await KeyboardTranscription.transcribe(
                    record.url, hints: preferences.recognitionHints, audioSeconds: record.seconds
                )
                let steps = await DictationPipeline(preferences: preferences, language: language.identifier)
                    .run(heard, translationSource: language.locale.language)
                guard !steps.formatted.isEmpty else { return }
                Self.hold(
                    resultID: UUID().uuidString,
                    text: steps.formatted,
                    heard: steps.translated == nil ? steps.heard : nil,
                    document: record.document,
                    stoppedAfter: record.cutShort ? record.seconds : nil
                )
            } catch {
                KeyboardProbeLog.shared.write("a left recording didn't transcribe: \(Self.describe(error))")
            }
        }
    }

    #if targetEnvironment(simulator)
    /// Simulator only, which has no microphone and no interruptions (`ios/docs/dictation.md`):
    /// `capture-debug.js` left in the App Group runs once in the capture page, to stand in a
    /// recording for the microphone or interrupt the capture by hand, and each recording is
    /// kept there as `capture-debug.wav` to hear what the keyboard got.
    private func runSimulatorScript() {
        guard let capture, let group = Self.simulatorFolder else { return }
        let url = group.appendingPathComponent("capture-debug.js")
        guard let script = try? String(contentsOf: url, encoding: .utf8) else { return }
        try? FileManager.default.removeItem(at: url)
        capture.evaluate(script)
        KeyboardProbeLog.shared.write("simulator: ran capture-debug.js (\(script.count) characters)")
    }

    private static func keepForSimulator(_ recording: URL) {
        guard let kept = simulatorFolder?.appendingPathComponent("capture-debug.wav") else { return }
        try? FileManager.default.removeItem(at: kept)
        try? FileManager.default.copyItem(at: recording, to: kept)
    }

    private static var simulatorFolder: URL? {
        FileManager.default.containerURL(forSecurityApplicationGroupIdentifier: KeyboardBridge.appGroup)
    }
    #endif

    private static func hold(resultID: String, text: String, heard: String?, document: UUID?, stoppedAfter: TimeInterval? = nil) {
        KeyboardBridge().heldDictation = KeyboardHeldDictation(
            id: resultID,
            text: text,
            heard: heard,
            document: document,
            finishedAt: Date().timeIntervalSince1970,
            stoppedAfter: stoppedAfter
        )
        KeyboardProbeLog.shared.write("held a dictation for the next keyboard: \(text.count) chars")
    }

    /// The jobs this keyboard process is transcribing, which no keyboard view may start again
    /// from the recording they left (`recoverLeftRecording`).
    private static var transcribingJobs: Set<String> = []

    /// Keeps `job`'s recording for whichever keyboard comes next, in case iOS ends this one
    /// before it has transcribed it (`KeyboardInterruptedRecording`).
    private static func leaveRecording(of job: Job) {
        guard let recording = job.recording else { return }
        KeyboardInterruptedRecording(
            jobID: job.id,
            fileName: recording.fileName,
            document: job.document,
            seconds: recording.seconds,
            cutShort: job.stoppedAfter != nil,
            at: Date().timeIntervalSince1970
        ).save()
    }

    private func finishRecording(jobID: String) {
        releaseSend(sent: false)
        guard case .active(let state) = session, state.job.id == jobID else { return }
        guard case .streaming(var sink, let startedAt) = state.resources else {
            stopUnstartedCapture(reason: "stopped before audio arrived")
            return
        }
        sink.stopLive()
        endCaptureOwnership()
        releaseAudioSession()
        let job = state.job
        // Labs › Show what goes in: the preview's words are not this dictation's text, so note
        // whether there were any before the sink drops them (`ShowWhatGoesInSettings`).
        job.previewShown = liveText.map { $0.showsPreview && $0.transcript != nil } ?? false
        let file = sink.pcmFile
        let seconds = Date().timeIntervalSince1970 - startedAt
        let frames: AVAudioFramePosition
        do {
            frames = try file.finish()
        } catch {
            try? FileManager.default.removeItem(at: file.url)
            fail(
                UserFacingError.Context.microphone.fallback,
                detail: "Could not save audio file: \(Self.describe(error))"
            )
            return
        }
        KeyboardProbeLog.shared.write("stopped after \(String(format: "%.1f", seconds)) s, frames=\(frames) \(KeyboardProbeLog.memory())")
        #if targetEnvironment(simulator)
        Self.keepForSimulator(file.url)
        #endif
        guard !EmptyCapture.isTooShort(frames: frames, sampleRate: file.outputSampleRate) else {
            try? FileManager.default.removeItem(at: file.url)
            if state.stopRequested {
                fail(
                    String(localized: "Hold a little longer to talk"),
                    detail: "push-to-talk capture too short",
                    duration: 3
                )
            } else {
                endQuietly("too short to hold a word")
            }
            return
        }
        guard #available(iOS 26.0, *) else {
            setSession(.idle)
            return
        }
        let transcribingStartedAt = Date().timeIntervalSince1970
        setSession(.transcribing(job: job, startedAt: transcribingStartedAt, task: nil))
        let url = file.url
        job.recording = (url.lastPathComponent, seconds)
        if job.interrupted {
            job.stoppedAfter = seconds
            Self.leaveRecording(of: job)
        }
        let preferences = job.preferences
        let hints = preferences.recognitionHints
        Self.transcribingJobs.insert(job.id)
        let task = Task { [weak self] in
            defer { Self.transcribingJobs.remove(job.id) }
            let started = Date()
            do {
                let (heard, language, engine) = try await KeyboardTranscription.transcribe(url, hints: hints, audioSeconds: seconds)
                // A recording left for the next keyboard stays until its text is held.
                if !job.interrupted { try? FileManager.default.removeItem(at: url) }
                let locale = language.identifier
                // The app's steps (but Apple Intelligence's cleanup), snapshotted at capture start.
                let pipeline = DictationPipeline(preferences: preferences, language: locale)
                let steps = await pipeline.run(heard, translationSource: language.locale.language)
                let translated = steps.translated
                let text = steps.formatted
                KeyboardProbeLog.shared.write("transcribed in \(String(format: "%.2f", Date().timeIntervalSince(started))) s: \(text.count) chars \(KeyboardProbeLog.memory())")
                if let failure = steps.translationFailure {
                    KeyboardProbeLog.shared.write("pasted as spoken: \(failure.source)->\(failure.target) \(failure.reason.rawValue) \(failure.detail ?? "")")
                }
                guard !Task.isCancelled else { return }
                // A translation's words can't be compared with what was heard, so it isn't learned from.
                let resultID = UUID().uuidString
                let learnable = translated == nil ? steps.heard : nil
                guard let self, !job.interrupted else {
                    // The keyboard hid before it finished, or is gone: the next one delivers it.
                    if !text.isEmpty {
                        Self.hold(resultID: resultID, text: text, heard: learnable, document: job.document, stoppedAfter: job.stoppedAfter)
                    }
                    try? FileManager.default.removeItem(at: url)
                    KeyboardInterruptedRecording.clear(jobID: job.id)
                    if let self, self.session.job === job {
                        self.setSession(.idle)
                    }
                    return
                }
                // Record typing logs keeps every step; nothing is kept while it is off.
                let stages: DictationStages? = TypingLogSettings().isEnabled
                    ? DictationStages(
                        engine: engine,
                        locale: locale,
                        style: preferences.style.rawValue,
                        recordedMS: Int((seconds * 1000).rounded()),
                        transcribeMS: Int((Date().timeIntervalSince(started) * 1000).rounded()),
                        raw: heard,
                        fixed: steps.fixed,
                        spelled: preferences.vocabulary.isEmpty ? nil : steps.spelled,
                        tagged: preferences.cleanupTagger && preferences.style != .verbatim ? steps.tagged : nil,
                        translated: translated,
                        formatted: steps.formatted
                    )
                    : nil
                await self.showAndHoldFinalWords(text, job: job)
                self.setSession(.finished(
                    job: job,
                    result: KeyboardResult(
                        id: resultID,
                        transcript: text,
                        heard: learnable,
                        stages: stages,
                        translationFailure: steps.translationFailure
                    )
                ))
            } catch {
                // Given up on with the keyboard gone, its recording waits for the next keyboard.
                if !(job.interrupted && Task.isCancelled) {
                    try? FileManager.default.removeItem(at: url)
                    KeyboardInterruptedRecording.clear(jobID: job.id)
                }
                guard let self, !Task.isCancelled,
                      case .transcribing(let currentJob, _, _) = self.session, currentJob.id == jobID else { return }
                if EmptyCapture.endsQuietly(error) {
                    self.endQuietly("no speech")
                } else {
                    self.fail(
                        UserFacingError.message(for: error, context: .transcription),
                        detail: "Transcription failed: \(Self.describe(error))"
                    )
                }
            }
        }
        if case .transcribing(let currentJob, let startedAt, _) = session, currentJob === job {
            setSession(.transcribing(job: job, startedAt: startedAt, task: task))
        }
    }

    /// Labs › Show what goes in: the preview's words are provisional, and the text that goes in
    /// comes from the whole recording read again once it stopped (the speech model, the style,
    /// clean-up, punctuation and numbers), so it can read differently from them. While the
    /// preview is up, its words become that text, which stays `holdMilliseconds` before it goes
    /// in, so the last words seen are the words inserted. Off, the text goes in at once.
    private func showAndHoldFinalWords(_ text: String, job: Job) async {
        guard ShowWhatGoesInSettings.holds(
            enabled: ShowWhatGoesInSettings().isEnabled,
            previewShown: job.previewShown,
            text: text,
            interrupted: job.interrupted
        ) else { return }
        liveText?.update(LiveTranscript(settled: text))
        KeyboardProbeLog.shared.write(
            "show what goes in: holding \(text.count) chars for \(ShowWhatGoesInSettings.holdMilliseconds) ms"
        )
        try? await Task.sleep(for: .milliseconds(ShowWhatGoesInSettings.holdMilliseconds))
    }

    /// `message` is what the keyboard shows; `detail`, for the log only, may carry codes.
    private func fail(_ message: String, detail: String? = nil, duration: TimeInterval = 6) {
        stopAndListenWhileIdleIfOwned()
        if case .armed(let armed) = session {
            if case .capturing(var state) = armed {
                state.resources.discard()
            }
            endCaptureOwnership()
            releaseAudioSession()
            setSession(.armed(.failed(job: armed.job, requestedAt: armed.requestedAt, message: message, detail: detail)))
            KeyboardProbeLog.shared.write("FAILED at touch-down (held): \(detail ?? message) \(KeyboardProbeLog.memory())")
            return
        }
        if case .active(var state) = session {
            state.resources.discard()
        }
        endCaptureOwnership()
        releaseAudioSession()
        KeyboardProbeLog.shared.write("FAILED: \(detail ?? message) \(KeyboardProbeLog.memory())")
        setSession(.failed(message: message, until: Date().timeIntervalSince1970 + duration))
    }

    /// Nothing to insert and nothing wrong: back to idle without a message.
    private func endQuietly(_ reason: String) {
        stopAndListenWhileIdleIfOwned()
        if case .active(var state) = session {
            state.resources.discard()
        }
        endCaptureOwnership()
        releaseAudioSession()
        KeyboardProbeLog.shared.write("ended quietly: \(reason)")
        // For onboarding's practice only; the keyboard shows nothing.
        KeyboardBridge().lastEmptyDictationAt = Date().timeIntervalSince1970
        setSession(.idle)
    }

    nonisolated private static func describe(_ error: Error) -> String {
        let ns = error as NSError
        return "\(ns.domain) \(ns.code) \(ns.localizedDescription)"
    }

    nonisolated private static func describe(_ permission: AVAudioApplication.recordPermission) -> String {
        switch permission {
        case .granted: "granted"
        case .denied: "denied"
        case .undetermined: "undetermined"
        @unknown default: "unknown"
        }
    }

    nonisolated private static func describe(_ status: SFSpeechRecognizerAuthorizationStatus) -> String {
        switch status {
        case .authorized: "authorized"
        case .denied: "denied"
        case .restricted: "restricted"
        case .notDetermined: "notDetermined"
        @unknown default: "unknown"
        }
    }
}
