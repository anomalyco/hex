import Foundation

/// Static compositor errors. Descriptions never include paths, event payloads or key text.
enum HudFxError: LocalizedError {
    case invalidArguments
    case invalidInput
    case invalidTimeline
    case unreadableMedia
    case writerUnavailable
    case encodeFailed
    case writeFailed
    case processingFailed

    var errorDescription: String? {
        switch self {
        case .invalidArguments: return "hud-fx: invalid arguments"
        case .invalidInput: return "hud-fx: invalid input"
        case .invalidTimeline: return "hud-fx: invalid timeline"
        case .unreadableMedia: return "hud-fx: unreadable media"
        case .writerUnavailable: return "hud-fx: video writer unavailable"
        case .encodeFailed: return "hud-fx: video encode failed"
        case .writeFailed: return "hud-fx: video write failed"
        case .processingFailed: return "hud-fx: compositing failed"
        }
    }
}

struct HudFxVisibility: OptionSet {
    let rawValue: UInt8
    static let camera = HudFxVisibility(rawValue: 1 << 0)
    static let drawing = HudFxVisibility(rawValue: 1 << 1)
    static let clicks = HudFxVisibility(rawValue: 1 << 2)
    static let shortcuts = HudFxVisibility(rawValue: 1 << 3)
}

enum HudFxCodec: String, Decodable {
    case h264
    case hevc
}

enum HudFxCameraFrame: String, Decodable {
    case circle
    case square
    case portrait
}

struct HudFxRgb: Decodable {
    let r: UInt8
    let g: UInt8
    let b: UInt8
}

struct HudFxTheme: Decodable {
    let base: HudFxRgb
    let ink: HudFxRgb
    let danger: HudFxRgb
    let layer: HudFxRgb
}

struct HudFxSpec: Decodable {
    let width: UInt32
    let height: UInt32
    let scale: Double
    let fps: UInt32
    let codec: HudFxCodec
    let quality: Double
    let cameraFrame: HudFxCameraFrame
    let cameraTopPt: Double

    enum CodingKeys: String, CodingKey {
        case width, height, scale, fps, codec, quality
        case cameraFrame = "camera_frame"
        case cameraTopPt = "camera_top_pt"
    }

    init(from decoder: Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        width = try container.decode(UInt32.self, forKey: .width)
        height = try container.decode(UInt32.self, forKey: .height)
        scale = try container.decode(Double.self, forKey: .scale)
        fps = try container.decode(UInt32.self, forKey: .fps)
        codec = try container.decode(HudFxCodec.self, forKey: .codec)
        quality = try container.decode(Double.self, forKey: .quality)
        cameraFrame = try container.decode(HudFxCameraFrame.self, forKey: .cameraFrame)
        cameraTopPt = try container.decodeIfPresent(Double.self, forKey: .cameraTopPt) ?? 48.0
    }
}

struct HudFxCameraSpan: Decodable {
    let startNs: UInt64
    let endNs: UInt64

    enum CodingKeys: String, CodingKey {
        case startNs = "start_ns"
        case endNs = "end_ns"
    }
}

struct HudFxCameraTrack: Decodable {
    let startNs: UInt64
    let spans: [HudFxCameraSpan]

    enum CodingKeys: String, CodingKey {
        case startNs = "start_ns"
        case spans
    }
}

struct HudFxClick: Decodable {
    let x: Double
    let y: Double
    let hostNs: UInt64

    enum CodingKeys: String, CodingKey {
        case x, y
        case hostNs = "host_ns"
    }
}

enum HudFxPhysicalKey: String {
    case a, b, c, d, e, f, g, h, i, j, k, l, m
    case n, o, p, q, r, s, t, u, v, w, x, y, z
    case digit0 = "digit0"
    case digit1 = "digit1"
    case digit2 = "digit2"
    case digit3 = "digit3"
    case digit4 = "digit4"
    case digit5 = "digit5"
    case digit6 = "digit6"
    case digit7 = "digit7"
    case digit8 = "digit8"
    case digit9 = "digit9"
    case minus = "minus"
    case equal = "equal"
    case bracketLeft = "bracket_left"
    case bracketRight = "bracket_right"
    case backslash = "backslash"
    case semicolon = "semicolon"
    case quote = "quote"
    case comma = "comma"
    case period = "period"
    case slash = "slash"
    case grave = "grave"

