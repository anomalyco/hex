import Foundation

/// App Group settings for Settings › Labs › Keyboard › Clipboard history (OFF by default).
@MainActor
struct ClipboardHistorySettings {
    private enum Key {
        static let enabled = "experiments.clipboardHistory"
        static let retention = "settings.clipboardHistoryRetention"
        static let lastSeenChangeCount = "keyboard.clipboardHistory.lastSeenChangeCount"
        static let pasteAccessNeedsAllow = "keyboard.clipboardHistory.pasteAccessNeedsAllow"
        static let confirmedSilentPaste = "keyboard.clipboardHistory.confirmedSilentPaste"
    }

    private let defaults: UserDefaults?

    init(defaults: UserDefaults? = KeyboardBridge.sharedDefaults) {
        self.defaults = defaults
    }

    /// OFF by default like every new opt-in Lab.
    var isEnabled: Bool {
        get { defaults?.bool(forKey: Key.enabled) ?? false }
        nonmutating set { defaults?.set(newValue, forKey: Key.enabled) }
    }

    /// Retention period for unpinned clipboard items (default: 24 hours).
    var retention: ClipboardRetention {
        get {
            guard let raw = defaults?.string(forKey: Key.retention),
                  let parsed = ClipboardRetention(rawValue: raw) else {
                return .oneDay
            }
            return parsed
        }
        nonmutating set { defaults?.set(newValue.rawValue, forKey: Key.retention) }
    }

    /// Last `UIPasteboard.general.changeCount` inspected, so reopening the keyboard never re-reads
    /// the same copy or loops iOS's "Allow Paste" prompt.
    var lastSeenChangeCount: Int? {
        get { defaults?.object(forKey: Key.lastSeenChangeCount) as? Int }
        nonmutating set {
            if let newValue {
                defaults?.set(newValue, forKey: Key.lastSeenChangeCount)
            } else {
                defaults?.removeObject(forKey: Key.lastSeenChangeCount)
            }
        }
    }

    /// True after a pasteboard item with text returned `nil` (user tapped Don't Allow under Ask).
    /// Cleared automatically as soon as any read succeeds.
    var pasteAccessNeedsAllow: Bool {
        get { defaults?.bool(forKey: Key.pasteAccessNeedsAllow) ?? false }
        nonmutating set { defaults?.set(newValue, forKey: Key.pasteAccessNeedsAllow) }
    }

    /// True once a cross-app read succeeded quickly without iOS's Allow Paste prompt, so later
    /// slow reads reflect a genuine Universal Clipboard fetch rather than an Ask dialog wait.
    var hasConfirmedSilentPaste: Bool {
        get { defaults?.bool(forKey: Key.confirmedSilentPaste) ?? false }
        nonmutating set { defaults?.set(newValue, forKey: Key.confirmedSilentPaste) }
    }

    /// Toggles the Lab. Turning it OFF immediately clears tracking state and deletes all stored
    /// `.clip` entries from `store` while leaving `.dictation` entries untouched.
    func setEnabled(_ enabled: Bool, store: ClipboardHistoryStore? = nil) {
        isEnabled = enabled
        if !enabled {
            lastSeenChangeCount = nil
            pasteAccessNeedsAllow = false
            store?.deleteAllClips()
        }
    }
}

