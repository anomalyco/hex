import Foundation
import Observation
import os

/// App-private state for Labs › Transcribe with OpenCode.
/// Metadata lives in `UserDefaults.standard` (never the App Group); the pairing token lives
/// exclusively in the app's private Keychain (`OpenCodeKeychain`).
@MainActor
@Observable
final class OpenCodeTranscriptionStore {
    static let shared = OpenCodeTranscriptionStore()

    private static let log = Logger(subsystem: "anomaly.hex.mobile", category: "opencode")

    private enum Key {
        static let enabled = "opencode.transcription.enabled"
        static let serverName = "opencode.transcription.serverName"
        static let serverURLs = "opencode.transcription.serverURLs"
        static let modelProviderID = "opencode.transcription.modelProviderID"
        static let modelID = "opencode.transcription.modelID"
        static let modelName = "opencode.transcription.modelName"
    }

    enum ModelsLoadState: Equatable {
        case idle
        case loading
        case loaded([OpenCodeTranscriptionModel])
        case unreachable
        case unauthorized
    }

    private let defaults: UserDefaults
    private let keychain: OpenCodeKeychain
    private let client: OpenCodeClient

    private(set) var isEnabled: Bool
    private(set) var serverName: String?
    private(set) var serverURLs: [URL]
    private(set) var selectedModel: OpenCodeTranscriptionModel?
    private(set) var hasStoredToken: Bool
    private(set) var modelsState: ModelsLoadState = .idle
    private(set) var lastFailure: OpenCodeTranscriptionFailure?

    init(
        defaults: UserDefaults = .standard,
        keychain: OpenCodeKeychain = OpenCodeKeychain(),
        client: OpenCodeClient = OpenCodeClient()
    ) {
        self.defaults = defaults
        self.keychain = keychain
        self.client = client
        self.isEnabled = defaults.bool(forKey: Key.enabled)
        self.serverName = defaults.string(forKey: Key.serverName)
        let savedStrings = defaults.stringArray(forKey: Key.serverURLs) ?? []
        self.serverURLs = OpenCodePairingLink.deduplicateOrigins(
            savedStrings.compactMap { OpenCodePairingLink.normalizeOrigin($0) }
        )
        if let providerID = defaults.string(forKey: Key.modelProviderID), !providerID.isEmpty,
           let modelID = defaults.string(forKey: Key.modelID), !modelID.isEmpty {
            let modelName = defaults.string(forKey: Key.modelName)
            self.selectedModel = OpenCodeTranscriptionModel(
                providerID: providerID,
                id: modelID,
                name: (modelName?.isEmpty == false ? modelName! : modelID)
            )
        } else {
            self.selectedModel = nil
        }
        self.hasStoredToken = keychain.hasToken
    }

    var isPaired: Bool {
        hasStoredToken && !serverURLs.isEmpty
    }

    /// True only when the lab is on, a computer is paired with a token in Keychain, and a
    /// transcription model is selected.
    var isActiveForDictation: Bool {
        isEnabled && isPaired && selectedModel != nil
    }