    var label: String {
        switch self {
        case .minus: return "-"
        case .equal: return "="
        case .bracketLeft: return "["
        case .bracketRight: return "]"
        case .backslash: return "\\"
        case .semicolon: return ";"
        case .quote: return "'"
        case .comma: return ","
        case .period: return "."
        case .slash: return "/"
        case .grave: return "`"
        case .digit0: return "0"
        case .digit1: return "1"
        case .digit2: return "2"
        case .digit3: return "3"
        case .digit4: return "4"
        case .digit5: return "5"
        case .digit6: return "6"
        case .digit7: return "7"
        case .digit8: return "8"
        case .digit9: return "9"
        default:
            return rawValue.uppercased()
        }
    }
}

enum HudFxSpecialKey: String {
    case escape = "escape"
    case tab = "tab"
    case returnKey = "return"
    case keypadEnter = "keypad_enter"
    case deleteKey = "delete"
    case forwardDelete = "forward_delete"
    case up = "up"
    case down = "down"
    case left = "left"
    case right = "right"
    case home = "home"
    case end = "end"
    case pageUp = "page_up"
    case pageDown = "page_down"
    case f1 = "f1"
    case f2 = "f2"
    case f3 = "f3"
    case f4 = "f4"
    case f5 = "f5"
    case f6 = "f6"
    case f7 = "f7"
    case f8 = "f8"
    case f9 = "f9"
    case f10 = "f10"
    case f11 = "f11"
    case f12 = "f12"

    var label: String {
        switch self {
        case .escape: return "Esc"
        case .tab: return "⇥"
        case .returnKey: return "↩"
        case .keypadEnter: return "↩"
        case .deleteKey: return "⌫"
        case .forwardDelete: return "⌦"
        case .up: return "↑"
        case .down: return "↓"
        case .left: return "←"
        case .right: return "→"
        case .home: return "Home"
        case .end: return "End"
        case .pageUp: return "PgUp"
        case .pageDown: return "PgDn"
        case .f1: return "F1"
        case .f2: return "F2"
        case .f3: return "F3"
        case .f4: return "F4"
        case .f5: return "F5"
        case .f6: return "F6"
        case .f7: return "F7"
        case .f8: return "F8"
        case .f9: return "F9"
        case .f10: return "F10"
        case .f11: return "F11"
        case .f12: return "F12"
        }
    }
}

enum HudFxShortcutKey: Decodable {
    case physical(HudFxPhysicalKey)
    case special(HudFxSpecialKey)

    init(from decoder: Decoder) throws {
        let container = try decoder.singleValueContainer()
        let raw = try container.decode(String.self)
        if let key = HudFxPhysicalKey(rawValue: raw) {
            self = .physical(key)
        } else if let key = HudFxSpecialKey(rawValue: raw) {
            self = .special(key)
        } else {
            throw HudFxError.invalidTimeline
        }
    }

    var label: String {
        switch self {
        case .physical(let key): return key.label
        case .special(let key): return key.label
        }
    }
}

enum HudFxShortcutKind: String, Decodable {
    case chord
    case special
}

struct HudFxShortcut: Decodable {
    let kind: HudFxShortcutKind
    let key: HudFxShortcutKey
    let command: Bool
    let control: Bool
    let shift: Bool
    let option: Bool

    enum CodingKeys: String, CodingKey {
        case kind, key, command, control, shift, option
    }

    init(from decoder: Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        kind = try container.decode(HudFxShortcutKind.self, forKey: .kind)
        key = try container.decode(HudFxShortcutKey.self, forKey: .key)
        command = try container.decodeIfPresent(Bool.self, forKey: .command) ?? false
        control = try container.decodeIfPresent(Bool.self, forKey: .control) ?? false
        shift = try container.decodeIfPresent(Bool.self, forKey: .shift) ?? false
        option = try container.decodeIfPresent(Bool.self, forKey: .option) ?? false
    }

