import Foundation

/// One meeting as Hex shows it: what its files say.
nonisolated struct Meeting: Identifiable, Equatable, Sendable {
    var manifest: MeetingManifest
    var lines: [MeetingLine] = []
    /// What the person typed during or after the meeting.
    var notes = ""
    /// The recording's size, 0 once it's deleted.
    var audioBytes: Int64 = 0
    var synced: MeetingSyncRecord?

    var id: String { manifest.id }
    var hasAudio: Bool { audioBytes > 0 }
    var isLabelled: Bool { !manifest.speakers.isEmpty }
    /// Ended before its transcript was done, with audio to make one from.
    var canRecover: Bool { hasAudio && lines.isEmpty && (manifest.status == .interrupted || manifest.status == .failed) }

    /// A line to know it by: the first note, or how it began.
    var preview: String? { MeetingMarks.preview(of: notes) ?? lines.first?.text }

    var markdown: String { MeetingMarkdown.render(manifest, lines: lines, notes: notes) }

    /// Whether every word of `query` is in the title, notes, speakers or transcript.
    func matches(_ query: String) -> Bool {
        let words = query.split(whereSeparator: \.isWhitespace)
        return words.allSatisfy { word in
            manifest.title.localizedStandardContains(word)
                || notes.localizedStandardContains(word)
                || manifest.speakers.contains { $0.name.localizedStandardContains(word) }
                || lines.contains { $0.text.localizedStandardContains(word) }
        }
    }
}

/// The last copy of a meeting in the sync folder. Stays on the iPhone.
nonisolated struct MeetingSyncRecord: Codable, Equatable, Sendable {
    var at: Date
    /// What was in it (`MeetingExport.digest`), so an unchanged meeting isn't written again.
    var digest: String
}

/// Meetings on disk: `Application Support/meetings/<created_at_ms>-<hex>/`.
nonisolated struct MeetingFolder: Sendable {
    private static let syncRecord = "sync.json"
    let root: URL

    init(root: URL = Self.defaultRoot) {
        self.root = root
    }

    static var defaultRoot: URL {
        FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask)[0]
            .appendingPathComponent("meetings", isDirectory: true)
    }

    func directory(_ id: String) -> URL { root.appendingPathComponent(id, isDirectory: true) }
    func audio(_ id: String) -> URL { file(MeetingFile.audio, id) }
    private func file(_ name: String, _ id: String) -> URL { directory(id).appendingPathComponent(name) }

    // MARK: Reading

    func load(_ id: String) -> Meeting? {
        guard let data = try? Data(contentsOf: file(MeetingFile.manifest, id)),
              let manifest = try? MeetingCodec.manifest(from: data), manifest.id == id else { return nil }
        let size = (try? FileManager.default.attributesOfItem(atPath: audio(id).path)[.size] as? NSNumber)?.int64Value ?? 0
        return Meeting(
            manifest: manifest,
            lines: (try? Data(contentsOf: file(MeetingFile.transcript, id))).map(MeetingCodec.lines) ?? [],
            notes: (try? String(contentsOf: file(MeetingFile.notes, id), encoding: .utf8)) ?? "",
            audioBytes: size > Int64(MeetingWAV.headerBytes) ? size : 0,
            synced: (try? Data(contentsOf: file(Self.syncRecord, id))).flatMap { try? JSONDecoder().decode(MeetingSyncRecord.self, from: $0) }
        )
    }

    /// Every meeting, newest first.
    func loadAll() -> [Meeting] {
        let names = (try? FileManager.default.contentsOfDirectory(atPath: root.path)) ?? []
        return names.compactMap(load).sorted { $0.manifest.createdAtMS > $1.manifest.createdAtMS }
    }

    func words(_ id: String) -> [MeetingWord] {
        (try? Data(contentsOf: file(MeetingFile.words, id))).flatMap { try? JSONDecoder().decode([MeetingWord].self, from: $0) } ?? []
    }

    // MARK: Writing

    /// Writes the meeting's files, each in one step, the manifest last: whoever reads it finds
    /// the transcript it describes. A transcript appears only once there is one.
    func save(_ meeting: Meeting) throws {
        let directory = directory(meeting.id)
        try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
        if meeting.manifest.status == .complete || !meeting.lines.isEmpty {
            for (name, data) in try MeetingExport.transcriptFiles(meeting) {
                try write(data, to: name, meeting.id)
            }
        }
        if meeting.notes.isEmpty {
            try? FileManager.default.removeItem(at: file(MeetingFile.notes, meeting.id))
        } else {
            try write(Data(meeting.notes.utf8), to: MeetingFile.notes, meeting.id)
        }
        try write(MeetingCodec.encode(meeting.manifest), to: MeetingFile.manifest, meeting.id)
        MeetingWAV.excludeFromBackup(audio(meeting.id))
    }

    func save(words: [MeetingWord], _ id: String) throws {
        try write(JSONEncoder().encode(words), to: MeetingFile.words, id)
    }

    func save(_ record: MeetingSyncRecord?, _ id: String) {
        guard let record, let data = try? JSONEncoder().encode(record) else {
            try? FileManager.default.removeItem(at: file(Self.syncRecord, id))
            return
        }
        try? write(data, to: Self.syncRecord, id)
    }

    private func write(_ data: Data, to name: String, _ id: String) throws {
        // Written while the iPhone is locked, too.
        try data.write(to: file(name, id), options: [.atomic, .completeFileProtectionUntilFirstUserAuthentication])
    }

    func deleteAudio(_ id: String) {
        try? FileManager.default.removeItem(at: audio(id))
    }

    func delete(_ id: String) {
        try? FileManager.default.removeItem(at: directory(id))
    }

    // MARK: After a crash

    /// Meetings Hex was ended in the middle of. One with audio waits as interrupted with its
    /// header fitted to what was recorded; one whose words were already written is complete;
    /// an empty one goes.
    func recover(now: Date = Date()) {
        for meeting in loadAll() {
            guard [.starting, .recording, .transcribing].contains(meeting.manifest.status) else { continue }
            var meeting = meeting
            let audioURL = audio(meeting.id)
            let samples: Int
            let isEmptyAudio: Bool
            if !FileManager.default.fileExists(atPath: audioURL.path) {
                samples = 0
                isEmptyAudio = true
            } else {
                do {
                    samples = try MeetingWAV.repair(audioURL)
                    isEmptyAudio = samples == 0 && MeetingWAV.samples(at: audioURL) == 0
                } catch {
                    // Keep the recording on I/O or permission errors instead of treating it as empty.
                    samples = MeetingWAV.samples(at: audioURL)
                    isEmptyAudio = false
                }
            }
            if !meeting.lines.isEmpty {
                meeting.manifest.status = .complete
            } else if isEmptyAudio, meeting.notes.isEmpty {
                delete(meeting.id)
                continue
            } else {
                meeting.manifest.status = .interrupted
            }
            meeting.manifest.finish(samples: samples, at: now)
            try? save(meeting)
        }
    }
}

nonisolated extension MeetingManifest {
    /// Fills in how long the recording is. When it ended is worked out from there if it was
    /// never written down.
    mutating func finish(samples: Int, at end: Date) {
        if samples > 0 {
            microphone.samples = samples
            durationMS = Int64(samples) * 1000 / Int64(MeetingWAV.sampleRate)
        }
        if endedAtMS == nil {
            let now = Int64((end.timeIntervalSince1970 * 1000).rounded())
            endedAtMS = status == .interrupted || status == .complete ? createdAtMS + (durationMS ?? 0) : now
        }
    }
}
