import AVFAudio
import Foundation
import os

nonisolated struct OpenCodeTranscriptionModel: Codable, Equatable, Hashable, Identifiable, Sendable {
    let providerID: String
    let id: String
    let name: String

    var compositeID: String { "\(providerID)/\(id)" }
}

nonisolated struct OpenCodeRedeemResult: Equatable, Sendable {
    let token: String
    let deviceName: String?
    let winningOrigin: URL
}

nonisolated struct OpenCodeServerInfo: Equatable, Sendable {
    let hostname: String?
    let urls: [URL]
}

nonisolated struct OpenCodeTranscriptionResult: Equatable, Sendable {
    let text: String
    let language: String?
    let duration: Double?
}

nonisolated enum OpenCodeRedeemError: Error, Equatable, Sendable {
    case expiredOrUsed
    case serverTooOld
    case unreachable
    case invalidResponse

    var userMessage: String {
        switch self {
        case .expiredOrUsed:
            String(localized: "That pairing code expired or was already used. Create a new one in OpenCode.")
        case .serverTooOld:
            String(localized: "Update OpenCode on your computer to pair with Hex.")
        case .unreachable:
            String(localized: "Hex couldn't reach your computer. Check that OpenCode is running and reachable from this iPhone.")
        case .invalidResponse:
            String(localized: "Your computer returned an unexpected response while pairing.")
        }
    }
}

nonisolated enum OpenCodeModelsError: Error, Equatable, Sendable {
    case unauthorized
    case unreachable
}

nonisolated enum OpenCodeTranscriptionFailure: Error, Equatable, Sendable {
    case balanceOrQuota
    case unauthorized
    case modelUnavailable
    case rateLimited
    case unreachable
    case emptyTranscript
    case tooLong
    case failed

    /// Plain-language note shown on the lab's page when the last dictation fell back to
    /// on-device speech. Never includes raw server error text.
    var userMessage: String {
        switch self {
        case .balanceOrQuota:
            String(localized: "OpenCode couldn't transcribe the last dictation. Check your OpenCode balance.")
        case .unauthorized:
            String(localized: "OpenCode couldn't transcribe the last dictation. Pair your computer again.")
        case .modelUnavailable:
            String(localized: "OpenCode couldn't transcribe the last dictation. The selected model wasn't available.")
        case .rateLimited:
            String(localized: "OpenCode couldn't transcribe the last dictation. Too many requests.")
        case .unreachable:
            String(localized: "OpenCode couldn't transcribe the last dictation. Couldn't reach your computer.")
        case .emptyTranscript, .failed:
            String(localized: "OpenCode couldn't transcribe the last dictation. Hex used on-device speech instead.")
        case .tooLong:
            String(localized: "The last dictation was over 5 minutes, so Hex transcribed it on this iPhone.")
        }
    }
}

/// Ensures HTTP redirects are never followed (critical for single-use `/auth/connect/<code>`
/// and for keeping Basic auth credentials off redirect targets).
nonisolated final class OpenCodeNoRedirectDelegate: NSObject, URLSessionTaskDelegate, Sendable {
    static let shared = OpenCodeNoRedirectDelegate()

    func urlSession(
        _ session: URLSession,
        task: URLSessionTask,
        willPerformHTTPRedirection response: HTTPURLResponse,
        newRequest request: URLRequest,
        completionHandler: @escaping @Sendable (URLRequest?) -> Void
    ) {
        completionHandler(nil)
    }
}

