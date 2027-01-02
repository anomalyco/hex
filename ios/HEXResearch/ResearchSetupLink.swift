#if HEX_RESEARCH
import Foundation
import Observation

/// Parsing never touches Keychain or the network.
nonisolated enum ResearchSetupLink {
    struct Config: Identifiable, Equatable, Sendable {
        let id = UUID()
        let endpoint: URL
        let token: String
        let label: String?
        var maskedToken: String { "••••" + token.suffix(4) }

        fileprivate init(endpoint: URL, token: String, label: String?) {
            self.endpoint = endpoint
            self.token = token
            self.label = label
        }
    }

    enum Failure: Error, LocalizedError {
        case link, endpoint, token, label

        var errorDescription: String? {
            switch self {
            case .link: "Use a hexresearch://configure link with endpoint, token and an optional label."
            case .endpoint: "Use the exact HTTPS receiver URL ending in /v1/drops/keyboard.touch, without credentials, a query or a fragment."
            case .token: "Use a write-only token with 16–256 printable ASCII characters and no spaces."
            case .label: "Use a label of 1–32 letters, numbers, dots, underscores or hyphens."
            }
        }
    }

    static func parse(_ url: URL) -> Result<Config, Failure> {
        guard let parts = URLComponents(url: url, resolvingAgainstBaseURL: false),
              parts.scheme == "hexresearch", parts.host == "configure",
              parts.user == nil, parts.password == nil, parts.port == nil,
              parts.path.isEmpty, parts.fragment == nil,
              let items = parts.queryItems,
              items.allSatisfy({ ["endpoint", "token", "label"].contains($0.name) }),
              Set(items.map(\.name)).count == items.count,
              let endpoint = items.first(where: { $0.name == "endpoint" })?.value,
              let token = items.first(where: { $0.name == "token" })?.value else {
            return .failure(.link)
        }
        if items.contains(where: { $0.name == "label" && $0.value == nil }) {
            return .failure(.label)
        }
        return config(endpoint: endpoint, token: token,
                      label: items.first(where: { $0.name == "label" })?.value)
    }

    static func config(endpoint: String, token: String, label: String? = nil) -> Result<Config, Failure> {
        guard let url = try? ResearchTransport.endpoint(endpoint) else { return .failure(.endpoint) }
        let token = token.trimmingCharacters(in: .whitespacesAndNewlines)
        guard (16...256).contains(token.utf8.count),
              token.utf8.allSatisfy({ (33...126).contains($0) }) else { return .failure(.token) }
        if let label {
            let allowed = "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789._-"
            guard (1...32).contains(label.utf8.count), label.allSatisfy({ allowed.contains($0) }) else {
                return .failure(.label)
            }
        }
        return .success(Config(endpoint: url, token: token, label: label))
    }
}

/// The only setup-link write path is an explicit confirmation of the displayed ID.
/// A second link cannot replace credentials underneath an open confirmation.
@MainActor @Observable
final class ResearchSetupConfirmation {
    private(set) var pending: ResearchSetupLink.Config?
    private(set) var error: String?
    private let save: (ResearchSetupLink.Config) throws -> Void

    init(save: @escaping (ResearchSetupLink.Config) throws -> Void = ResearchKeychain.saveReceiver) {
        self.save = save
    }

    func open(_ url: URL) {
        guard pending == nil else { return }
        switch ResearchSetupLink.parse(url) {
        case .success(let config):
            pending = config
            error = nil
        case .failure(let failure):
            error = failure.localizedDescription
        }
    }

    func cancel() {
        pending = nil
        error = nil
    }

    @discardableResult
    func confirm(_ id: UUID) -> Bool {
        guard let config = pending, config.id == id else { return false }
        do {
            try save(config)
            cancel()
            return true
        } catch {
            self.error = "Couldn’t save the receiver. Unlock this iPhone and try again."
            return false
        }
    }
}
#endif