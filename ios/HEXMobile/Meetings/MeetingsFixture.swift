import SwiftUI

#if DEBUG
/// Simulator scenes for Meetings (`--snap-state meetings-<name>`), and `meetings-demo`, which
/// plays a meeting from Record to its synced transcript. Nothing in them is real: the people are
/// made up, the microphone is a script, and so are the speech model and the speaker labels.
/// Everything between them (the recorder and its file, alignment, renaming, saving) is the app's.
@MainActor
enum MeetingsFixture {
    static let scene: String? = {
        let args = ProcessInfo.processInfo.arguments
        guard let index = args.firstIndex(of: "--snap-state"), index + 1 < args.count,
              args[index + 1].hasPrefix("meetings-") else { return nil }
        return String(args[index + 1].dropFirst("meetings-".count)).replacingOccurrences(of: "-wide", with: "")
    }()

    /// `meetings-<name>-wide` turns the iPhone on its side, where a big one has a wide layout.
    static func turnIfWide() {
        guard ProcessInfo.processInfo.arguments.contains(where: { $0.hasPrefix("meetings-") && $0.hasSuffix("-wide") }) else { return }
        for case let scene as UIWindowScene in UIApplication.shared.connectedScenes {
            scene.requestGeometryUpdate(.iOS(interfaceOrientations: .landscapeRight))
        }
    }

    static let controller: MeetingsController? = scene.map { make($0) }

    /// The screens the scene opens on.
    static var path: [MeetingRoute] {
        switch scene {
        case nil, "home", "home-recording", "home-working", "island": []
        case "list", "empty", "demo": [.list]
        case "settings", "settings-download", "settings-folder": [.list, .settings]
        default: [.list, .meeting(sync.id)]
        }
    }

    private static func make(_ scene: String) -> MeetingsController {
        let suite = UserDefaults(suiteName: "hex.meetings.fixture")!
        suite.removePersistentDomain(forName: "hex.meetings.fixture")
        MeetingSettings().isEnabled = true
        let folder = MeetingFolder(root: FileManager.default.temporaryDirectory.appendingPathComponent("meetings-fixture"))
        try? FileManager.default.removeItem(at: folder.root)
        let installed = !["unlabeled", "settings", "settings-download"].contains(scene)
        var runner = MeetingDiarizerStore.Runner()
        runner.isInstalled = { installed }
        runner.installedBytes = { MeetingDiarizerModel.downloadBytes }
        let controller = MeetingsController(
            dictation: nil,
            microphone: ScriptedMicrophone.shared,
            folder: folder,
            settings: MeetingSettings(defaults: suite),
            diarizer: MeetingDiarizerStore(runner: runner),
            sync: MeetingSyncFolder(defaults: suite),
            engines: engines,
            // The scenes' status bar says 9:41, and so does a meeting recorded in one.
            now: { [launch = Date()] in
                // A Live Activity's clock runs on the real time.
                if scene == "island" { return Date() }
                let calendar = Calendar.current
                return calendar.date(bySettingHour: 9, minute: 41, second: 0, of: launch)!.addingTimeInterval(Date().timeIntervalSince(launch))
            }
        )
        show(scene, in: controller)
        return controller
    }