/// Audio inspection and 16 kHz mono 16-bit WAV conversion for OpenCode transcription.
nonisolated enum OpenCodeAudioEncoder {
    /// Recordings longer than 5 minutes stay on device.
    static let maxDuration: TimeInterval = 300.0

    /// Timeout formula: 20 s + clip length, capped at 90 s.
    static func timeout(for clipDuration: TimeInterval) -> TimeInterval {
        min(20.0 + max(0.0, clipDuration), 90.0)
    }

    /// Maps an explicit Hex dictation language (BCP 47, or nil for Automatic) to the ISO 639-1
    /// language code expected by transcription models.
    static func isoLanguageCode(from explicitDictationLanguage: String?) -> String? {
        guard let explicit = explicitDictationLanguage?.trimmingCharacters(in: .whitespacesAndNewlines),
              !explicit.isEmpty else {
            return nil
        }
        if explicit.lowercased().hasPrefix("hi-latn") { return "hi" }
        if explicit.lowercased().hasPrefix("el-latn") { return "el" }
        let locale = Locale(identifier: explicit)
        if let code = locale.language.languageCode?.identifier, !code.isEmpty {
            return code.lowercased()
        }
        let primary = explicit.split(whereSeparator: { $0 == "-" || $0 == "_" }).first.map(String.init)
        return primary?.isEmpty == false ? primary?.lowercased() : nil
    }

    static func wavData(
        from url: URL,
        reportedDuration: TimeInterval
    ) throws -> (data: Data, duration: TimeInterval) {
        if reportedDuration > maxDuration {
            throw OpenCodeTranscriptionFailure.tooLong
        }

        let inputFile = try AVAudioFile(forReading: url)
        let inputFormat = inputFile.fileFormat
        let sampleRate = inputFormat.sampleRate
        guard sampleRate > 0 else {
            throw OpenCodeTranscriptionFailure.failed
        }
        let actualDuration = Double(inputFile.length) / sampleRate
        if actualDuration > maxDuration {
            throw OpenCodeTranscriptionFailure.tooLong
        }
        let duration = max(reportedDuration, actualDuration)

        // Hex's app already records 16 kHz mono 16-bit signed integer PCM WAV; reuse directly.
        if url.pathExtension.lowercased() == "wav",
           sampleRate == 16_000,
           inputFormat.channelCount == 1,
           inputFormat.commonFormat == .pcmFormatInt16 {
            let raw = try Data(contentsOf: url)
            if raw.count >= 44, raw.prefix(4) == Data("RIFF".utf8) {
                return (raw, duration)
            }
        }

        // Convert any other format to 16 kHz mono 16-bit PCM WAV in a temporary file.
        guard let targetFormat = AVAudioFormat(
            commonFormat: .pcmFormatInt16,
            sampleRate: 16_000,
            channels: 1,
            interleaved: true
        ),
        let converter = AVAudioConverter(from: inputFile.processingFormat, to: targetFormat) else {
            throw OpenCodeTranscriptionFailure.failed
        }

        let tempURL = FileManager.default.temporaryDirectory
            .appendingPathComponent("hex-opencode-\(UUID().uuidString)")
            .appendingPathExtension("wav")
        defer { try? FileManager.default.removeItem(at: tempURL) }

        let outputFile = try AVAudioFile(
            forWriting: tempURL,
            settings: targetFormat.settings,
            commonFormat: .pcmFormatInt16,
            interleaved: true
        )

        let inputChunkFrames: AVAudioFrameCount = 8_192
        let ratio = targetFormat.sampleRate / inputFile.processingFormat.sampleRate
        let outputCapacity = AVAudioFrameCount(max(4_096, Int(ceil(Double(inputChunkFrames) * ratio)) + 1_024))
        guard let inputBuffer = AVAudioPCMBuffer(
            pcmFormat: inputFile.processingFormat,
            frameCapacity: inputChunkFrames
        ),
        let outputBuffer = AVAudioPCMBuffer(
            pcmFormat: targetFormat,
            frameCapacity: outputCapacity
        ) else {
            throw OpenCodeTranscriptionFailure.failed
        }

        var reachedEOF = false
        while true {
            var convertError: NSError?
            let status = converter.convert(to: outputBuffer, error: &convertError) { _, outStatus in
                if reachedEOF {
                    outStatus.pointee = .endOfStream
                    return nil
                }
                do {
                    inputBuffer.frameLength = 0
                    try inputFile.read(into: inputBuffer)
                    if inputBuffer.frameLength == 0 {
                        reachedEOF = true
                        outStatus.pointee = .endOfStream
                        return nil
                    }
                    outStatus.pointee = .haveData
                    return inputBuffer
                } catch {
                    reachedEOF = true
                    outStatus.pointee = .endOfStream
                    return nil
                }
            }
            if let convertError { throw convertError }
            if outputBuffer.frameLength > 0 {
                try outputFile.write(from: outputBuffer)
            }
            if status == .endOfStream || status == .error {
                break
            }
        }

        let converted = try Data(contentsOf: tempURL)
        return (converted, duration)
    }
}

