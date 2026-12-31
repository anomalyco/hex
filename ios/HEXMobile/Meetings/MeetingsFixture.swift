#if DEBUG
import SwiftUI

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
                ScriptedMicrophone.shared.speed = 125
                if let id = await controller.start() { controller.setTitle("Product sync", id) }
                try? await Task.sleep(for: .seconds(2))
                ScriptedMicrophone.shared.speed = 1
                controller.recorder.pause()
                controller.resume()
            }
        case "recording", "home-recording", "recording-paused", "recording-notes":
            current.manifest.status = .recording
            current.lines = []
            current.notes = scene == "recording-notes"
                ? "Ship Thursday if the export fix lands today\n[4:10] Search is first after Thursday" : ""
            controller.show(fixture: [current] + past, active: id)
            controller.recorder.show(fixture: scene == "recording-paused" ? .paused(.user) : .recording, seconds: 4 * 60 + 12)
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
            current.lines = MeetingAlignment.align(MeetingsFixtureScript.words, turns: []).lines
            controller.show(fixture: [current] + past)
        case "rename":
            // Nobody has a name yet but the first.
            current.manifest.speakers[1] = .voice(2)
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

    /// The recording being read in a scene that has none on disk. The demo reads its own.
    static var wave: [Float]? {
        guard let scene, scene != "demo" else { return nil }
        return (0 ..< MeetingReadingWave.columns).map { column in
            Float(0.16 + 0.84 * MeetingsFixtureScript.loudness(Double(column) * 0.31 + 40))
        }
    }

    // MARK: Made-up meetings

    private static let engines = MeetingsController.Engines(
        transcribe: { _, _, progress in
            for step in 1 ... 34 {
                try await Task.sleep(for: .milliseconds(50))
                progress(Double(step) / 34)
            }
            return (MeetingTranscriber.Output(words: MeetingsFixtureScript.words, warnings: []), "en-US")
        },
        label: { _, progress in
            for step in 1 ... 26 {
                try await Task.sleep(for: .milliseconds(50))
                progress(Double(step) / 26)
            }
            return await MeetingsFixtureScript.turns
        }
    )

    private static func meeting(
        _ title: String, daysAgo: Int, hour: Int, minute: Int, minutes: Double, names: [String],
        said: String = "", lines: [MeetingLine]? = nil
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
            manifest: manifest, lines: lines ?? [MeetingLine(startMS: 1_200, endMS: 6_000, text: said, speaker: "s1")],
            audioBytes: Int64(minutes * 60 * 32_000),
            synced: MeetingSyncRecord(at: date, digest: "")
        )
    }

    static let sync: Meeting = {
        let aligned = MeetingAlignment.align(MeetingsFixtureScript.words, turns: MeetingsFixtureScript.turns)
        var meeting = Self.meeting(
            "Product sync", daysAgo: 0, hour: 9, minute: 12, minutes: MeetingsFixtureScript.seconds / 60,
            names: ["Maya", "You", ""], lines: aligned.lines
        )
        meeting.notes = "Ship Thursday if the export fix lands today\n[1:08] New button labels, check German\n[4:12] Search is first after Thursday"
        return meeting
    }()

    private static let coffee = meeting(
        "Coffee with Maya", daysAgo: 1, hour: 15, minute: 45, minutes: 38, names: ["You", "Maya"],
        said: "So how was the first month? You look like you've slept, which is more than I managed."
    )
    private static let review = meeting(
        "Design review", daysAgo: 1, hour: 11, minute: 0, minutes: 52, names: ["Maya", "You", "Theo", "Ines"],
        said: "Let's start with the settings screens, because that's where most of the comments are."
    )
    private static let standup = meeting(
        "Planning the workshop", daysAgo: 4, hour: 10, minute: 15, minutes: 67, names: ["You", "Ines", "Theo"],
        said: "We have the room from ten to four, and I'd like everyone to leave with something they made."
    )
    private static let interrupted: Meeting = {
        var meeting = Self.meeting("Studio visit", daysAgo: 4, hour: 9, minute: 5, minutes: 14, names: [], lines: [])
        meeting.manifest.status = .interrupted
        meeting.synced = nil
        return meeting
    }()
}
#endif
