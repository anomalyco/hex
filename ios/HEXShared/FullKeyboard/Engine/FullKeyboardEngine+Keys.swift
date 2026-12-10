import QuartzCore
import UIKit

/// What the engine hands Spatial autocorrect and Record typing logs when the keys or the
/// field change: the letter keys to read taps against, and the keys' and shift's state.
@MainActor
extension FullKeyboardEngine {
    /// The letter keys Spatial autocorrect scores taps against: this layout's, moved by
    /// `tapOffsets`; once Adaptive touch has a profile in use, by its personal centres
    /// instead, with the others beside them as the baseline no correction may go past
    /// (`AutocorrectEngine.decoderBaselineKeys`). Until it has one (too little evidence, a
    /// typist who lands on the centres, a grip it doesn't know) the keys read exactly as with
    /// it off: it is on for everyone, and must cost no one what Learn how I type already
    /// learned. Off the letters page the last letters page's stay: a closing mark from the
    /// 123 page still reads the word's taps ("ofthe." -> "of the.").
    func syncDecoderKeys() {
        hitOffsets = [:]
        guard let keys = TypingDecoder.Keys(layout: layout, offsets: tapOffsets) else { return }
        autocorrect.decoderGeometricKeys = tapOffsets.isEmpty ? keys : TypingDecoder.Keys(layout: layout)
        guard let adaptive = adaptiveTouch?.offsets(for: layout), !adaptive.isEmpty,
              let personal = TypingDecoder.Keys(layout: layout, offsets: adaptive) else {
            autocorrect.decoderKeys = keys
            autocorrect.decoderBaselineKeys = nil
            return
        }
        autocorrect.decoderKeys = personal
        autocorrect.decoderBaselineKeys = personal == keys ? nil : keys
        if adaptiveHitTest { hitOffsets = adaptive }
    }

    /// How much of a personal centre's offset the hit test uses, how far past a key's hit
    /// frame (in key pitches) a touch may be read as that key, and by how many nats the
    /// neighbour's centre must fit the touch better than the centre of the key under it.
    static let hitShrink: CGFloat = 0.75
    static let hitReach: CGFloat = 0.2
    static let hitMargin = 0.5

    private static func letter(of key: KeyboardKey) -> Character? {
        guard !key.isNumberRow, let c = key.character, c.count == 1, let letter = c.first, letter.isLetter else { return nil }
        return letter
    }

    /// Labs › Shift key targets (`adaptiveHitTest`): the letter key a touch at `point` is read as when
    /// your own centres (Adaptive touch, three quarters of each offset) put it nearer a
    /// neighbouring letter than the key under it, `stock`. Anchored: only a touch within
    /// `hitReach` of the neighbour's hit frame can move, so the middle of every key always
    /// types that key, whatever was learned, and with no profile in use nothing moves at
    /// all. The letter odds still have the last word (`key(at:)`), and a touch read this
    /// way teaches nothing, as one the letter odds claimed (`ActiveTouch.claimed`).
    func personalKey(at point: CGPoint, stock: KeyboardKey) -> KeyboardKey? {
        guard adaptiveHitTest, !hitOffsets.isEmpty, layerState.layer == .letters, Self.letter(of: stock) != nil,
              let pitch = autocorrect.decoderKeys?.pitch, pitch.width > 0, pitch.height > 0 else { return nil }
        let spread = TypingDecoder.Parameters()
        let sx = pitch.width * CGFloat(spread.sigmaX), sy = pitch.height * CGFloat(spread.sigmaY)
        func cost(_ key: KeyboardKey, shifted: Bool) -> Double {
            let offset = shifted ? (Self.letter(of: key).flatMap { hitOffsets[$0] } ?? .zero) : .zero
            let dx = (point.x - key.frame.midX - Self.hitShrink * offset.dx) / sx
            let dy = (point.y - key.frame.midY - Self.hitShrink * offset.dy) / sy
            return Double(0.5 * (dx * dx + dy * dy))
        }
        let personalStock = cost(stock, shifted: true)
        let stockStock = cost(stock, shifted: false)
        var best = stock
        var bestCost = personalStock - Self.hitMargin
        for other in layout.keys where other.kind != stock.kind && Self.letter(of: other) != nil {
            let dx = max(other.hitFrame.minX - point.x, 0, point.x - other.hitFrame.maxX)
            let dy = max(other.hitFrame.minY - point.y, 0, point.y - other.hitFrame.maxY)
            guard dx <= Self.hitReach * pitch.width, dy <= Self.hitReach * pitch.height else { continue }
            let fit = cost(other, shifted: true)
            // On staggered rows a corner of `stock`'s flat hitFrame can already sit closer to
            // `other`'s unshifted centre (e.g. `i`'s lower-left corner vs `j`). Compare against
            // any pre-existing stock advantage so zero/irrelevant offsets never move a border.
            let stockAdvantage = max(0, stockStock - cost(other, shifted: false))
            guard personalStock - fit > stockAdvantage + Self.hitMargin else { continue }
            if fit < bestCost {
                best = other
                bestCost = fit
            }
        }
        return best.kind == stock.kind ? nil : best
    }

