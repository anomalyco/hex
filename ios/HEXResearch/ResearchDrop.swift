#if HEX_RESEARCH
import Foundation
import Security

/// Versioned local policies: only the typed projection crosses the network boundary.
/// The receiver must pin each policy's digest before admitting drops that carry it.
nonisolated enum ResearchDrop {
    /// Every upload the user previewed and approved: real-typing drops, and practice drills
    /// while auto-send is off.
    static let policy = "hex-keyboard-zero-prose/v1\nclosed-keyboard-contract;no-media;no-words;preview-required\n"
    static var policyHash: String { ResearchGeometry.sha256(Data(policy.utf8)) }
    /// Practice drills sent while the user keeps typing, without a preview. Only prompt
    /// drills qualify: the app wrote every target, so no personal text can be in them.
    static let drillAutoPolicy = "hex-keyboard-zero-prose/v2\nclosed-keyboard-contract;no-media;no-words;drill-auto-send\n"
    static var drillAutoPolicyHash: String { ResearchGeometry.sha256(Data(drillAutoPolicy.utf8)) }
    /// The receiver's envelope limit (`MAX_ENVELOPE_BYTES`).
    static let maxEnvelopeBytes = 32 * 1024

    struct Envelope: Encodable, Sendable {
        struct Provenance: Encodable, Sendable {
            let collector = "hex-ios-research"
            let collectedDay: String
            let build = "hex-ios-research-v1"
            let participantHash: String
        }
        struct Licence: Encodable, Sendable {
            let kind = "proprietary"
            let source: String
            let trainingAllowed: Bool
        }
        struct Consent: Encodable, Sendable {
            let optIn = true
            let mode: String
            let wordsIncluded = false
            let policyVersion = 1
            let scope: [String]
        }
        struct Screen: Encodable, Sendable {
            let policyHash: String
            let verdict = "allow"
            let scannedBytes: Int
        }
        let schemaVersion = 2
        let dropId: String
        let kind = "keyboard.touch"
        let contentSha256: String
        let payload: KeyboardTouchPayload
        let media: [String] = []
        let provenance: Provenance
        let licence: Licence
        let consent: Consent
        let edgeScreen: Screen
    }

    /// `autoSent` marks a practice drill sent without a preview; it is refused for anything else.
    static func encode(_ payload: KeyboardTouchPayload, split: PromptDrill.Split,
                       participantHash: String, autoSent: Bool = false, now: Date = Date()) throws -> Data {
        guard participantHash.count == 64, participantHash.allSatisfy({ "0123456789abcdef".contains($0) }) else {
            throw ResearchSieve.Failure.invalid
        }
        // A real-typing drop is never sent without a preview.
        guard !autoSent || payload.mode == .promptDrill else { throw ResearchSieve.Failure.invalid }
        // All payload numbers are integers and all keys/strings ASCII, so sortedKeys is RFC 8785.
        let canonical = try payload.json()
        let contentHash = ResearchGeometry.sha256(Data("crucible/drop-payload/v1\n".utf8) + canonical)
        let formatter = DateFormatter()
        formatter.calendar = Calendar(identifier: .gregorian)
        formatter.locale = Locale(identifier: "en_US_POSIX")
        formatter.timeZone = TimeZone(secondsFromGMT: 0)
        formatter.dateFormat = "yyyy-MM-dd"
        let envelope = Envelope(
            dropId: "d_" + UUID().uuidString.replacingOccurrences(of: "-", with: "").lowercased(),
            contentSha256: contentHash, payload: payload,
            provenance: .init(collectedDay: formatter.string(from: now), participantHash: participantHash),
            licence: .init(source: payload.mode == .promptDrill ? "hex-keyboard-drill" : "hex-keyboard-drop",
                           trainingAllowed: split == .train),
            consent: .init(mode: payload.mode == .promptDrill ? "prompt-drill" : "per-drop-previewed",
                           scope: split == .train ? ["train"] : ["eval", "arena"]),
            edgeScreen: .init(policyHash: autoSent ? drillAutoPolicyHash : policyHash, scannedBytes: canonical.count)
        )
        let encoder = JSONEncoder()
        encoder.outputFormatting = [.sortedKeys, .withoutEscapingSlashes]
        let compact = try encoder.encode(envelope)
        guard compact.count <= maxEnvelopeBytes else { throw ResearchSieve.Failure.tooLarge }
        // Nobody reads an auto-sent drill, so it goes compact and fits more words per request.
        if autoSent { return compact }
        encoder.outputFormatting.insert(.prettyPrinted)
        let pretty = try encoder.encode(envelope)
        // Small drops are easier to inspect line by line; the preview always shows the
        // same bytes as the request, including this whitespace choice.
        return pretty.count <= maxEnvelopeBytes ? pretty : compact
    }
}

