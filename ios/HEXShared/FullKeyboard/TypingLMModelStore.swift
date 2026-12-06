import Foundation

/// Settings › Labs › Smart context autocorrect's typing model: one multilingual language model
/// that reads the sentence before the word being typed. Hex downloads it as one pinned release
/// asset and gets it ready (`TypingLMDownload`, in the app only: the keyboard makes no network
/// requests and compiles nothing); the keyboard loads what is in the App Group
/// (`KeyboardNeuralLM`) and types exactly as before whenever it isn't there.
nonisolated enum TypingLMModelStore {
    /// The release asset Hex downloads, pinned by size and SHA-256.
    struct Release: Equatable, Sendable {
        let tag: String
        let asset: String
        let bytes: Int64
        let sha256: String

        var downloadURL: URL {
            #if DEBUG
            if let override = ProcessInfo.processInfo.environment["HEX_TYPING_LM_URL"],
               let url = URL(string: override), !override.isEmpty {
                return url
            }
            #endif
            return URL(string: "https://github.com/anomalyco/hex/releases/download/\(tag)/\(asset)")!
        }

        /// The compiled model's folder name, so another release never loads an older copy.
        var compiledName: String { "HexTypingLM.\(sha256.prefix(16)).mlmodelc" }
    }

    // RELEASE STAMP. These name the published asset
    // (https://github.com/anomalyco/hex/releases/tag/ios-typing-lm-v1): `bytes` is the zip's
    // exact size and `sha256` its digest, from `HexTypingLM-38M-v1-fp16.zip.sha256`. A
    // download that differs in either is deleted unread. The release's 16-bit weights are
    // the ones every keyboard has room to load the first time (`TypingLMBudget`); the same
    // weights packed in 8 bits are half the download and are not what Hex ships.
    static let release = Release(
        tag: "ios-typing-lm-v1",
        asset: "HexTypingLM-38M-v1-fp16.zip",
        bytes: 69_548_524,
        sha256: "0e305a0231f344c31b68a06c29a582238e9c19a96b97f27f9ed21a2e3d4ba9a6"
    )

    static let folderName = "typing-lm-v1"
    static let packageName = "HexTypingLM.mlpackage"
    static let tokenizerName = "tokenizer.json"
    /// The tokenizer as the keyboard reads it (`TypingLMTokenizer.compile`), written by the app.
    static let tokenizerTableName = "tokenizer.hxtk"
    static let metadataName = "metadata.json"
    static let licensesName = "LICENSES.md"
    /// Written last, holding the release's digest: the keyboard loads only a marked folder.
    static let completeMarker = ".complete"

    /// What the release's zip holds at its top level, and nothing else.
    static let archiveEntries = [packageName, tokenizerName, metadataName, licensesName]

    /// A folder to load from instead of the App Group's (`HEX_TYPING_LM_DIR`): the simulator,
    /// the tests and `scripts/typing-gate.py`, which have no download.
    static var overrideDirectory: URL? {
        #if DEBUG
        if let override = ProcessInfo.processInfo.environment["HEX_TYPING_LM_DIR"], !override.isEmpty {
            return URL(fileURLWithPath: override, isDirectory: true)
        }
        #endif
        return nil
    }

    /// `Library/Application Support/models` in the App Group, beside the speech models
    /// (`SpeechModelStore.root`); the process's own Application Support where there is no
    /// App Group (an unsigned simulator build).
    static var modelsRoot: URL {
        let base = FileManager.default.containerURL(forSecurityApplicationGroupIdentifier: KeyboardBridge.appGroup)?
            .appendingPathComponent("Library/Application Support", isDirectory: true)
            ?? FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask)[0]
        return base.appendingPathComponent("models", isDirectory: true)
    }

    static var directory: URL {
        overrideDirectory ?? modelsRoot.appendingPathComponent(folderName, isDirectory: true)
    }

    /// Creates `root`, out of backups (the model downloads again).
    static func prepareRoot(_ root: URL = modelsRoot) throws {
        var folder = root
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        var values = URLResourceValues()
        values.isExcludedFromBackup = true
        try? folder.setResourceValues(values)
    }

    /// A model ready to load: its compiled folder and its tokenizer.
    struct Installed: Equatable, Sendable {
        let directory: URL
        let model: URL
        /// `tokenizer.hxtk`, or in an override folder without one the release's `tokenizer.json`.
        let tokenizer: URL
        /// How the weights are stored ("fp16", "int8_pc"), from `metadata.json`.
        let quantization: String?
    }

    /// The model in `directory`, when everything the keyboard loads is there. The App Group's
    /// folder also needs its marker with this build's release in it; an override folder
    /// (`requiresMarker` false) is taken as it is.
    static func installed(
        in directory: URL = directory,
        release: Release = release,
        requiresMarker: Bool = overrideDirectory == nil
    ) -> Installed? {
        let fm = FileManager.default
        if requiresMarker {
            guard let marker = try? String(contentsOf: directory.appendingPathComponent(completeMarker), encoding: .utf8),
                  marker.trimmingCharacters(in: .whitespacesAndNewlines) == release.sha256 else { return nil }
        }
        let pinned = directory.appendingPathComponent(release.compiledName, isDirectory: true)
        var model: URL? = isDirectory(pinned, fm) ? pinned : nil
        if model == nil, !requiresMarker {
            model = (try? fm.contentsOfDirectory(at: directory, includingPropertiesForKeys: nil))?
                .filter { $0.pathExtension == "mlmodelc" && isDirectory($0, fm) }
                .min { $0.lastPathComponent < $1.lastPathComponent }
        }
        guard let model else { return nil }
        let table = directory.appendingPathComponent(tokenizerTableName)
        let json = directory.appendingPathComponent(tokenizerName)
        let tokenizer: URL
        if fm.fileExists(atPath: table.path) {
            tokenizer = table
        } else if !requiresMarker, fm.fileExists(atPath: json.path) {
            tokenizer = json
        } else {
            return nil
        }
        return Installed(directory: directory, model: model, tokenizer: tokenizer, quantization: quantization(in: directory))
    }

    private static func quantization(in directory: URL) -> String? {
        guard let data = try? Data(contentsOf: directory.appendingPathComponent(metadataName)),
              data.count <= 65_536,
              let object = try? JSONSerialization.jsonObject(with: data) as? [String: Any] else { return nil }
        return object["quantization"] as? String
    }

    private static func isDirectory(_ url: URL, _ fm: FileManager) -> Bool {
        var isDir: ObjCBool = false
        return fm.fileExists(atPath: url.path, isDirectory: &isDir) && isDir.boolValue
    }
}

