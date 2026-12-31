import CryptoKit
import Foundation
import Observation

/// What goes to the sync folder for one meeting: `<id>/` with the files desktop Hex reads.
nonisolated struct MeetingExport: Sendable {
    let id: String
    /// In the order they are written, the manifest last.
    let files: [(name: String, data: Data)]
    /// The recording, only with Include audio.
    let audio: URL?
    let digest: String

    init(_ meeting: Meeting, audio: URL?) throws {
        var manifest = meeting.manifest
        if audio == nil, manifest.audioRemovedAtMS == nil {
            // The copy has no recording, and says so: desktop Hex then offers nothing that needs one.
            manifest.audioRemovedAtMS = manifest.endedAtMS ?? manifest.createdAtMS
        }
        let files = try Self.transcriptFiles(meeting) + [(MeetingFile.manifest, MeetingCodec.encode(manifest))]
        var hash = SHA256()
        for file in files {
            hash.update(data: Data(file.name.utf8))
            hash.update(data: file.data)
        }
        hash.update(data: Data((audio == nil ? "" : MeetingFile.audio).utf8))
        id = meeting.id
        self.files = files
        self.audio = audio
        digest = hash.finalize().map { String(format: "%02x", $0) }.joined()
    }

    static func transcriptFiles(_ meeting: Meeting) throws -> [(name: String, data: Data)] {
        let speakers = meeting.manifest.speakers
        return [
            (MeetingFile.transcript, try MeetingCodec.encode(MeetingCodec.tracked(meeting.lines, speakers: speakers))),
            (MeetingFile.markdown, Data(meeting.markdown.utf8)),
        ]
    }

    /// Writes the copy into `folder`. Each file is replaced in one step, so a computer that
    /// syncs meanwhile never sees half of one.
    func write(to folder: URL) throws {
        var coordination: NSError?
        var failure: Error?
        let target = folder.appendingPathComponent(id, isDirectory: true)
        NSFileCoordinator().coordinate(writingItemAt: target, options: .forMerging, error: &coordination) { target in
            do {
                try FileManager.default.createDirectory(at: target, withIntermediateDirectories: true)
                if let audio { try copyAudio(audio, into: target) }
                for file in files {
                    try file.data.write(to: target.appendingPathComponent(file.name), options: .atomic)
                }
            } catch {
                failure = error
            }
        }
        if let error = failure ?? coordination { throw error }
    }

    private func copyAudio(_ audio: URL, into target: URL) throws {
        let copy = target.appendingPathComponent(MeetingFile.audio)
        // A recording never changes once it's done: the same size is the same file.
        let size = { (url: URL) in (try? FileManager.default.attributesOfItem(atPath: url.path)[.size] as? NSNumber)?.int64Value }
        if let there = size(copy), there == size(audio) { return }
        let partial = target.appendingPathComponent(".\(MeetingFile.audio).partial")
        try? FileManager.default.removeItem(at: partial)
        try FileManager.default.copyItem(at: audio, to: partial)
        if FileManager.default.fileExists(atPath: copy.path) {
            _ = try FileManager.default.replaceItemAt(copy, withItemAt: partial)
        } else {
            try FileManager.default.moveItem(at: partial, to: copy)
        }
    }
}

/// The folder meetings are copied to: any one Files can open, such as iCloud Drive or a
/// Tailscale drive. Hex has no server in it.
@MainActor
@Observable
final class MeetingSyncFolder {
    enum State: Equatable {
        case idle
        case syncing
        case failed(String)
    }

    static let bookmarkKey = "meetings.sync.bookmark"
    static let nameKey = "meetings.sync.name"
    static let lastSyncedKey = "meetings.sync.last"

    private(set) var state = State.idle
    /// The picked folder's name, nil without one.
    private(set) var name: String?
    private(set) var lastSynced: Date?
    typealias Writer = @Sendable ([MeetingExport], Data) async -> Outcome