    private static func show(_ scene: String, in controller: MeetingsController) {
        var current = sync
        let past = [coffee, review, standup, interrupted]
        let id = current.id
        if scene != "settings", scene != "empty" {
            controller.sync.show(fixture: "Hex Meetings", lastSynced: Date().addingTimeInterval(-20))
        }
        switch scene {
        case "empty":
            controller.show(fixture: [])
        case "demo":
            controller.show(fixture: past)
            // A real folder: the meeting it records is really copied there.
            let target = FileManager.default.temporaryDirectory.appendingPathComponent("Hex Meetings", isDirectory: true)
            try? FileManager.default.createDirectory(at: target, withIntermediateDirectories: true)
            controller.sync.choose(target)
        case "island":
            // Recording for real, so its Live Activity is up once Hex leaves the screen.
            controller.show(fixture: past)
            Task {
                ScriptedMicrophone.shared.speed = 700
                await controller.start()
                try? await Task.sleep(for: .seconds(2))
                ScriptedMicrophone.shared.speed = 1
                controller.recorder.pause()
                controller.resume()
            }
        case "recording", "home-recording", "paused", "recording-notes":
            current.manifest.status = .recording
            current.lines = []
            if scene != "recording-notes" { current.notes = "" }
            controller.show(fixture: [current] + past, active: id)
            controller.recorder.show(fixture: scene == "paused" ? .paused(.user) : .recording, seconds: 24 * 60 + 18)
        case "transcribing", "labeling", "home-working":
            current.manifest.status = .transcribing
            current.lines = []
            controller.show(fixture: [current] + past, stages: [id: scene == "labeling" ? .labeling(0.38) : .transcribing(0.64)])
        case "interrupted":
            current.manifest.status = .interrupted
            current.manifest.speakers = []
            current.lines = []
            current.notes = ""
            controller.show(fixture: [current] + past)
        case "unlabeled":
            current.manifest.speakers = []
            current.lines = MeetingAlignment.align(words, turns: []).lines
            controller.show(fixture: [current] + past)
        case "rename":
            controller.show(fixture: [current] + past)
            Task {
                try? await Task.sleep(for: .seconds(1.2))
                MeetingsDirector.shared.renaming = "s2"
            }
        case "settings-download":
            controller.show(fixture: [current] + past)
            controller.diarizer.show(fixture: .downloading(0.46))
        default:
            controller.show(fixture: [current] + past)
        }
    }

    // MARK: Made-up meetings

    private static let script: [(voice: String, at: Double, text: String)] = [
        ("b", 2.1, "Okay, I think that's everyone. Two things today: the onboarding copy, and whether we ship on Thursday."),
        ("a", 10.4, "I rewrote the first screen last night. It's down to one sentence and a button."),
        ("b", 17.2, "Good. Does it still say what happens to your data?"),
        ("a", 21.6, "It does, on the second screen. Right where people start to wonder about it."),
        ("c", 28.3, "That tested well. Four out of five people read it this time, and nobody asked where the recordings go."),
        ("b", 37.9, "Then let's keep it. What's left before Thursday?"),
        ("c", 42.5, "Just the export bug. Long titles get cut off in the shared file. I have a fix, and it needs a second pair of eyes."),
        ("a", 53.0, "Send it over, I'll look after lunch."),
        ("b", 57.4, "Great. If that lands today we ship on Thursday. If it doesn't, we say so tomorrow morning and move to Monday."),
        ("c", 68.8, "Works for me."),
    ]

    static let words: [MeetingWord] = script.flatMap { line in
        MeetingWordTiming.spread(line.text, over: Int64(line.at * 1000) ... Int64((line.at + Double(line.text.count) * 0.062) * 1000))
    }

    private static let turns: [MeetingVoiceTurn] = script.map { line in
        MeetingVoiceTurn(
            voice: line.voice,
            startMS: Int64(line.at * 1000) - 80,
            endMS: Int64((line.at + Double(line.text.count) * 0.062) * 1000) + 120
        )
    }

    private static let engines = MeetingsController.Engines(
        transcribe: { _, _, progress in
            for step in 1 ... 32 {
                try await Task.sleep(for: .milliseconds(50))
                progress(Double(step) / 32)
            }
            return (MeetingTranscriber.Output(words: words, warnings: []), "en-US")
        },
        label: { _, progress in
            for step in 1 ... 28 {
                try await Task.sleep(for: .milliseconds(50))
                progress(Double(step) / 28)
            }
            return await turns
        }
    )

    private static func meeting(
        _ title: String, daysAgo: Int, hour: Int, minute: Int, minutes: Double, names: [String],
        lines: [MeetingLine] = [MeetingLine(startMS: 0, endMS: 1000, text: "Thanks for making the time.", speaker: "s1")]
    ) -> Meeting {
        let calendar = Calendar.current
        let day = calendar.date(byAdding: .day, value: -daysAgo, to: calendar.startOfDay(for: Date()))!
        let date = calendar.date(bySettingHour: hour, minute: minute, second: 0, of: day)!
        var manifest = MeetingManifest(
            id: MeetingManifest.newID(at: date, random: UInt32(title.count)), title: title, titleSource: .user, createdAt: date
        )
        manifest.status = .complete
        manifest.imported = false
        manifest.finish(samples: Int(minutes * 60) * MeetingWAV.sampleRate, at: date)
        manifest.speakers = names.enumerated().map { index, name in MeetingSpeaker.voice(index + 1).renamed(name) }
        return Meeting(
            manifest: manifest, lines: lines, audioBytes: Int64(minutes * 60 * 32_000),
            synced: MeetingSyncRecord(at: date, digest: "")
        )
    }

