import Foundation
import XCTest
@testable import HEX

final class HexInboxTests: XCTestCase {
    private var scratch: URL!
    private var privateFolder: URL!

    override func setUpWithError() throws {
        try super.setUpWithError()
        scratch = FileManager.default.temporaryDirectory
            .appendingPathComponent("HexInboxTests-\(UUID().uuidString)", isDirectory: true)
        privateFolder = scratch.appendingPathComponent("HexInbox", isDirectory: true)
        try FileManager.default.createDirectory(at: scratch, withIntermediateDirectories: true)
    }

    override func tearDownWithError() throws {
        if let scratch {
            try? FileManager.default.removeItem(at: scratch)
        }
        try super.tearDownWithError()
    }

    private func validWordsData() -> Data {
        HexWordsWriter.phone(
            vocabulary: ["Taildrive", "Rune"],
            replacements: [WordReplacement(heard: "tail drive", write: "Taildrive")],
            appVersion: "1.0.5"
        ).data
    }

    private func files(in directory: URL) -> [URL] {
        (try? FileManager.default.contentsOfDirectory(at: directory, includingPropertiesForKeys: nil)) ?? []
    }

    // MARK: Coordinated File Provider read & temp copy

    /// Reproduces #3477: `.fileImporter` hands a security-scoped remote File Provider URL that
    /// cannot be opened directly until `NSFileCoordinator` materializes it (potentially at a
    /// distinct `coordinatedURL`), copies it into `HexInbox`'s private folder, and parses it.
    func testCoordinatedReadMaterializesRemoteProviderURLIntoPrivateCopy() async throws {
        let unmaterializedURL = scratch
            .appendingPathComponent("TaildriveProvider", isDirectory: true)
            .appendingPathComponent("custom.hexwords")
        // Without coordination, direct reads fail with nil ("Hex couldn't open that file.").
        XCTAssertNil(HexWordsReader.read(contentsOf: unmaterializedURL))

        let materializedDir = scratch.appendingPathComponent("Materialized", isDirectory: true)
        try FileManager.default.createDirectory(at: materializedDir, withIntermediateDirectories: true)
        let materializedURL = materializedDir.appendingPathComponent("fetched-blob")
        let payload = validWordsData()

        let tracker = ScopeTracker()
        let hooks = HexInbox.AccessHooks(
            startAccessing: { url in tracker.start(url, returns: true) },
            stopAccessing: { url in tracker.stop(url) },
            coordinate: { requestedURL, _, accessor in
                XCTAssertEqual(requestedURL, unmaterializedURL)
                XCTAssertFalse(Thread.isMainThread, "File coordination must run off the main thread")
                XCTAssertEqual(tracker.activeCount, 1, "Security scope must be held during coordination")
                try? payload.write(to: materializedURL, options: .atomic)
                accessor(materializedURL)
                XCTAssertEqual(tracker.activeCount, 1, "Security scope must remain held across the accessor copy")
            }
        )

        let rawStaged = await HexInbox.stageCoordinated(unmaterializedURL, privateFolder: privateFolder, hooks: hooks)
        let staged = try XCTUnwrap(rawStaged)
        XCTAssertEqual(tracker.snapshot, .init(starts: 1, stops: 1, active: 0, urlsMatch: true, ranOnMainThread: false))

        guard case .read(let parsed) = staged.result else {
            return XCTFail("Expected .read, got \(String(describing: staged.result))")
        }
        XCTAssertEqual(parsed.vocabulary.map(\.term), ["Taildrive", "Rune"])
        XCTAssertEqual(parsed.replacements, [HexWordsReplacement(heard: "tail drive", write: "Taildrive")])

        let copy = try XCTUnwrap(staged.temporaryCopy)
        XCTAssertEqual(copy.deletingLastPathComponent().standardizedFileURL, privateFolder.standardizedFileURL)
        XCTAssertNotEqual(copy.lastPathComponent, unmaterializedURL.lastPathComponent)
        XCTAssertNotNil(UUID(uuidString: copy.lastPathComponent))
        XCTAssertTrue(FileManager.default.fileExists(atPath: copy.path))
        XCTAssertEqual(files(in: privateFolder).count, 1)

        staged.cleanup()
        XCTAssertFalse(FileManager.default.fileExists(atPath: copy.path))
        XCTAssertTrue(files(in: privateFolder).isEmpty)
        // Never deletes the user's source / materialized provider file.
        XCTAssertTrue(FileManager.default.fileExists(atPath: materializedURL.path))
    }

