import AVFAudio
import UIKit

/// One foreground extension assertion. All AVAudioSession calls share WebKit's setup queue;
/// release is synchronous so hiding/suspending cannot leave a queued duck behind.
@MainActor
final class KeyboardWarmDucking {
    nonisolated static let audioSessionQueue = DispatchQueue(label: "anomaly.hex.keyboard.audio-session", qos: .userInitiated)
    private let assertion: Assertion
    private var owner: Int?
    private var jobID: String?
    private(set) var isActive = false
    private(set) var generation = 0
    nonisolated(unsafe) private var observers: [NSObjectProtocol] = []

    init(session: any AudioSessionControlling = AVAudioSession.sharedInstance()) {
        assertion = Assertion(session: session)
        for name in [AVAudioSession.interruptionNotification, AVAudioSession.mediaServicesWereResetNotification,
                     UIApplication.willResignActiveNotification, .NSExtensionHostWillResignActive] {
            observers.append(NotificationCenter.default.addObserver(forName: name, object: nil, queue: .main) { [weak self] _ in
                MainActor.assumeIsolated { self?.end() }
            })
        }
    }

    deinit {
        for observer in observers { NotificationCenter.default.removeObserver(observer) }
        let assertion = assertion
        Self.audioSessionQueue.sync { assertion.end() }
    }

    /// The autoclosure reads the preference once per recording edge, never on an idle tick.
    func sync(owner: Int, snapshot: KeyboardSnapshot, eligible: Bool, coldCaptureActive: Bool,
              now: TimeInterval, behavior: @autoclosure () -> WhileDictatingAudioBehavior) {
        let next = eligible && !coldCaptureActive && snapshot.state == .recording
            && snapshot.isAvailable(at: now) && !snapshot.appDucksOtherAudio ? snapshot.jobID : nil
        guard let next else {
            if self.owner == owner { end(); jobID = nil }
            return
        }
        guard self.owner != owner || jobID != next else { return }
        end()
        self.owner = owner
        jobID = next
        guard behavior() == .lowerAudio else { return }
        isActive = true
        generation &+= 1
        let token = generation
        let assertion = assertion
        Self.audioSessionQueue.async { assertion.begin() }
        DispatchQueue.main.asyncAfter(deadline: .now() + 65) { [weak self] in
            self?.expire(generation: token)
        }
    }

    func end(owner: Int? = nil) {
        guard owner == nil || owner == self.owner, isActive else { return }
        isActive = false
        let assertion = assertion
        Self.audioSessionQueue.sync { assertion.end() }
    }

    /// Retain the job identity after watchdog/interruption/Stop: a stale snapshot cannot rearm it.
    func expire(generation: Int) {
        if generation == self.generation { end() }
    }

    nonisolated private final class Assertion: @unchecked Sendable {
        let session: any AudioSessionControlling
        private var active = false
        init(session: any AudioSessionControlling) { self.session = session }

        func begin() {
            active = true
            do {
                // Assert even at a track boundary: isOtherAudioPlaying is only a momentary sample.
                try session.setCategory(.playback, mode: .default, options: [.mixWithOthers, .duckOthers])
                try session.setActive(true, options: [])
            } catch { end() }
        }

        func end() {
            guard active else { return }
            active = false
            try? session.setActive(false, options: .notifyOthersOnDeactivation)
        }
    }
}
