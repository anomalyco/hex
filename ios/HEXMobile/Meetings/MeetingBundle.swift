import Foundation

/// The files of one meeting, in the shape desktop Hex reads (`src/meeting.rs`,
/// `src/meeting/speakers.rs`): `manifest.json`, `transcript.ndjson` and `transcript.md`, with the
/// recording beside them as `microphone.wav`. `notes.md` and `words.json` are the iPhone's own.
nonisolated enum MeetingFile {
    static let manifest = "manifest.json"
    static let transcript = "transcript.ndjson"
    static let markdown = "transcript.md"
    static let audio = "microphone.wav"
    static let notes = "notes.md"
    /// Word times, kept so Label speakers can run again without transcribing again.
    static let words = "words.json"
}

nonisolated enum MeetingStatus: String, Codable, Sendable {
    case starting, recording, transcribing, complete, interrupted, failed
}

nonisolated enum MeetingTitleSource: String, Codable, Sendable {
    case `default`, call, calendar, user
}

nonisolated enum MeetingSource: String, Codable, Sendable {
    case system, microphone
}

nonisolated struct MeetingTrack: Codable, Equatable, Sendable {
    var file: String
    var sampleRate: Int?
    var samples: Int
    var droppedPackets = 0

    enum CodingKeys: String, CodingKey {
        case file
        case sampleRate = "sample_rate"
        case samples
        case droppedPackets = "dropped_packets"
    }
}

/// One voice in a meeting: `Speaker 2` until someone names it. Desktop Hex reads a voice as
/// `from: "voice"` with its number, and a typed name as `from: "user"`.
nonisolated struct MeetingSpeaker: Codable, Equatable, Identifiable, Sendable {
    enum Origin: String, Codable, Sendable {
        case voice, user
        case callApp = "call_app"
        case calendar
    }

    var id: String
    var name: String
    var voice: Int?
    var from: Origin

    static func voice(_ number: Int) -> MeetingSpeaker {
        MeetingSpeaker(id: "s\(number)", name: "Speaker \(number)", voice: number, from: .voice)
    }

    var isYou: Bool { name.caseInsensitiveCompare(MeetingSpeakerName.you) == .orderedSame }

    /// This speaker called `typed`, or `Speaker 2` again when nothing usable was typed.
    func renamed(_ typed: String) -> MeetingSpeaker {
        var copy = self
        if let name = MeetingSpeakerName.clean(typed) {
            copy.name = name
            copy.from = .user
        } else {
            let number = voice ?? Int(id.dropFirst()) ?? 1
            copy.name = "Speaker \(number)"
            copy.voice = number
            copy.from = .voice
        }
        return copy
    }
}

/// What a speaker may be called: desktop Hex's rules (`SpeakerName::parse`), plus `You`.
nonisolated enum MeetingSpeakerName {
    static let you = "You"
    static let maxCharacters = 64
    private static let markup: Set<Character> = ["*", "`", "[", "]", "<", ">", "\\"]
    private static let reserved = ["them", "speaker", "notes"]

    /// `typed` on one line without markup, or nil when nothing usable is left or it is one of
    /// Hex's own labels, `Speaker 2` included.
    static func clean(_ typed: String) -> String? {
        let visible = typed.map { $0.isWhitespace ? " " : $0 }.filter { character in
            !markup.contains(character) && !character.unicodeScalars.allSatisfy(isInvisible)
        }
        let spaced = String(visible).split(separator: " ").joined(separator: " ")
        let name = String(spaced.prefix(maxCharacters)).trimmingCharacters(in: .whitespaces)
        guard !name.isEmpty else { return nil }
        let lowered = name.lowercased()
        if lowered == you.lowercased() { return you }
        if reserved.contains(lowered) { return nil }
        let parts = lowered.split(separator: " ")
        if parts.count == 2, parts[0] == "speaker", parts[1].allSatisfy(\.isASCIIDigit) { return nil }
        return name
    }

    private static func isInvisible(_ scalar: Unicode.Scalar) -> Bool {
        switch scalar.properties.generalCategory {
        case .control, .format: true
        default: false
        }
    }
}

private extension Character {
    nonisolated var isASCIIDigit: Bool { isASCII && isNumber }
}

