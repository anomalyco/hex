import CoreGraphics
import Foundation
import UIKit

/// Learn how I type (on by default): a private, on-device record of how you type and dictate,
/// kept in the App Group so the app can show it and the keyboard can personalize itself.
///
/// It is deliberately not a keystroke log or a copy of what you write. Taps are folded into
/// per-key averages (where your finger lands relative to each key), so no sequence of letters
/// is ever stored, and corrections are word-level pairs: a word you erased and retyped,
/// autocorrect fixes, fixes you undid, suggestions you picked, and words you fixed in a
/// dictation, with at most a word of context on each side. Nothing leaves the iPhone.
struct TypingJournalSettings {
    private enum Key {
        static let enabled = "experiments.typingJournal"
        static let learnsPerLanguage = "experiments.learnPerLanguage"
        static let disabledDictationFixes = "typingJournal.disabledDictationFixes"
        static let erasedAt = "typingJournal.erasedAt"
        static let editedAt = "typingJournal.editedAt"
    }

    private let defaults: UserDefaults?

    init(defaults: UserDefaults? = KeyboardBridge.sharedDefaults) {
        self.defaults = defaults
    }

    /// Learn how I type: on until you turn it off. Only a switch you turned off is saved as
    /// off, so an iPhone that never touched it learns.
    var isEnabled: Bool {
        get { defaults.map { $0.object(forKey: Key.enabled) as? Bool ?? true } ?? false }
        nonmutating set { defaults?.set(newValue, forKey: Key.enabled) }
    }

    /// Experiment (Learn each language separately): learned words and fixes stay with the
    /// language you typed or dictated them in. Off by default, like every experiment: one
    /// shared list and one shared learning, exactly as before.
    var learnsPerLanguage: Bool {
        get { defaults?.bool(forKey: Key.learnsPerLanguage) ?? false }
        nonmutating set { defaults?.set(newValue, forKey: Key.learnsPerLanguage) }
    }

    /// Learned dictation fixes you switched off in Typing insights (their ids).
    var disabledDictationFixes: Set<String> {
        get { Set(defaults?.stringArray(forKey: Key.disabledDictationFixes) ?? []) }
        nonmutating set { defaults?.set(newValue.sorted(), forKey: Key.disabledDictationFixes) }
    }

    /// The words autocorrect learned to leave alone (`LearnedWordsStore`), the shared list
    /// and every language's own.
    func eraseLearnedWords() {
        guard let defaults else { return }
        defaults.removeObject(forKey: LearnedWordsStore.defaultsKey)
        for key in defaults.dictionaryRepresentation().keys where LearnedWordsStore.isScopedKey(key) {
            defaults.removeObject(forKey: key)
        }
    }

    /// When Delete what Hex learned last ran, so another process drops what it still holds.
    var erasedAt: TimeInterval {
        get { defaults?.double(forKey: Key.erasedAt) ?? 0 }
        nonmutating set { defaults?.set(newValue, forKey: Key.erasedAt) }
    }

    /// When Typing insights last edited or removed a learned fix on disk, so another process
    /// reloads corrections from disk without overwriting the change.
    var editedAt: TimeInterval {
        get { defaults?.double(forKey: Key.editedAt) ?? 0 }
        nonmutating set { defaults?.set(newValue, forKey: Key.editedAt) }
    }
}

nonisolated struct TypingJournalKeyStats: Codable, Equatable, Sendable {
    var count = 0
    /// Sums of the tap's offset from the keycap centre, in keycap widths and heights.
    var dx = 0.0
    var dy = 0.0

    var meanOffset: CGVector { count == 0 ? .zero : CGVector(dx: dx / Double(count), dy: dy / Double(count)) }
}

nonisolated struct TypingJournalCorrection: Codable, Equatable, Sendable {
    enum Kind: String, Codable, Sendable {
        /// You erased a word and typed another.
        case retyped
        /// Autocorrect replaced it on space.
        case autocorrected
        /// You undid autocorrect with one backspace.
        case undone
        /// You tapped a suggestion.
        case picked
        /// You tapped what you typed instead of the autocorrection space would apply.
        case keptTyped
    }

    var kind: Kind
    var typed: String
    var final: String
    var at: TimeInterval
    /// The keyboard language it was typed in (`KeyboardLanguage.rawValue`); nil for a
    /// journal written before corrections carried one. It marks the language either way
    /// (`Learn each language separately`).
    var language: String? = nil
}

