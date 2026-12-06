import FluidAudio
import Foundation

/// Parakeet Ultra: Moondream's post-training of NVIDIA Parakeet TDT 0.6B v3 (25 European
/// languages, CC BY 4.0), downloaded and loaded through FluidAudio's native `.parakeetUltra` /
/// `AsrModelVersion.ultra` in Hex's shared App Group (`SpeechModelStore.parakeetUltra`).
nonisolated enum ParakeetUltraModel {
    /// Published size of `FluidInference/parakeet-ultra-coreml` (~632.2 MB), for UI copy and
    /// progress before every file is on disk.
    static let expectedBytes: Int64 = 632_162_964

    /// In the App Group (`SpeechModelStore`), out of backups, so Settings › Dictation › Speech
    /// model in keyboard can load it too; FluidAudio finds it by `Repo.parakeetUltra.folderName`.
    static var directory: URL {
        SpeechModelStore.parakeetUltra
    }

    /// Where 0.15.5 stored Parakeet Ultra in the app's own Application Support before App Group
    /// storage (`SpeechModelStore.moveLegacyDownloads`).
    static var legacyAppContainerDirectory: URL {
        let support = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask)[0]
        return support
            .appendingPathComponent("SpeechModels", isDirectory: true)
            .appendingPathComponent(SpeechModelStore.legacyParakeetUltraFolder, isDirectory: true)
    }

    /// Earlier folders `SpeechModelStore.moveLegacyDownloads` renames into `directory`.
    static var legacyDirectories: [URL] {
        [
            SpeechModelStore.legacyAppGroupParakeetUltra,
            legacyAppContainerDirectory,
            AsrModels.defaultCacheDirectory(for: .ultra),
        ]
    }

    /// Every required `.mlmodelc` bundle and `parakeet_vocab.json` is load-ready with no
    /// `.partial` staging files remaining.
    static func isDownloaded(in directory: URL = directory) -> Bool {
        guard !hasPartialFiles(in: directory) else { return false }
        if directory.lastPathComponent == Repo.parakeetUltra.folderName {
            return AsrModels.modelsExist(at: directory, version: .ultra)
        }
        return hasCompleteBundleLayout(at: directory)
    }

    /// Bytes on disk so far, finished files and `.partial` weights alike, skipping sidecar
    /// validators and hidden markers.
    static func bytesOnDisk(in directory: URL = directory) -> Int64 {
        let keys: [URLResourceKey] = [.fileSizeKey, .isRegularFileKey]
        guard let enumerator = FileManager.default.enumerator(
            at: directory,
            includingPropertiesForKeys: keys
        ) else { return 0 }
        var total: Int64 = 0
        for case let file as URL in enumerator {
            let name = file.lastPathComponent
            if name.hasPrefix(".") || name.hasSuffix(".partial.etag") { continue }
            guard let values = try? file.resourceValues(forKeys: Set(keys)),
                  values.isRegularFile == true else { continue }
            total += Int64(values.fileSize ?? 0)
        }
        return total
    }

    /// Downloads missing files of `Repo.parakeetUltra` into `directory` via FluidAudio's
    /// `ModelHub`, which streams into `.partial` files and resumes interrupted transfers by byte
    /// range. `progress` receives the bytes downloaded so far.
    static func download(
        to directory: URL = directory,
        progress: @escaping @Sendable (Int64) -> Void
    ) async throws {
        SpeechModelStore.prepareRoot()
        excludeFromBackup(directory)
        let initialBytes = bytesOnDisk(in: directory)
        progress(initialBytes)

        let parent = directory.deletingLastPathComponent()
        // ParakeetUltraDownload runs its own 20 s suspension-aware stall watch around each try.
        let config = DownloadConfig(minStallBytes: 0, stallWindow: 0)
        try await ModelHub.download(.parakeetUltra, to: parent, config: config) { event in
            guard case .downloading = event.phase else { return }
            let downloadFraction = min(1, max(0, event.fractionCompleted * 2))
            let estimatedBytes = Int64((downloadFraction * Double(expectedBytes)).rounded())
            progress(max(initialBytes, estimatedBytes))
        }

        let vocabulary = directory.appendingPathComponent(ModelNames.ASR.vocabularyFile)
        if !FileManager.default.fileExists(atPath: vocabulary.path) {
            let remoteVocabulary = try ModelRegistry.resolveModel(
                Repo.parakeetUltra.remotePath,
                ModelNames.ASR.vocabularyFile
            )
            let data = try await ModelHub.fetchFile(
                from: remoteVocabulary,
                description: ModelNames.ASR.vocabularyFile
            )
            try data.write(to: vocabulary, options: .atomic)
        }

        excludeFromBackup(directory)
        SpeechModelStore.markComplete(directory)
        progress(bytesOnDisk(in: directory))
    }

    /// Settings › Dictation › Model set back to English: a complete download stays, so picking
    /// Multilingual again needs no download; a partial one goes. True when it removed it.
    @discardableResult
    static func removeUnlessComplete(from directory: URL = directory) -> Bool {
        guard !isDownloaded(in: directory) else { return false }
        remove(from: directory)
        return true
    }

    /// Removes the download, partial files included, and any copy left at an earlier path.
    static func remove(from directory: URL = directory) {
        try? FileManager.default.removeItem(at: directory)
        guard directory.standardizedFileURL == Self.directory.standardizedFileURL else { return }
        // What Core ML compiled was for these files: a new download compiles again.
        ParakeetCompileRecord(key: ParakeetUltraTranscriber.compileRecordKey).forget()
        for legacy in legacyDirectories where legacy.standardizedFileURL != directory.standardizedFileURL {
            try? FileManager.default.removeItem(at: legacy)
        }
    }

    /// Writes a minimal load-ready `.mlmodelc` + vocabulary layout that satisfies
    /// `AsrModels.modelsExist(at:version: .ultra)` without weights, for UI snapshot scenes and
    /// unit tests that never invoke Core ML inference.
    static func writeStubCompleteModel(in directory: URL = directory) throws {
        let fm = FileManager.default
        let mil = Data(#"program() { "@model_path/weights/weight.bin" }"#.utf8)
        for bundleName in ModelNames.ASR.requiredModelsV3() {
            let bundle = directory.appendingPathComponent(bundleName, isDirectory: true)
            let weights = bundle.appendingPathComponent("weights", isDirectory: true)
            try fm.createDirectory(at: weights, withIntermediateDirectories: true)
            try Data([0x01]).write(to: bundle.appendingPathComponent("coremldata.bin"))
            try mil.write(to: bundle.appendingPathComponent("model.mil"))
            try Data([0x01]).write(to: weights.appendingPathComponent("weight.bin"))
        }
        let vocabulary = directory.appendingPathComponent(ModelNames.ASR.vocabularyFile)
        try Data(#"{"0":"<unk>"}"#.utf8).write(to: vocabulary)
        SpeechModelStore.markComplete(directory)
    }

    private static func excludeFromBackup(_ directory: URL) {
        try? FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
        var folder = directory
        var values = URLResourceValues()
        values.isExcludedFromBackup = true
        try? folder.setResourceValues(values)
    }

    /// Layout check matching FluidAudio's `ModelCache.isCacheComplete` for folders whose name is
    /// not yet `Repo.parakeetUltra.folderName` (such as 0.15.5's `parakeet-ultra-coreml-95eaa59`
    /// before `moveLegacyDownloads` renames it).
    private static func hasCompleteBundleLayout(at directory: URL) -> Bool {
        let fm = FileManager.default
        guard fm.fileExists(atPath: directory.appendingPathComponent(ModelNames.ASR.vocabularyFile).path) else {
            return false
        }
        for bundleName in ModelNames.ASR.requiredModelsV3() {
            let bundle = directory.appendingPathComponent(bundleName, isDirectory: true)
            guard fm.fileExists(atPath: bundle.appendingPathComponent("coremldata.bin").path),
                  let mil = fm.contents(atPath: bundle.appendingPathComponent("model.mil").path),
                  let lastNonWhitespace = mil.last(where: { $0 != 0x09 && $0 != 0x0A && $0 != 0x0D && $0 != 0x20 }),
                  lastNonWhitespace == UInt8(ascii: "}"),
                  let weightSize = (try? fm.attributesOfItem(
                      atPath: bundle.appendingPathComponent("weights/weight.bin").path
                  )[.size] as? NSNumber)?.int64Value,
                  weightSize > 0 else {
                return false
            }
        }
        return true
    }

    private static func hasPartialFiles(in directory: URL) -> Bool {
        guard let enumerator = FileManager.default.enumerator(
            at: directory,
            includingPropertiesForKeys: nil
        ) else { return false }
        for case let item as URL in enumerator where item.pathExtension == "partial" {
            return true
        }
        return false
    }
}