    /// Hands the layout and shift to typing logs, which writes a line when either changed.
    func logState(_ cause: String) {
        typingLog?.keyboardState(layout: layout, shift: shift, cause: cause)
    }

    /// Whether a finger going down at `point`, in the strip's bottom rim just above row 1 (8 pt
    /// under suggestions, 6 pt under the Hex cell), belongs to the keys while you type (a key is
    /// down, or one went down or came up within `stripTouchGuard`). Keeps the 25 pt centerline free.
    func takesStripTouch(at point: CGPoint) -> Bool {
        let strip = layout.stripFrame
        let bar = layout.stripBarFrame
        let inSuggestions = point.x >= strip.minX && point.x < strip.maxX
        let rimTop = inSuggestions ? strip.maxY - 8 : bar.maxY - 6
        guard point.y < layout.touchAreaFrame.minY, point.y >= rimTop,
              point.x >= bar.minX, point.x < bar.maxX else { return false }
        if !touches.isEmpty { return true }
        guard let last = lastKeyTouchAt else { return false }
        let elapsed = clock() - last
        return elapsed >= 0 && elapsed < Self.stripTouchGuard
    }

    /// `point`, or for one above the keys (a strip touch `takesStripTouch(at:)` gave them)
    /// the same spot on row 1's top edge.
    func pointOnKeys(_ point: CGPoint) -> CGPoint {
        let top = layout.touchAreaFrame.minY
        return point.y < top ? CGPoint(x: point.x, y: top) : point
    }

    /// The kind of key a finger going down at `point` lands on, or nil off the keys: what
    /// `touchBegan(id:at:)` will press, up to the next-letter odds choosing a neighbouring
    /// letter. Cheap and free of side effects, so the key haptic can fire before any typing.
    func keyKind(at point: CGPoint) -> KeyKind? {
        layout.hitTest(pointOnKeys(point))?.kind
    }

    /// The kinds of every key a finger holds down now, its slide's key too.
    var pressedKinds: Set<KeyKind> {
        Set(touches.values.flatMap { touch in [touch.key.kind] + (touch.slideKey.map { [$0.kind] } ?? []) })
    }

    /// A key's label as the keys read it: upper case on the letters page with shift on, and the
    /// Dvorak punctuation keys' `<`, `>` and `:` with a shift you pressed (the docked iPad draws
    /// Apple's own pairs).
    func displayLabel(for key: KeyboardKey) -> String {
        guard let character = key.character else { return key.label }
        if typesFrenchApostrophe(character) { return SmartPunctuation.apostrophe }
        guard isUppercase, layerState.layer == .letters else { return character }
        if let shifted = key.shifted, layout.metrics.pad?.isDocked != true, shift.isUserShift { return shifted }
        return layout.language == .korean ? HangulComposer.shifted(character) : character.uppercased()
    }