nonisolated struct TypingJournalSnapshot: Codable, Equatable, Sendable {
    static let correctionLimit = 2000
    static let dictationFixLimit = 1000
    static let dictationOutcomeLimit = 500

    var keys: [String: TypingJournalKeyStats] = [:]
    var corrections: [TypingJournalCorrection] = []
    /// Word-level (heard → meant) pairs from dictations, with counts.
    var dictationFixes: [TypingJournalDictationFix] = []
    /// What happened to each dictation (kept, edited, …), without its text.
    var dictationOutcomes: [TypingJournalDictationOutcome] = []

    var tapCount: Int { keys.values.reduce(0) { $0 + $1.count } }

    var isEmpty: Bool {
        tapCount == 0 && corrections.isEmpty && dictationFixes.isEmpty && dictationOutcomes.isEmpty
    }
}

extension TypingJournalSnapshot {
    private enum CodingKeys: String, CodingKey {
        case keys, corrections, dictationFixes, dictationOutcomes
    }

    /// Journals written before dictation learning have only keys and corrections.
    nonisolated init(from decoder: Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        keys = try container.decodeIfPresent([String: TypingJournalKeyStats].self, forKey: .keys) ?? [:]
        corrections = try container.decodeIfPresent([TypingJournalCorrection].self, forKey: .corrections) ?? []
        dictationFixes = try container.decodeIfPresent([TypingJournalDictationFix].self, forKey: .dictationFixes) ?? []
        dictationOutcomes = try container.decodeIfPresent([TypingJournalDictationOutcome].self, forKey: .dictationOutcomes) ?? []
    }
}

nonisolated private final class TypingJournalLifecycleObservers {
    var tokens: [NSObjectProtocol] = []

    deinit {
        for token in tokens {
            NotificationCenter.default.removeObserver(token)
        }
    }
}

@MainActor
final class TypingJournal {
    static let fileName = "typing-journal.json"
    static let defaultSaveInterval: TimeInterval = 2
    private static let writeQueue = DispatchQueue(label: "anomaly.hex.typing-journal.writer", qos: .utility)
    private static var shared: TypingJournal?

    /// The one journal this process writes while Learn how I type is on, shared by the
    /// keys and dictation so they never overwrite each other; nil while it is off.
    static func sharedIfEnabled(settings: TypingJournalSettings = TypingJournalSettings()) -> TypingJournal? {
        guard settings.isEnabled else {
            shared?.flush()
            shared = nil
            return nil
        }
        if let shared { return shared }
        let journal = TypingJournal(settings: settings)
        shared = journal
        return journal
    }

    private let url: URL?
    private let settings: TypingJournalSettings
    private let saveInterval: TimeInterval
    private let lifecycle = TypingJournalLifecycleObservers()
    private var snapshot: TypingJournalSnapshot
    /// Taps not yet written, added to whatever is on disk when saving.
    private var pendingKeys: [String: TypingJournalKeyStats] = [:]
    private var unsavedTaps = 0
    private var needsSave = false
    private var pendingSaveWork: DispatchWorkItem?
    private var inFlightWrites = 0
    private var writeSequence = 0
    nonisolated(unsafe) private var completedWrites = 0
    private var erasedWord: String?
    private var loadedAt: TimeInterval
    private var syncedEditedAt: TimeInterval
    private var fileDate: Date?
    private var lastDiskCheckAt: TimeInterval = 0
    private var learning: (revision: Int, disabled: Set<String>, value: TypingLearning)?
    /// `typingLearning(for:)`, one language at a time, for Learn each language separately.
    private var languageLearning: [String: (revision: Int, disabled: Set<String>, value: TypingLearning)] = [:]
    /// Bumped whenever corrections or dictation fixes change.
    private(set) var revision = 0
    /// Bumped whenever per-key tap offsets (`snapshot.keys` or `pendingKeys`) change.
    private(set) var keysRevision = 0
    private static let diskStatMinInterval: TimeInterval = 1.0

    /// Completed disk writes performed by this journal instance (for tests).
    var writeCount: Int { Self.writeQueue.sync { completedWrites } }

