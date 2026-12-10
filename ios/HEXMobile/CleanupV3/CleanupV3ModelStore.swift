import CoreML
import CryptoKit
import Foundation
import Network

/// Pinned schema-3 model artifact, atomic folder installer, and content-hashed `.mlmodelc` cache
/// (`src/dictation/cleanup/model.rs`, `src/dictation/cleanup/v2/mod.rs`, `v2/runtime.rs`).
///
/// Installed strictly in the host app's `Application Support/models/cleanup-v3/` so `HEXKeyboard.appex`
/// never bundles or memory-maps the ~28.5 MB Core ML package.
nonisolated enum CleanupV3ModelStore {
    struct Artifact: Equatable, Sendable {
        let tag: String
        let asset: String
        let bytes: Int64
        let sha256: String
        let root: String
        let name: String

        var downloadURL: URL {
            #if DEBUG
            if let override = ProcessInfo.processInfo.environment["HEX_CLEANUP_MODEL_URL"],
               let url = URL(string: override), !override.isEmpty {
                return url
            }
            #endif
            return URL(string: "https://github.com/anomalyco/hex/releases/download/\(tag)/\(asset)")!
        }

        func partialURL(in modelsDir: URL) -> URL {
            modelsDir.appendingPathComponent("\(asset).partial", isDirectory: false)
        }
    }

    static let taggerV3MacOS = Artifact(
        tag: "model-cleanup-tagger-3",
        asset: "HexCleanupTagger-3-macos.zip",
        bytes: 30_444_561,
        sha256: "7fe0c6d2d0330ad0ed7ceaf82c518cef4c04b12b28dfd12490a7dca9cdc1f603",
        root: "cleanup-v3",
        name: "HexCleanupTagger-3-macos"
    )

    static let archiveLimits = CleanupV3Archive.Limits(entries: 64, bytes: 64 << 20)
    static let packageName = "CleanupTaggerV3.mlpackage"
    static let precompiledName = "CleanupTaggerV3.mlmodelc"
    static let tokenizerName = "tokenizer.json"
    static let runtimeName = "runtime.json"
    static let pinName = ".pin"

    enum StoreError: Error, Equatable, LocalizedError {
        case notInstalled
        case badStatus(Int)
        case sizeMismatch(got: Int64, expected: Int64)
        case checksumMismatch
        case invalidBundle
        case compileFailed(String)

        var errorDescription: String? {
            switch self {
            case .notInstalled:
                "the cleanup model is not installed"
            case .badStatus(let status):
                "cleanup model download failed with HTTP \(status)"
            case .sizeMismatch(let got, let expected):
                "downloaded \(got) bytes for the cleanup model, expected \(expected)"
            case .checksumMismatch:
                "checksum mismatch for the cleanup model"
            case .invalidBundle:
                "the cleanup model bundle is invalid"
            case .compileFailed(let message):
                "could not compile the cleanup model: \(message)"
            }
        }
    }

    static var usesDefaultDirectory: Bool {
        #if DEBUG
        let env = ProcessInfo.processInfo.environment
        for key in ["HEX_CLEANUP_MODEL_DIR", "HEX_CLEANUP_V2_DIR"] {
            if let value = env[key], !value.isEmpty { return false }
        }
        #endif
        return true
    }

    static var modelsDirectory: URL {
        let support = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask)[0]
        return support.appendingPathComponent("models", isDirectory: true)
    }

    static var defaultDirectory: URL {
        #if DEBUG
        let env = ProcessInfo.processInfo.environment
        for key in ["HEX_CLEANUP_MODEL_DIR", "HEX_CLEANUP_V2_DIR"] {
            if let override = env[key], !override.isEmpty {
                return URL(fileURLWithPath: override, isDirectory: true)
            }
        }
        #endif
        return modelsDirectory.appendingPathComponent(taggerV3MacOS.root, isDirectory: true)
    }

    static func prepareModelsDirectory(_ directory: URL = modelsDirectory) throws {
        try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
        var folder = directory
        var values = URLResourceValues()
        values.isExcludedFromBackup = true
        try? folder.setResourceValues(values)
    }

    static func pinMatches(in folder: URL, artifact: Artifact = taggerV3MacOS) -> Bool {
        guard let pin = try? String(contentsOf: folder.appendingPathComponent(pinName), encoding: .utf8) else {
            return false
        }
        return pin == artifact.sha256
    }

    /// Validates an installed schema-3 folder (`v2/mod.rs::is_installed`).
    static func isInstalled(
        in folder: URL = defaultDirectory,
        requirePin: Bool = usesDefaultDirectory,
        artifact: Artifact = taggerV3MacOS
    ) -> Bool {
        let fm = FileManager.default
        guard isRegularFile(folder.appendingPathComponent(tokenizerName), fileManager: fm) else {
            return false
        }
        if requirePin && !pinMatches(in: folder, artifact: artifact) {
            return false
        }
        guard let runtimeData = try? Data(contentsOf: folder.appendingPathComponent(runtimeName)),
              (try? CleanupV3Config.parse(runtimeData)) != nil else {
            return false
        }
        return isDirectory(folder.appendingPathComponent(packageName), fileManager: fm)
            || isDirectory(folder.appendingPathComponent(precompiledName), fileManager: fm)
    }

    /// Recursive content hash across all filenames and file digests inside `CleanupTaggerV3.mlpackage`
    /// (`v2/runtime.rs::compiled_name`), ensuring weight-only updates invalidate stale `.mlmodelc` caches.
    static func compiledModelName(in folder: URL, package: String = packageName) throws -> String {
        let packageURL = folder.appendingPathComponent(package, isDirectory: true)
        var hasher = SHA256()
        try hashDirectoryContents(at: packageURL, into: &hasher)
        let digest = hasher.finalize().map { String(format: "%02x", $0) }.joined()
        let stem = package.hasSuffix(".mlpackage")
            ? String(package.dropLast(".mlpackage".count))
            : package
        return "\(stem).\(digest.prefix(16)).mlmodelc"
    }

    private static func hashDirectoryContents(at directory: URL, into hasher: inout SHA256) throws {
        let fm = FileManager.default
        let urls = try fm.contentsOfDirectory(at: directory, includingPropertiesForKeys: [.isDirectoryKey])
            .sorted { $0.lastPathComponent < $1.lastPathComponent }
        for entry in urls {
            hasher.update(data: Data(entry.lastPathComponent.utf8))
            if isDirectory(entry, fileManager: fm) {
                try hashDirectoryContents(at: entry, into: &hasher)
            } else {
                let fileDigest = try sha256(of: entry)
                hasher.update(data: Data(fileDigest.utf8))
            }
        }
    }

    static func resolveCompiledModelURL(
        in folder: URL,
        compile: (URL, URL) throws -> Void = compilePackage
    ) throws -> URL {
        let fm = FileManager.default
        guard isRegularFile(folder.appendingPathComponent(tokenizerName), fileManager: fm),
              isRegularFile(folder.appendingPathComponent(runtimeName), fileManager: fm) else {
            throw StoreError.notInstalled
        }
        let precompiled = folder.appendingPathComponent(precompiledName, isDirectory: true)
        if isDirectory(precompiled, fileManager: fm) {
            return precompiled
        }
        let package = folder.appendingPathComponent(packageName, isDirectory: true)
        guard isDirectory(package, fileManager: fm) else {
            throw StoreError.notInstalled
        }

        let name: String
        do {
            name = try compiledModelName(in: folder, package: packageName)
        } catch {
            throw StoreError.compileFailed(error.localizedDescription)
        }
        let target = folder.appendingPathComponent(name, isDirectory: true)
        if isDirectory(target, fileManager: fm) {
            return target
        }

        let staging = folder.appendingPathComponent(".CleanupTaggerV3.compiling", isDirectory: true)
        try? fm.removeItem(at: staging)
        do {
            try compile(package, staging)
            if isDirectory(target, fileManager: fm) {
                try? fm.removeItem(at: staging)
            } else {
                try fm.moveItem(at: staging, to: target)
            }
        } catch {
            try? fm.removeItem(at: staging)
            throw StoreError.compileFailed(error.localizedDescription)
        }

        if let entries = try? fm.contentsOfDirectory(at: folder, includingPropertiesForKeys: nil) {
            for entry in entries {
                let other = entry.lastPathComponent
                if other != name && other.hasPrefix("CleanupTaggerV3.") && other.hasSuffix(".mlmodelc") {
                    try? fm.removeItem(at: entry)
                }
            }
        }
        return target
    }

    /// Atomic folder installation with `.partial` resumption, SHA-256 + byte verification,
    /// safe zip unpacking, and `.pin` receipt (`src/dictation/cleanup/model.rs::install_folder`).
    static func installFolder(
        artifact: Artifact = taggerV3MacOS,
        modelsDir: URL = modelsDirectory,
        isReady: (URL) -> Bool = { isInstalled(in: $0, requirePin: true) },
        fetchArchive: (URL) async throws -> Void
    ) async throws -> URL {
        let fm = FileManager.default
        try prepareModelsDirectory(modelsDir)
        let target = modelsDir.appendingPathComponent(artifact.root, isDirectory: true)
        if pinMatches(in: target, artifact: artifact) && isReady(target) {
            return target
        }

        let partial = artifact.partialURL(in: modelsDir)
        if let existingSize = fileSize(of: partial), existingSize > artifact.bytes {
            try? fm.removeItem(at: partial)
        }

        try await fetchArchive(partial)

        do {
            try verifyArchive(at: partial, artifact: artifact)
        } catch {
            try? fm.removeItem(at: partial)
            throw error
        }

        let staging = modelsDir.appendingPathComponent(".\(artifact.name).unpacking", isDirectory: true)
        try? fm.removeItem(at: staging)
        try fm.createDirectory(at: staging, withIntermediateDirectories: true)

        do {
            try CleanupV3Archive.unpack(
                archive: partial,
                destination: staging,
                root: artifact.root,
                limits: archiveLimits
            )
            let extracted = staging.appendingPathComponent(artifact.root, isDirectory: true)
            try Data(artifact.sha256.utf8).write(to: extracted.appendingPathComponent(pinName), options: .atomic)
            guard isReady(extracted) else {
                throw StoreError.invalidBundle
            }
            if fm.fileExists(atPath: target.path) {
                try fm.removeItem(at: target)
            }
            try fm.moveItem(at: extracted, to: target)
            try? fm.removeItem(at: staging)
            try? fm.removeItem(at: partial)
            return target
        } catch {
            try? fm.removeItem(at: staging)
            try? fm.removeItem(at: partial)
            throw error
        }
    }

    static func fetchArchive(
        artifact: Artifact = taggerV3MacOS,
        to partial: URL,
        session: URLSession = .shared
    ) async throws {
        let offset = fileSize(of: partial) ?? 0
        guard offset < artifact.bytes else { return }
        var request = URLRequest(url: artifact.downloadURL)
        if offset > 0 {
            request.setValue("bytes=\(offset)-", forHTTPHeaderField: "Range")
        }
        let writer = try CleanupArchiveWriter(url: partial, offset: offset)
        try await writer.run(request, session: session)
    }

    static func startInstall(
        artifact: Artifact = taggerV3MacOS,
        modelsDir: URL = modelsDirectory,
        mayDownload: @escaping @Sendable () async -> Bool = defaultMayDownload,
        onInstalled: @escaping @Sendable () -> Void
    ) {
        guard ProcessInfo.processInfo.environment["XCTestConfigurationFilePath"] == nil else {
            return
        }
        guard installCoordinator.beginAttempt() else { return }
        Task.detached(priority: .utility) {
            guard await mayDownload() else {
                installCoordinator.finishAttempt(succeeded: true)
                return
            }
            do {
                let folder = try await installFolder(
                    artifact: artifact,
                    modelsDir: modelsDir
                ) { partial in
                    try await fetchArchive(artifact: artifact, to: partial)
                }
                _ = try resolveCompiledModelURL(in: folder)
                installCoordinator.finishAttempt(succeeded: true)
                onInstalled()
            } catch {
                installCoordinator.finishAttempt(succeeded: false)
            }
        }
    }

    /// Whether a cleanup model download may start now: the person's opt-in from Settings ›
    /// Dictation › Download on cellular, or an unmetered connection. `--simulate-cellular`
    /// (simulator scenes) reads as cellular.
    static func mayDownload(allowsCellular: Bool, simulatedCellular: Bool, unmetered: Bool) -> Bool {
        allowsCellular || (!simulatedCellular && unmetered)
    }

    static func defaultMayDownload() async -> Bool {
        // Settings › Dictation › Download on cellular: an explicit opt-in downloads on any
        // connection, so a cellular-only iPhone still gets the model.
        let allowsCellular = CleanupTaggerSettings().allowCellularDownload
        let simulatedCellular = ProcessInfo.processInfo.arguments.contains("--simulate-cellular")
        if allowsCellular || simulatedCellular {
            return mayDownload(
                allowsCellular: allowsCellular,
                simulatedCellular: simulatedCellular,
                unmetered: false
            )
        }
        let monitor = NWPathMonitor()
        defer { monitor.cancel() }
        let unmetered = await withCheckedContinuation { (continuation: CheckedContinuation<Bool, Never>) in
            let once = OnceGate()
            monitor.pathUpdateHandler = { path in
                guard once.claim() else { return }
                let allowed = KeyboardParakeetDownload.isUnmetered(
                    satisfied: path.status == .satisfied,
                    expensive: path.isExpensive,
                    constrained: path.isConstrained,
                    cellular: path.usesInterfaceType(.cellular)
                )
                continuation.resume(returning: allowed)
            }
            monitor.start(queue: DispatchQueue.global(qos: .utility))
        }
        return mayDownload(
            allowsCellular: false,
            simulatedCellular: false,
            unmetered: unmetered
        )
    }

    static func verifyArchive(at archive: URL, artifact: Artifact) throws {
        let got = fileSize(of: archive) ?? 0
        guard got == artifact.bytes else {
            throw StoreError.sizeMismatch(got: got, expected: artifact.bytes)
        }
        guard try sha256(of: archive) == artifact.sha256 else {
            throw StoreError.checksumMismatch
        }
    }

    static func sha256(of url: URL) throws -> String {
        let handle = try FileHandle(forReadingFrom: url)
        defer { try? handle.close() }
        var hasher = SHA256()
        while try autoreleasepool(invoking: {
            guard let chunk = try handle.read(upToCount: 4 << 20), !chunk.isEmpty else { return false }
            hasher.update(data: chunk)
            return true
        }) {}
        return hasher.finalize().map { String(format: "%02x", $0) }.joined()
    }

    static func fileSize(of url: URL) -> Int64? {
        (try? FileManager.default.attributesOfItem(atPath: url.path)[.size] as? NSNumber)?.int64Value
    }

    private static func compilePackage(from source: URL, to destination: URL) throws {
        let box = CleanupCompileResultBox()
        let done = DispatchSemaphore(value: 0)
        Task.detached(priority: .utility) {
            do {
                let temporary = try await MLModel.compileModel(at: source)
                box.set(.success(temporary))
            } catch {
                box.set(.failure(error))
            }
            done.signal()
        }
        done.wait()
        let temporary = try box.get()
        do {
            try FileManager.default.moveItem(at: temporary, to: destination)
        } catch {
            try? FileManager.default.removeItem(at: temporary)
            throw error
        }
    }

    private static func isDirectory(_ url: URL, fileManager: FileManager) -> Bool {
        var isDir: ObjCBool = false
        return fileManager.fileExists(atPath: url.path, isDirectory: &isDir) && isDir.boolValue
    }

    private static func isRegularFile(_ url: URL, fileManager: FileManager) -> Bool {
        var isDir: ObjCBool = false
        return fileManager.fileExists(atPath: url.path, isDirectory: &isDir) && !isDir.boolValue
    }

    private static let installCoordinator = InstallCoordinator()
}

