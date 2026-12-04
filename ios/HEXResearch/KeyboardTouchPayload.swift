#if HEX_RESEARCH
import Foundation
import CryptoKit

/// Closed, zero-prose projection of Crucible src/core/keyboard.ts.
/// Strings are enums or hashes. Never add a field holding input text to these types.
nonisolated struct KeyboardTouchPayload: Codable, Sendable {
    enum Mode: String, Codable { case realDropFeatures = "real_drop_features", promptDrill = "prompt_drill" }
    enum LanguageCode: String, Codable, CaseIterable {
        case en, es, de, fr, nb, pt, it, nl, sv, da, fi, other
        init(log: String?) { self = Self(rawValue: log ?? "") ?? .other }
    }
    struct Device: Codable, Sendable {
        enum Family: String, Codable { case phone, tablet, desktop, other }
        enum Platform: String, Codable { case ios }
        enum Pointer: String, Codable { case touch }
        var platform: Platform = .ios
        var pointerType: Pointer = .touch
        var family: Family = .phone
        var hz: Int = 60
    }
    struct Language: Codable, Sendable {
        struct Switch: Codable, Sendable {
            enum Via: String, Codable { case spaceSwipe = "space_swipe", globe, autoDetect = "auto_detect" }
            var atRelMs: Int
            var via: Via
            var to: LanguageCode
        }
        var primary: LanguageCode
        var partner: LanguageCode?
        var switches: [Switch] = []
    }
    struct Layout: Codable, Equatable, Sendable {
        struct Key: Codable, Equatable, Sendable {
            var id: Int
            var x: Int
            var y: Int
            var width: Int
            var height: Int
        }
        var layoutHash: String
        var keys: [Key]
    }
    struct Touch: Codable, Sendable {
        enum Phase: String, Codable { case began, moved, ended, cancelled }
        var phase: Phase
        var x: Int
        var y: Int
        var r: Int?
        var tRelMs: Int
        var layoutHash: String
        var resolvedKeyId: Int
        var underKeyId: Int?
    }
    struct Event: Codable, Sendable {
        enum Interaction: String, Codable { case tap, swipe }
        struct Swipe: Codable, Sendable {
            var pointCount: Int
            var decodeUs: Int
            var chosenRank: Rank
            var topScore: Int?
            var margin: Int?
        }
        enum Rank: Codable, Equatable, Sendable {
            case hit(Int), miss
            init(from decoder: Decoder) throws {
                let c = try decoder.singleValueContainer()
                if let n = try? c.decode(Int.self), (1...4).contains(n) { self = .hit(n) }
                else if try c.decode(String.self) == "miss" { self = .miss }
                else { throw ResearchSieve.Failure.invalid }
            }
            func encode(to encoder: Encoder) throws {
                var c = encoder.singleValueContainer()
                switch self { case .hit(let n): try c.encode(n); case .miss: try c.encode("miss") }
            }
        }
        struct Autocorrect: Codable, Sendable {
            enum Revert: String, Codable { case backspace, stripRevert = "strip_revert", retype }
            var triggered: Bool
            var undone: Bool
            var revertedVia: Revert?
            var editDist: Int
            var keyDist: Int
            var fromInDict: Bool
            var toInDict: Bool
            var decodeUs: Int?
        }
        struct VocabIndex: Codable, Sendable {
            var vocabSha256: String
            var targetIdx: Int
            var committedIdx: Int
            var top4Idx: [Int]
            var prevWordIdx: Int?
        }
        var interaction: Interaction = .tap
        var touches: [Touch] = []
        var swipe: Swipe?
        var autocorrect: Autocorrect?
        var vocabRef: VocabIndex?
    }
    enum Kind: String, Codable { case keyboardTouch = "keyboard.touch" }
    var kind: Kind = .keyboardTouch
    var mode: Mode = .realDropFeatures
    var device: Device
    var language: Language
    var layouts: [Layout]
    var events: [Event]

    func json(pretty: Bool = false) throws -> Data {
        guard (1...16).contains(layouts.count), (1...200).contains(events.count),
              language.switches.count <= 64, (15...500).contains(device.hz),
              events.allSatisfy({ $0.touches.count <= 512 && (($0.vocabRef != nil) == (mode == .promptDrill)) })
        else { throw ResearchSieve.Failure.tooLarge }
        let encoder = JSONEncoder()
        encoder.outputFormatting = pretty ? [.sortedKeys, .prettyPrinted, .withoutEscapingSlashes] : [.sortedKeys, .withoutEscapingSlashes]
        let bytes = try encoder.encode(self)
        guard bytes.count <= (pretty ? 100_000 : 30 * 1024) else { throw ResearchSieve.Failure.tooLarge }
        return bytes
    }
}

nonisolated enum ResearchGeometry {
    static func keyID(_ text: String?) -> Int {
        guard let text else { return 255 }
        let controls = ["shift", "delete", "space", "return", "hex", "globe", "layer:numbers",
                        "layer:symbols", "layer:letters", "emoji", "dismiss"]
        if let i = controls.firstIndex(of: text) { return 240 + i }
        if text.unicodeScalars.count == 1, let n = text.unicodeScalars.first?.value, (32..<127).contains(n) { return Int(n) }
        let extras = Array("áàâäãåæçéèêëíìîïñóòôöõøúùûüýÿßœ€£¥¢§°¿¡«»‘’“”–—…•").map(String.init)
        return extras.firstIndex(of: text).map { 128 + $0 } ?? 255
    }

    /// Exactly JSON.stringify(keys) in the bridge's id,x,y,width,height insertion order.
    static func hash(_ keys: [KeyboardTouchPayload.Layout.Key]) -> String {
        let json = "[" + keys.map {
            "{\"id\":\($0.id),\"x\":\($0.x),\"y\":\($0.y),\"width\":\($0.width),\"height\":\($0.height)}"
        }.joined(separator: ",") + "]"
        var hash: UInt64 = 0xcbf29ce484222325
        for byte in json.utf8 { hash = (hash ^ UInt64(byte)) &* 0x100000001b3 }
        return String(format: "%016llx", hash)
    }

    static func sha256(_ data: Data) -> String {
        SHA256.hash(data: data).map { String(format: "%02x", $0) }.joined()
    }
}
#endif
