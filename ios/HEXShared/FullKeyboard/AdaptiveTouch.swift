import CoreGraphics
import Foundation
import QuartzCore

/// Settings › Labs › Adaptive touch, on until turned off. In the App Group so the app and
/// the keyboard both see the switch and the reset; only quantized bias statistics live in
/// `adaptive-touch-v2.bin`.
struct AdaptiveTouchSettings {
    fileprivate enum Key {
        static let enabled = "experiments.adaptiveTouch"
        static let resetAt = "adaptiveTouch.resetAt"
        static let summaryTaps = "adaptiveTouch.summary.taps"
        static let summaryActive = "adaptiveTouch.summary.active"
    }

    private let defaults: UserDefaults?

    init(defaults: UserDefaults? = KeyboardBridge.sharedDefaults) {
        self.defaults = defaults
    }

    /// On until you turn it off. Only a switch you set is saved, so a tester who turned it
    /// off stays off (and one who turned it on stays on); while it was never touched it
    /// follows Learn how I type, Privacy's switch for learning from your taps, which is on
    /// until turned off too.
    var isEnabled: Bool {
        get {
            guard let defaults else { return false }
            return defaults.object(forKey: Key.enabled) as? Bool ?? TypingJournalSettings(defaults: defaults).isEnabled
        }
        nonmutating set { defaults?.set(newValue, forKey: Key.enabled) }
    }

    /// Whether Adaptive touch runs in a keyboard with Full Access (`fullAccess`) or without:
    /// without it, only once you turned the switch on yourself. A keyboard without Full
    /// Access may not be able to read the App Group at all (`docs/verification.md`), and then
    /// could not tell a switch you turned off from one never touched.
    func isEnabled(fullAccess: Bool) -> Bool {
        fullAccess ? isEnabled : defaults?.object(forKey: Key.enabled) as? Bool == true
    }

    /// When Reset touch learning (or Delete what Hex learned) last ran: any keyboard holding
    /// older averages, in memory or on disk, drops them immediately.
    var resetAt: TimeInterval {
        get { defaults?.double(forKey: Key.resetAt) ?? 0 }
        nonmutating set { defaults?.set(newValue, forKey: Key.resetAt) }
    }

    /// Summary counts reported to Settings (taps learned on a single plane and active flag).
    var summary: (taps: Int, active: Bool)? {
        get {
            guard let defaults, defaults.object(forKey: Key.summaryTaps) != nil else { return nil }
            return (defaults.integer(forKey: Key.summaryTaps), defaults.bool(forKey: Key.summaryActive))
        }
        nonmutating set {
            if let newValue {
                defaults?.set(newValue.taps, forKey: Key.summaryTaps)
                defaults?.set(newValue.active, forKey: Key.summaryActive)
            } else {
                defaults?.removeObject(forKey: Key.summaryTaps)
                defaults?.removeObject(forKey: Key.summaryActive)
            }
        }
    }

    /// Reset touch learning: every keyboard forgets what it learned at once, and removes
    /// any stored file in the shared container.
    func requestReset(now: TimeInterval = Date().timeIntervalSince1970) {
        resetAt = max(now, resetAt + 0.001)
        summary = nil
        if let url = AdaptiveTouch.defaultURL {
            try? FileManager.default.removeItem(at: url)
        }
        if let legacy = AdaptiveTouch.legacyV1URL {
            try? FileManager.default.removeItem(at: legacy)
        }
    }
}

/// What Settings says under the switch.
enum AdaptiveTouchStatus: Equatable {
    /// Without Full Access the keyboard keeps its averages in memory until it closes.
    case sessionOnly
    case learning(taps: Int)
    case active

    static func current(settings: AdaptiveTouchSettings = AdaptiveTouchSettings(), fullAccessConfirmed: Bool) -> AdaptiveTouchStatus {
        guard fullAccessConfirmed else { return .sessionOnly }
        guard let summary = settings.summary else { return .learning(taps: 0) }
        return summary.active ? .active : .learning(taps: min(summary.taps, AdaptiveTouchModel.activeTaps))
    }
}

