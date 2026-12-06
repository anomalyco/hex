import FluidAudio
import Foundation

extension SpeechModelStore {
    /// Where Parakeet V2 was before it moved to the App Group: FluidAudio's own cache folder.
    nonisolated static var legacyParakeetV2: URL {
        AsrModels.defaultCacheDirectory(for: .v2)
    }

    /// Moves Parakeet's files from earlier folders (including 0.15.5's `parakeet-ultra-coreml-95eaa59`
    /// in the App Group or the app's Application Support) into FluidAudio's App Group folders,
    /// once, at launch before anything reads or writes them: a rename on the same volume, so
    /// nothing downloads again. A folder already at the destination wins unless only the old one
    /// is complete. Core ML compiles moved files again (18 s for Ultra on an iPhone 17 Pro on
    /// FluidAudio 0.15.5), so a moved model's compile record goes: V2 then says it's optimizing
    /// for this iPhone, and Ultra gets ready beside the engine that dictates, as after its download.
    nonisolated static func moveLegacyDownloads(fileManager: FileManager = .default) {
        move(
            from: legacyParakeetV2,
            to: ParakeetTranscriber.cacheDirectory,
            isComplete: { AsrModels.modelsExist(at: $0, version: .v2) },
            forgetting: ParakeetCompileRecord(key: ParakeetCompileRecord.v2Key),
            fileManager: fileManager
        )
        let ultraCompileRecord = ParakeetCompileRecord(key: ParakeetUltraTranscriber.compileRecordKey)
        for legacy in ParakeetUltraModel.legacyDirectories {
            move(
                from: legacy,
                to: ParakeetUltraModel.directory,
                isComplete: { ParakeetUltraModel.isDownloaded(in: $0) },
                forgetting: ultraCompileRecord,
                fileManager: fileManager
            )
        }
        if ParakeetUltraModel.isDownloaded(), !isComplete(ParakeetUltraModel.directory) {
            markComplete(ParakeetUltraModel.directory)
        }
    }

    nonisolated static func move(
        from old: URL,
        to new: URL,
        isComplete: (URL) -> Bool,
        forgetting record: ParakeetCompileRecord,
        fileManager: FileManager
    ) {
        guard old.standardizedFileURL != new.standardizedFileURL,
              fileManager.fileExists(atPath: old.path) else { return }
        if fileManager.fileExists(atPath: new.path) {
            guard !isComplete(new), isComplete(old) else {
                try? fileManager.removeItem(at: old)
                return
            }
            try? fileManager.removeItem(at: new)
        }
        prepareRoot()
        try? fileManager.createDirectory(at: new.deletingLastPathComponent(), withIntermediateDirectories: true)
        do {
            try fileManager.moveItem(at: old, to: new)
            record.forget()
            print("speech model moved to the App Group: \(new.lastPathComponent)")
        } catch {
            print("speech model didn't move to the App Group (\(new.lastPathComponent)): \(error)")
        }
    }
}