    @MainActor
    func testDefaultNSFileCoordinatorRunsOffMainThreadAndCleansUpCopy() async throws {
        let source = scratch.appendingPathComponent("local-picked.hexwords")
        try validWordsData().write(to: source, options: .atomic)

        let tracker = ScopeTracker()
        // Uses default `AccessHooks.defaultCoordinate` (real `NSFileCoordinator`).
        let hooks = HexInbox.AccessHooks(
            startAccessing: { tracker.start($0, returns: true) },
            stopAccessing: { tracker.stop($0) }
        )

        let rawStaged = await HexInbox.stageCoordinated(source, privateFolder: privateFolder, hooks: hooks)
        let staged = try XCTUnwrap(rawStaged)
        defer { staged.cleanup() }

        guard case .read(let file) = staged.result else {
            return XCTFail("Expected .read, got \(String(describing: staged.result))")
        }
        XCTAssertEqual(file.vocabulary.count, 2)
        XCTAssertEqual(tracker.snapshot, .init(starts: 1, stops: 1, active: 0, urlsMatch: true, ranOnMainThread: false))

        let copy = try XCTUnwrap(staged.temporaryCopy)
        XCTAssertTrue(FileManager.default.fileExists(atPath: copy.path))
        staged.cleanup()
        XCTAssertTrue(files(in: privateFolder).isEmpty)
        XCTAssertTrue(FileManager.default.fileExists(atPath: source.path))
    }

    // MARK: Security-scoped balance across error, refusal, and non-scoped URLs

    func testSecurityScopedAccessBalancedOnErrorRefusalMissingAndUnscoped() async throws {
        let validURL = scratch.appendingPathComponent("valid.hexwords")
        try validWordsData().write(to: validURL)

        let invalidURL = scratch.appendingPathComponent("invalid.hexwords")
        try Data("{\"format\":\"other\",\"version\":1}".utf8).write(to: invalidURL)

        let oversizedURL = scratch.appendingPathComponent("huge.hexwords")
        FileManager.default.createFile(atPath: oversizedURL.path, contents: nil)
        let handle = try FileHandle(forWritingTo: oversizedURL)
        try handle.truncate(atOffset: UInt64(HexWordsReader.maxBytes + 1))
        try handle.close()

        let missingURL = scratch.appendingPathComponent("does-not-exist.hexwords")

        // 1. Coordination error (remote provider offline / failed to materialize).
        do {
            let tracker = ScopeTracker()
            let hooks = HexInbox.AccessHooks(
                startAccessing: { tracker.start($0, returns: true) },
                stopAccessing: { tracker.stop($0) },
                coordinate: { _, _, _ in
                    throw NSError(domain: NSCocoaErrorDomain, code: NSFileReadUnknownError)
                }
            )
            let rawStaged = await HexInbox.stageCoordinated(validURL, privateFolder: privateFolder, hooks: hooks)
            let staged = try XCTUnwrap(rawStaged)
            XCTAssertNil(staged.result)
            XCTAssertNil(staged.temporaryCopy)
            XCTAssertTrue(files(in: privateFolder).isEmpty)
            XCTAssertEqual(tracker.snapshot, .init(starts: 1, stops: 1, active: 0, urlsMatch: true, ranOnMainThread: false))
        }

        // 2. Oversized refusal.
        do {
            let tracker = ScopeTracker()
            let hooks = HexInbox.AccessHooks(
                startAccessing: { tracker.start($0, returns: true) },
                stopAccessing: { tracker.stop($0) }
            )
            let rawStaged = await HexInbox.stageCoordinated(oversizedURL, privateFolder: privateFolder, hooks: hooks)
            let staged = try XCTUnwrap(rawStaged)
            XCTAssertEqual(staged.result, .refused(.tooLarge))
            XCTAssertNil(staged.temporaryCopy)
            XCTAssertTrue(files(in: privateFolder).isEmpty)
            XCTAssertEqual(tracker.snapshot, .init(starts: 1, stops: 1, active: 0, urlsMatch: true, ranOnMainThread: false))
        }

        // 3. Invalid format refusal.
        do {
            let tracker = ScopeTracker()
            let hooks = HexInbox.AccessHooks(
                startAccessing: { tracker.start($0, returns: true) },
                stopAccessing: { tracker.stop($0) }
            )
            let rawStaged = await HexInbox.stageCoordinated(invalidURL, privateFolder: privateFolder, hooks: hooks)
            let staged = try XCTUnwrap(rawStaged)
            XCTAssertEqual(staged.result, .refused(.notHexWords))
            XCTAssertEqual(tracker.snapshot, .init(starts: 1, stops: 1, active: 0, urlsMatch: true, ranOnMainThread: false))
            staged.cleanup()
            XCTAssertTrue(files(in: privateFolder).isEmpty)
        }

        // 4. Missing file -> nil, no temp files, balanced scope.
        do {
            let tracker = ScopeTracker()
            let hooks = HexInbox.AccessHooks(
                startAccessing: { tracker.start($0, returns: true) },
                stopAccessing: { tracker.stop($0) }
            )
            let rawStaged = await HexInbox.stageCoordinated(missingURL, privateFolder: privateFolder, hooks: hooks)
            let staged = try XCTUnwrap(rawStaged)
            XCTAssertNil(staged.result)
            XCTAssertNil(staged.temporaryCopy)
            XCTAssertTrue(files(in: privateFolder).isEmpty)
            XCTAssertEqual(tracker.snapshot, .init(starts: 1, stops: 1, active: 0, urlsMatch: true, ranOnMainThread: false))
        }

        // 5. Non-security-scoped URL (`startAccessing` returns false): never calls `stopAccessing`.
        do {
            let tracker = ScopeTracker()
            let hooks = HexInbox.AccessHooks(
                startAccessing: { tracker.start($0, returns: false) },
                stopAccessing: { tracker.stop($0) }
            )
            let rawStaged = await HexInbox.stageCoordinated(validURL, privateFolder: privateFolder, hooks: hooks)
            let staged = try XCTUnwrap(rawStaged)
            defer { staged.cleanup() }
            if case .read = staged.result {} else { XCTFail("Expected .read") }
            XCTAssertEqual(tracker.snapshot, .init(starts: 1, stops: 0, active: 0, urlsMatch: true, ranOnMainThread: false))
        }
    }