    init(
        directory: URL? = FileManager.default.containerURL(
            forSecurityApplicationGroupIdentifier: KeyboardBridge.appGroup
        ),
        settings: TypingJournalSettings = TypingJournalSettings(),
        saveInterval: TimeInterval = TypingJournal.defaultSaveInterval
    ) {
        url = directory?.appendingPathComponent(Self.fileName)
        self.settings = settings
        self.saveInterval = max(0, saveInterval)
        snapshot = Self.load(from: url)
        loadedAt = max(Date().timeIntervalSince1970, settings.erasedAt)
        syncedEditedAt = settings.editedAt
        fileDate = url.flatMap(Self.modificationDate)
        lastDiskCheckAt = CACurrentMediaTime()
        let notifications: [Notification.Name] = [
            UIApplication.willResignActiveNotification,
            UIApplication.didEnterBackgroundNotification,
            .NSExtensionHostWillResignActive,
            .NSExtensionHostDidEnterBackground,
        ]
        lifecycle.tokens = notifications.map { name in
            NotificationCenter.default.addObserver(forName: name, object: nil, queue: .main) { [weak self] _ in
                MainActor.assumeIsolated {
                    self?.flush()
                }
            }
        }
    }

    static func load(from url: URL?) -> TypingJournalSnapshot {
        guard let url, let data = try? Data(contentsOf: url),
              let snapshot = try? JSONDecoder().decode(TypingJournalSnapshot.self, from: data)
        else { return TypingJournalSnapshot() }
        return snapshot
    }

    /// Erases everything Learn how I type gathered: the file, the switched-off fixes, the words
    /// autocorrect learned to keep, and (through `erasedAt`) whatever another process still
    /// holds in memory.
    static func delete(
        in directory: URL? = FileManager.default.containerURL(
            forSecurityApplicationGroupIdentifier: KeyboardBridge.appGroup
        ),
        settings: TypingJournalSettings = TypingJournalSettings()
    ) {
        let now = Date().timeIntervalSince1970
        settings.erasedAt = max(now.nextUp, settings.erasedAt.nextUp, settings.editedAt.nextUp)
        settings.editedAt = 0
        settings.disabledDictationFixes = []
        settings.eraseLearnedWords()
        shared?.refreshFromDisk(force: true)
        if let url = directory?.appendingPathComponent(fileName) {
            writeQueue.sync {
                try? FileManager.default.removeItem(at: url)
            }
        }
    }

    /// Removes every teaching correction matching `(typed, final)` from the journal on disk and
    /// bumps `editedAt` so any open journal reloads without writing the removed pair back.
    static func removeTypingFix(
        typed: String,
        final: String,
        in directory: URL? = FileManager.default.containerURL(
            forSecurityApplicationGroupIdentifier: KeyboardBridge.appGroup
        ),
        settings: TypingJournalSettings = TypingJournalSettings()
    ) {
        guard !typed.isEmpty, !final.isEmpty, let url = directory?.appendingPathComponent(fileName) else { return }
        if let shared, shared.url == url {
            shared.flush()
        }
        let changed = writeQueue.sync { () -> Bool in
            var snapshot = load(from: url)
            let before = snapshot.corrections.count
            snapshot.corrections.removeAll {
                $0.isTypingFix && $0.typed == typed && $0.final == final
            }
            guard snapshot.corrections.count != before else { return false }
            return writeSnapshot(snapshot, to: url) != nil
        }
        guard changed else { return }
        bumpEditedAt(settings: settings)
        if let shared, shared.url == url {
            shared.refreshFromDisk(force: true)
        }
    }

    /// Replaces every teaching correction matching `(fromTyped, fromFinal)` with the trimmed
    /// `(toTyped, toFinal)` pair, keeping it a teaching fix and bumping `editedAt` for open journals.
    static func updateTypingFix(
        fromTyped: String,
        fromFinal: String,
        toTyped: String,
        toFinal: String,
        in directory: URL? = FileManager.default.containerURL(
            forSecurityApplicationGroupIdentifier: KeyboardBridge.appGroup
        ),
        settings: TypingJournalSettings = TypingJournalSettings()
    ) {
        let nextTyped = toTyped.trimmingCharacters(in: .whitespacesAndNewlines)
        let nextFinal = toFinal.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !fromTyped.isEmpty, !fromFinal.isEmpty,
              !nextTyped.isEmpty, !nextFinal.isEmpty,
              nextTyped != nextFinal,
              nextTyped != fromTyped || nextFinal != fromFinal,
              let url = directory?.appendingPathComponent(fileName)
        else { return }
        if let shared, shared.url == url {
            shared.flush()
        }
        let changed = writeQueue.sync { () -> Bool in
            var snapshot = load(from: url)
            var updated = false
            for index in snapshot.corrections.indices where snapshot.corrections[index].isTypingFix
                && snapshot.corrections[index].typed == fromTyped
                && snapshot.corrections[index].final == fromFinal {
                snapshot.corrections[index].typed = nextTyped
                snapshot.corrections[index].final = nextFinal
                if snapshot.corrections[index].kind == .autocorrected || !snapshot.corrections[index].teaches {
                    snapshot.corrections[index].kind = .picked
                }
                updated = true
            }
            guard updated else { return false }
            return writeSnapshot(snapshot, to: url) != nil
        }
        guard changed else { return }
        bumpEditedAt(settings: settings)
        if let shared, shared.url == url {
            shared.refreshFromDisk(force: true)
        }
    }

