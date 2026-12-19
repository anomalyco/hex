import Foundation

/// Decoded payload from an OpenCode pairing QR code or link.
/// Never log `code` or raw link fragments.
nonisolated struct OpenCodePairingPayload: Equatable, Sendable {
    let code: String
    let urls: [URL]
    let name: String?

    var displayName: String {
        if let name, !name.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
            return name.trimmingCharacters(in: .whitespacesAndNewlines)
        }
        if let host = urls.first?.host, !host.isEmpty {
            return host
        }
        return String(localized: "OpenCode")
    }
}

nonisolated enum OpenCodePairingLinkError: Error, Equatable, Sendable {
    case invalidFormat
    case missingCode
    case noReachableAddresses
}

/// Decodes all four OpenCode pairing formats:
/// 1. `https://opencode.ai/pair#<base64url of JSON>`
/// 2. Raw JSON `{"code":"...","urls":["..."],"name":"optional"}`
/// 3. `opencode://pair?code=...&url=...&url=...&name=...` or `opencode-ios://pair?...`
/// 4. `http(s)://host[:port]/auth/connect/<code>`
nonisolated enum OpenCodePairingLink {

    private struct JSONPayload: Decodable {
        let code: String?
        let urls: [String]?
        let name: String?
    }

    static func decode(_ raw: String) throws -> OpenCodePairingPayload {
        let trimmed = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else { throw OpenCodePairingLinkError.invalidFormat }

        // (b) Raw JSON object
        if trimmed.hasPrefix("{") {
            return try decodeJSON(Data(trimmed.utf8))
        }

        guard let components = URLComponents(string: trimmed),
              let scheme = components.scheme?.lowercased() else {
            throw OpenCodePairingLinkError.invalidFormat
        }

        // (c) opencode://pair?... or opencode-ios://pair?...
        if scheme == "opencode" || scheme == "opencode-ios" {
            let host = components.host?.lowercased() ?? ""
            let path = components.path.lowercased().trimmingCharacters(in: CharacterSet(charactersIn: "/"))
            guard host == "pair" || (host.isEmpty && path == "pair") else {
                throw OpenCodePairingLinkError.invalidFormat
            }
            let items = components.queryItems ?? []
            let rawCode = items.first(where: { $0.name == "code" })?.value
            let code = try validateCode(rawCode)
            let rawURLs = items.filter { $0.name == "url" }.compactMap(\.value)
            guard !rawURLs.isEmpty else { throw OpenCodePairingLinkError.noReachableAddresses }
            let origins = deduplicateOrigins(rawURLs.compactMap { normalizeOrigin($0) })
            guard !origins.isEmpty else { throw OpenCodePairingLinkError.noReachableAddresses }
            let name = cleanedName(items.first(where: { $0.name == "name" })?.value)
            return OpenCodePairingPayload(code: code, urls: origins, name: name)
        }

        guard scheme == "http" || scheme == "https" else {
            throw OpenCodePairingLinkError.invalidFormat
        }

        // (a) https://opencode.ai/pair#<base64url of JSON>
        if let fragment = components.fragment, !fragment.isEmpty {
            let host = components.host?.lowercased() ?? ""
            let path = components.path.lowercased().trimmingCharacters(in: CharacterSet(charactersIn: "/"))
            if host == "opencode.ai", path == "pair" {
                let decodedFragment = fragment.removingPercentEncoding ?? fragment
                guard let data = decodeBase64URL(decodedFragment) else {
                    throw OpenCodePairingLinkError.invalidFormat
                }
                return try decodeJSON(data)
            }
        }

        // (d) http(s)://host[:port]/auth/connect/<code>
        let pathParts = components.path.split(separator: "/", omittingEmptySubsequences: true)
        if pathParts.count == 3,
           pathParts[0].lowercased() == "auth",
           pathParts[1].lowercased() == "connect" {
            let rawCode = String(pathParts[2])
            let code = try validateCode(rawCode)
            guard let origin = normalizeOrigin(trimmed) else {
                throw OpenCodePairingLinkError.noReachableAddresses
            }
            let name = cleanedName(components.queryItems?.first(where: { $0.name == "name" })?.value)
            return OpenCodePairingPayload(code: code, urls: [origin], name: name)
        }

        throw OpenCodePairingLinkError.invalidFormat
    }

    private static func decodeJSON(_ data: Data) throws -> OpenCodePairingPayload {
        let payload: JSONPayload
        do {
            payload = try JSONDecoder().decode(JSONPayload.self, from: data)
        } catch {
            throw OpenCodePairingLinkError.invalidFormat
        }
        let code = try validateCode(payload.code)
        let rawURLs = payload.urls ?? []
        guard !rawURLs.isEmpty else { throw OpenCodePairingLinkError.noReachableAddresses }
        let origins = deduplicateOrigins(rawURLs.compactMap { normalizeOrigin($0) })
        guard !origins.isEmpty else { throw OpenCodePairingLinkError.noReachableAddresses }
        return OpenCodePairingPayload(code: code, urls: origins, name: cleanedName(payload.name))
    }

    private static func validateCode(_ raw: String?) throws -> String {
        guard let raw else { throw OpenCodePairingLinkError.missingCode }
        let code = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !code.isEmpty else { throw OpenCodePairingLinkError.missingCode }
        let disallowed = CharacterSet.whitespacesAndNewlines
            .union(.controlCharacters)
            .union(CharacterSet(charactersIn: "/?#\\"))
        guard code.rangeOfCharacter(from: disallowed) == nil else {
            throw OpenCodePairingLinkError.invalidFormat
        }
        return code
    }

    private static func cleanedName(_ raw: String?) -> String? {
        guard let raw else { return nil }
        let trimmed = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        return trimmed.isEmpty ? nil : trimmed
    }

    private static func decodeBase64URL(_ input: String) -> Data? {
        let cleaned = input
            .trimmingCharacters(in: .whitespacesAndNewlines)
            .replacingOccurrences(of: "-", with: "+")
            .replacingOccurrences(of: "_", with: "/")
        guard !cleaned.isEmpty else { return nil }
        let remainder = cleaned.count % 4
        if remainder == 1 { return nil }
        let padded = remainder == 0 ? cleaned : cleaned + String(repeating: "=", count: 4 - remainder)
        return Data(base64Encoded: padded)
    }

    /// Normalizes a server URL to `scheme://host[:port]`, rejecting non-http(s), credentials,
    /// and loopback addresses.
    static func normalizeOrigin(_ raw: String) -> URL? {
        let trimmed = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        guard let components = URLComponents(string: trimmed),
              let scheme = components.scheme?.lowercased(),
              scheme == "http" || scheme == "https",
              let host = components.host, !host.isEmpty,
              components.user == nil, components.password == nil else {
            return nil
        }
        if isLoopbackHost(host) {
            return nil
        }
        var normalized = URLComponents()
        normalized.scheme = scheme
        normalized.host = host
        normalized.port = components.port
        return normalized.url
    }

    static func isLoopbackHost(_ host: String) -> Bool {
        let lowered = host.lowercased().trimmingCharacters(in: CharacterSet(charactersIn: "[]"))
        if lowered == "localhost" || lowered.hasSuffix(".localhost") {
            return true
        }
        if lowered == "::1" || lowered == "::" || lowered == "0.0.0.0" {
            return true
        }
        if lowered.hasPrefix("127.") {
            let octets = lowered.split(separator: ".")
            if octets.count == 4, octets.allSatisfy({ UInt8($0) != nil }) {
                return true
            }
        }
        return false
    }

    static func deduplicateOrigins(_ urls: [URL]) -> [URL] {
        var seen = Set<String>()
        var result: [URL] = []
        for url in urls {
            guard let components = URLComponents(url: url, resolvingAgainstBaseURL: false),
                  let scheme = components.scheme?.lowercased(),
                  let host = components.host?.lowercased() else { continue }
            let defaultPort = (scheme == "https" && components.port == 443)
                || (scheme == "http" && components.port == 80)
            let portPart = (components.port != nil && !defaultPort) ? ":\(components.port!)" : ""
            let key = "\(scheme)://\(host)\(portPart)"
            if seen.insert(key).inserted {
                result.append(url)
            }
        }
        return result
    }
}