    /// Whether the letter keys read as capitals.
    var keycapsUppercase: Bool { isUppercase }

    /// A key's label as its keycap shows it (`keycapsUppercase`); pop-ups use `displayLabel`.
    func keycapLabel(for key: KeyboardKey) -> String {
        guard let character = key.character else { return key.label }
        if typesFrenchApostrophe(character) { return SmartPunctuation.apostrophe }
        guard keycapsUppercase else { return character }
        if let shifted = key.shifted, layout.metrics.pad?.isDocked != true, shift.isUserShift { return shifted }
        return layout.language == .korean ? HangulComposer.shifted(character) : character.uppercased()
    }

    /// The key a touch going down at `point` presses: the one under it, or a neighbouring
    /// letter within `letterReach` points that is enough likelier to come next in the word.
    /// The number row's digits are never letters: a digit's tap stays a digit, and no digit
    /// claims a row-1 letter's.
    func key(at point: CGPoint) -> KeyboardKey? {
        let point = pointOnKeys(point)
        guard let stock = layout.hitTest(point) else { return nil }
        let key = personalKey(at: point, stock: stock) ?? stock
        guard key.character != nil, !key.isNumberRow, let model = letterOdds, layerState.layer == .letters,
              field.takesWords, autocorrect.isEnabled, target.autocorrectionType != .no,
              shift.state != .locked, model.language == language.rawValue else { return key }
        let reach = letterReach
        let near = layout.keys.filter {
            $0.character != nil && !$0.isNumberRow && $0.kind != key.kind && Self.distance(from: point, to: $0.hitFrame) < reach
        }
        guard !near.isEmpty, let continuations = continuationMass(model, computeIfMissing: true) else { return key }
        // An accented letter without a key of its own is typed from its base letter's (é from e).
        var mass = [Double](repeating: 0, count: continuations.count)
        let keyed = Set(layout.keys.compactMap { key in
            key.character.flatMap { $0.count == 1 ? model.codes[Character($0)] : nil }
        })
        for (code, m) in continuations.enumerated() where m > 0 {
            mass[keyed.contains(UInt8(code)) ? code : Int(model.baseCodes[code])] += m
        }
        let total = mass.reduce(0, +)
        func odds(_ k: KeyboardKey) -> Double? {
            guard let c = k.character, c.count == 1, let code = model.codes[Character(c)] else { return nil }
            return log(mass[Int(code)] + total * 1e-4)
        }
        guard let own = odds(key) else { return key }
        var best = key
        var bestScore = own
        for other in near {
            guard let theirs = odds(other) else { continue }
            let score = theirs - letterOddsPerPoint * Double(Self.distance(from: point, to: other.hitFrame))
            if score > bestScore {
                best = other
                bestScore = score
            }
        }
        return best
    }

    /// The word list's next-letter frequencies after the word being typed, or nil when they
    /// can't help: inside something that isn't a word, or a word the list doesn't have.
    func continuationMass(_ model: TypingDecoderModel, computeIfMissing: Bool = false) -> [Double]? {
        guard model === letterOdds else { return nil }
        let before = typingContext ?? ""
        let token = AutocorrectEngine.currentToken(in: before)
        if token == nil, let last = before.last, last.isLetter || last.isNumber || last == "'" { return nil }
        guard let prefix = model.encode((token ?? "").lowercased()) else { return nil }
        if prefix.isEmpty {
            if let cached = wordStartMass { return cached }
            guard computeIfMissing else { return nil }
            let mass = model.continuations(after: [])
            wordStartMass = .some(mass)
            return mass
        }
        if let cache = continuationCache, cache.prefix == prefix { return cache.mass }
        guard computeIfMissing else { return nil }
        let mass = model.continuations(after: prefix)
        continuationCache = (prefix, mass)
        return mass
    }