    private static func bumpEditedAt(settings: TypingJournalSettings) {
        let now = Date().timeIntervalSince1970
        settings.editedAt = max(now.nextUp, settings.editedAt.nextUp, settings.erasedAt.nextUp)
    }

    /// The learned dictation fixes on disk, for the app's dictation; empty while off.
    static func storedDictationCorrections(
        settings: TypingJournalSettings = TypingJournalSettings(),
        directory: URL? = FileManager.default.containerURL(
            forSecurityApplicationGroupIdentifier: KeyboardBridge.appGroup
        ),
        language: String? = nil
    ) -> [DictationCorrection] {
        guard settings.isEnabled else { return [] }
        return load(from: directory?.appendingPathComponent(fileName)).dictationCorrections(
            disabled: settings.disabledDictationFixes,
            language: settings.learnsPerLanguage ? LanguageLearning.dictationCode(language) : nil
        )
    }

    /// Fields a journal may learn from: plain text or web search that allows autocorrect,
    /// never addresses, codes, or anything credential-shaped.
    static func allows(field: KeyboardFieldKind, target: KeyboardTextTarget) -> Bool {
        guard field.takesWords, target.autocorrectionType != .no else { return false }
        let blocked: Set<UITextContentType> = [
            .password, .newPassword, .oneTimeCode, .username, .emailAddress, .URL,
            .creditCardNumber, .telephoneNumber,
        ]
        if let type = target.textContentType, blocked.contains(type) { return false }
        return true
    }

    var current: TypingJournalSnapshot {
        syncExternalChanges()
        var merged = snapshot
        Self.add(pendingKeys, to: &merged)
        return merged
    }

    /// Per-key tap stats without cloning the ~3,500 correction/dictation arrays on `snapshot`.
    var currentKeys: [String: TypingJournalKeyStats] {
        syncExternalChanges()
        guard !pendingKeys.isEmpty else { return snapshot.keys }
        var merged = snapshot.keys
        for (key, stats) in pendingKeys {
            var entry = merged[key] ?? TypingJournalKeyStats()
            entry.count += stats.count
            entry.dx += stats.dx
            entry.dy += stats.dy
            merged[key] = entry
        }
        return merged
    }

    /// Picks up external writes on keyboard appearance without per-keystroke `stat()` churn.
    func refreshNow() {
        refreshFromDisk(force: true)
    }

    /// Typo fixes, rejected autocorrections, and single-word dictation spellings for the keys,
    /// derived once per change.
    var typingLearning: TypingLearning {
        refreshFromDisk(force: false)
        let disabled = settings.disabledDictationFixes
        if let learning, learning.revision == revision, learning.disabled == disabled { return learning.value }
        var value = TypingLearning.derive(from: snapshot.corrections)
        value.dictationWords = TypingLearning.singleWords(from: snapshot.dictationCorrections(disabled: disabled))
        learning = (revision, disabled, value)
        return value
    }

    /// Typo fixes and rejected autocorrections for `language`'s keys: with Learn each
    /// language separately on, only the corrections typed in that language and the ones never
    /// tagged; off, all of them.
    func typingLearning(for language: KeyboardLanguage?) -> TypingLearning {
        guard settings.learnsPerLanguage, let language else { return typingLearning }
        refreshFromDisk(force: false)
        let code = language.rawValue
        let disabled = settings.disabledDictationFixes
        if let cached = languageLearning[code], cached.revision == revision, cached.disabled == disabled {
            return cached.value
        }
        var value = TypingLearning.derive(from: snapshot.corrections, language: code)
        value.dictationWords = TypingLearning.singleWords(
            from: snapshot.dictationCorrections(disabled: disabled, language: LanguageLearning.dictationCode(code))
        )
        languageLearning[code] = (revision, disabled, value)
        return value
    }

