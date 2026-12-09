import QuartzCore
import UIKit

/// Settings › Keyboard › Swipe typing: slide from a letter through the letters of a word and lift,
/// and the word goes in, as with Apple's QuickPath and Gboard's glide typing. English and
/// Spanish, and with Settings › Labs › Swipe typing in more languages on every layout
/// with a typing model (French (France), Polish, and German while its model is chosen); every
/// other layout keeps a drag as a slide to another key.
///
/// A touch on a letter key becomes a swipe once it travels more than a key's pitch from
/// where it went down: the key no longer types, a light trail follows the finger, and the
/// strip shows what the path reads as so far. Lifting the finger types the best reading
/// (`FullKeyboardEngine.typeSwipedWord`, which spaces and capitalises it) and offers the
/// next three in the strip. Taps, holds for accents, and slides of a key or less keep
/// working as before, and so do delete, the space bar's trackpad, 123 and the Hex key, which
/// no swipe starts on.
@MainActor
final class SwipeTyping {
    private(set) var decoder: SwipeDecoder
    private unowned let engine: FullKeyboardEngine
    /// The light trail behind the finger; the key plane holds it above its keys.
    let trail = SwipeTrailView()

    /// A touch's points so far and when each came (`UITouch.timestamp`): the decoder reads
    /// where the finger paused from the times.
    struct Stroke {
        var points: [CGPoint] = []
        var times: [TimeInterval] = []
        var wasMidWord = false

        mutating func add(_ point: CGPoint, at time: TimeInterval) {
            let clamped = max(time, times.last ?? time)
            if points.count >= 2 {
                let anchor = points[points.count - 2]
                let prev = points[points.count - 1]
                if hypot(prev.x - anchor.x, prev.y - anchor.y) < 0.05,
                   hypot(point.x - anchor.x, point.y - anchor.y) < 0.05 {
                    points[points.count - 1] = point
                    times[times.count - 1] = clamped
                    return
                }
            }
            points.append(point)
            times.append(clamped)
        }

        func acceptsCoalesced(_ point: CGPoint, at time: TimeInterval) -> Bool {
            guard let lastTime = times.last, let lastPoint = points.last else { return true }
            if time < lastTime { return false }
            if time == lastTime, hypot(point.x - lastPoint.x, point.y - lastPoint.y) < 0.05 { return false }
            return true
        }
    }

    /// Letter touches that may still become swipes: their strokes so far.
    private var pending: [Int: Stroke] = [:]
    /// The swipe under way.
    private var active: (id: Int, stroke: Stroke)?
    /// Bumped by every swipe's start and end, so a reading of an older one is dropped.
    private var generation = 0
    private var previewInFlight = false
    private var lastPreviewAt: TimeInterval = 0
    /// Decodes while the finger moves, for the strip, off the main thread.
    private static let previewQueue = DispatchQueue(label: "anomaly.hex.swipe-preview", qos: .userInitiated)
    static let previewInterval: TimeInterval = 0.07
    /// Your own words (`AutocorrectEngine.ownWords`) as the decoder has them.
    private var ownWordsRevision: Int?

    /// How long the last swipe's decode took, for Record typing logs and probes.
    private(set) var lastDecodeTime: TimeInterval?
    /// Nats more a rare reading the dictionary knows only with a capital costs, unless it is
    /// one of your own words: the model's lowercase list holds names and abbreviations ("gs",
    /// "ut", "kent") that a loose swipe of a common word could read as, and they would go in
    /// capitalised mid-sentence. Common ones ("john", "york", "english") cost nothing more, and
    /// nor does any in English, whose model holds SCOWL's names at their own counts: there the
    /// 4 nats let "clause" beat a swiped "Claude" half the time to save 9 of the benchmark's
    /// 12,515 typical swipes (`android/benchmark/typing/README.md` › Swipe typing).
    var nameCost = 4.0
    /// Gentler penalty for rare strongly capitalised English proper nouns (`en.names` share >= 90)
    /// during mid-sentence lowercase swipes so loose glides of common words (`lots`) are not
    /// hijacked into proper nouns (`Lakers`) without burying deliberate swipes.
    static let englishLowercaseNameCost = 2.5
    /// The model's cost (-ln p) past which such a word counts as rare: about its 2,500th word.
    static let commonNameCost = 10.0

