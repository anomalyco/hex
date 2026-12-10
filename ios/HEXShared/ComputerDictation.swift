import Foundation

/// Labs › Transcribe on my computer: a dictation's recording goes to Hex on the person's own
/// computer (paired with `hex phones pair`, Labs › Phones can dictate through this computer
/// there) over their tailnet or home network, and its text comes back. The computer answers on
/// the model it already holds, after its own dictations. When it can't, the iPhone transcribes
/// the recording itself, or, with Use only my computer, says so; that setting also keeps the
/// keyboard from loading a speech model, which is what a keyboard short of memory needs. The
/// recording is sent once and kept nowhere new. Protocol: desktop Hex's `docs/phones.md`.
nonisolated struct ComputerDictationSettings {
    static let enabledKey = "experiments.computerDictation"
    static let onlyKey = "experiments.computerDictation.only"
    static let urlKey = "experiments.computerDictation.url"
    static let tokenKey = "experiments.computerDictation.token"
    static let offerKey = "experiments.computerDictation.offer"

    private let defaults: UserDefaults?

    init(defaults: UserDefaults? = KeyboardBridge.sharedDefaults) {
        self.defaults = defaults
    }

    var isEnabled: Bool {
        get { defaults?.bool(forKey: Self.enabledKey) ?? false }
        nonmutating set { defaults?.set(newValue, forKey: Self.enabledKey) }
    }

    /// Use only my computer.
    var onlyComputer: Bool {
        get { defaults?.bool(forKey: Self.onlyKey) ?? false }
        nonmutating set { defaults?.set(newValue, forKey: Self.onlyKey) }
    }

    var computer: PairedComputer? {
        guard let url = defaults?.string(forKey: Self.urlKey),
              let token = defaults?.string(forKey: Self.tokenKey),
              ComputerAddress.problem(url) == nil else { return nil }
        return PairedComputer(url: url, token: token)
    }

    /// Where a dictation goes now: the paired computer while the lab is on.
    var activeComputer: PairedComputer? { isEnabled ? computer : nil }

    /// With Use only my computer and a computer to send to, the keyboard loads no model.
    var skipsLocalModel: Bool { onlyComputer && activeComputer != nil }

    func save(_ computer: PairedComputer) {
        defaults?.set(computer.url, forKey: Self.urlKey)
        defaults?.set(computer.token, forKey: Self.tokenKey)
    }

    func forget() {
        defaults?.removeObject(forKey: Self.urlKey)
        defaults?.removeObject(forKey: Self.tokenKey)
    }

    /// A QR code's link opened in Hex, waiting in Labs for the person to tap Pair.
    var offer: PairingOffer? {
        get { defaults?.string(forKey: Self.offerKey).flatMap(PairingOffer.init(link:)) }
        nonmutating set { defaults?.set(newValue?.link, forKey: Self.offerKey) }
    }
}

nonisolated struct PairedComputer: Equatable, Sendable {
    let url: String
    let token: String

    var host: String { URLComponents(string: url)?.host ?? url }
}

/// The address and one-time code `hex phones pair` shows, typed or from its QR code's
/// `hex-pair://v1` link.
nonisolated struct PairingOffer: Equatable, Sendable {
    let url: String
    let code: String

    init(url: String, code: String) {
        self.url = url
        self.code = code
    }

    init?(link: String) {
        guard let components = URLComponents(string: link.trimmingCharacters(in: .whitespaces)),
              components.scheme == "hex-pair", components.host == "v1",
              let url = components.queryItems?.first(where: { $0.name == "url" })?.value,
              let code = components.queryItems?.first(where: { $0.name == "code" })?.value,
              !code.isEmpty, ComputerAddress.problem(url) == nil else { return nil }
        self.init(url: url, code: code)
    }

    var link: String {
        var components = URLComponents()
        components.scheme = "hex-pair"
        components.host = "v1"
        components.queryItems = [URLQueryItem(name: "url", value: url), URLQueryItem(name: "code", value: code)]
        return components.string ?? ""
    }
}

nonisolated enum ComputerAddress {
    enum Problem: Equatable { case notAnAddress, unencrypted }

    /// Nil when the iPhone may send dictation to `url`: https to any host, or http only to a
    /// tailnet or private network address written as numbers.
    static func problem(_ url: String) -> Problem? {
        guard let components = URLComponents(string: url.trimmingCharacters(in: .whitespaces)),
              let scheme = components.scheme?.lowercased(),
              let host = components.host, !host.isEmpty,
              components.user == nil, components.query == nil, components.fragment == nil,
              components.path.trimmingCharacters(in: CharacterSet(charactersIn: "/")).isEmpty
        else { return .notAnAddress }
        switch scheme {
        case "https": return nil
        case "http": return privateLiteral(host.trimmingCharacters(in: CharacterSet(charactersIn: "[]"))) ? nil : .unencrypted
        default: return .notAnAddress
        }
    }

    static func normalize(_ url: String) -> String {
        var url = url.trimmingCharacters(in: .whitespaces)
        while url.hasSuffix("/") { url.removeLast() }
        return url
    }

    /// 100.64/10 and fd7a:115c:a1e0::/48 (tailnet), 10/8, 172.16/12, 192.168/16 and fc00::/7.
    static func privateLiteral(_ host: String) -> Bool {
        let octets = host.split(separator: ".", omittingEmptySubsequences: false).map { UInt8($0) }
        if octets.count == 4, octets.allSatisfy({ $0 != nil }) {
            let a = octets[0]!, b = octets[1]!
            return a == 10 || (a == 172 && (16...31).contains(b)) || (a == 192 && b == 168)
                || (a == 100 && (64...127).contains(b))
        }
        guard host.contains(":") else { return false }
        var address = in6_addr()
        guard inet_pton(AF_INET6, host, &address) == 1 else { return false }
        return withUnsafeBytes(of: address) { ($0[0] & 0xfe) == 0xfc }
    }
}