    // MARK: Oversized vs format refusal vs unreadable nil

    func testOversizedInvalidFormatAndUnreadableDistinction() async throws {
        let notJSON = scratch.appendingPathComponent("corrupt.hexwords")
        try Data("not json at all".utf8).write(to: notJSON)

        let empty = scratch.appendingPathComponent("empty.hexwords")
        try Data().write(to: empty)

        let directory = scratch.appendingPathComponent("folder.hexwords", isDirectory: true)
        try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)

        let rawNotJSON = await HexInbox.stageCoordinated(notJSON, privateFolder: privateFolder)
        let notJSONStaged = try XCTUnwrap(rawNotJSON)
        XCTAssertEqual(notJSONStaged.result, .refused(.notJSON))
        notJSONStaged.cleanup()

        let rawEmpty = await HexInbox.stageCoordinated(empty, privateFolder: privateFolder)
        let emptyStaged = try XCTUnwrap(rawEmpty)
        XCTAssertEqual(emptyStaged.result, .refused(.empty))
        emptyStaged.cleanup()

        let rawDir = await HexInbox.stageCoordinated(directory, privateFolder: privateFolder)
        let dirStaged = try XCTUnwrap(rawDir)
        XCTAssertNil(dirStaged.result)
        XCTAssertNil(dirStaged.temporaryCopy)