    var clock: () -> TimeInterval = { CACurrentMediaTime() }

    init(engine: FullKeyboardEngine, model: TypingDecoderModel) {
        self.engine = engine
        decoder = SwipeDecoder(model: model)
        syncWords()
    }

    var model: TypingDecoderModel { decoder.model }

    /// How far a letter touch travels before it is a swipe: a key's width and gap.
    var threshold: CGFloat { engine.layout.swipePitch }

    var isSwiping: Bool { active != nil }

    /// Words never offered (slurs, and swear words unless Suggest swear words is on), the
    /// language's contractions, and your own words; rebuilt only when one of them changed.
    func syncWords() {
        let autocorrect = engine.autocorrect
        let revision = autocorrect.ownWordsRevision
        guard revision != ownWordsRevision else { return }
        ownWordsRevision = revision
        let model = decoder.model
        let blocked = TypingDecoder.NeverSuggest(
            autocorrect.offensiveWords.blocked(allowSwearing: autocorrect.allowsSwearing), model: model
        )
        var extra = SwipeDecoder.ExtraWords()
        if model.language == KeyboardLanguage.english.rawValue {
            extra.add(AutocorrectEngine.englishContractions, cost: { SwipeDecoder.costOfContraction($0) }, model: model, contractions: true)
        }
        extra.add(autocorrect.ownWords, cost: SwipeDecoder.ownWordCost, model: model)
        decoder.configureWords(neverSuggest: blocked, extraWords: extra)
    }

    // MARK: - Touches (from `KeyboardKeyPlaneView`)

    /// Before a touch goes down: a swipe still under way ends first, so its word goes in
    /// before the new key's letter.
    func touchWillBegin() {
        if let swipe = active { finish(swipe.id, stroke: swipe.stroke) }
    }

    /// After the engine took a touch: a letter key's may become a swipe. `time` is the
    /// touch's timestamp (now when nil).
    func began(id: Int, at point: CGPoint, time: TimeInterval? = nil) {
        guard engine.allowsSwipes, let touch = engine.touches[id], !touch.committed,
              touch.key.character?.first?.isLetter == true else { return }
        var stroke = Stroke(wasMidWord: engine.isMidTappedWord)
        stroke.add(point, at: time ?? clock())
        pending[id] = stroke
    }

    /// Records intermediate 240 Hz coalesced sub-frame samples into the active or pending
    /// swipe stroke so fast corners and double-letter loops aren't clipped to frame rate.
    func recordCoalesced(id: Int, point: CGPoint, time: TimeInterval) {
        if var swipe = active, swipe.id == id {
            guard swipe.stroke.acceptsCoalesced(point, at: time) else { return }
            swipe.stroke.add(point, at: time)
            active = swipe
            trail.appendCoalesced(point)
            return
        }
        guard var stroke = pending[id], stroke.acceptsCoalesced(point, at: time) else { return }
        stroke.add(point, at: time)
        pending[id] = stroke
    }

    /// True when the touch is a swipe (now or already): the plane leaves it to this.
    func moved(id: Int, to point: CGPoint, time: TimeInterval? = nil) -> Bool {
        if var swipe = active, swipe.id == id {
            swipe.stroke.add(point, at: time ?? clock())
            active = swipe
            trail.add(point)
            schedulePreview()
            return true
        }
        guard var stroke = pending[id] else { return false }
        stroke.add(point, at: time ?? clock())
        pending[id] = stroke
        // A touch the keys moved off a character key (row 2 slid onto the space bar) can no
        // longer become a swipe: forget the stroke rather than read its letters as a word.
        // A punctuation mark or digit under the finger is still a character key: a swipe that
        // crosses one before it has gone a key's pitch keeps its stroke and promotes as before.
        guard let touch = engine.touches[id], touch.key.character != nil else {
            pending[id] = nil
            return false
        }
        let promotionThreshold = stroke.wasMidWord ? threshold * 1.65 : threshold
        guard let first = stroke.points.first, hypot(point.x - first.x, point.y - first.y) > promotionThreshold,
              !touch.committed, engine.activeAccentMenu == nil,
              touch.flick == nil, engine.allowsSwipes else { return false }
        pending[id] = nil
        syncWords()
        engine.beginSwipe(touchID: id)
        active = (id, stroke)
        generation += 1
        lastPreviewAt = 0
        trail.begin(stroke.points)
        schedulePreview()
        return true
    }