    func validate() throws {
        switch kind {
        case .chord:
            guard case .physical = key else { throw HudFxError.invalidTimeline }
            guard command || control else { throw HudFxError.invalidTimeline }
        case .special:
            guard case .special = key else { throw HudFxError.invalidTimeline }
        }
    }

    var label: String {
        var label = ""
        if control { label += "⌃" }
        if option { label += "⌥" }
        if shift { label += "⇧" }
        if command { label += "⌘" }
        return label + key.label
    }
}

struct HudFxKey: Decodable {
    let shortcut: HudFxShortcut
    let hostNs: UInt64

    enum CodingKeys: String, CodingKey {
        case shortcut
        case hostNs = "host_ns"
    }
}

struct HudFxStroke: Decodable {
    let points: [[Double]]
    let hostNs: UInt64
    let ttlMs: UInt64

    enum CodingKeys: String, CodingKey {
        case points
        case hostNs = "host_ns"
        case ttlMs = "ttl_ms"
    }
}

struct HudFxEffects: Decodable {
    let clicks: [HudFxClick]
    let keys: [HudFxKey]
    let strokes: [HudFxStroke]

    enum CodingKeys: String, CodingKey {
        case clicks, keys, strokes
    }

    init(from decoder: Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        clicks = try container.decodeIfPresent([HudFxClick].self, forKey: .clicks) ?? []
        keys = try container.decodeIfPresent([HudFxKey].self, forKey: .keys) ?? []
        strokes = try container.decodeIfPresent([HudFxStroke].self, forKey: .strokes) ?? []
    }
}

struct HudFxTimeline: Decodable {
    let version: UInt32
    let cleanStartNs: UInt64
    let spec: HudFxSpec
    let theme: HudFxTheme
    let camera: HudFxCameraTrack?
    let effects: HudFxEffects

    enum CodingKeys: String, CodingKey {
        case version
        case cleanStartNs = "clean_start_ns"
        case spec, theme, camera, effects
    }

    static func decode(data: Data) throws -> HudFxTimeline {
        let timeline: HudFxTimeline
        do {
            timeline = try JSONDecoder().decode(HudFxTimeline.self, from: data)
        } catch let error as HudFxError {
            throw error
        } catch {
            throw HudFxError.invalidTimeline
        }
        try timeline.validate()
        return timeline
    }

    func validate() throws {
        guard version == 1 else { throw HudFxError.invalidTimeline }
        guard spec.width >= 2, spec.height >= 2,
              spec.width % 2 == 0, spec.height % 2 == 0 else {
            throw HudFxError.invalidTimeline
        }
        guard spec.scale.isFinite, spec.scale > 0,
              spec.fps > 0,
              spec.quality.isFinite, spec.quality >= 0, spec.quality <= 1,
              spec.cameraTopPt.isFinite, spec.cameraTopPt >= 0 else {
            throw HudFxError.invalidTimeline
        }
        if let camera {
            var previousEnd: UInt64?
            for span in camera.spans {
                guard span.startNs >= camera.startNs, span.startNs < span.endNs else {
                    throw HudFxError.invalidTimeline
                }
                if let previousEnd {
                    guard span.startNs >= previousEnd else { throw HudFxError.invalidTimeline }
                }
                previousEnd = span.endNs
            }
        }
        for click in effects.clicks {
            guard click.x.isFinite, click.y.isFinite else { throw HudFxError.invalidTimeline }
        }
        for key in effects.keys {
            try key.shortcut.validate()
        }
        for stroke in effects.strokes {
            guard !stroke.points.isEmpty else { throw HudFxError.invalidTimeline }
            for point in stroke.points {
                guard point.count == 2, point[0].isFinite, point[1].isFinite else {
                    throw HudFxError.invalidTimeline
                }
            }
        }
    }
}

func hudFxHostDeltaSeconds(hostNs: UInt64, cleanStartNs: UInt64) -> Double {
    if hostNs >= cleanStartNs {
        return Double(hostNs - cleanStartNs) / 1_000_000_000.0
    }
    return -Double(cleanStartNs - hostNs) / 1_000_000_000.0
}