    /// The learned dictation fixes, minus the ones switched off in Typing insights.
    func dictationCorrections(language: String? = nil) -> [DictationCorrection] {
        refreshFromDisk(force: true)
        return snapshot.dictationCorrections(
            disabled: settings.disabledDictationFixes,
            language: settings.learnsPerLanguage ? LanguageLearning.dictationCode(language) : nil
        )
    }

    func recordTap(on key: KeyboardKey, at point: CGPoint) {
        guard let character = key.character?.lowercased(), character.count == 1,
              key.frame.width > 0, key.frame.height > 0 else { return }
        syncExternalChanges()
        var stats = pendingKeys[character] ?? TypingJournalKeyStats()
        stats.count += 1
        stats.dx += Double((point.x - key.frame.midX) / key.frame.width)
        stats.dy += Double((point.y - key.frame.midY) / key.frame.height)
        pendingKeys[character] = stats
        keysRevision &+= 1
        unsavedTaps += 1
        if unsavedTaps >= 40 { scheduleSave() }
    }

    /// Called before a backspace removes part of the word being typed.
    func willErase(word: String?) {
        guard erasedWord == nil, let word, !word.isEmpty else { return }
        erasedWord = word
    }

    /// Called when a word is finished; a retyped word the erased one was a slip of is a fix
    /// (`TypingLearning.isSlip`), never a change of mind.
    func didFinish(word: String?, language: String? = nil) {
        defer { erasedWord = nil }
        guard let erased = erasedWord, let word, !word.isEmpty,
              erased.lowercased() != word.lowercased(),
              TypingLearning.isSlip(typed: erased, final: word, language: language)
        else { return }
        record(.retyped, typed: erased, final: word, language: language)
    }

    func record(_ kind: TypingJournalCorrection.Kind, typed: String, final: String, language: String? = nil) {
        guard !typed.isEmpty, !final.isEmpty, typed != final else { return }
        if kind != .retyped { erasedWord = nil }
        refreshFromDisk(force: true)
        snapshot.corrections.append(
            TypingJournalCorrection(
                kind: kind, typed: typed, final: final, at: Date().timeIntervalSince1970, language: language
            )
        )
        if snapshot.corrections.count > TypingJournalSnapshot.correctionLimit {
            snapshot.corrections.removeFirst(snapshot.corrections.count - TypingJournalSnapshot.correctionLimit)
        }
        revision += 1
        scheduleSave()
    }

    /// Adds what happened to one dictation: its outcome, and its word pairs with counts,
    /// kept under the language it was dictated in (`LanguageLearning.dictationCode`).
    func recordDictation(_ result: DictationEditResult, language: String? = nil) {
        refreshFromDisk(force: true)
        let now = Date().timeIntervalSince1970
        snapshot.dictationOutcomes.append(TypingJournalDictationOutcome(
            outcome: result.outcome,
            words: result.wordCount,
            changedWords: result.changedWordCount,
            at: now
        ))
        if snapshot.dictationOutcomes.count > TypingJournalSnapshot.dictationOutcomeLimit {
            snapshot.dictationOutcomes.removeFirst(
                snapshot.dictationOutcomes.count - TypingJournalSnapshot.dictationOutcomeLimit
            )
        }
        snapshot.dictationFixes = TypingJournalDictationFix.merging(
            result, into: snapshot.dictationFixes, at: now, language: LanguageLearning.dictationCode(language)
        )
        revision += 1
        scheduleSave()
    }

    /// Coalesces rapid word corrections and tap batches into at most one background write per
    /// `saveInterval`, keeping JSON encoding and `.atomic` disk sync off the main thread.
    private func scheduleSave() {
        if !needsSave, inFlightWrites == 0 {
            refreshFromDisk(force: true)
        }
        needsSave = true
        guard pendingSaveWork == nil else { return }
        let work = DispatchWorkItem { [weak self] in
            MainActor.assumeIsolated {
                self?.enqueueSave()
            }
        }
        pendingSaveWork = work
        DispatchQueue.main.asyncAfter(deadline: .now() + saveInterval, execute: work)
    }