nonisolated struct MeetingManifest: Codable, Equatable, Sendable {
    static let schemaVersion = 1
    /// Written once voices were told apart on this iPhone.
    static let currentDiarizer = 1

    var schemaVersion = MeetingManifest.schemaVersion
    var id: String
    var title: String
    var titleSource: MeetingTitleSource
    var status: MeetingStatus
    var createdAtMS: Int64
    var createdTZOffsetSeconds: Int?
    var endedAtMS: Int64?
    var durationMS: Int64?
    var system: MeetingTrack
    var microphone: MeetingTrack
    var error: String?
    /// The transcript has one unlabelled voice: desktop Hex calls it Speaker, not You.
    var imported: Bool
    var speakers: [MeetingSpeaker]
    var audioRemovedAtMS: Int64?
    var diarizerVersion: Int?
    var transcriptLanguage: String?
    var warnings: [String]

    enum CodingKeys: String, CodingKey {
        case schemaVersion = "schema_version"
        case id, title
        case titleSource = "title_source"
        case status
        case createdAtMS = "created_at_ms"
        case createdTZOffsetSeconds = "created_tz_offset_secs"
        case endedAtMS = "ended_at_ms"
        case durationMS = "duration_ms"
        case system, microphone, error, imported, speakers
        case audioRemovedAtMS = "audio_removed_at_ms"
        case diarizerVersion = "diarizer_version"
        case transcriptLanguage = "transcript_language"
        case warnings
    }

    init(id: String, title: String, titleSource: MeetingTitleSource, createdAt: Date, timeZone: TimeZone = .current) {
        self.id = id
        self.title = title
        self.titleSource = titleSource
        status = .recording
        createdAtMS = Int64((createdAt.timeIntervalSince1970 * 1000).rounded())
        createdTZOffsetSeconds = timeZone.secondsFromGMT(for: createdAt)
        system = MeetingTrack(file: "system.wav", sampleRate: nil, samples: 0)
        microphone = MeetingTrack(file: MeetingFile.audio, sampleRate: MeetingWAV.sampleRate, samples: 0)
        imported = true
        speakers = []
        warnings = []
    }

    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        schemaVersion = try c.decodeIfPresent(Int.self, forKey: .schemaVersion) ?? 1
        id = try c.decode(String.self, forKey: .id)
        title = try c.decode(String.self, forKey: .title)
        titleSource = (try? c.decodeIfPresent(MeetingTitleSource.self, forKey: .titleSource)) ?? .user
        status = try c.decode(MeetingStatus.self, forKey: .status)
        createdAtMS = try c.decode(Int64.self, forKey: .createdAtMS)
        createdTZOffsetSeconds = try c.decodeIfPresent(Int.self, forKey: .createdTZOffsetSeconds)
        endedAtMS = try c.decodeIfPresent(Int64.self, forKey: .endedAtMS)
        durationMS = try c.decodeIfPresent(Int64.self, forKey: .durationMS)
        system = try c.decode(MeetingTrack.self, forKey: .system)
        microphone = try c.decode(MeetingTrack.self, forKey: .microphone)
        error = try c.decodeIfPresent(String.self, forKey: .error)
        imported = try c.decodeIfPresent(Bool.self, forKey: .imported) ?? false
        speakers = (try? c.decodeIfPresent([MeetingSpeaker].self, forKey: .speakers)) ?? []
        audioRemovedAtMS = try c.decodeIfPresent(Int64.self, forKey: .audioRemovedAtMS)
        diarizerVersion = try c.decodeIfPresent(Int.self, forKey: .diarizerVersion)
        transcriptLanguage = try c.decodeIfPresent(String.self, forKey: .transcriptLanguage)
        warnings = try c.decodeIfPresent([String].self, forKey: .warnings) ?? []
    }

    var createdAt: Date { Date(timeIntervalSince1970: Double(createdAtMS) / 1000) }
    var duration: TimeInterval { Double(durationMS ?? 0) / 1000 }

    func speaker(_ id: String?) -> MeetingSpeaker? {
        guard let id else { return nil }
        return speakers.first { $0.id == id }
    }

    /// `<created_at_ms>-<shorthex>`, as desktop Hex names a meeting's folder.
    static func newID(at date: Date, random: UInt32 = .random(in: .min ... .max)) -> String {
        "\(Int64((date.timeIntervalSince1970 * 1000).rounded()))-\(String(format: "%08x", random))"
    }

    /// `Meeting · 2:15 PM`, in the iPhone's own clock.
    static func defaultTitle(at date: Date, locale: Locale = .hexInterface, timeZone: TimeZone = .current) -> String {
        var style = Date.FormatStyle(date: .omitted, time: .shortened, locale: locale)
        style.timeZone = timeZone
        let clock = date.formatted(style).replacingOccurrences(of: "\u{202F}", with: " ")
        return String(localized: "Meeting · \(clock)")
    }
}