/// The letter keys of one 3-row letters page as Adaptive touch reads taps on it: physical
/// slots, stock drawn frames, unshifted hit frames, left/right thumb zones, adjacent row
/// neighbors, and pitch (unified on `characterWidth + gap`).
nonisolated struct AdaptiveTouchGeometry: Equatable, Sendable {
    struct AdjacentPair: Equatable, Sendable {
        var left: Int
        var right: Int
    }

    var key: UInt64
    var language: String
    var letters: [Unicode.Scalar]
    var frames: [CGRect]
    var hitFrames: [CGRect]
    /// Row and thumb-zone index (`row * 2 + (isRightZone ? 1 : 0)`).
    var groups: [Int]
    /// True for keys in the right-thumb zone (split right half, or right of `touchAreaFrame.midX`).
    var isRightZone: [Bool]
    /// Slots on rows above one another whose keys overlap across (centres within 0.75 pitch):
    /// each letter's one or two keys on the row below.
    struct StackedPair: Equatable, Sendable {
        var upper: Int
        var lower: Int
    }

    /// Horizontally adjacent slot pairs on the same row for pairwise anti-compression clamping.
    var adjacentPairs: [AdjacentPair]
    /// Vertically neighbouring slot pairs, for the same guard down the rows.
    var stackedPairs: [StackedPair]
    /// Each slot's row among the letter rows, the top one 0, and its place along that row,
    /// the leftmost 0: both rise by one across every pair (`AdaptiveTouchModel.separate`).
    var rows: [Int]
    var columns: [Int]
    /// Letters on two keys (a split layout's G and V): learned per key, never moved in the decoder.
    var duplicated: [Bool]
    var pitch: CGSize
    var touchTop: CGFloat

    init?(layout: KeyboardLayout) {
        guard layout.layer == .letters else { return nil }
        let m = layout.metrics
        let pitchWidth = layout.isSplit ? SplitGeometry.pitch : layout.characterWidth + m.gap
        let pitchHeight = m.keyHeight + m.rowGap
        guard pitchWidth > 0, pitchHeight > 0 else { return nil }

        var letters: [Unicode.Scalar] = []
        var frames: [CGRect] = []
        var hitFrames: [CGRect] = []
        var rowsSeen: [Int] = []
        var groups: [Int] = []
        var isRightZone: [Bool] = []

        let rowsSig = "\(Int((m.keyHeight * 4).rounded())):\(Int((pitchHeight * 4).rounded()))"
        let punctuation = layout.hasDvorakPunctuationRow ? "dvorakPunctuation|" : ""
        let insetBucket = layout.horizontalInset > 0 ? "inset\(Int((layout.horizontalInset / 10).rounded()))|" : ""
        var signature = "\(layout.posture)|\(layout.orientation)|\(layout.isSplit)|\(layout.hexPlacement)|\(Int((layout.width / 10).rounded()))|\(rowsSig)|\(punctuation)\(insetBucket)"
        let midline = layout.split?.middle ?? layout.touchAreaFrame.midX

        for key in layout.keys where !key.isNumberRow {
            guard let c = key.character, c.count == 1, c.first?.isLetter == true,
                  let scalar = c.lowercased().unicodeScalars.first,
                  letters.count < AdaptiveTouchModel.slotLimit else { continue }
            let right = layout.split != nil ? (key.frame.midX >= midline) : (key.frame.midX > midline + 1)
            letters.append(scalar)
            frames.append(key.frame)
            hitFrames.append(key.hitFrame)
            rowsSeen.append(key.row)
            isRightZone.append(right)
            groups.append(key.row * 2 + (right ? 1 : 0))
            signature.unicodeScalars.append(scalar)
            signature += "\(key.row)\(right ? "r" : "")"
        }

        // Guard against non-standard / non-3-row grids.
        guard letters.count >= 20, Set(rowsSeen).count >= 3 else { return nil }

        var duplicated = [Bool](repeating: false, count: letters.count)
        for i in letters.indices where letters.filter({ $0 == letters[i] }).count > 1 {
            duplicated[i] = true
        }

        var pairs: [AdjacentPair] = []
        var columns = [Int](repeating: 0, count: letters.count)
        let byRow = Dictionary(grouping: letters.indices, by: { rowsSeen[$0] })
        for rowIndices in byRow.values {
            let sorted = rowIndices.sorted { frames[$0].midX < frames[$1].midX }
            for (column, slot) in sorted.enumerated() { columns[slot] = column }
            guard sorted.count >= 2 else { continue }
            for k in 0..<(sorted.count - 1) {
                let l = sorted[k], r = sorted[k + 1]
                let dx = frames[r].midX - frames[l].midX
                if dx > 0, dx <= 1.5 * pitchWidth {
                    pairs.append(AdjacentPair(left: l, right: r))
                }
            }
        }
        pairs.sort { $0.left == $1.left ? $0.right < $1.right : $0.left < $1.left }

        let rowOrder = Set(rowsSeen).sorted()
        let rows = rowsSeen.map { rowOrder.firstIndex(of: $0) ?? 0 }
        var stacked: [StackedPair] = []
        for upper in letters.indices {
            for lower in letters.indices where rows[lower] == rows[upper] + 1
                && abs(frames[lower].midX - frames[upper].midX) <= 0.75 * pitchWidth {
                stacked.append(StackedPair(upper: upper, lower: lower))
            }
        }

        self.language = layout.language.rawValue
        self.letters = letters
        self.frames = frames
        self.hitFrames = hitFrames
        self.groups = groups
        self.isRightZone = isRightZone
        self.adjacentPairs = pairs
        self.stackedPairs = stacked
        self.rows = rows
        self.columns = columns
        self.duplicated = duplicated
        self.key = Self.hash(signature)
        self.pitch = CGSize(width: pitchWidth, height: pitchHeight)
        self.touchTop = layout.touchAreaFrame.minY
    }

    /// FNV-1a 64, stable across launches.
    static func hash(_ text: String) -> UInt64 {
        var h: UInt64 = 0xCBF2_9CE4_8422_2325
        for byte in text.utf8 {
            h ^= UInt64(byte)
            h = h &* 0x100_0000_01B3
        }
        return h == 0 ? 1 : h
    }

    /// The physical key whose unshifted hit rectangle holds `point`.
    func slot(at point: CGPoint) -> Int? {
        hitFrames.firstIndex { $0.contains(point) }
    }

    /// The key for `letter` nearest `point` (one of a split layout's two G keys).
    func slot(for letter: Unicode.Scalar, near point: CGPoint) -> Int? {
        var best: Int?
        var bestDistance = CGFloat.infinity
        for i in letters.indices where letters[i] == letter {
            let d = hypot(frames[i].midX - point.x, frames[i].midY - point.y)
            if d < bestDistance {
                best = i
                bestDistance = d
            }
        }
        return best
    }
}