/// Serialized, atomic, owner-only (`0o600`), backup-excluded disk persistence.
nonisolated private enum ClipboardFileIO {
    static let queue = DispatchQueue(label: "anomaly.hex.clipboard-history.io", qos: .utility)

    static func read(from url: URL) -> [ClipboardEntry]? {
        guard let data = try? Data(contentsOf: url) else { return nil }
        let decoder = JSONDecoder()
        decoder.dateDecodingStrategy = .millisecondsSince1970
        return try? decoder.decode([ClipboardEntry].self, from: data)
    }

    static func encode(_ entries: [ClipboardEntry]) -> Data? {
        let encoder = JSONEncoder()
        encoder.dateEncodingStrategy = .millisecondsSince1970
        return try? encoder.encode(entries)
    }

    static func write(_ data: Data, to url: URL) {
        let fm = FileManager.default
        let folder = url.deletingLastPathComponent()
        var excluded = URLResourceValues()
        excluded.isExcludedFromBackup = true

        try? fm.createDirectory(
            at: folder,
            withIntermediateDirectories: true,
            attributes: [
                .protectionKey: FileProtectionType.completeUntilFirstUserAuthentication,
                .posixPermissions: 0o700,
            ]
        )
        var folderURL = folder
        try? folderURL.setResourceValues(excluded)

        let tempURL = folder.appendingPathComponent(".clips-\(UUID().uuidString).tmp")
        guard fm.createFile(
            atPath: tempURL.path,
            contents: data,
            attributes: [
                .protectionKey: FileProtectionType.completeUntilFirstUserAuthentication,
                .posixPermissions: 0o600,
            ]
        ) else { return }

        var tempResource = tempURL
        try? tempResource.setResourceValues(excluded)

        if rename(tempURL.path, url.path) != 0 {
            try? fm.removeItem(at: tempURL)
            return
        }
        var finalURL = url
        try? finalURL.setResourceValues(excluded)
    }

    static func remove(at url: URL) {
        try? FileManager.default.removeItem(at: url)
    }
}

/// Local-only JSON store in the shared App Group (`Library/Application Support/ClipboardHistory/clips.json`).
@MainActor
final class ClipboardHistoryStore {
    static let maxRecentClips = 40
    static let maxPinnedClips = 30
    static let maxDictations = 30

    static let shared = ClipboardHistoryStore()

    nonisolated static var defaultFileURL: URL? {
        FileManager.default
            .containerURL(forSecurityApplicationGroupIdentifier: KeyboardBridge.appGroup)?
            .appendingPathComponent("Library", isDirectory: true)
            .appendingPathComponent("Application Support", isDirectory: true)
            .appendingPathComponent("ClipboardHistory", isDirectory: true)
            .appendingPathComponent("clips.json")
    }

    let fileURL: URL?
    let settings: ClipboardHistorySettings
    private let writesSynchronously: Bool
    private(set) var entries: [ClipboardEntry] = []
    private var loaded = false

    init(
        fileURL: URL? = ClipboardHistoryStore.defaultFileURL,
        settings: ClipboardHistorySettings = ClipboardHistorySettings(),
        writesSynchronously: Bool = false
    ) {
        self.fileURL = fileURL
        self.settings = settings
        self.writesSynchronously = writesSynchronously
    }

    /// Reads fresh entries from disk (capturing cross-process updates between Hex and HEXKeyboard)
    /// and prunes expired unpinned clips.
    @discardableResult
    func reload(now: Date = Date()) -> [ClipboardEntry] {
        let diskEntries: [ClipboardEntry]
        if let fileURL {
            if !writesSynchronously {
                ClipboardFileIO.queue.sync {}
            }
            diskEntries = ClipboardFileIO.read(from: fileURL) ?? []
        } else {
            diskEntries = entries
        }
        loaded = true
        let normalized = Self.normalize(diskEntries, retention: settings.retention, now: now)
        entries = normalized
        if normalized != diskEntries, fileURL != nil {
            persist()
        }
        return entries
    }

    /// Seeds in-memory state for snapshot fixtures without writing to disk.
    func loadPreviewEntries(_ preview: [ClipboardEntry]) {
        loaded = true
        entries = preview
    }

    @discardableResult
    func addClip(
        _ rawText: String,
        fromUniversalClipboard: Bool = false,
        now: Date = Date()
    ) -> ClipboardEntry? {
        add(rawText, kind: .clip, fromUniversalClipboard: fromUniversalClipboard, trimOuter: false, now: now)
    }

    @discardableResult
    func addDictation(_ rawText: String, now: Date = Date()) -> ClipboardEntry? {
        add(rawText, kind: .dictation, fromUniversalClipboard: false, trimOuter: true, now: now)
    }