    static let sync: Meeting = {
        let aligned = MeetingAlignment.align(words, turns: turns)
        var meeting = Self.meeting("Product sync", daysAgo: 0, hour: 9, minute: 30, minutes: 24.3, names: ["You", "", ""], lines: aligned.lines)
        meeting.notes = "Ship Thursday if the export fix lands today\nMaya reviews after lunch"
        return meeting
    }()

    private static let coffee = meeting("Coffee with Maya", daysAgo: 1, hour: 15, minute: 45, minutes: 38, names: ["You", "Maya"])
    private static let review = meeting("Design review", daysAgo: 1, hour: 11, minute: 0, minutes: 52, names: ["Maya", "You", "Theo", "Ines"])
    private static let standup = meeting("Planning the workshop", daysAgo: 4, hour: 10, minute: 15, minutes: 67, names: ["You", "Ines", "Theo"])
    private static let interrupted: Meeting = {
        var meeting = Self.meeting("Studio visit", daysAgo: 5, hour: 16, minute: 20, minutes: 19, names: [], lines: [])
        meeting.manifest.status = .interrupted
        meeting.synced = nil
        return meeting
    }()
}

/// A microphone with nobody in front of it: a voice-like hum, at real time or faster.
@MainActor
final class ScriptedMicrophone: MeetingMicrophone {
    static let shared = ScriptedMicrophone()
    var onEvent: ((AudioSystemEvent) -> Void)?
    /// How many seconds of meeting pass in one.
    var speed = 1.0
    private var task: Task<Void, Never>?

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
                let samples = [Int16](repeating: 900, count: Int(owed))
                owed -= Double(samples.count)
                samples.withUnsafeBufferPointer(sink)
            }
        }
    }

    func stop() {
        task?.cancel()
        task = nil
    }

    func release() { stop() }
}

/// Plays `meetings-demo`: presses what a person would, where they would, and shows the touch.
@MainActor
@Observable
final class MeetingsDirector {
    static let shared = MeetingsDirector()
    /// The speaker whose rename sheet is open, by the script's hand.
    var renaming: String?
    var typed = ""
    private(set) var touch: CGPoint?
    @ObservationIgnored fileprivate var targets: [String: NSHashTable<UIView>] = [:]
    @ObservationIgnored private var started = false

    func play(_ controller: MeetingsController) async {
        MeetingsFixture.turnIfWide()
        guard MeetingsFixture.scene == "demo", !started else { return }
        started = true
        await rest(1.6)
        await tap("record")
        guard let id = await controller.start() else { return }
        controller.go(to: [.list, .meeting(id)])
        await rest(2.2)
        // Twenty-odd minutes pass.
        ScriptedMicrophone.shared.speed = 1_430
        await rest(1)
        ScriptedMicrophone.shared.speed = 1
        controller.setTitle("Product sync", id)
        await rest(0.8)
        await tap("notes")
        for index in "Ship Thursday if the export fix lands".indices {
            controller.setNotes(String("Ship Thursday if the export fix lands"[...index]), id)
            await rest(0.035)
        }
        await rest(0.9)
        await tap("stop")
        controller.stop()
        while controller.stage(id) != nil { await rest(0.1) }
        await rest(1.8)
        for (speaker, name) in [("s1", "Maya"), ("s2", "You")] {
            await tap("speaker-\(speaker)")
            typed = ""
            renaming = speaker
            await rest(0.7)
            for index in name.indices {
                typed = String(name[...index])
                await rest(0.11)
            }
            await rest(0.5)
            renaming = nil
            await rest(1.1)
        }
        await rest(0.6)
        controller.go(to: [.list])
        await rest(1.3)
        controller.go(to: [.list, .settings])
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
                    .fill(Color(white: 0.55).opacity(0.5))
                    .stroke(Color.white.opacity(0.7), lineWidth: 1.5)
                    .frame(width: 46, height: 46)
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