/// Adaptive touch v2 runtime controller for one keyboard process: stages words via
/// `AdaptiveTouchSpans`, updates `AdaptiveTouchModel`, monitors recent log-likelihood gain
/// against stock centres for instant fallback on grip/hand-off switches, and persists the
/// fixed 1,728-byte binary off the main thread.
@MainActor
final class AdaptiveTouch {
    enum Storage: Equatable {
        case file(URL)
        case memory
    }

    enum Mode {
        case learn
        case monitor
        case frozen
    }

    nonisolated static let fileName = "adaptive-touch-v2.bin"
    static let monitorWindow = 32
    static let monitorMinimum = 16
    static let disengageAxis: Float = -0.06
    static let disengageGain: Float = -0.10
    static let switchAxis: Float = -0.08
    static let switchGain: Float = -0.12
    static let engageAxis: Float = -0.02
    static let minEngageGain: Float = 0.035
    static let weakQuality: Float = 1
    static let pickedQuality: Float = 2
    static let strongQuality: Float = 3
    /// Tight 0.85-pitch hard gate with Huber linear taper over [0.55, 0.85] pitch.
    static let maxAdmitPitches: CGFloat = 0.85
    static let huberFlatPitches: CGFloat = 0.55
    static let saveEveryWords = 15
    static let saveEveryTaps = 75