    private func add(
        _ rawText: String,
        kind: ClipboardEntry.Kind,
        fromUniversalClipboard: Bool,
        trimOuter: Bool,
        now: Date
    ) -> ClipboardEntry? {
        let candidate = trimOuter ? rawText.trimmingCharacters(in: .whitespacesAndNewlines) : rawText
        guard !candidate.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else { return nil }
        let text = ClipboardCleaner.truncate(candidate)
        ensureLoaded(now: now)

        var updated = entries
        let result: ClipboardEntry
        if let index = updated.firstIndex(where: { $0.kind == kind && $0.text == text }) {
            var existing = updated.remove(at: index)
            existing.createdAt = now
            if fromUniversalClipboard {
                existing.fromUniversalClipboard = true
            }
            result = existing
        } else {
            result = ClipboardEntry(
                text: text,
                kind: kind,
                createdAt: now,
                pinned: false,
                fromUniversalClipboard: fromUniversalClipboard
            )
        }
        updated.insert(result, at: 0)
        entries = Self.normalize(updated, retention: settings.retention, now: now)
        persist()
        return result
    }

    func setPinned(_ pinned: Bool, id: UUID, now: Date = Date()) {
        ensureLoaded(now: now)
        guard let index = entries.firstIndex(where: { $0.id == id }) else { return }
        guard entries[index].pinned != pinned else { return }
        entries[index].pinned = pinned
        entries = Self.normalize(entries, retention: settings.retention, now: now)
        persist()
    }

    func togglePin(id: UUID, now: Date = Date()) {
        ensureLoaded(now: now)
        guard let index = entries.firstIndex(where: { $0.id == id }) else { return }
        entries[index].pinned.toggle()
        entries = Self.normalize(entries, retention: settings.retention, now: now)
        persist()
    }

    func delete(id: UUID, now: Date = Date()) {
        ensureLoaded(now: now)
        let before = entries.count
        entries.removeAll { $0.id == id }
        guard entries.count != before else { return }
        persist()
    }

    /// Removes all unpinned `.clip` items; pinned clips and dictations stay intact.
    func clearUnpinnedClips(now: Date = Date()) {
        ensureLoaded(now: now)
        let before = entries.count
        entries.removeAll { $0.kind == .clip && !$0.pinned }
        guard entries.count != before else { return }
        persist()
    }

    /// Removes all unpinned `.dictation` items; pinned dictations and clips stay intact.
    func clearUnpinnedDictations(now: Date = Date()) {
        ensureLoaded(now: now)
        let before = entries.count
        entries.removeAll { $0.kind == .dictation && !$0.pinned }
        guard entries.count != before else { return }
        persist()
    }

    /// Removes every `.clip` entry (pinned and unpinned) while keeping `.dictation` entries intact.
    /// Called when the user turns Settings › Labs › Keyboard › Clipboard history OFF or chooses Clear all clips.
    func deleteAllClips() {
        if let fileURL, !loaded {
            if !writesSynchronously { ClipboardFileIO.queue.sync {} }
            entries = ClipboardFileIO.read(from: fileURL) ?? []
            loaded = true
        }
        entries.removeAll { $0.kind == .clip }
        persist()
    }

    /// Removes every entry (clips and dictations) and deletes `clips.json`.
    func deleteAll() {
        loaded = true
        entries = []
        persist()
    }

    func prune(now: Date = Date()) {
        ensureLoaded(now: now)
        let normalized = Self.normalize(entries, retention: settings.retention, now: now)
        guard normalized != entries else { return }
        entries = normalized
        persist()
    }

    func counts(now: Date = Date()) -> ClipboardHistoryCounts {
        prune(now: now)
        var unpinnedClips = 0
        var pinnedClips = 0
        var dictations = 0
        for entry in entries {
            switch entry.kind {
            case .clip:
                if entry.pinned { pinnedClips += 1 } else { unpinnedClips += 1 }
            case .dictation:
                dictations += 1
            }
        }
        return ClipboardHistoryCounts(
            unpinnedClips: unpinnedClips,
            pinnedClips: pinnedClips,
            dictations: dictations
        )
    }

    func hasClearableUnpinned(for filter: ClipboardHistoryFilter) -> Bool {
        switch filter {
        case .dictations:
            entries.contains { $0.kind == .dictation && !$0.pinned }
        case .pinned:
            false
        case .all, .links:
            entries.contains { $0.kind == .clip && !$0.pinned }
        }
    }

