import SwiftUI

#if DEBUG
/// A microphone with nobody in front of it: a hum as loud as a room of people talking, at real
/// time or faster.
@MainActor
final class ScriptedMicrophone: MeetingMicrophone {
    static let shared = ScriptedMicrophone()
    var onEvent: ((AudioSystemEvent) -> Void)?
    /// How many seconds of meeting pass in one.
    var speed = 1.0
    private var task: Task<Void, Never>?
    private var sample = 0

    func requestPermission() async -> Bool { true }

    func start(_ sink: @escaping @Sendable (UnsafeBufferPointer<Int16>) -> Void) throws {
        stop()
        task = Task { [weak self] in
            var last = ContinuousClock.now
            var owed = 0.0
            while !Task.isCancelled {
                try? await Task.sleep(for: .milliseconds(33))
                guard let self else { return }
                let now = ContinuousClock.now
                owed += Double((now - last).components.attoseconds) / 1e18 * self.speed * Double(MeetingWAV.sampleRate)
                last = now
                let samples = self.hum(Int(owed))
                owed -= Double(samples.count)
                samples.withUnsafeBufferPointer(sink)
            }
        }
    }

    private func hum(_ count: Int) -> [Int16] {
        let start = sample
        sample += count
        // The loudness changes slowly; a value for every 10 ms is plenty.
        let hop = MeetingWAV.sampleRate / 100
        var loudness = 0.0
        return (start ..< start + count).map { index in
            if index % hop == 0 || index == start {
                let time = Double(index) / Double(MeetingWAV.sampleRate)
                loudness = MeetingsFixtureScript.loudness(time) * MeetingsFixtureScript.presence(time)
            }
            return Int16((14 + 7_500 * loudness * loudness) * (index % 114 < 57 ? 1 : -1))
        }
    }

    func stop() {
        task?.cancel()
        task = nil
    }

    func release() {
        stop()
        sample = 0
    }
}

/// Plays `meetings-demo`: presses what a person would, where they would, and shows the touch.
@MainActor
@Observable
final class MeetingsDirector {
    static let shared = MeetingsDirector()
    /// The speaker whose rename sheet is open, by the script's hand.
    var renaming: String?
    var typed = ""
    /// A finished meeting shows its notes instead of its transcript.
    var showsNotes = MeetingsFixture.scene == "detail-notes"
    private(set) var touch: CGPoint?
    @ObservationIgnored fileprivate var targets: [String: NSHashTable<UIView>] = [:]
    @ObservationIgnored private var started = false

    func play(_ controller: MeetingsController) async {
        MeetingsFixture.turnIfWide()
        guard MeetingsFixture.scene == "demo", !started else { return }
        started = true
        await rest(0.9)
        await tap("record")
        guard let id = await controller.start() else { return }
        controller.go(to: [.list, .meeting(id)])
        await rest(2.6)
        await pass(to: 253, in: controller)
        controller.setTitle("Product sync", id)
        await rest(1)
        await tap("pause")
        controller.recorder.pause()
        await rest(1)
        await tap("pause")
        controller.resume()
        await rest(0.9)
        await tap("mark")
        withAnimation(HexMotion.settleAnimation(reduceMotion: false)) { controller.mark(id) }
        await rest(0.6)
        let stamp = controller.meeting(id)?.notes ?? ""
        let note = "Search is first after Thursday"
        for index in note.indices {
            controller.setNotes(stamp + note[...index], id)
            await rest(0.022)
        }
        await rest(0.8)
        await pass(to: MeetingsFixtureScript.seconds - 15.6, in: controller)
        await rest(0.7)
        await tap("stop")
        controller.stop()
        while controller.stage(id) != nil { await rest(0.1) }
        await rest(1.6)
        await tap("tab-notes")
        showsNotes = true
        await rest(1.2)
        await tap("tab-transcript")
        showsNotes = false
        await rest(0.6)
        for (speaker, name) in [("s1", "Maya"), ("s2", "You")] {
            await tap("speaker-\(speaker)")
            typed = ""
            renaming = speaker
            await rest(0.85)
            if name == "You" {
                await tap("name-You")
                typed = name
            } else {
                for index in name.indices {
                    typed = String(name[...index])
                    await rest(0.1)
                }
                await rest(0.4)
            }
            renaming = nil
            await rest(0.9)
        }
        await rest(0.3)
        controller.go(to: [.list])
        await rest(1.2)
        controller.go(to: [.list, .settings])
    }

    /// Minutes of meeting in a second, up to a moment of it.
    private func pass(to seconds: Double, in controller: MeetingsController) async {
        let left = seconds - controller.recorder.elapsed
        guard left > 0 else { return }
        ScriptedMicrophone.shared.speed = left / 0.9
        while controller.recorder.elapsed < seconds { await rest(0.02) }
        ScriptedMicrophone.shared.speed = 1
    }

    private func tap(_ target: String) async {
        // The topmost one on screen: a speaker's name is on every line they said.
        let frames = targets[target]?.allObjects.filter { $0.window != nil }.map { $0.convert($0.bounds, to: nil) } ?? []
        if let frame = frames.filter({ $0.minY > 60 }).min(by: { $0.minY < $1.minY }) {
            withAnimation(.easeOut(duration: 0.16)) { touch = CGPoint(x: frame.midX, y: frame.midY) }
            await rest(0.32)
            withAnimation(.easeIn(duration: 0.2)) { touch = nil }
        }
        await rest(0.08)
    }

    private func rest(_ seconds: Double) async {
        try? await Task.sleep(for: .seconds(seconds))
    }
}

/// Marks a control's place for the demo's fingertip.
private struct MeetingDemoProbe: UIViewRepresentable {
    let name: String

    func makeUIView(context: Context) -> UIView {
        let view = UIView()
        let director = MeetingsDirector.shared
        let views = director.targets[name] ?? .weakObjects()
        views.add(view)
        director.targets[name] = views
        return view
    }

    func updateUIView(_ view: UIView, context: Context) {}
}

/// The demo's fingertip, over everything.
struct MeetingsDemoTouch: View {
    var body: some View {
        GeometryReader { geo in
            if let touch = MeetingsDirector.shared.touch {
                Circle()
                    .fill(Color(white: 0.7).opacity(0.35))
                    .stroke(Color.white.opacity(0.6), lineWidth: 1)
                    .frame(width: 44, height: 44)
                    .shadow(color: .black.opacity(0.3), radius: 6)
                    .position(x: touch.x - geo.frame(in: .global).minX, y: touch.y - geo.frame(in: .global).minY)
                    .transition(.opacity)
            }
        }
        .ignoresSafeArea()
        .allowsHitTesting(false)
    }
}
#endif

extension View {
    /// Where `meetings-demo` touches; nothing outside debug builds.
    @ViewBuilder
    func meetingDemoTarget(_ name: String) -> some View {
        #if DEBUG
        if MeetingsFixture.scene == "demo" {
            background { MeetingDemoProbe(name: name).allowsHitTesting(false) }
        } else {
            self
        }
        #else
        self
        #endif
    }
}