        XCTAssertTrue(files(in: privateFolder).isEmpty)
    }

    // MARK: Cancellation safety

    func testCancellingDuringCoordinationBalancesScopeAndLeavesNoTempFiles() async {
        let url = scratch.appendingPathComponent("slow-remote.hexwords")
        let enteredCoordination = DispatchSemaphore(value: 0)
        let unblockCoordination = DispatchSemaphore(value: 0)
        let tracker = ScopeTracker()

        let hooks = HexInbox.AccessHooks(
            startAccessing: { tracker.start($0, returns: true) },
            stopAccessing: { tracker.stop($0) },
            coordinate: { _, registerCancel, _ in
                registerCancel { unblockCoordination.signal() }
                enteredCoordination.signal()
                _ = unblockCoordination.wait(timeout: .now() + 5)
                throw NSError(domain: NSCocoaErrorDomain, code: NSUserCancelledError)
            }
        )

        let folder = privateFolder!
        let task = Task {
            await HexInbox.stageCoordinated(url, privateFolder: folder, hooks: hooks)
        }
        XCTAssertEqual(enteredCoordination.wait(timeout: .now() + 5), .success)
        task.cancel()

        let staged = await task.value
        XCTAssertNil(staged)
        XCTAssertEqual(tracker.snapshot, .init(starts: 1, stops: 1, active: 0, urlsMatch: true, ranOnMainThread: false))
        XCTAssertTrue(files(in: privateFolder).isEmpty)
    }

    func testCancellingAfterTempCopyCreatedDeletesDanglingTempFile() async throws {
        let source = scratch.appendingPathComponent("race.hexwords")
        try validWordsData().write(to: source)

        let copiedToTemp = DispatchSemaphore(value: 0)
        let finishCoordination = DispatchSemaphore(value: 0)
        let tracker = ScopeTracker()
        let folder = privateFolder!

        let hooks = HexInbox.AccessHooks(
            startAccessing: { tracker.start($0, returns: true) },
            stopAccessing: { tracker.stop($0) },
            coordinate: { requestedURL, registerCancel, accessor in
                registerCancel { finishCoordination.signal() }
                accessor(requestedURL)
                copiedToTemp.signal()
                _ = finishCoordination.wait(timeout: .now() + 5)
            }
        )

        let task = Task {
            await HexInbox.stageCoordinated(source, privateFolder: folder, hooks: hooks)
        }
        XCTAssertEqual(copiedToTemp.wait(timeout: .now() + 5), .success)
        XCTAssertEqual(files(in: folder).count, 1, "Accessor should have created private copy")
        task.cancel()

        let staged = await task.value
        XCTAssertNil(staged)
        XCTAssertEqual(tracker.snapshot, .init(starts: 1, stops: 1, active: 0, urlsMatch: true, ranOnMainThread: false))
        XCTAssertTrue(files(in: folder).isEmpty, "Cancellation must delete the staged temp copy")
    }

    // MARK: Inbox classification & sweep

    @MainActor
    func testInboxClassificationNonFileURLAndSweep() throws {
        let fakeInbox = scratch.appendingPathComponent("Documents/Inbox", isDirectory: true)
        try FileManager.default.createDirectory(at: fakeInbox, withIntermediateDirectories: true)

        let inboxFile = fakeInbox.appendingPathComponent("airdrop.hexwords")
        let remoteFile = scratch.appendingPathComponent("Taildrive/words.hexwords")
        XCTAssertTrue(HexInbox.isInInbox(inboxFile, inboxFolders: [fakeInbox]))
        XCTAssertFalse(HexInbox.isInInbox(remoteFile, inboxFolders: [fakeInbox]))
        XCTAssertFalse(HexInbox.open(URL(string: "hex-dictation://start")!))

        try FileManager.default.createDirectory(at: privateFolder, withIntermediateDirectories: true)
        let leftoverPrivate = privateFolder.appendingPathComponent(UUID().uuidString)
        try Data("temp".utf8).write(to: leftoverPrivate)

        let freshInbox = fakeInbox.appendingPathComponent("fresh.hexwords")
        let staleInbox = fakeInbox.appendingPathComponent("stale.hexwords")
        try validWordsData().write(to: freshInbox)
        try validWordsData().write(to: staleInbox)
        let twoHoursAgo = Date(timeIntervalSinceNow: -7200)
        try FileManager.default.setAttributes([.modificationDate: twoHoursAgo], ofItemAtPath: staleInbox.path)

        HexInbox.sweep(now: Date(), privateFolder: privateFolder, inboxFolders: [fakeInbox])
        XCTAssertFalse(FileManager.default.fileExists(atPath: privateFolder.path))
        XCTAssertTrue(FileManager.default.fileExists(atPath: freshInbox.path))
        XCTAssertFalse(FileManager.default.fileExists(atPath: staleInbox.path))
    }
}

private nonisolated final class ScopeTracker: @unchecked Sendable {
    struct Snapshot: Equatable {
        let starts: Int
        let stops: Int
        let active: Int
        let urlsMatch: Bool
        let ranOnMainThread: Bool
    }

    private let lock = NSLock()
    private var starts = 0
    private var stops = 0
    private var active = 0
    private var startedURL: URL?
    private var urlsMatch = true
    private var sawMainThread = false

    var activeCount: Int {
        lock.withLock { active }
    }

    var snapshot: Snapshot {
        lock.withLock {
            Snapshot(
                starts: starts,
                stops: stops,
                active: active,
                urlsMatch: urlsMatch,
                ranOnMainThread: sawMainThread
            )
        }
    }

    func start(_ url: URL, returns result: Bool) -> Bool {
        lock.withLock {
            if Thread.isMainThread { sawMainThread = true }
            starts += 1
            startedURL = url
            if result { active += 1 }
            return result
        }
    }

    func stop(_ url: URL) {
        lock.withLock {
            if Thread.isMainThread { sawMainThread = true }
            stops += 1
            active -= 1
            if startedURL != url { urlsMatch = false }
        }
    }
}