    private func enqueueSave() {
        pendingSaveWork = nil
        syncExternalChanges()
        guard needsSave || !pendingKeys.isEmpty else { return }
        if inFlightWrites > 0 {
            scheduleSave()
            return
        }
        Self.add(pendingKeys, to: &snapshot)
        pendingKeys = [:]
        unsavedTaps = 0
        needsSave = false
        guard let url else { return }
        let snapshotToWrite = snapshot
        let generation = loadedAt
        let editedGeneration = syncedEditedAt
        writeSequence += 1
        let sequence = writeSequence
        inFlightWrites += 1
        Self.writeQueue.async { [weak self] in
            let writtenDate = Self.writeSnapshot(snapshotToWrite, to: url)
            if writtenDate != nil { self?.completedWrites += 1 }
            DispatchQueue.main.async {
                MainActor.assumeIsolated {
                    guard let self else { return }
                    self.inFlightWrites -= 1
                    if self.writeSequence == sequence,
                       self.loadedAt == generation,
                       self.syncedEditedAt == editedGeneration,
                       !self.needsSave {
                        self.fileDate = writtenDate
                    }
                }
            }
        }
    }

    /// Synchronously flushes any unsaved taps, corrections, or dictation fixes on the serial
    /// writer queue so nothing is lost when the keyboard disappears or the host backgrounds.
    func flush() {
        pendingSaveWork?.cancel()
        pendingSaveWork = nil
        syncExternalChanges()
        guard needsSave || !pendingKeys.isEmpty else {
            if inFlightWrites > 0 {
                writeSequence += 1
                Self.writeQueue.sync {}
                fileDate = url.flatMap(Self.modificationDate)
            }
            return
        }
        if !needsSave, inFlightWrites == 0 {
            refreshFromDisk(force: true)
        }
        Self.add(pendingKeys, to: &snapshot)
        pendingKeys = [:]
        unsavedTaps = 0
        needsSave = false
        guard let url else { return }
        let snapshotToWrite = snapshot
        writeSequence += 1
        let writtenDate = Self.writeQueue.sync { () -> Date? in
            let date = Self.writeSnapshot(snapshotToWrite, to: url)
            if date != nil { self.completedWrites += 1 }
            return date
        }
        fileDate = writtenDate
    }

    func save() {
        flush()
    }

    nonisolated private static func writeSnapshot(_ snapshot: TypingJournalSnapshot, to url: URL) -> Date? {
        autoreleasepool {
            guard let data = try? JSONEncoder().encode(snapshot),
                  (try? data.write(to: url, options: .atomic)) != nil
            else { return nil }
            return modificationDate(url)
        }
    }

    /// Picks up what another process (the keyboard, or the app's keyboard preview) wrote,
    /// and forgets everything when Delete what Hex learned ran since this journal loaded.
    private func refreshFromDisk(force: Bool = false) {
        syncExternalChanges()
        guard !needsSave, inFlightWrites == 0, let url else { return }
        let now = CACurrentMediaTime()
        if !force, now - lastDiskCheckAt < Self.diskStatMinInterval {
            return
        }
        lastDiskCheckAt = now
        let date = Self.modificationDate(url)
        guard date != fileDate else { return }
        snapshot = Self.load(from: url)
        fileDate = date
        revision += 1
        keysRevision &+= 1
    }

    private func syncExternalChanges() {
        dropPendingIfErased()
        let editedAt = settings.editedAt
        guard editedAt > syncedEditedAt else { return }
        if inFlightWrites > 0 {
            writeSequence += 1
            Self.writeQueue.sync {}
        }
        syncedEditedAt = editedAt
        snapshot = Self.load(from: url)
        fileDate = url.flatMap(Self.modificationDate)
        lastDiskCheckAt = CACurrentMediaTime()
        if pendingKeys.isEmpty {
            pendingSaveWork?.cancel()
            pendingSaveWork = nil
            needsSave = false
        }
        revision += 1
        keysRevision &+= 1
    }

    private func dropPendingIfErased() {
        let erasedAt = settings.erasedAt
        guard erasedAt > loadedAt else { return }
        pendingSaveWork?.cancel()
        pendingSaveWork = nil
        needsSave = false
        snapshot = TypingJournalSnapshot()
        pendingKeys = [:]
        unsavedTaps = 0
        erasedWord = nil
        loadedAt = erasedAt
        syncedEditedAt = settings.editedAt
        fileDate = nil
        revision += 1
        keysRevision &+= 1
    }

    private static func add(_ pending: [String: TypingJournalKeyStats], to snapshot: inout TypingJournalSnapshot) {
        for (key, stats) in pending {
            var merged = snapshot.keys[key] ?? TypingJournalKeyStats()
            merged.count += stats.count
            merged.dx += stats.dx
            merged.dy += stats.dy
            snapshot.keys[key] = merged
        }
    }

    nonisolated private static func modificationDate(_ url: URL) -> Date? {
        (try? FileManager.default.attributesOfItem(atPath: url.path))?[.modificationDate] as? Date
    }
}