    /// Whether a shift press goes down while another finger holds an uncommitted space or
    /// delete: Caps Lock stays on through that quick rollover, as Apple's does.
    func capsLockHoldsThroughRollover(for key: KeyboardKey) -> Bool {
        key.kind == .shift && shift.state == .locked && touches.values.contains {
            !$0.committed && ($0.key.kind == .space || $0.key.kind == .delete)
        }
    }

    /// A thumb that landed low on row 2 and slides predominantly down onto the space bar: the
    /// touch retargeted to space, or nil for any other move. Reading `.space` here covers the
    /// band over the bar too, so a slide that stays just above the keycap still types a space.
    func rowTwoSlideToSpace(_ touch: ActiveTouch, at point: CGPoint) -> ActiveTouch? {
        guard touch.key.character != nil, !touch.committed, touch.key.row == 2,
              touch.downPoint.y >= touch.key.frame.midY,
              let space = layout.hitTest(point), space.kind == .space else { return nil }
        let dx = point.x - touch.downPoint.x
        let dy = point.y - touch.downPoint.y
        let minDY: CGFloat = isMidTappedWord ? 14 : 8
        guard dy >= minDY, dy > abs(dx) else { return nil }
        var retargeted = touch
        retargeted.claimed = false
        retargeted.key = space
        retargeted.startPoint = point
        return retargeted
    }

    /// The character key under `point` that a 123 or shift press types on letting go, or nil
    /// over any other key or off the keys.
    func slideTarget(for touch: ActiveTouch, at point: CGPoint) -> KeyboardKey? {
        guard Self.slidesToType(touch), let under = layout.hitTest(point),
              under.character != nil, under.kind != touch.key.kind else { return nil }
        return under
    }

    /// Whether the user is actively mid-word via taps (not after a just-swiped word or held space).
    var isMidTappedWord: Bool {
        guard swipedWord == nil, !spacePending else { return false }
        if !tokenTaps.isEmpty { return true }
        guard let last = typingContext?.last else { return false }
        return last.isLetter || last == "'"
    }

    /// Replays a swipe touch that was rescued back to a tap without double-logging its tap offset.
    func commitRescuedSwipeTap(id: Int, at point: CGPoint) {
        touchBegan(id: id, at: point, recordsTap: false)
        touchEnded(id: id, at: point)
    }

    /// Marks any held `123`/`#+=` touch as a two-thumb chord so lifting it returns to `returnLayer`.
    func noteTypedDuringHeldLayerSwitch() {
        for (otherID, var held) in touches where held.returnLayer != nil && !held.typedWhileHeld {
            held.typedWhileHeld = true
            touches[otherID] = held
        }
    }

    /// A 123 or shift touch lifted: slid onto a character, it types that character and goes
    /// back; used in a two-thumb chord or slid back to the page key, it goes back; off the keys
    /// it types nothing.
    func layerSwitchEnded(_ touch: ActiveTouch, at point: CGPoint) {
        guard let returnLayer = touch.returnLayer else { return }
        if !touch.typedWhileHeld, let under = slideTarget(for: touch, at: point), let character = under.character {
            if dropsSuggestionSpace(before: character) || !correctWord(endingWith: character) {
                insert(character, source: "slide")
            }
            layerState.switchTo(returnLayer)
            rebuildLayout(cause: "layer_slide")
            refreshAutoCapitalization()
        } else if touch.typedWhileHeld || (touch.hasSlid && layout.hitTest(point)?.kind == .layerSwitch(returnLayer)) {
            if touch.typedWhileHeld {
                commitHeldRolloverTouches()
            }
            layerState.switchTo(returnLayer)
            if returnLayer == .letters, shift.state != .locked { shift.reset() }
            rebuildLayout(cause: touch.typedWhileHeld ? "layer_chord" : "layer_slide_back")
            if returnLayer == .letters { refreshAutoCapitalization() }
        }
    }
}