/// The iPhones the typing model runs on: 6 GB of memory or more (they report about 5.5 GB),
/// the same line as the keyboard's speech model (`KeyboardParakeetSettings.fits`). A 4 GB
/// iPhone's keyboard gets 60 to 70 MB in all, and keeps the typing models it has.
nonisolated enum TypingLMHardwareGate {
    static let minimumPhysicalMemory: UInt64 = 5_000_000_000

    static func isEligible(physicalMemory: UInt64 = ProcessInfo.processInfo.physicalMemory) -> Bool {
        physicalMemory >= minimumPhysicalMemory
    }
}

/// What the typing model may cost the keyboard, whose memory iOS limits (131 to 177 MB on the
/// iPhones that run it). Measured on a Mac with the trained weights, `.cpuAndNeuralEngine`:
/// loaded, the model adds 13 MB to the footprint (its weights sit with the Neural Engine,
/// outside the limit). The first load in a process is another matter: Core ML keeps its compiled
/// copy in each process's own Caches, so the keyboard's first load compiles again whatever Hex
/// did, and rises 21 MB with the release's 16-bit weights but 129 MB with 8-bit ones
/// (`firstLoadRise`): those would fit only a keyboard with the highest limit that has just
/// opened (33 MB of 177), which is why the release is not packed that way. A load that iOS
/// ends anyway is not tried again (`KeyboardNeuralLM.interruptedFor`).
nonisolated enum TypingLMBudget {
    static let megabyte = 1_048_576
    /// The keyboard limit below which it never loads, as the speech model's.
    static var requiredLimit: Int { KeyboardParakeetBudget.requiredLimit }
    /// Room left (`os_proc_available_memory`) before a load Core ML has compiled here before:
    /// its 13 MB, the keyboard's own growth, and the 24 MB a transcription keeps.
    static let loadHeadroom = 48 * megabyte
    /// Room that must stay once it is loaded; with less, it is let go again.
    static let loadedHeadroom = 24 * megabyte
    /// On top of a first load's rise.
    static let firstLoadMargin = 8 * megabyte
    /// A keyboard limit under this (a 6 GB iPhone's 131 MB) gives the model up while the
    /// keyboard dictates; above it both stay loaded.
    static let yieldsBelowLimit = 160 * megabyte
    /// After a memory warning, no new load in this process for this long.
    static let reloadAfterWarning: TimeInterval = 300
    /// The Neural Engine's memory must rise at least this much for a load to count as on it.
    static let neuralEngineEvidence = 8 * megabyte
    /// The share of the model's work Core ML must plan for the Neural Engine where that
    /// memory isn't reported. The model plans 0.33 with every weight there (the embedding
    /// lookup is priced on the CPU), so a half would turn it away.
    static let neuralEngineShare = 0.10

    /// How far the footprint rises while Core ML compiles the model in a process for the
    /// first time, by how the weights are stored, measured as above with a few megabytes
    /// over (21 and 129 MB at the peak); an unknown packing counts as worse than either.
    static func firstLoadRise(quantization: String?) -> Int {
        switch quantization {
        case "fp16": 32 * megabyte
        case "int8_pc": 132 * megabyte
        default: 160 * megabyte
        }
    }

    /// Whether a keyboard with `footprint` and `available` (bytes) may load the model.
    /// `available` 0 is a process iOS sets no limit for (the simulator): it may.
    static func allowsLoad(footprint: Int, available: Int, firstLoad: Bool, quantization: String?) -> Bool {
        guard available > 0 else { return true }
        guard footprint + available >= requiredLimit else { return false }
        let needed = firstLoad ? firstLoadRise(quantization: quantization) + firstLoadMargin : loadHeadroom
        return available >= max(needed, loadHeadroom)
    }

    /// Whether the model stays loaded with `available` left.
    static func allowsStaying(available: Int) -> Bool {
        available == 0 || available >= loadedHeadroom
    }

    /// Whether the model steps aside while the keyboard dictates.
    static func yieldsForDictation(footprint: Int, available: Int) -> Bool {
        available > 0 && footprint + available < yieldsBelowLimit
    }
}