    /// Whether the touch is the swipe under way.
    func owns(_ id: Int) -> Bool { active?.id == id }

    /// A touch that never became a swipe ended.
    func forget(_ id: Int) {
        pending[id] = nil
    }

    /// The swipe's finger lifted: its word goes in.
    func ended(id: Int, at point: CGPoint, time: TimeInterval? = nil) {
        guard var swipe = active, swipe.id == id else { return }
        swipe.stroke.add(point, at: time ?? clock())
        finish(id, stroke: swipe.stroke)
    }

    /// The system cancelled the swipe's touch: nothing goes in.
    func cancelled(id: Int) {
        pending[id] = nil
        guard let swipe = active, swipe.id == id else { return }
        active = nil
        generation += 1
        trail.fade()
        engine.endSwipe(typing: [], points: swipe.stroke.points.count, decodeTime: nil)
    }

    func cancelAll() {
        pending.removeAll()
        guard active != nil else { return }
        active = nil
        generation += 1
        trail.clear()
        engine.endSwipe(typing: [], points: 0, decodeTime: nil)
    }

    private func finish(_ id: Int, stroke: Stroke) {
        active = nil
        pending[id] = nil
        generation += 1
        trail.fade()
        let started = clock()
        let layout = engine.layout
        // A thumb that began low on row 2 and slid down onto the space bar meant a space, not a
        // word the stroke's letters spell: type it as a tap on the space bar would.
        if let last = rowTwoSpaceRescue(stroke, layout: layout) {
            let elapsed = clock() - started
            lastDecodeTime = elapsed
            engine.endSwipe(typing: [], points: stroke.points.count, decodeTime: elapsed)
            engine.commitRescuedSwipeTap(id: id, at: last)
            return
        }
        let leftContext = engine.swipeLeftContext
        let snapshot = engine.swipeNeuralSnapshot(leftContext: leftContext)
        let limit = snapshot != nil ? SwipeNeuralBlend.candidateLimit : 8
        let candidates = decoder.decode(
            stroke.points.map(layout.joinedForSwipe), times: stroke.times, keys: engine.swipeKeys,
            previous: engine.swipePreviousWord, startsSentence: engine.swipeStartsSentence, limit: limit
        )
        let (scored, neuralDiagnostic) = rankedCandidates(
            candidates, snapshot: snapshot, recordDiagnostic: engine.typingLog != nil
        )
        let capsLock = engine.shift.state == .locked
        let words = engine.autocorrect.readingsOfferingOwnCapitals(scored.map(\.text), capsLock: capsLock, model: model)
        let adjustedDiagnostic = neuralDiagnostic.map { diag in
            var copy = diag
            copy.bigramReadings = engine.autocorrect.readingsOfferingOwnCapitals(
                diag.bigramReadings, capsLock: capsLock, model: model
            )
            return copy
        }
        let elapsed = clock() - started
        lastDecodeTime = elapsed
        if let letter = slidTapLetter(stroke), let start = stroke.points.first,
           !words.prefix(2).contains(where: { Self.word($0, startsAndEndsWith: letter) }) {
            // A tap that slid: its letter goes in as a tap's would, after the space a swiped
            // word before it keeps pending and with the capital shift gives it.
            engine.endSwipe(typing: [], points: stroke.points.count, decodeTime: elapsed)
            engine.commitRescuedSwipeTap(id: id, at: start)
            return
        }
        if isMicroRoll(stroke, layout: layout), let start = stroke.points.first,
           stroke.wasMidWord || words.first.map(isRareMicroRollWord) == true {
            // Mid-word, any two-key micro-roll (even common words like "as", "in", "on", "to")
            // is a fast thumb roll off a letter tap; at a word boundary, rare readings rescue too.
            engine.endSwipe(typing: [], points: stroke.points.count, decodeTime: elapsed)
            engine.commitRescuedSwipeTap(id: id, at: start)
            return
        }
        engine.endSwipe(typing: words, points: stroke.points.count, decodeTime: elapsed,
                        topScore: scored.first.map { -$0.cost },
                        margin: scored.count > 1 ? scored[1].cost - scored[0].cost : nil,
                        scoredCandidates: engine.autocorrect.typingLMReadsField && engine.autocorrect.typingLM != nil ? scored : [],
                        leftContext: leftContext,
                        neuralDiagnostic: adjustedDiagnostic)
    }