    var displayServerName: String {
        if let serverName, !serverName.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
            return serverName
        }
        return String(localized: "OpenCode")
    }

    /// True when the server's model list loaded and no longer offers the saved model.
    var isSelectedModelUnavailable: Bool {
        guard let selectedModel, case .loaded(let models) = modelsState else { return false }
        return !models.contains(where: { $0.compositeID == selectedModel.compositeID })
    }

    func setEnabled(_ enabled: Bool) {
        let effective = enabled && isPaired
        isEnabled = effective
        defaults.set(effective, forKey: Key.enabled)
        if !effective {
            lastFailure = nil
        }
    }

    func selectModel(_ model: OpenCodeTranscriptionModel) {
        selectedModel = model
        defaults.set(model.providerID, forKey: Key.modelProviderID)
        defaults.set(model.id, forKey: Key.modelID)
        defaults.set(model.name, forKey: Key.modelName)
        if lastFailure == .modelUnavailable {
            lastFailure = nil
        }
    }

    /// Redeems a pairing payload once, queries `/api/info` for alternate addresses, stores
    /// the token in the app-private Keychain, and saves the server metadata.
    func pair(payload: OpenCodePairingPayload) async throws {
        let redeemed = try await client.redeem(payload)
        let info = await client.fetchInfo(
            origin: redeemed.winningOrigin,
            token: redeemed.token
        )

        try keychain.saveToken(redeemed.token)

        var combined: [URL] = [redeemed.winningOrigin]
        combined.append(contentsOf: payload.urls)
        if let info {
            combined.append(contentsOf: info.urls)
        }
        let deduplicated = OpenCodePairingLink.deduplicateOrigins(combined)

        let resolvedName = payload.name
            ?? redeemed.deviceName
            ?? info?.hostname
            ?? redeemed.winningOrigin.host
            ?? String(localized: "OpenCode")

        serverName = resolvedName
        serverURLs = deduplicated
        hasStoredToken = true
        lastFailure = nil
        modelsState = .idle

        defaults.set(resolvedName, forKey: Key.serverName)
        defaults.set(deduplicated.map(\.absoluteString), forKey: Key.serverURLs)
        // New pairing stays off until the person explicitly turns the switch on.
        isEnabled = false
        defaults.set(false, forKey: Key.enabled)
        selectedModel = nil
        defaults.removeObject(forKey: Key.modelProviderID)
        defaults.removeObject(forKey: Key.modelID)
        defaults.removeObject(forKey: Key.modelName)

        await refreshModels()
    }

    func refreshModels() async {
        guard isPaired, let token = keychain.loadToken() else {
            hasStoredToken = false
            modelsState = .idle
            return
        }
        modelsState = .loading
        let urls = serverURLs
        let client = self.client
        do {
            let models = try await client.fetchTranscriptionModels(urls: urls, token: token)
            // Guard against Forget happening while loading.
            guard isPaired else {
                modelsState = .idle
                return
            }
            modelsState = .loaded(models)
            if let current = selectedModel,
               let refreshed = models.first(where: { $0.compositeID == current.compositeID }),
               refreshed.name != current.name {
                selectModel(refreshed)
            }
        } catch OpenCodeModelsError.unauthorized {
            modelsState = .unauthorized
        } catch is CancellationError {
            if modelsState == .loading {
                modelsState = .idle
            }
        } catch {
            modelsState = .unreachable
        }
    }

    func forgetServer() {
        keychain.deleteToken()
        hasStoredToken = false
        isEnabled = false
        serverName = nil
        serverURLs = []
        selectedModel = nil
        modelsState = .idle
        lastFailure = nil

        defaults.removeObject(forKey: Key.enabled)
        defaults.removeObject(forKey: Key.serverName)
        defaults.removeObject(forKey: Key.serverURLs)
        defaults.removeObject(forKey: Key.modelProviderID)
        defaults.removeObject(forKey: Key.modelID)
        defaults.removeObject(forKey: Key.modelName)
    }

    /// Transcribes `audioURL` through the paired OpenCode server when enabled and configured.
    /// Returns `nil` when disabled, unconfigured, over 5 minutes, or on any error so the caller
    /// falls back cleanly to on-device transcription.
    func transcribeIfEnabled(
        audioURL: URL,
        duration: TimeInterval,
        explicitLanguage: String?
    ) async -> OpenCodeTranscriptionResult? {
        guard isActiveForDictation,
              let model = selectedModel,
              let token = keychain.loadToken() else {
            return nil
        }
        let urls = serverURLs
        guard !urls.isEmpty else { return nil }

        if duration > OpenCodeAudioEncoder.maxDuration {
            lastFailure = .tooLong
            return nil
        }

        let language = OpenCodeAudioEncoder.isoLanguageCode(from: explicitLanguage)
        let client = self.client

        do {
            let encoded: (data: Data, duration: TimeInterval)? = try await Task.detached(priority: .userInitiated) {
                let wav = try OpenCodeAudioEncoder.wavData(from: audioURL, reportedDuration: duration)
                let samples = try CohereNanoFrontend.loadAudio16kMono(from: audioURL)
                if CohereNanoFrontend.isSilent(samples[...]) {
                    return nil
                }
                return wav
            }.value

            try Task.checkCancellation()

            guard let encoded else {
                // Silent recording: never upload and record no failure note; the on-device
                // engine handles it and ends quietly as usual.
                return nil
            }

            let result = try await client.transcribe(
                urls: urls,
                token: token,
                model: model,
                wavData: encoded.data,
                clipDuration: encoded.duration,
                language: language
            )
            lastFailure = nil
            Self.log.notice("opencode transcription succeeded")
            return result
        } catch is CancellationError {
            return nil
        } catch let failure as OpenCodeTranscriptionFailure {
            lastFailure = failure
            Self.log.notice("opencode transcription fell back to on-device")
            return nil
        } catch {
            lastFailure = .failed
            Self.log.notice("opencode transcription failed during audio preparation; fell back to on-device")
            return nil
        }
    }
}