    private static var shared: AdaptiveTouch?

    /// `persistent`: the keyboard has Full Access, so the switch is read where it is kept and
    /// the averages can be saved; without it Adaptive touch runs (in memory) only once
    /// turned on by hand (`AdaptiveTouchSettings.isEnabled(fullAccess:)`).
    static func sharedIfEnabled(settings: AdaptiveTouchSettings = AdaptiveTouchSettings(), persistent: Bool) -> AdaptiveTouch? {
        guard settings.isEnabled(fullAccess: persistent) else {
            shared?.save()
            shared = nil
            return nil
        }
        let storage: Storage = persistent ? (defaultURL.map(Storage.file) ?? .memory) : .memory
        if let shared, shared.storage == storage {
            shared.applyResetIfNeeded()
            return shared
        }
        shared?.save()
        let touch = AdaptiveTouch(storage: storage, settings: settings)
        shared = touch
        return touch
    }

    static var current: AdaptiveTouch? { shared }

    nonisolated static var defaultURL: URL? {
        if let group = FileManager.default.containerURL(forSecurityApplicationGroupIdentifier: KeyboardBridge.appGroup) {
            return group.appendingPathComponent(fileName)
        }
        return FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask).first?
            .appendingPathComponent("AdaptiveTouch", isDirectory: true)
            .appendingPathComponent(fileName)
    }

    nonisolated static var legacyV1URL: URL? {
        FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask).first?
            .appendingPathComponent("AdaptiveTouch", isDirectory: true)
            .appendingPathComponent("adaptive-touch.bin")
    }

    let storage: Storage
    private let settings: AdaptiveTouchSettings
    private(set) var model: AdaptiveTouchModel
    var mode: Mode = .learn
    var onChange: (() -> Void)?
    var clock: () -> TimeInterval = { CACurrentMediaTime() }
    /// Optional override for known-word validation in isolated tests.
    var wordValidator: ((String) -> Bool)?
    private(set) var version = 0
    private(set) var geometry: AdaptiveTouchGeometry?
    var spans = AdaptiveTouchSpans()
    private var gains = [Float](repeating: 0, count: AdaptiveTouchModel.contextLimit * AdaptiveTouch.monitorWindow * 2)
    private var gainCount = [Int](repeating: 0, count: AdaptiveTouchModel.contextLimit)
    private var gainHead = [Int](repeating: 0, count: AdaptiveTouchModel.contextLimit)
    private var unsaved = 0
    private var unsavedWords = 0
    private var offsetsCache: (geometry: UInt64, version: Int, offsets: [Character: CGVector])?
    private static let writer = DispatchQueue(label: "anomaly.hex.adaptive-touch.writer", qos: .utility)

    init(storage: Storage, settings: AdaptiveTouchSettings = AdaptiveTouchSettings()) {
        self.storage = storage
        self.settings = settings
        var model = AdaptiveTouchModel()
        let resetAt = settings.resetAt
        if case .file(let url) = storage {
            if let legacy = Self.legacyV1URL, legacy != url {
                try? FileManager.default.removeItem(at: legacy)
            }
            if let data = try? Data(contentsOf: url, options: [.mappedIfSafe]),
               let loaded = AdaptiveTouchModel(data: data),
               loaded.generation >= resetAt {
                model = loaded
            } else {
                try? FileManager.default.removeItem(at: url)
            }
        }
        model.generation = max(model.generation, resetAt)
        self.model = model
    }

    // MARK: - Decoder

    /// Personal centre offsets in layout points by letter, or `[:]` when inactive.
    func offsets(for layout: KeyboardLayout) -> [Character: CGVector] {
        guard layout.layer == .letters else { return [:] }
        sync(layout)
        guard let geometry else { return [:] }
        if let cache = offsetsCache, cache.geometry == geometry.key, cache.version == version {
            return cache.offsets
        }
        var out: [Character: CGVector] = [:]
        if let c = model.contexts.firstIndex(where: { $0.geometry == geometry.key && $0.inUse && $0.hasSnapshot && !$0.bimodal }) {
            // Whatever the file held (a version 2 snapshot, read at half scale), what the
            // decoder reads is inside the bounds and keeps every neighbour apart; a snapshot
            // promoted by this build already does, and passes through unchanged.
            var x = geometry.letters.indices.map { AdaptiveTouchModel.quantized(model.offset(context: c, slot: $0).x, bound: AdaptiveTouchModel.boundX) }
            var y = geometry.letters.indices.map { AdaptiveTouchModel.quantized(model.offset(context: c, slot: $0).y, bound: AdaptiveTouchModel.boundY) }
            AdaptiveTouchModel.separate(x: &x, y: &y, geometry: geometry)
            for s in geometry.letters.indices where !geometry.duplicated[s] {
                guard x[s] != 0 || y[s] != 0 else { continue }
                out[Character(geometry.letters[s])] = CGVector(
                    dx: CGFloat(Float(x[s]) / AdaptiveTouchModel.snapScale) * geometry.pitch.width,
                    dy: CGFloat(Float(y[s]) / AdaptiveTouchModel.snapScale) * geometry.pitch.height
                )
            }
        }
        offsetsCache = (geometry.key, version, out)
        return out
    }

    private func sync(_ layout: KeyboardLayout) {
        let next = AdaptiveTouchGeometry(layout: layout)
        guard next != geometry else { return }
        if next?.key != geometry?.key || next?.frames != geometry?.frames { spans.forget() }
        geometry = next
    }

    var isActive: Bool {
        guard let geometry else { return false }
        return model.contexts.contains { $0.geometry == geometry.key && $0.inUse && !$0.bimodal }
    }

    // MARK: - Sessions, Reset & Async Persistence

    func beginSession() {
        spans.forget()
        model.session &+= 1
        applyResetIfNeeded()
    }

    func applyResetIfNeeded() {
        let resetAt = settings.resetAt
        guard resetAt > model.generation else { return }
        let hadProfile = model.contexts.contains(where: \.inUse)
        model = AdaptiveTouchModel()
        model.generation = resetAt
        spans.forget()
        for i in gainCount.indices {
            gainCount[i] = 0
            gainHead[i] = 0
        }
        unsaved = 0
        unsavedWords = 0
        if case .file(let url) = storage { try? FileManager.default.removeItem(at: url) }
        if hadProfile { changed() }
    }

    func noteCommittedWord() {
        guard mode == .learn else { return }
        unsavedWords += 1
        if unsavedWords >= Self.saveEveryWords { save() }
    }

    func save() {
        applyResetIfNeeded()
        guard case .file(let url) = storage, unsaved > 0 else { return }
        unsaved = 0
        unsavedWords = 0
        let data = model.serialized()
        let generation = model.generation
        let resetDefaults = settings
        settings.summary = (Int(model.contexts.map(\.accepted).max() ?? 0), model.contexts.contains(where: \.inUse))
        let latestResetAt = resetDefaults.resetAt
        Self.writer.async {
            let groupReset = KeyboardBridge.sharedDefaults?.double(forKey: AdaptiveTouchSettings.Key.resetAt) ?? 0
            guard max(latestResetAt, groupReset) <= generation else {
                try? FileManager.default.removeItem(at: url)
                return
            }
            Self.write(data, to: url)
        }
    }

    static func waitForWrites() {
        writer.sync {}
    }

    nonisolated private static func write(_ data: Data, to url: URL) {
        let folder = url.deletingLastPathComponent()
        var excluded = URLResourceValues()
        excluded.isExcludedFromBackup = true
        try? FileManager.default.createDirectory(
            at: folder, withIntermediateDirectories: true,
            attributes: [.protectionKey: FileProtectionType.completeUntilFirstUserAuthentication]
        )
        var folderURL = folder
        try? folderURL.setResourceValues(excluded)
        guard (try? data.write(to: url, options: [.atomic, .completeFileProtectionUntilFirstUserAuthentication])) != nil else { return }
        var fileURL = url
        try? fileURL.setResourceValues(excluded)
    }

    // MARK: - Admission & Regime Monitoring

    /// Admits one tap whose residual is measured strictly against the immutable stock keycap
    /// centre (`geometry.frames[slot]`), normalized by `geometry.pitch`.
    func admit(slot: Int, point: CGPoint, quality: Float) {
        guard mode != .frozen, let geometry, geometry.letters.indices.contains(slot) else { return }
        let frame = geometry.frames[slot]
        guard frame.width > 0, frame.height > 0, geometry.pitch.width > 0, geometry.pitch.height > 0 else { return }
        let px = (point.x - frame.midX) / geometry.pitch.width
        let py = (point.y - frame.midY) / geometry.pitch.height
        let distance = (px * px + py * py).squareRoot()
        guard px.isFinite, py.isFinite, distance <= Self.maxAdmitPitches else { return }
        let taper: Float = distance <= Self.huberFlatPitches
            ? 1
            : Float((Self.maxAdmitPitches - distance) / (Self.maxAdmitPitches - Self.huberFlatPitches))
        guard taper > 0 else { return }

        let sx = Float(TypingDecoder.Parameters().sigmaX)
        let sy = Float(TypingDecoder.Parameters().sigmaY)
        let rx = Float(px) * taper
        let ry = Float(py) * taper
        for c in model.contexts.indices where model.contexts[c].geometry == geometry.key && model.contexts[c].hasSnapshot {
            let o = model.offset(context: c, slot: slot)
            pushGain(
                x: (rx * o.x - 0.5 * o.x * o.x) / (sx * sx),
                y: (ry * o.y - 0.5 * o.y * o.y) / (sy * sy),
                context: c
            )
        }

        if mode == .learn {
            let learning = learningContext(for: geometry.key)
            if model.contexts[learning].sessionStamp != model.session {
                model.contexts[learning].sessionStamp = model.session
                if model.contexts[learning].sessions < .max { model.contexts[learning].sessions += 1 }
            }
            model.add(
                context: learning,
                slot: slot,
                isRight: geometry.isRightZone[slot],
                x: Float(px),
                y: Float(py),
                weight: quality * taper
            )
            if quality >= Self.strongQuality {
                model.contexts[learning].strong &+= 1
            } else if quality >= Self.pickedQuality {
                model.contexts[learning].picked &+= 1
            } else {
                model.contexts[learning].weak &+= 1
            }
            let ctx = model.contexts[learning]
            if ctx.accepted >= UInt32(AdaptiveTouchModel.candidateTaps),
               ctx.sincePromotion >= UInt32(AdaptiveTouchModel.promotionEvery) {
                let wasInUse = ctx.inUse
                model.promote(context: learning, geometry: geometry)
                if wasInUse || model.contexts[learning].inUse { changed() }
            }
            unsaved += 1
            if unsaved >= Self.saveEveryTaps { save() }
        }
        decideRegime(geometry: geometry.key)
    }

    private func learningContext(for geometry: UInt64) -> Int {
        if let c = model.contexts.firstIndex(where: { $0.geometry == geometry && $0.learning }) {
            model.clock &+= 1
            model.contexts[c].lastUsed = model.clock
            return c
        }
        let isNew = model.context(geometry: geometry, regime: 0) == nil
        let c = model.ensureContext(geometry: geometry, regime: 0)
        // A slot taken over from another key plane starts its fit monitor empty: the gains
        // left in it were measured on that plane's profile.
        if isNew { resetGains(c) }
        model.contexts[c].learning = true
        return c
    }

    private func decideRegime(geometry: UInt64) {
        let regimes = model.contexts.indices.filter { model.contexts[$0].geometry == geometry }
        var didChange = false
        for c in regimes where model.contexts[c].inUse && (
            model.contexts[c].bimodal || (gainCount[c] >= Self.monitorMinimum && misfits(c, axis: Self.disengageAxis, total: Self.disengageGain))
        ) {
            model.contexts[c].inUse = false
            didChange = true
        }
        if mode == .learn, let learning = regimes.first(where: { model.contexts[$0].learning }),
           model.contexts[learning].hasSnapshot,
           model.contexts[learning].accepted >= UInt32(AdaptiveTouchModel.activeTaps),
           model.contexts[learning].sessions >= UInt16(AdaptiveTouchModel.activeSessions),
           gainCount[learning] >= Self.monitorMinimum + 8,
           (model.contexts[learning].bimodal || (misfits(learning, axis: Self.switchAxis, total: Self.switchGain) && recentGain(learning) < 0)) {
            let regime: UInt8 = model.contexts[learning].regime == 0 ? 1 : 0
            let next: Int
            if let other = model.context(geometry: geometry, regime: regime) {
                if model.contexts[other].hasSnapshot, !(gainCount[other] > 0 && recentGain(other) > 0 && !model.contexts[other].bimodal) {
                    model.clear(other)
                    model.contexts[other].geometry = geometry
                    model.contexts[other].regime = regime
                    model.clock &+= 1
                    model.contexts[other].lastUsed = model.clock
                    resetGains(other)
                }
                next = other
            } else {
                next = model.ensureContext(geometry: geometry, regime: regime)
                resetGains(next)
            }
            model.contexts[learning].learning = false
            model.contexts[next].learning = true
        }
        if !model.contexts.indices.contains(where: { model.contexts[$0].geometry == geometry && model.contexts[$0].inUse }) {
            let ready = model.contexts.indices.filter {
                guard model.contexts[$0].geometry == geometry, model.contexts[$0].isActiveEligible,
                      gainCount[$0] >= Self.monitorMinimum else { return false }
                let g = meanGain($0)
                return g.x + g.y >= Self.minEngageGain && min(g.x, g.y) > Self.engageAxis && recentGain($0) >= Self.minEngageGain
            }
            if let best = ready.max(by: { meanGain($0).x + meanGain($0).y < meanGain($1).x + meanGain($1).y }) {
                model.contexts[best].inUse = true
                if mode == .learn {
                    for c in model.contexts.indices where model.contexts[c].geometry == geometry {
                        model.contexts[c].learning = c == best
                    }
                }
                didChange = true
            }
        }
        if didChange { changed() }
    }

    private func pushGain(x: Float, y: Float, context c: Int) {
        let i = (c * Self.monitorWindow + gainHead[c]) * 2
        gains[i] = x
        gains[i + 1] = y
        gainHead[c] = (gainHead[c] + 1) % Self.monitorWindow
        gainCount[c] = min(Self.monitorWindow, gainCount[c] + 1)
    }

    private func misfits(_ c: Int, axis: Float, total: Float) -> Bool {
        let g = meanGain(c)
        return min(g.x, g.y) < axis || g.x + g.y < total
    }

    private func resetGains(_ c: Int) {
        gainCount[c] = 0
        gainHead[c] = 0
    }

    private func meanGain(_ c: Int) -> (x: Float, y: Float) {
        guard gainCount[c] > 0 else { return (0, 0) }
        var x: Float = 0, y: Float = 0
        for k in 0..<gainCount[c] {
            x += gains[(c * Self.monitorWindow + k) * 2]
            y += gains[(c * Self.monitorWindow + k) * 2 + 1]
        }
        return (x / Float(gainCount[c]), y / Float(gainCount[c]))
    }

    private func recentGain(_ c: Int) -> Float {
        let n = min(gainCount[c], Self.monitorWindow / 4)
        guard n > 0 else { return 0 }
        var sum: Float = 0
        for k in 1...n {
            let i = (c * Self.monitorWindow + (gainHead[c] - k + Self.monitorWindow) % Self.monitorWindow) * 2
            sum += gains[i] + gains[i + 1]
        }
        return sum / Float(n)
    }

    private func changed() {
        version += 1
        onChange?()
    }
}