    /// The last point of a row-2 to space-bar downward stroke, or nil for any other swipe.
    private func rowTwoSpaceRescue(_ stroke: Stroke, layout: KeyboardLayout) -> CGPoint? {
        guard let first = stroke.points.first, let last = stroke.points.last,
              let down = layout.hitTest(first), down.row == 2,
              down.character?.first?.isLetter == true,
              layout.hitTest(last)?.kind == .space else { return nil }
        let dx = last.x - first.x
        let dy = last.y - first.y
        guard dy > 0, dy > abs(dx), distinctLetterKeys(stroke, layout: layout).count <= 2 else { return nil }
        return last
    }

    /// Up to this many letter keys under a short stroke before it is a thumb roll.
    private static let microRollKeyReach = 2
    /// Nats above which a short stroke's reading is rare enough to be a micro-roll's junk.
    /// "we" (5.9) and "as" (5.0) stay; "re" (9.0) and "jk" (12.0) do not.
    private static let microRollCommonCost = 8.5
    /// Everyday two-key words the model itself finds costly ("ok" is 10.0 nats): prose
    /// still, never a roll's junk.
    private static let microRollEverydayWords: Set<String> = ["ok"]

    private func distinctLetterKeys(_ stroke: Stroke, layout: KeyboardLayout) -> Set<String> {
        Set(stroke.points.compactMap { point in
            guard let key = layout.hitTest(point), key.character?.first?.isLetter == true else { return nil }
            return key.character
        })
    }

    /// A short, quick stroke across one or two letters: the shape a thumb makes rolling off a
    /// key, not the deliberate path through a word's letters.
    private func isMicroRoll(_ stroke: Stroke, layout: KeyboardLayout) -> Bool {
        guard distinctLetterKeys(stroke, layout: layout).count <= Self.microRollKeyReach,
              let first = stroke.times.first, let last = stroke.times.last, last >= first,
              last - first < 0.18, let start = stroke.points.first else { return false }
        var length: CGFloat = 0
        var previous = start
        for point in stroke.points.dropFirst() {
            length += hypot(point.x - previous.x, point.y - previous.y)
            previous = point
        }
        let maxLength = stroke.wasMidWord ? threshold * 1.95 : threshold * 1.6
        return length < maxLength
    }

    /// Whether a micro-roll's reading is junk rather than common prose. Your own words stay.
    private func isRareMicroRollWord(_ word: String) -> Bool {
        let lower = word.lowercased()
        if Self.microRollEverydayWords.contains(lower) { return false }
        if engine.autocorrect.ownWords.contains(where: { $0.lowercased() == lower }) { return false }
        guard let index = model.index(of: lower) else { return true }
        return model.unigramCost(index) > Self.microRollCommonCost
    }

    /// How far (key pitches) a swipe may go from where it went down and still be a tap
    /// that slid, when it lifts on the key it started on.
    static let slidTapReach: CGFloat = 1.6

    /// The letter of a swipe that came back to the key it went down on without going more
    /// than `slidTapReach` pitches from it ("a" dragged a little too far and back): the
    /// decoder reads no word of one letter, so it read "as". Nil for any other swipe.
    private func slidTapLetter(_ stroke: Stroke) -> String? {
        guard let first = stroke.points.first, let last = stroke.points.last else { return nil }
        let reach = threshold * Self.slidTapReach
        guard stroke.points.allSatisfy({ hypot($0.x - first.x, $0.y - first.y) <= reach }) else { return nil }
        let layout = engine.layout
        guard let down = layout.hitTest(first), down == layout.hitTest(last),
              let letter = down.character, letter.count == 1 else { return nil }
        return letter.lowercased()
    }

    /// Whether `word` begins and ends on `letter`'s key ("lol" on l, "pop" on p): a word a
    /// swipe that comes back to its key can mean.
    static func word(_ word: String, startsAndEndsWith letter: String) -> Bool {
        func base(_ character: Character?) -> String? {
            character.map { String($0).lowercased().decomposedStringWithCanonicalMapping.unicodeScalars.first.map(String.init) ?? "" }
        }
        return word.count > 1 && base(word.first) == letter && base(word.last) == letter
    }