nonisolated enum ResearchKeychain {
    enum Failure: Error { case unavailable }
    private struct Receiver: Codable {
        let endpoint: String
        let token: String
        /// The label the user confirmed with the receiver; absent for older or manual setups.
        var label: String?
    }
    static func saveReceiver(_ config: ResearchSetupLink.Config) throws {
        let receiver = Receiver(endpoint: config.endpoint.absoluteString, token: config.token, label: config.label)
        let data = try JSONEncoder().encode(receiver)
        // One atomic Keychain item: a failed save cannot pair a new host with an old token.
        try save(String(decoding: data, as: UTF8.self), account: "receiver")
    }
    static func loadReceiver() throws -> (endpoint: String, token: String, label: String?)? {
        if let value = try load("receiver") {
            let receiver = try JSONDecoder().decode(Receiver.self, from: Data(value.utf8))
            return (receiver.endpoint, receiver.token, receiver.label)
        }
        // Preserve receivers configured before setup links were added.
        guard let endpoint = try load("endpoint"), let token = try load("bearer") else { return nil }
        return (endpoint, token, nil)
    }
    /// Where uploads go, for status rows. Never includes the token.
    static func receiverStatus() -> ResearchFlow.Receiver? {
        guard let saved = try? loadReceiver() else { return nil }
        return ResearchFlow.Receiver(endpoint: saved.endpoint, label: saved.label)
    }
    static func load(_ account: String) throws -> String? {
        let query: [String: Any] = [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: "hex.keyboard.research",
            kSecAttrAccount as String: account,
            kSecReturnData as String: true,
            kSecMatchLimit as String: kSecMatchLimitOne,
        ]
        var value: CFTypeRef?
        let status = SecItemCopyMatching(query as CFDictionary, &value)
        if status == errSecItemNotFound { return nil }
        guard status == errSecSuccess, let data = value as? Data else { throw Failure.unavailable }
        return String(data: data, encoding: .utf8)
    }
    static func save(_ value: String, account: String) throws {
        let query: [String: Any] = [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: "hex.keyboard.research",
            kSecAttrAccount as String: account,
        ]
        let attrs: [String: Any] = [
            kSecValueData as String: Data(value.utf8),
            kSecAttrAccessible as String: kSecAttrAccessibleWhenUnlockedThisDeviceOnly,
        ]
        let status = SecItemUpdate(query as CFDictionary, attrs as CFDictionary)
        if status == errSecItemNotFound {
            guard SecItemAdd(query.merging(attrs) { _, new in new } as CFDictionary, nil) == errSecSuccess else { throw Failure.unavailable }
        } else if status != errSecSuccess { throw Failure.unavailable }
    }
    static func participant() throws -> String {
        if let saved = try load("participant") { return saved }
        let random = ResearchGeometry.sha256(Data(UUID().uuidString.utf8))
        try save(random, account: "participant")
        return random
    }
}

nonisolated final class ResearchTransport: NSObject, URLSessionTaskDelegate, Sendable {
    enum Failure: Error, LocalizedError {
        /// `reason` is the receiver's own word for it (`{"error": "unpinned_policy_hash"}`).
        case configuration, refused(Int, reason: String? = nil)
        /// A refusal that would repeat on every retry: a bad token, an unpinned policy, a
        /// malformed or oversized drop. Timeouts, rate limits and server errors are worth retrying.
        var isFinal: Bool {
            switch self {
            case .configuration: true
            case .refused(let status, _): (400..<500).contains(status) && status != 408 && status != 429
            }
        }
        var errorDescription: String? {
            switch self {
            case .configuration: "Save an HTTPS drop endpoint and a write-only token."
            case .refused(let status, let reason):
                "Crucible refused the drop (HTTP \(status)\(reason.map { " · \($0)" } ?? "")). Check the token and pinned policy, or export the JSON."
            }
        }
    }
    static func endpoint(_ value: String) throws -> URL {
        guard let parts = URLComponents(string: value), parts.scheme == "https",
              let host = parts.host, !host.isEmpty, parts.user == nil, parts.password == nil,
              parts.query == nil, parts.fragment == nil,
              parts.percentEncodedPath == "/v1/drops/keyboard.touch", let url = parts.url else { throw Failure.configuration }
        return url
    }
    func send(_ bytes: Data) async throws {
        guard let receiver = try ResearchKeychain.loadReceiver() else { throw Failure.configuration }
        let endpoint = receiver.endpoint, token = receiver.token
        guard !token.isEmpty,
              !token.contains("\r"), !token.contains("\n") else { throw Failure.configuration }
        var request = URLRequest(url: try Self.endpoint(endpoint))
        request.httpMethod = "POST"
        request.setValue("Bearer " + token, forHTTPHeaderField: "Authorization")
        request.setValue("application/json", forHTTPHeaderField: "Content-Type")
        request.httpBody = bytes
        request.timeoutInterval = 30
        let configuration = URLSessionConfiguration.ephemeral
        configuration.httpShouldSetCookies = false
        configuration.urlCache = nil
        let session = URLSession(configuration: configuration, delegate: self, delegateQueue: nil)
        defer { session.invalidateAndCancel() }
        let (body, response) = try await session.data(for: request)
        guard let response = response as? HTTPURLResponse, (200..<300).contains(response.statusCode) else {
            throw Failure.refused((response as? HTTPURLResponse)?.statusCode ?? 0, reason: Self.reason(body))
        }
    }

    /// The receiver's `{"error": "..."}`, cut to at most 256 printable ASCII characters so
    /// a hostile or broken body can't put anything else on screen. Nil when there isn't one.
    static func reason(_ body: Data) -> String? {
        guard body.count <= 4096,
              let object = try? JSONSerialization.jsonObject(with: body) as? [String: Any],
              let error = object["error"] as? String else { return nil }
        let printable = String(String.UnicodeScalarView(error.unicodeScalars.filter { (0x20...0x7E).contains($0.value) }))
        let trimmed = String(printable.trimmingCharacters(in: .whitespaces).prefix(256))
        return trimmed.isEmpty ? nil : trimmed
    }
    /// Never forward credentials or a previewed payload to a redirected destination.
    func urlSession(_ session: URLSession, task: URLSessionTask,
                    willPerformHTTPRedirection response: HTTPURLResponse,
                    newRequest request: URLRequest,
                    completionHandler: @escaping @Sendable (URLRequest?) -> Void) {
        completionHandler(nil)
    }
}
#endif