private nonisolated final class InstallCoordinator: @unchecked Sendable {
    private static let retryCooldown: Duration = .seconds(60)
    private let lock = NSLock()
    private var installing = false
    private var lastFailure: ContinuousClock.Instant?

    func beginAttempt() -> Bool {
        lock.withLock {
            guard !installing else { return false }
            if let lastFailure, ContinuousClock.now - lastFailure < Self.retryCooldown {
                return false
            }
            installing = true
            return true
        }
    }

    func finishAttempt(succeeded: Bool) {
        lock.withLock {
            installing = false
            lastFailure = succeeded ? nil : ContinuousClock.now
        }
    }
}

private nonisolated final class CleanupCompileResultBox: @unchecked Sendable {
    private let lock = NSLock()
    private var result: Result<URL, Error> = .failure(
        CleanupV3ModelStore.StoreError.compileFailed("the cleanup model did not compile")
    )

    func set(_ value: Result<URL, Error>) {
        lock.withLock { result = value }
    }

    func get() throws -> URL {
        try lock.withLock { try result.get() }
    }
}

private nonisolated final class CleanupArchiveWriter: NSObject, URLSessionDataDelegate, @unchecked Sendable {
    private let lock = NSLock()
    private let url: URL
    private let offset: Int64
    private var handle: FileHandle?
    private var failure: Error?
    private var continuation: CheckedContinuation<Void, Error>?

    init(url: URL, offset: Int64) throws {
        self.url = url
        self.offset = offset
        if !FileManager.default.fileExists(atPath: url.path) {
            FileManager.default.createFile(atPath: url.path, contents: nil)
        }
    }

    func run(_ request: URLRequest, session: URLSession) async throws {
        let task = session.dataTask(with: request)
        task.delegate = self
        try await withTaskCancellationHandler {
            try await withCheckedThrowingContinuation { (continuation: CheckedContinuation<Void, Error>) in
                lock.withLock { self.continuation = continuation }
                task.resume()
            }
        } onCancel: {
            task.cancel()
        }
    }

    func urlSession(
        _ session: URLSession,
        dataTask: URLSessionDataTask,
        didReceive response: URLResponse,
        completionHandler: @escaping @Sendable (URLSession.ResponseDisposition) -> Void
    ) {
        let status = (response as? HTTPURLResponse)?.statusCode ?? 0
        let opened: Bool = lock.withLock {
            guard status == 200 || status == 206, let handle = try? FileHandle(forWritingTo: url) else {
                failure = CleanupV3ModelStore.StoreError.badStatus(status)
                return false
            }
            let start = status == 206 ? offset : 0
            try? handle.truncate(atOffset: UInt64(start))
            _ = try? handle.seekToEnd()
            self.handle = handle
            return true
        }
        completionHandler(opened ? .allow : .cancel)
    }

    func urlSession(_ session: URLSession, dataTask: URLSessionDataTask, didReceive data: Data) {
        lock.withLock {
            guard let handle else { return }
            do {
                try handle.write(contentsOf: data)
            } catch {
                failure = error
                dataTask.cancel()
            }
        }
    }

    func urlSession(_ session: URLSession, task: URLSessionTask, didCompleteWithError error: Error?) {
        let (continuation, result): (CheckedContinuation<Void, Error>?, Error?) = lock.withLock {
            try? handle?.close()
            handle = nil
            let continuation = self.continuation
            self.continuation = nil
            return (continuation, failure ?? error)
        }
        if let result {
            continuation?.resume(throwing: result)
        } else {
            continuation?.resume()
        }
    }
}