    /// The readings best first once a rare name or abbreviation costs `nameCost` more,
    /// and re-ranked with `snapshot` when provided.
    func ranked(_ candidates: [SwipeDecoder.Candidate], snapshot: TypingLMSnapshot? = nil) -> [String] {
        rankedCandidates(candidates, snapshot: snapshot).candidates.map(\.text)
    }

    private func rankedCandidates(
        _ candidates: [SwipeDecoder.Candidate],
        snapshot: TypingLMSnapshot? = nil,
        recordDiagnostic: Bool = false
    ) -> (candidates: [SwipeDecoder.Candidate], diagnostic: SwipeNeuralBlend.Diagnostic?) {
        let model = decoder.model
        let isEnglish = model.language == KeyboardLanguage.english.rawValue
        let englishNames = isEnglish && !engine.isUppercase && !engine.swipeStartsSentence
            ? HexWordList.bundled("en", "names")
            : nil
        let penalty = isEnglish ? Self.englishLowercaseNameCost : nameCost
        return SwipeNeuralBlend.rank(
            candidates,
            model: model,
            snapshot: snapshot,
            rareNameCost: penalty,
            isRareName: { text in
                if let englishNames {
                    let lower = text.lowercased()
                    guard !engine.autocorrect.ownWords.contains(where: { $0.lowercased() == lower }),
                          let share = englishNames.value(of: lower),
                          share >= TypingDecoder.strongProperNounShare else { return false }
                    return model.index(of: lower).map { model.unigramCost($0) > Self.commonNameCost } ?? false
                }
                guard !isEnglish, engine.swipeReadsAsName(text) else { return false }
                return model.index(of: text).map { model.unigramCost($0) > Self.commonNameCost } ?? true
            },
            spelling: { lower in engine.autocorrect.modelSpelling(of: lower) },
            recordDiagnostic: recordDiagnostic
        )
    }

    // MARK: - The word so far

    /// Reads the path so far off the main thread, at most every `previewInterval`, and shows
    /// its best word in the strip while the swipe is still the same one.
    private func schedulePreview() {
        guard let swipe = active, !previewInFlight, swipe.stroke.points.count >= 3 else { return }
        let now = clock()
        guard now - lastPreviewAt >= Self.previewInterval else { return }
        previewInFlight = true
        lastPreviewAt = now
        let decoder = decoder, keys = engine.swipeKeys, previous = engine.swipePreviousWord, startsSentence = engine.swipeStartsSentence
        let leftContext = engine.swipeLeftContext
        let initialSnapshot = engine.swipeNeuralSnapshot(leftContext: leftContext)
        let previewLimit = initialSnapshot != nil ? SwipeNeuralBlend.previewCandidateLimit : 3
        let points = swipe.stroke.points.map(engine.layout.joinedForSwipe), times = swipe.stroke.times, generation = generation
        Self.previewQueue.async { [weak self] in
            let candidates = decoder.decode(points, times: times, keys: keys, previous: previous, startsSentence: startsSentence, limit: previewLimit)
            DispatchQueue.main.async {
                MainActor.assumeIsolated {
                    guard let self else { return }
                    self.previewInFlight = false
                    guard self.generation == generation, self.active != nil else { return }
                    let activeSnapshot = self.engine.swipeNeuralSnapshot(leftContext: leftContext) ?? initialSnapshot
                    self.engine.showSwipePreview(self.ranked(candidates, snapshot: activeSnapshot))
                }
            }
        }
    }

    // MARK: - Spacing

    /// Whether a swiped word needs a space before it, as Apple's keyboard adds one: unless
    /// the text before the cursor is empty or ends in a space, a line break, an attachment
    /// (U+FFFC: a shared link's card or a picture in the text) or opening punctuation (a
    /// bracket, an opening quote, ¿ or ¡, or a mark that starts a word such as @ # /). A
    /// straight quote opens when nothing or a space comes before it. Apple's keyboard swipes
    /// "hello" right after an attachment with no space, in Messages after a link's card (which
    /// then moves the word to its own line) and in a text view after a picture mid-line (black
    /// box, iOS 27.2 simulator); Hex's space there began the word's line.
    static func needsSpace(before: String?) -> Bool {
        guard let before, let last = before.last else { return false }
        if last.isWhitespace || last.isNewline || last == "\u{FFFC}" || opening.contains(last) { return false }
        if last == "\"" || last == "'" {
            let previous = before.dropLast().last
            return !(previous == nil || previous!.isWhitespace || previous!.isNewline || opening.contains(previous!))
        }
        return true
    }