/// One line of `transcript.ndjson`: a stretch of one person talking.
nonisolated struct MeetingLine: Codable, Equatable, Identifiable, Sendable {
    var source: MeetingSource
    var startMS: Int64
    var endMS: Int64
    var text: String
    var speaker: String?

    var id: String { "\(startMS)-\(endMS)-\(speaker ?? "")" }

    enum CodingKeys: String, CodingKey {
        case source
        case startMS = "start_ms"
        case endMS = "end_ms"
        case text, speaker
    }

    init(startMS: Int64, endMS: Int64, text: String, speaker: String? = nil, source: MeetingSource = .microphone) {
        self.source = source
        self.startMS = startMS
        self.endMS = endMS
        self.text = text
        self.speaker = speaker
    }
}

nonisolated enum MeetingCodec {
    static func encode(_ manifest: MeetingManifest) throws -> Data {
        let encoder = JSONEncoder()
        encoder.outputFormatting = [.prettyPrinted, .sortedKeys, .withoutEscapingSlashes]
        return try encoder.encode(manifest) + Data("\n".utf8)
    }

    static func manifest(from data: Data) throws -> MeetingManifest {
        try JSONDecoder().decode(MeetingManifest.self, from: data)
    }

    /// One JSON object per line, each ending in a newline: desktop Hex drops an unfinished
    /// last line.
    static func encode(_ lines: [MeetingLine]) throws -> Data {
        let encoder = JSONEncoder()
        encoder.outputFormatting = [.sortedKeys, .withoutEscapingSlashes]
        var data = Data()
        for line in lines {
            data.append(try encoder.encode(line))
            data.append(0x0A)
        }
        return data
    }

    static func lines(from data: Data) -> [MeetingLine] {
        let decoder = JSONDecoder()
        return data.split(separator: 0x0A).compactMap { try? decoder.decode(MeetingLine.self, from: $0) }
    }

    /// `lines` on the track desktop Hex names people on. It calls everything on the microphone
    /// You, whoever the line says is talking, so in a labelled meeting everyone but You is
    /// written as `system`; in one without labels every line stays on the microphone.
    static func tracked(_ lines: [MeetingLine], speakers: [MeetingSpeaker]) -> [MeetingLine] {
        lines.map { line in
            var copy = line
            let speaker = speakers.first { $0.id == line.speaker }
            copy.source = speaker == nil || speaker?.isYou == true ? .microphone : .system
            return copy
        }
    }
}

/// `transcript.md` and what Share and Copy hand over.
nonisolated enum MeetingMarkdown {
    /// `04:07`, or `1:04:07` past the hour, as desktop Hex writes a line's time.
    static func clock(_ ms: Int64) -> String {
        let seconds = max(0, ms) / 1000
        let (h, m, s) = (seconds / 3600, seconds / 60 % 60, seconds % 60)
        return h > 0 ? String(format: "%d:%02d:%02d", h, m, s) : String(format: "%02d:%02d", m, s)
    }

    static func label(of line: MeetingLine, in manifest: MeetingManifest) -> String {
        manifest.speaker(line.speaker)?.name ?? "Speaker"
    }

    /// The title, the notes when there are any, then `**00:12 Maya**  text` a line.
    static func render(_ manifest: MeetingManifest, lines: [MeetingLine], notes: String) -> String {
        var parts = ["# \(oneLine(manifest.title))"]
        let notes = notes.trimmingCharacters(in: .whitespacesAndNewlines)
        if !notes.isEmpty {
            parts.append("## Notes\n\n\(notes)\n\n## Transcript")
        }
        parts += lines.map { line in
            "**\(clock(line.startMS)) \(label(of: line, in: manifest))**  \(oneLine(line.text))"
        }
        return parts.joined(separator: "\n\n") + "\n"
    }

    private static func oneLine(_ text: String) -> String {
        text.split(whereSeparator: \.isNewline).joined(separator: " ").trimmingCharacters(in: .whitespaces)
    }
}