/// HTTP client for OpenCode speech transcription.
/// Calls ONLY the four permitted routes:
/// - `GET /auth/connect/<code>`
/// - `GET /api/info`
/// - `GET /api/model?types=transcription`
/// - `POST /api/experimental/generate/transcription`
nonisolated struct OpenCodeClient: Sendable {
    private static let log = Logger(subsystem: "anomaly.hex.mobile", category: "opencode")

    private let makeConfiguration: @Sendable () -> URLSessionConfiguration

    init(
        configurationFactory: @escaping @Sendable () -> URLSessionConfiguration = {
            Self.defaultConfiguration()
        }
    ) {
        self.makeConfiguration = configurationFactory
    }

    static func defaultConfiguration() -> URLSessionConfiguration {
        let config = URLSessionConfiguration.ephemeral
        config.waitsForConnectivity = false
        config.httpShouldSetCookies = false
        config.httpCookieAcceptPolicy = .never
        config.urlCache = nil
        config.requestCachePolicy = .reloadIgnoringLocalAndRemoteCacheData
        return config
    }

    private func makeSession(timeout: TimeInterval) -> URLSession {
        let config = makeConfiguration()
        config.timeoutIntervalForRequest = timeout
        config.timeoutIntervalForResource = timeout
        return URLSession(configuration: config, delegate: OpenCodeNoRedirectDelegate.shared, delegateQueue: nil)
    }

    static func basicAuthHeader(token: String) -> String {
        let raw = "opencode:\(token)"
        return "Basic \(Data(raw.utf8).base64EncodedString())"
    }

    // MARK: - 1. Redeem Pairing Code

    /// Races every listed address once with `GET <origin>/auth/connect/<code>` (no auth,
    /// 15 s timeout, never follows redirects, never retries). First HTTP 200 wins; the rest
    /// are cancelled immediately.
    private enum RedeemOutcome: Sendable {
        case success(OpenCodeRedeemResult)
        case failure(OpenCodeRedeemError)
    }

    func redeem(_ payload: OpenCodePairingPayload) async throws -> OpenCodeRedeemResult {
        guard !payload.urls.isEmpty else { throw OpenCodeRedeemError.unreachable }

        let session = makeSession(timeout: 15)
        defer { session.finishTasksAndInvalidate() }

        let result: Result<OpenCodeRedeemResult, OpenCodeRedeemError> = await withTaskGroup(of: RedeemOutcome.self) { group in
            for origin in payload.urls {
                group.addTask {
                    await Self.redeemSingle(origin: origin, code: payload.code, session: session)
                }
            }

            var sawExpired = false
            var sawTooOld = false
            var sawInvalidResponse = false

            for await outcome in group {
                switch outcome {
                case .success(let value):
                    group.cancelAll()
                    return .success(value)
                case .failure(let error):
                    switch error {
                    case .expiredOrUsed: sawExpired = true
                    case .serverTooOld: sawTooOld = true
                    case .invalidResponse: sawInvalidResponse = true
                    case .unreachable: break
                    }
                }
            }

            if sawExpired { return .failure(.expiredOrUsed) }
            if sawTooOld { return .failure(.serverTooOld) }
            if sawInvalidResponse { return .failure(.invalidResponse) }
            return .failure(.unreachable)
        }
        return try result.get()
    }

    private static func redeemSingle(
        origin: URL,
        code: String,
        session: URLSession
    ) async -> RedeemOutcome {
        guard let encodedCode = code.addingPercentEncoding(withAllowedCharacters: .urlPathAllowed),
              var components = URLComponents(url: origin, resolvingAgainstBaseURL: false) else {
            return .failure(.unreachable)
        }
        components.path = "/auth/connect/\(encodedCode)"
        guard let url = components.url else { return .failure(.unreachable) }

        var request = URLRequest(url: url)
        request.httpMethod = "GET"
        request.setValue("application/json", forHTTPHeaderField: "Accept")
        request.timeoutInterval = 15

        do {
            let (data, response) = try await session.data(for: request)
            guard let http = response as? HTTPURLResponse else {
                return .failure(.invalidResponse)
            }
            switch http.statusCode {
            case 200:
                guard let parsed = parseRedeemResponse(data) else {
                    return .failure(.invalidResponse)
                }
                return .success(OpenCodeRedeemResult(
                    token: parsed.token,
                    deviceName: parsed.deviceName,
                    winningOrigin: origin
                ))
            case 401:
                return .failure(.expiredOrUsed)
            case 404:
                return .failure(.serverTooOld)
            default:
                return .failure(.unreachable)
            }
        } catch {
            return .failure(.unreachable)
        }
    }

    private static func parseRedeemResponse(_ data: Data) -> (token: String, deviceName: String?)? {
        guard let obj = (try? JSONSerialization.jsonObject(with: data)) as? [String: Any] else {
            return nil
        }
        let body = (obj["data"] as? [String: Any]) ?? obj
        guard let token = body["token"] as? String, !token.isEmpty else {
            return nil
        }
        let rawName = (body["deviceName"] as? String)?.trimmingCharacters(in: .whitespacesAndNewlines)
        let deviceName = rawName?.isEmpty == false ? rawName : nil
        return (token, deviceName)
    }

    // MARK: - 2. Server Info (`GET /api/info`)

    func fetchInfo(
        origin: URL,
        token: String
    ) async -> OpenCodeServerInfo? {
        guard var components = URLComponents(url: origin, resolvingAgainstBaseURL: false) else {
            return nil
        }
        components.path = "/api/info"
        guard let url = components.url else { return nil }

        let session = makeSession(timeout: 10)
        defer { session.finishTasksAndInvalidate() }

        var request = URLRequest(url: url)
        request.httpMethod = "GET"
        request.setValue(Self.basicAuthHeader(token: token), forHTTPHeaderField: "Authorization")
        request.setValue("application/json", forHTTPHeaderField: "Accept")
        request.timeoutInterval = 10

        do {
            let (data, response) = try await session.data(for: request)
            guard let http = response as? HTTPURLResponse, http.statusCode == 200,
                  let obj = (try? JSONSerialization.jsonObject(with: data)) as? [String: Any] else {
                return nil
            }
            let body = (obj["data"] as? [String: Any]) ?? obj
            let rawHost = (body["hostname"] as? String)?.trimmingCharacters(in: .whitespacesAndNewlines)
            let hostname = rawHost?.isEmpty == false ? rawHost : nil
            let rawURLs = body["urls"] as? [String] ?? []
            let urls = OpenCodePairingLink.deduplicateOrigins(
                rawURLs.compactMap { OpenCodePairingLink.normalizeOrigin($0) }
            )
            return OpenCodeServerInfo(hostname: hostname, urls: urls)
        } catch {
            return nil
        }
    }

    // MARK: - 3. Transcription Models (`GET /api/model?types=transcription`)

    /// Tries saved addresses in order and returns the first valid answer without persisting
    /// which address worked.
    func fetchTranscriptionModels(
        urls: [URL],
        token: String
    ) async throws -> [OpenCodeTranscriptionModel] {
        guard !urls.isEmpty else { throw OpenCodeModelsError.unreachable }

        let perAddressTimeout: TimeInterval = urls.count > 1 ? 8 : 12
        let session = makeSession(timeout: perAddressTimeout)
        defer { session.finishTasksAndInvalidate() }

        for origin in urls {
            try Task.checkCancellation()
            guard var components = URLComponents(url: origin, resolvingAgainstBaseURL: false) else {
                continue
            }
            components.path = "/api/model"
            components.queryItems = [URLQueryItem(name: "types", value: "transcription")]
            guard let url = components.url else { continue }

            var request = URLRequest(url: url)
            request.httpMethod = "GET"
            request.setValue(Self.basicAuthHeader(token: token), forHTTPHeaderField: "Authorization")
            request.setValue("application/json", forHTTPHeaderField: "Accept")
            request.timeoutInterval = perAddressTimeout

            do {
                let (data, response) = try await session.data(for: request)
                guard let http = response as? HTTPURLResponse else { continue }
                if http.statusCode == 401 || http.statusCode == 403 {
                    throw OpenCodeModelsError.unauthorized
                }
                guard http.statusCode == 200 else { continue }
                return Self.parseModelsResponse(data)
            } catch let error as OpenCodeModelsError {
                throw error
            } catch is CancellationError {
                throw CancellationError()
            } catch {
                continue
            }
        }
        throw OpenCodeModelsError.unreachable
    }

    static func parseModelsResponse(_ data: Data) -> [OpenCodeTranscriptionModel] {
        let json = try? JSONSerialization.jsonObject(with: data)
        let rawList: [[String: Any]]
        if let array = json as? [[String: Any]] {
            rawList = array
        } else if let dict = json as? [String: Any], let array = dict["data"] as? [[String: Any]] {
            rawList = array
        } else {
            return []
        }

        var seen = Set<String>()
        var models: [OpenCodeTranscriptionModel] = []
        for item in rawList {
            if let enabled = item["enabled"] as? Bool, !enabled {
                continue
            }
            guard let providerID = (item["providerID"] as? String)?.trimmingCharacters(in: .whitespacesAndNewlines),
                  !providerID.isEmpty,
                  let id = (item["id"] as? String)?.trimmingCharacters(in: .whitespacesAndNewlines),
                  !id.isEmpty else {
                continue
            }
            let rawName = (item["name"] as? String)?.trimmingCharacters(in: .whitespacesAndNewlines)
            let name = rawName?.isEmpty == false ? rawName! : id
            let model = OpenCodeTranscriptionModel(providerID: providerID, id: id, name: name)
            if seen.insert(model.compositeID).inserted {
                models.append(model)
            }
        }
        return models
    }

    // MARK: - 4. Transcribe (`POST /api/experimental/generate/transcription`)

    /// Sends WAV audio to the first saved address that answers, within the total timeout
    /// `min(20 + clipDuration, 90)` seconds.
    func transcribe(
        urls: [URL],
        token: String,
        model: OpenCodeTranscriptionModel,
        wavData: Data,
        clipDuration: TimeInterval,
        language: String?
    ) async throws -> OpenCodeTranscriptionResult {
        guard !urls.isEmpty else { throw OpenCodeTranscriptionFailure.unreachable }

        var payload: [String: Any] = [
            "model": [
                "providerID": model.providerID,
                "id": model.id,
            ],
            "audio": [
                "data": wavData.base64EncodedString(),
                "mime": "audio/wav",
            ],
        ]
        if let language, !language.isEmpty {
            payload["language"] = language
        }
        let body = try JSONSerialization.data(withJSONObject: payload)

        let totalBudget = OpenCodeAudioEncoder.timeout(for: clipDuration)
        let deadline = ContinuousClock.now + .seconds(totalBudget)

        var lastFailure: OpenCodeTranscriptionFailure = .unreachable

        for origin in urls {
            try Task.checkCancellation()
            let remaining = Self.secondsRemaining(until: deadline)
            guard remaining > 0.5 else {
                throw OpenCodeTranscriptionFailure.unreachable
            }
            guard var components = URLComponents(url: origin, resolvingAgainstBaseURL: false) else {
                continue
            }
            components.path = "/api/experimental/generate/transcription"
            guard let url = components.url else { continue }

            let session = makeSession(timeout: remaining)
            defer { session.finishTasksAndInvalidate() }

            var request = URLRequest(url: url)
            request.httpMethod = "POST"
            request.httpBody = body
            request.setValue(Self.basicAuthHeader(token: token), forHTTPHeaderField: "Authorization")
            request.setValue("application/json", forHTTPHeaderField: "Content-Type")
            request.setValue("application/json", forHTTPHeaderField: "Accept")
            request.timeoutInterval = remaining

            do {
                let (data, response) = try await session.data(for: request)
                guard let http = response as? HTTPURLResponse else {
                    lastFailure = .failed
                    continue
                }
                if http.statusCode == 200 {
                    guard let result = Self.parseTranscriptionResponse(data) else {
                        Self.log.notice("opencode transcription returned empty text")
                        throw OpenCodeTranscriptionFailure.emptyTranscript
                    }
                    return result
                }
                let classified = Self.classifyHTTPError(statusCode: http.statusCode, body: data)
                Self.log.notice("opencode transcription answered status=\(http.statusCode, privacy: .public)")
                // Terminal application-level failures (auth, balance, bad model, rate limit)
                // won't succeed on an alternate address of the same server.
                switch classified {
                case .balanceOrQuota, .unauthorized, .modelUnavailable, .rateLimited:
                    throw classified
                case .unreachable, .emptyTranscript, .tooLong, .failed:
                    lastFailure = classified
                    continue
                }
            } catch let failure as OpenCodeTranscriptionFailure {
                throw failure
            } catch is CancellationError {
                throw CancellationError()
            } catch {
                lastFailure = .unreachable
                continue
            }
        }

        throw lastFailure
    }

    private static func secondsRemaining(until deadline: ContinuousClock.Instant) -> TimeInterval {
        let diff = deadline - ContinuousClock.now
        let comps = diff.components
        return Double(comps.seconds) + Double(comps.attoseconds) / 1e18
    }

    static func parseTranscriptionResponse(_ data: Data) -> OpenCodeTranscriptionResult? {
        guard let obj = (try? JSONSerialization.jsonObject(with: data)) as? [String: Any] else {
            return nil
        }
        let body = (obj["data"] as? [String: Any]) ?? obj
        guard let text = body["text"] as? String else { return nil }
        let trimmed = text.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else { return nil }
        let rawLanguage = (body["language"] as? String)?.trimmingCharacters(in: .whitespacesAndNewlines)
        let language = rawLanguage?.isEmpty == false ? rawLanguage : nil
        let duration = body["duration"] as? Double
        return OpenCodeTranscriptionResult(text: trimmed, language: language, duration: duration)
    }

    static func classifyHTTPError(statusCode: Int, body: Data) -> OpenCodeTranscriptionFailure {
        let lowerBody = String(decoding: body.prefix(2048), as: UTF8.self).lowercased()
        let billingHints = ["balance", "credit", "payment", "quota", "billing", "insufficient", "subscription", "paid", "plan"]
        let hasBillingHint = billingHints.contains { lowerBody.contains($0) }

        switch statusCode {
        case 401:
            return .unauthorized
        case 402:
            return .balanceOrQuota
        case 403:
            return hasBillingHint ? .balanceOrQuota : .unauthorized
        case 429:
            return hasBillingHint ? .balanceOrQuota : .rateLimited
        case 400, 404, 422:
            return hasBillingHint ? .balanceOrQuota : .modelUnavailable
        default:
            return hasBillingHint ? .balanceOrQuota : .failed
        }
    }
}