    private static let opening: Set<Character> = ["(", "[", "{", "<", "«", "‹", "“", "‘", "„", "¿", "¡", "@", "#", "/"]
}

extension KeyboardLanguage {
    /// Swipe typing's default layouts, English and Spanish. Another language swipes too with a
    /// typing model when Settings › Labs › Swipe typing in more languages is on
    /// (`FullKeyboardSettings.swipesIn`); elsewhere a drag stays a slide to another key.
    var supportsSwipeTyping: Bool { self == .english || self == .spanish }
}

/// The light trail behind a swiping finger: the last `tail` seconds of its path, which
/// shortens behind the finger and fades when it lifts. A shape layer, so the keyboard draws
/// no bitmap of its own for it.
@MainActor
final class SwipeTrailView: UIView {
    static let tail: TimeInterval = 0.45
    static let width: CGFloat = 6

    var palette = FullKeyboardPalette(isDark: false) {
        didSet { if palette != oldValue { shape.strokeColor = Self.color(palette).cgColor } }
    }
    var clock: () -> TimeInterval = { CACurrentMediaTime() }

    private let shape = CAShapeLayer()
    private var points: [(point: CGPoint, at: TimeInterval)] = []
    private var link: CADisplayLink?

    override init(frame: CGRect) {
        super.init(frame: frame)
        isUserInteractionEnabled = false
        isOpaque = false
        backgroundColor = .clear
        isAccessibilityElement = false
        shape.fillColor = nil
        shape.lineCap = .round
        shape.lineJoin = .round
        shape.lineWidth = Self.width
        shape.strokeColor = Self.color(palette).cgColor
        layer.addSublayer(shape)
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError() }

    static func color(_ palette: FullKeyboardPalette) -> UIColor {
        // The trail is drawn over the keys, so it follows them, not the glass.
        palette.keysAreDark ? UIColor(white: 1, alpha: 0.5) : palette.actionFill.withAlphaComponent(0.42)
    }

    override func layoutSubviews() {
        super.layoutSubviews()
        shape.frame = bounds
    }

    /// Off screen, the display link (which holds this view) stops.
    override func didMoveToWindow() {
        super.didMoveToWindow()
        if window == nil { clear() }
    }

    var isShowing: Bool { shape.path != nil }

    func begin(_ start: [CGPoint]) {
        shape.removeAllAnimations()
        shape.opacity = 1
        let now = clock()
        points = start.map { ($0, now) }
        if link == nil, window != nil {
            let link = CADisplayLink(target: self, selector: #selector(tick))
            link.add(to: .main, forMode: .common)
            self.link = link
        }
        redraw()
    }

    func appendCoalesced(_ point: CGPoint) {
        points.append((point, clock()))
    }

    func add(_ point: CGPoint) {
        points.append((point, clock()))
        redraw()
    }

    /// The finger lifted: the trail fades out.
    func fade() {
        stopTicking()
        guard shape.path != nil else { return }
        CATransaction.begin()
        CATransaction.setCompletionBlock { [weak self] in
            MainActor.assumeIsolated {
                guard let self, self.link == nil else { return }
                self.clear()
            }
        }
        let fade = CABasicAnimation(keyPath: "opacity")
        fade.fromValue = 1
        fade.toValue = 0
        fade.duration = 0.2
        shape.opacity = 0
        shape.add(fade, forKey: "fade")
        CATransaction.commit()
    }

    func clear() {
        stopTicking()
        points.removeAll()
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        shape.removeAllAnimations()
        shape.path = nil
        CATransaction.commit()
    }

    private func stopTicking() {
        link?.invalidate()
        link = nil
    }

    @objc private func tick() {
        redraw()
    }

    private func redraw() {
        // Points older than the tail drop off behind the finger, down to its last stretch.
        if let old = points.lastIndex(where: { $0.at < clock() - Self.tail }) {
            let drop = min(old, points.count - 2)
            if drop > 0 { points.removeFirst(drop) }
        }
        let path = CGMutablePath()
        if let first = points.first {
            path.move(to: first.point)
            for p in points.dropFirst() { path.addLine(to: p.point) }
        }
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        shape.path = points.count >= 2 ? path : nil
        CATransaction.commit()
    }
}