/// One HTTP exchange, replaceable in tests.
nonisolated protocol ComputerTransport: Sendable {
    func send(_ request: URLRequest) async throws -> (status: Int, body: Data)
}

nonisolated struct SessionTransport: ComputerTransport {
    /// How long to wait for the computer before the iPhone dictates itself.
    static let connectTimeout: TimeInterval = 1.5

    func send(_ request: URLRequest) async throws -> (status: Int, body: Data) {
        let configuration = URLSessionConfiguration.ephemeral
        configuration.timeoutIntervalForRequest = Self.connectTimeout
        configuration.timeoutIntervalForResource = request.timeoutInterval
        configuration.waitsForConnectivity = false
        let session = URLSession(configuration: configuration)
        defer { session.finishTasksAndInvalidate() }
        let (data, response) = try await session.data(for: request)
        return ((response as? HTTPURLResponse)?.statusCode ?? 0, data)
    }
}

nonisolated enum ComputerResult: Equatable, Sendable {
    case text(String)
    /// The computer removed this iPhone (`hex phones revoke`).
    case unpaired
    /// No answer, a busy engine, or another refusal.
    case unavailable
}

nonisolated enum ComputerPairing: Equatable, Sendable {
    case paired(PairedComputer)
    case wrongCode
    case noCode
    case unreachable
}

nonisolated struct ComputerClient: Sendable {
    /// The longest clip the computer takes in one piece (30 s), as 16 kHz 16-bit WAV.
    static let maxClipBytes = 44 + 30 * 16_000 * 2
    /// Behind the computer's own dictation, a clip waits up to 20 s for its engine.
    static let clipTimeout: TimeInterval = 25

    let transport: any ComputerTransport

    init(transport: any ComputerTransport = SessionTransport()) {
        self.transport = transport
    }

    func pair(_ offer: PairingOffer, name: String) async -> ComputerPairing {
        let base = ComputerAddress.normalize(offer.url)
        guard let url = URL(string: base + "/pair"),
              let body = try? JSONSerialization.data(withJSONObject: ["code": offer.code, "name": name]) else {
            return .unreachable
        }
        var request = URLRequest(url: url, timeoutInterval: 10)
        request.httpMethod = "POST"
        request.setValue("application/json", forHTTPHeaderField: "Content-Type")
        request.httpBody = body
        guard let (status, data) = try? await transport.send(request) else { return .unreachable }
        let json = (try? JSONSerialization.jsonObject(with: data)) as? [String: Any]
        if status == 200, let token = json?["token"] as? String {
            return .paired(PairedComputer(url: base, token: token))
        }
        switch json?["code"] as? String {
        case "pairing-code-wrong": return .wrongCode
        case "pairing-not-started": return .noCode
        default: return .unreachable
        }
    }

    /// Sends a 16 kHz mono WAV recording of at most 30 s.
    func transcribe(wav: Data, on computer: PairedComputer) async -> ComputerResult {
        guard wav.count <= Self.maxClipBytes, let url = URL(string: computer.url + "/transcriptions") else {
            return .unavailable
        }
        var request = URLRequest(url: url, timeoutInterval: Self.clipTimeout)
        request.httpMethod = "POST"
        request.setValue("Bearer \(computer.token)", forHTTPHeaderField: "Authorization")
        request.setValue("audio/wav", forHTTPHeaderField: "Content-Type")
        request.httpBody = wav
        guard let (status, data) = try? await transport.send(request) else { return .unavailable }
        switch status {
        case 200:
            let json = (try? JSONSerialization.jsonObject(with: data)) as? [String: Any]
            return (json?["transcript"] as? String).map(ComputerResult.text) ?? .unavailable
        case 401: return .unpaired
        default: return .unavailable
        }
    }
}

/// Use only my computer, and the computer couldn't take the dictation.
nonisolated enum ComputerDictationError: HexDescribedError {
    case unreachable
    case unpaired

    var errorDescription: String? {
        switch self {
        case .unreachable: String(localized: "Couldn’t reach your computer. Try again.")
        case .unpaired: String(localized: "Your computer removed this iPhone. Pair it again in Labs.")
        }
    }
}

/// The recording on the paired computer, or nil to transcribe it here. Throws only with Use
/// only my computer, when the computer can't take it.
nonisolated enum ComputerDictation {
    static func transcribe(
        _ url: URL,
        settings: ComputerDictationSettings = ComputerDictationSettings(),
        client: ComputerClient = ComputerClient()
    ) async throws -> String? {
        guard let computer = settings.activeComputer else { return nil }
        let wav = (try? Data(contentsOf: url, options: .mappedIfSafe)) ?? Data()
        let result = wav.isEmpty ? .unavailable : await client.transcribe(wav: wav, on: computer)
        switch result {
        case .text(let text): return text
        case .unpaired where settings.onlyComputer: throw ComputerDictationError.unpaired
        case .unavailable where settings.onlyComputer: throw ComputerDictationError.unreachable
        case .unpaired, .unavailable: return nil
        }
    }
}
