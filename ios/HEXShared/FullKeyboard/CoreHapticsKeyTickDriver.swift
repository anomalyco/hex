import CoreHaptics
import Foundation

/// Key-tap haptic driver backed directly by Core Haptics (`CHHapticEngine`), behind
/// Settings › Labs › Core Haptics key taps (`experiments.coreHapticsKeyTicks`, off by default).
///
/// Prebuilds one crisp transient `CHHapticPatternPlayer` per `KeyHapticStrength`, sets
/// `playsHapticsOnly = true` (no audio graph overhead or key-click interference) and
/// `isAutoShutdownEnabled = true` (powers down when idle), and handles `stoppedHandler`,
/// `resetHandler`, and lazy restart on the next key tap.
@MainActor
final class CoreHapticsKeyTickDriver {
    struct Profile: Equatable, Sendable {
        let intensity: Float
        let sharpness: Float
    }

    /// Maps Settings › Keyboard › Strength onto crisp transient pulses that match the
    /// relative feel of the UIKit rigid/medium key-tick scale.
    static func profile(for strength: KeyHapticStrength) -> Profile {
        switch strength {
        case .light: Profile(intensity: 0.45, sharpness: 0.85)
        case .medium: Profile(intensity: 0.75, sharpness: 0.85)
        case .strong: Profile(intensity: 1.0, sharpness: 0.65)
        }
    }

    /// Minimum pause after a failed rebuild before trying again, so an unavailable haptic
    /// server (for example during an audio interruption) never stalls typing.
    private static let failureCooldown: TimeInterval = 0.5

    private let supportsHaptics: Bool
    private var engine: CHHapticEngine?
    private var players: [KeyHapticStrength: CHHapticPatternPlayer] = [:]
    private var needsStart = true
    private var needsRebuild = false
    private var lastFailureAt: TimeInterval = -.infinity

    init(supportsHaptics: Bool = CHHapticEngine.capabilitiesForHardware().supportsHaptics) {
        self.supportsHaptics = supportsHaptics
    }

    var hasActiveEngine: Bool {
        engine != nil
    }

    /// Warms up the engine asynchronously when the keyboard appears, without blocking the
    /// first frame.
    func prepare() {
        guard ensureReady(), needsStart, let engine else { return }
        needsStart = false
        engine.start { [weak self] error in
            guard error != nil else { return }
            DispatchQueue.main.async {
                MainActor.assumeIsolated {
                    self?.needsStart = true
                }
            }
        }
    }

    /// Plays the prebuilt transient tap for `strength`, lazily starting or rebuilding the
    /// engine once if iOS stopped or reset it.
    func tick(strength: KeyHapticStrength) {
        guard supportsHaptics else { return }
        if playIfReady(strength: strength) { return }

        let now = ProcessInfo.processInfo.systemUptime
        guard now - lastFailureAt >= Self.failureCooldown else { return }
        tearDown()
        if !playIfReady(strength: strength) {
            lastFailureAt = now
            tearDown()
        }
    }

    /// Stops the engine and releases prebuilt players so idle/hidden memory and Taptic power
    /// stay zero.
    func tearDown() {
        players.removeAll()
        engine?.stop(completionHandler: nil)
        engine = nil
        needsStart = true
        needsRebuild = false
    }

    private func playIfReady(strength: KeyHapticStrength) -> Bool {
        guard ensureReady(), let engine else { return false }
        if needsStart {
            do {
                try engine.start()
                needsStart = false
            } catch {
                needsStart = true
                return false
            }
        }
        guard let player = players[strength] else { return false }
        do {
            try player.start(atTime: CHHapticTimeImmediate)
            return true
        } catch {
            needsStart = true
            return false
        }
    }

    private func ensureReady() -> Bool {
        guard supportsHaptics else { return false }
        if engine == nil {
            do {
                let created = try CHHapticEngine()
                created.playsHapticsOnly = true
                created.isAutoShutdownEnabled = true
                created.stoppedHandler = { [weak self] _ in
                    DispatchQueue.main.async {
                        MainActor.assumeIsolated {
                            self?.needsStart = true
                        }
                    }
                }
                created.resetHandler = { [weak self] in
                    DispatchQueue.main.async {
                        MainActor.assumeIsolated {
                            self?.handleReset()
                        }
                    }
                }
                engine = created
                needsStart = true
                needsRebuild = true
            } catch {
                return false
            }
        }
        if needsRebuild || players.isEmpty {
            guard let engine else { return false }
            var built: [KeyHapticStrength: CHHapticPatternPlayer] = [:]
            do {
                for strength in KeyHapticStrength.allCases {
                    let spec = Self.profile(for: strength)
                    let event = CHHapticEvent(
                        eventType: .hapticTransient,
                        parameters: [
                            CHHapticEventParameter(parameterID: .hapticIntensity, value: spec.intensity),
                            CHHapticEventParameter(parameterID: .hapticSharpness, value: spec.sharpness),
                        ],
                        relativeTime: 0
                    )
                    let pattern = try CHHapticPattern(events: [event], parameters: [])
                    built[strength] = try engine.makePlayer(with: pattern)
                }
                players = built
                needsRebuild = false
            } catch {
                players.removeAll()
                needsRebuild = true
                return false
            }
        }
        return !players.isEmpty
    }

    private func handleReset() {
        players.removeAll()
        needsRebuild = true
        needsStart = true
    }
}