    @ObservationIgnored private let defaults: UserDefaults
    @ObservationIgnored private let writer: Writer
    @ObservationIgnored private var generation: UInt64 = 0
    private nonisolated static let queue = DispatchQueue(label: "anomaly.hex.meeting.sync", qos: .utility)

    init(defaults: UserDefaults = .standard, writer: @escaping Writer = { await MeetingSyncFolder.run($0, bookmark: $1) }) {
        self.defaults = defaults
        self.writer = writer
        name = defaults.data(forKey: Self.bookmarkKey) == nil ? nil : defaults.string(forKey: Self.nameKey)
        lastSynced = defaults.object(forKey: Self.lastSyncedKey) as? Date
    }

    var isOn: Bool { name != nil }

    /// Remembers a folder the document picker handed over.
    func choose(_ url: URL) {
        generation &+= 1
        let scoped = url.startAccessingSecurityScopedResource()
        defer { if scoped { url.stopAccessingSecurityScopedResource() } }
        do {
            defaults.set(try url.bookmarkData(), forKey: Self.bookmarkKey)
            let shown = (try? url.resourceValues(forKeys: [.localizedNameKey]))?.localizedName ?? url.lastPathComponent
            defaults.set(shown, forKey: Self.nameKey)
            name = shown
            lastSynced = nil
            defaults.removeObject(forKey: Self.lastSyncedKey)
            state = .idle
        } catch {
            state = .failed(String(localized: "Hex can't use that folder. Pick another."))
        }
    }

    /// Stops syncing. What is in the folder stays there.
    func disconnect() {
        generation &+= 1
        for key in [Self.bookmarkKey, Self.nameKey, Self.lastSyncedKey] { defaults.removeObject(forKey: key) }
        name = nil
        lastSynced = nil
        state = .idle
    }

    /// Copies `exports` over, returning the ones that made it.
    func write(_ exports: [MeetingExport]) async -> [MeetingExport] {
        guard isOn, let bookmark = defaults.data(forKey: Self.bookmarkKey) else { return [] }
        let run = generation
        state = .syncing
        let result = await writer(exports, bookmark)
        guard isOn, run == generation else { return [] }
        if let renewed = result.bookmark { defaults.set(renewed, forKey: Self.bookmarkKey) }
        if let message = result.message {
            state = .failed(message)
        } else {
            state = .idle
            lastSynced = Date()
            defaults.set(lastSynced, forKey: Self.lastSyncedKey)
        }
        return result.written
    }

    nonisolated struct Outcome: Sendable {
        var written: [MeetingExport] = []
        var bookmark: Data?
        var message: String?
    }

    /// Off the main thread: a file provider may take its time, or its network.
    private nonisolated static func run(_ exports: [MeetingExport], bookmark: Data) async -> Outcome {
        await withCheckedContinuation { continuation in
            queue.async {
                var outcome = Outcome()
                var stale = false
                guard let folder = try? URL(resolvingBookmarkData: bookmark, bookmarkDataIsStale: &stale) else {
                    outcome.message = String(localized: "Hex can't find the sync folder. Pick it again.")
                    continuation.resume(returning: outcome)
                    return
                }
                let scoped = folder.startAccessingSecurityScopedResource()
                defer { if scoped { folder.stopAccessingSecurityScopedResource() } }
                if stale { outcome.bookmark = try? folder.bookmarkData() }
                do {
                    for export in exports {
                        try export.write(to: folder)
                        outcome.written.append(export)
                    }
                } catch {
                    outcome.message = String(localized: "Couldn't write to “\(folder.lastPathComponent)”. Hex will try again.")
                }
                continuation.resume(returning: outcome)
            }
        }
    }

    #if DEBUG
    func show(fixture name: String?, lastSynced: Date?, state: State = .idle) {
        self.name = name
        self.lastSynced = lastSynced
        self.state = state
    }
    #endif
}
