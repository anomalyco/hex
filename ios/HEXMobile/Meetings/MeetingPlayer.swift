import AVFAudio
import Observation
import SwiftUI

/// Listens to a meeting's recording. Nothing opens the file or touches the audio session before
/// Play is pressed.
@MainActor
@Observable
final class MeetingPlayer {
    private(set) var isPlaying = false
    /// Seconds into the recording.
    private(set) var time: TimeInterval = 0
    /// Something has been played or picked, so there is a place to show.
    private(set) var hasPlace = false
    @ObservationIgnored private var audio: AVAudioPlayer?
    @ObservationIgnored private var ticking: Task<Void, Never>?
    @ObservationIgnored private var watching: [Task<Void, Never>] = []

    /// Goes to `seconds`, and goes on playing if it was.
    func seek(to seconds: TimeInterval) {
        let clamped = max(0, seconds)
        time = audio.map { min(clamped, max(0, $0.duration)) } ?? clamped
        hasPlace = true
        audio?.currentTime = time
    }

    /// False when the recording can't be played.
    @discardableResult
    func play(_ url: URL, from seconds: TimeInterval? = nil) -> Bool {
        guard !MeetingMicrophoneHold.isHeld else { return false }
        if let seconds { seek(to: seconds) }
        do {
            let audio = try audio ?? AVAudioPlayer(contentsOf: url)
            self.audio = audio
            let session = AVAudioSession.sharedInstance()
            try session.setCategory(.playback, mode: .spokenAudio)
            try session.setActive(true)
            audio.currentTime = time >= audio.duration - 0.2 ? 0 : time
            guard audio.play() else { return false }
        } catch {
            return false
        }
        isPlaying = true
        hasPlace = true
        watch()
        ticking?.cancel()
        ticking = Task { [weak self] in
            while !Task.isCancelled {
                try? await Task.sleep(for: .milliseconds(50))
                self?.tick()
            }
        }
        return true
    }

    func pause() {
        guard isPlaying else { return }
        audio?.pause()
        time = audio?.currentTime ?? time
        rest()
    }

    /// Leaves the recording, and gives the audio session back if it had it.
    func stop() {
        pause()
        audio = nil
        for task in watching { task.cancel() }
        watching = []
    }

    private func tick() {
        guard let audio, isPlaying else { return }
        if audio.isPlaying {
            time = audio.currentTime
        } else {
            // It came to its end.
            time = 0
            rest()
        }
    }

    private func rest() {
        isPlaying = false
        ticking?.cancel()
        ticking = nil
        // A meeting or a dictation that has the session by now keeps it.
        guard !MeetingMicrophoneHold.isHeld, AVAudioSession.sharedInstance().category == .playback else { return }
        try? AVAudioSession.sharedInstance().setActive(false, options: .notifyOthersOnDeactivation)
    }

    /// A call, or headphones pulled out, pauses.
    private func watch() {
        guard watching.isEmpty else { return }
        let center = NotificationCenter.default
        watching = [
            Task { [weak self] in
                for await _ in center.notifications(named: AVAudioSession.interruptionNotification).map({ _ in () }) { self?.pause() }
            },
            Task { [weak self] in
                let changes = center.notifications(named: AVAudioSession.routeChangeNotification)
                    .map { $0.userInfo?[AVAudioSessionRouteChangeReasonKey] as? UInt }
                for await reason in changes where reason == AVAudioSession.RouteChangeReason.oldDeviceUnavailable.rawValue {
                    self?.pause()
                }
            },
        ]
    }
}

/// Play, a line to scrub, and where it is.
struct MeetingPlayerBar: View {
    let player: MeetingPlayer
    let duration: TimeInterval
    let toggle: () -> Void
    @State private var scrub: Double?

    private var place: Double { scrub ?? min(1, max(0, player.time / max(1, duration))) }

    var body: some View {
        HStack(spacing: 12) {
            Button(action: toggle) {
                Image(systemName: player.isPlaying ? "pause.fill" : "play.fill")
                    .font(.system(size: 15, weight: .semibold))
                    .contentTransition(.symbolEffect(.replace))
                    // A triangle's weight is left of its middle.
                    .offset(x: player.isPlaying ? 0 : 1)
                    .foregroundStyle(HexTheme.textContrast)
                    .frame(width: 36, height: 36)
                    .background { Circle().fill(HexTheme.warmPearl) }
                    .contentShape(Circle().inset(by: -6))
            }
            .buttonStyle(MeetingPressStyle())
            .accessibilityLabel(player.isPlaying ? "Pause" : "Play")
            .sensoryFeedback(.impact(weight: .light), trigger: player.isPlaying)

            Text(verbatim: HexTheme.formatLongClock(place * duration))
                .foregroundStyle(player.hasPlace ? MeetingInk.primary : MeetingInk.secondary)
            track
            Text(verbatim: HexTheme.formatLongClock(duration))
                .foregroundStyle(MeetingInk.tertiary)
        }
        .font(.footnote.weight(.medium))
        .monospacedDigit()
        .padding(.leading, 7)
        .padding(.trailing, 18)
        .frame(height: 50)
        .frame(maxWidth: 420)
        .meetingGlass(in: Capsule())
    }

    private var track: some View {
        GeometryReader { geo in
            let held = scrub != nil
            ZStack(alignment: .leading) {
                Capsule()
                    .fill(Color.white.opacity(0.14))
                Capsule()
                    .fill(HexTheme.warmPearl)
                    .frame(width: max(0, geo.size.width * place))
            }
            .frame(height: held ? 6 : 3)
            .frame(maxHeight: .infinity)
            .animation(.spring(duration: 0.22, bounce: 0), value: held)
            .contentShape(Rectangle())
            .gesture(
                DragGesture(minimumDistance: 0)
                    .onChanged { scrub = min(1, max(0, $0.location.x / max(1, geo.size.width))) }
                    .onEnded { _ in
                        if let scrub { player.seek(to: scrub * duration) }
                        scrub = nil
                    }
            )
        }
        .frame(height: 36)
        .accessibilityElement()
        .accessibilityLabel("Position")
        .accessibilityValue(Text(verbatim: HexTheme.formatLongClock(place * duration)))
        .accessibilityAdjustableAction { direction in
            player.seek(to: min(duration, max(0, player.time + (direction == .increment ? 15 : -15))))
        }
    }
}