    func filtered(_ filter: ClipboardHistoryFilter, now: Date = Date()) -> [ClipboardEntry] {
        let active = Self.normalize(entries, retention: settings.retention, now: now)
        switch filter {
        case .all:
            return active
        case .pinned:
            return active.filter(\.pinned)
        case .links:
            return active.filter(\.isURL)
        case .dictations:
            return active.filter { $0.kind == .dictation }
        }
    }

    func sections(
        for filter: ClipboardHistoryFilter,
        now: Date = Date(),
        calendar: Calendar = .autoupdatingCurrent
    ) -> [ClipboardSection] {
        let items = filtered(filter, now: now)
        guard !items.isEmpty else { return [] }

        if filter == .pinned {
            return [ClipboardSection(bucket: .pinned, entries: items.sorted(by: Self.newestFirst))]
        }

        var pinned: [ClipboardEntry] = []
        var byBucket: [ClipboardTimeBucket: [ClipboardEntry]] = [:]

        for item in items {
            if filter == .all && item.pinned {
                pinned.append(item)
            } else {
                let bucket = ClipboardTimeBucket.bucket(for: item.createdAt, now: now, calendar: calendar)
                byBucket[bucket, default: []].append(item)
            }
        }

        var result: [ClipboardSection] = []
        if !pinned.isEmpty {
            result.append(ClipboardSection(bucket: .pinned, entries: pinned.sorted(by: Self.newestFirst)))
        }
        for bucket in [ClipboardTimeBucket.justNow, .earlierToday, .yesterday, .older] {
            if let bucketItems = byBucket[bucket], !bucketItems.isEmpty {
                result.append(ClipboardSection(bucket: bucket, entries: bucketItems.sorted(by: Self.newestFirst)))
            }
        }
        return result
    }

    static func waitForWrites() {
        ClipboardFileIO.queue.sync {}
    }

    private func ensureLoaded(now: Date) {
        if !loaded {
            reload(now: now)
        }
    }

    private func persist() {
        guard let fileURL else { return }
        if entries.isEmpty {
            if writesSynchronously {
                ClipboardFileIO.remove(at: fileURL)
            } else {
                ClipboardFileIO.queue.async { ClipboardFileIO.remove(at: fileURL) }
            }
            return
        }
        guard let data = ClipboardFileIO.encode(entries) else { return }
        if writesSynchronously {
            ClipboardFileIO.write(data, to: fileURL)
        } else {
            ClipboardFileIO.queue.async { ClipboardFileIO.write(data, to: fileURL) }
        }
    }

    private static func newestFirst(_ lhs: ClipboardEntry, _ rhs: ClipboardEntry) -> Bool {
        if lhs.createdAt != rhs.createdAt {
            return lhs.createdAt > rhs.createdAt
        }
        return lhs.id.uuidString < rhs.id.uuidString
    }

    /// Applies retention to unpinned `.clip` items, enforces separate caps (30 pinned, 40 recent
    /// unpinned clips, 30 unpinned dictations), and orders pinned entries ahead of recent ones.
    static func normalize(
        _ items: [ClipboardEntry],
        retention: ClipboardRetention,
        now: Date
    ) -> [ClipboardEntry] {
        let unexpired = items.filter { entry in
            guard entry.kind == .clip, !entry.pinned, let interval = retention.interval else {
                return true
            }
            return now.timeIntervalSince(entry.createdAt) < interval
        }

        let pinned = unexpired
            .filter(\.pinned)
            .sorted(by: newestFirst)
            .prefix(maxPinnedClips)

        let recentClips = unexpired
            .filter { !$0.pinned && $0.kind == .clip }
            .sorted(by: newestFirst)
            .prefix(maxRecentClips)

        let recentDictations = unexpired
            .filter { !$0.pinned && $0.kind == .dictation }
            .sorted(by: newestFirst)
            .prefix(maxDictations)

        let combinedUnpinned = (Array(recentClips) + Array(recentDictations)).sorted(by: newestFirst)
        return Array(pinned) + combinedUnpinned
    }
}
