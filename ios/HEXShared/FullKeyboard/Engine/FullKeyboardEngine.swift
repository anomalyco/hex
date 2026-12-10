import QuartzCore
import UIKit

/// Everything the keys do, apart from drawing: multitouch with rollover, shift, pages,
/// long-press accents, spacebar cursor trackpad, cautious autocorrect, double-space period,
/// auto-capitalization and accelerating delete. Touches are identified by any stable integer
/// so tests can drive it without `UITouch`.
@MainActor
final class FullKeyboardEngine {
    /// Apple's callout replaces the key's pop-up about 382 ms after it appeared (iOS 27.2, 60 fps
    /// recordings); Hex's took 420 at 0.4 s, a frame later to show.
    static let accentHoldDelay: TimeInterval = 0.36
    /// How far below the held key's middle a finger lets go to close the callout untyped.
    static let accentCancelDrop: CGFloat = 57.5
    static let accentSlop: CGFloat = 10
    static let trackpadActivationDistance: CGFloat = 10
    /// The dictation bar's space bar moves the cursor a character per this many points.
    static let trackpadPointsPerCharacter: CGFloat = 7.5
    /// Holding the space bar this long without sliding starts the trackpad, as Apple's does;
    /// letting go then types no space. A slide moves the cursor only after it; before it, a
    /// slide is still a tap, or with two or more languages a language swipe.
    /// Apple's space bar turns into the trackpad 330 to 365 ms after touch-down (iOS 27.2, the
    /// cursor's first move after holds of 250 to 550 ms), and travel before then doesn't count.
    static let trackpadHoldDelay: TimeInterval = 0.35
    /// A finger on the strip's bottom 8 pt rim this soon after a key went down or came up (or
    /// while one is down) types the row-1 key below it (`takesStripTouch(at:)`).
    static let stripTouchGuard: TimeInterval = 0.12
    /// How far past its `hitFrame` an unclaimed character touch must slide before re-anchoring
    /// onto a neighbouring character key.
    static let characterBorderCushion: CGFloat = 12.5
    /// How far along the space bar a language swipe must go; a shorter one types a space.
    static let languageSwipeDistance: CGFloat = 40

    var shift = ShiftStateMachine()
    var layerState = KeyboardLayerState()
    private(set) var field: KeyboardFieldKind = .text
    var touches: [Int: ActiveTouch] = [:]
    /// Touch ids in the order they went down.
    var touchOrder: [Int] = []
    var lastSpaceAt: TimeInterval?
    /// The text before the cursor just after a suggestion typed its word and a space (or held
    /// it, `spacePending`). A space typed next, while the text is still that, is swallowed.
    var suggestionSpaceBefore: String?
    /// Unified shadow state around Hex's own inserts and deletes (`FullKeyboardEngine+HostText`).
    var hostShadow: HostShadowText?
    /// Re-entrant synchronous `textDidChange` guard depth while Hex mutates `target`.
    var ownEditDepth = 0
    /// Active field routing state captured in `configureForField()` so `.text` sub-field switches reset cleanly.
    var activeRoute: KeyboardFieldRoute?
    var activeTakesEmoji = true
    var activeDocumentIdentifier: UUID?
    /// When a key last went down or came up, for `takesStripTouch(at:)`.
    var lastKeyTouchAt: TimeInterval?
    /// Two-thumb selection: the switch, the range picked, and the Dictate waiting on its words.
    var trackpadSelectionState = TrackpadSelectionState()
    /// Settings › Labs › Korean keyboard (두벌식): its switch and composing run.
    var korean = KoreanKeyboardState()

    /// Where each letter of the word being typed was tapped (nil for one that came another
    /// way, such as an accent), for Spatial autocorrect.
    var tokenTaps: [CGPoint?] = []
    /// Spatial autocorrect: where you tend to tap each letter, from its centre (Learn how I type).
    var tapOffsets: [Character: CGVector] = [:] {
        didSet { if tapOffsets != oldValue { syncDecoderKeys() } }
    }

    /// The layout language's word list, which lets the likelier of two neighbouring letters
    /// claim a few points of the other's touch target, as Apple's keyboard does ("th" then a
    /// tap on the e/d border types e). Used only while autocorrect is on in a text field
    /// that allows it; nil keeps every target fixed.
    var letterOdds: TypingDecoderModel? {
        didSet {
            if letterOdds !== oldValue {
                suggestionWorker.invalidate()
                continuationCache = nil
                wordStartMass = nil
                stripState.language = nil
                autocorrect.contextModel = letterOdds
                primeWordStarts()
            }
        }
    }
    /// How far past its own target a likelier letter may reach, in points.
    var letterReach: CGFloat = 5
    /// Nats of odds (ln of how many times likelier) a letter needs for each point it claims.
    var letterOddsPerPoint = 0.8
    var continuationCache: (prefix: [UInt8], mass: [Double]?)?
    /// The first letters' frequencies, the costliest to add up (every word), kept apart.
    var wordStartMass: [Double]??

    private(set) var activeAccentMenu: AccentMenu?
    private var activeAccentTouchID: Int?
    /// The callout cell under the finger when it opened. Apple's callout keeps the key's own
    /// character selected until the finger moves into another cell (iOS 27.2: held and let go
    /// at the screen's edge, where the callout shifts so another cell is under the finger, it
    /// types the key's own); then the cell under the finger is the one.
    private var accentOpenCell: Int?
    private(set) var suggestions: [KeyboardSuggestion] = []
    private var stripState = SuggestionStripState()

    let suggestionWorker: SuggestionWorker
    private let continuationWorker: SuggestionWorker

    let target: KeyboardTextTarget
    let autocorrect: AutocorrectEngine
    /// Learn how I type (Privacy); nil while off.
    var journal: TypingJournal? {
        didSet { syncLearning() }
    }

    var learning: TypingJournal? {
        guard let journal, TypingJournal.allows(field: field, target: target) else { return nil }
        return journal
    }
    /// Record typing logs (Privacy › Advanced); nil while it is off, in fields it skips, and in the
    /// app's fixtures. Every call through it is skipped (arguments too) while nil.
    var typingLog: TypingLogger? { didSet { autocorrect.recordsNeuralDiagnostic = typingLog != nil } }
    /// Adaptive touch (Labs): personal key centres for Spatial autocorrect, in place of
    /// `tapOffsets`, learned from taps with evidence of what you meant. Nil while off.
    var adaptiveTouch: AdaptiveTouch? {
        didSet {
            guard adaptiveTouch !== oldValue else { return }
            adaptiveTouch?.onChange = { [weak self] in self?.syncDecoderKeys() }
            adaptiveTouch?.clock = { [weak self] in self?.clock() ?? CACurrentMediaTime() }
            adaptiveTouch?.forget()
            syncAdaptiveField()
            syncDecoderKeys()
        }
    }

    /// Adaptive touch where this field lets it learn (text or web search allowing autocorrect).
    var adaptiveLearning: AdaptiveTouch?
    /// Settings › Labs › Shift key targets: the keys themselves read a touch with Adaptive
    /// touch's personal centres, in a band along each border (`personalKey`). Off, only the
    /// decoder reads them.
    var adaptiveHitTest = false {
        didSet { if adaptiveHitTest != oldValue { syncDecoderKeys() } }
    }
    /// The personal centres' offsets by letter, in points, while `adaptiveHitTest` is on and
    /// a profile is in use; else none.
    var hitOffsets: [Character: CGVector] = [:]

    private func syncAdaptiveField() {
        adaptiveLearning = adaptiveTouch.flatMap { AdaptiveTouch.allows(field: field, target: target) ? $0 : nil }
    }
    var width: CGFloat = 375 { didSet { if width != oldValue { rebuildLayout() } } }
    var orientation: KeyboardOrientation = .portrait { didSet { if orientation != oldValue { rebuildLayout() } } }
    var showsGlobe = false { didSet { if showsGlobe != oldValue { rebuildLayout() } } }
    /// Settings › Keyboard › Emoji, in fields that take emoji.
    var showsEmoji = false { didSet { if showsEmoji != oldValue { rebuildLayout() } } }
    /// Settings › Labs › Emoji shortcodes: what a closing ":" types for a name typed
    /// in full (":pizza"), set by the keyboard from the App Group; nil is off.
    var emojiShortcode: ((String?) -> EmojiShortcode.Replacement?)?
    var horizontalInset: CGFloat = 0 { didSet { if horizontalInset != oldValue { rebuildLayout() } } }
    /// An iPhone, or the iPhone Duo folded or unfolded (`KeyboardPosture`).
    var posture: KeyboardPosture = .phone { didSet { if posture != oldValue { rebuildLayout() } } }
    /// Which iPhone key plane to draw (`KeyboardPhoneSize`), from the screen's size.
    var phoneSize: KeyboardPhoneSize = .regular { didSet { if phoneSize != oldValue { rebuildLayout() } } }
    /// How far iOS set the keyboard in from each side of the screen (the Duo).
    var windowInset: CGFloat = 0 { didSet { if windowInset != oldValue { rebuildLayout() } } }
    /// The iPad keyboard to draw, docked or floating (`KeyboardPadPlacement`); nil on an iPhone.
    var pad: KeyboardPadPlacement? { didSet { if pad != oldValue { rebuildLayout() } } }
    /// The height the keys really have; the rows fit it where iOS gives less than asked for.
    var availableHeight: CGFloat? { didSet { if availableHeight != oldValue { rebuildLayout() } } }
    /// Settings › Keyboard › Hex key: the strip's trailing (Right) or leading (Left) end.
    var hexPlacement: HexKeyPlacement = .stripTrailing {
        didSet { if hexPlacement != oldValue { rebuildLayout(cause: "hex_placement") } }
    }
    /// Settings › Keyboard › Number row (off by default): 1 to 0 above row 1, on an iPhone.
    var showsNumberRow = false {
        didSet { if showsNumberRow != oldValue { rebuildLayout(cause: "number_row") } }
    }
    /// Settings › Labs › Join the keyboard when unfolded (off by default): the Duo
    /// unfolded upright draws the joined keyboard instead of the split one.
    var joinsUnfoldedKeyboard = false {
        didSet { if joinsUnfoldedKeyboard != oldValue { rebuildLayout(cause: "join_unfolded") } }
    }
    /// Settings › Labs › Dvorak punctuation keys (off by default): English's Dvorak
    /// letters gain comma and period on row 1 and a semicolon by the space bar, which type
    /// `<`, `>` and `:` with shift.
    var dvorakPunctuation = false {
        didSet { if dvorakPunctuation != oldValue { rebuildLayout(cause: "dvorak_punctuation") } }
    }
    /// Settings › Labs › Comma and period keys (off by default): a comma left of the
    /// space bar and a period right of it on an iPhone's letters page in a text field, unless
    /// Dvorak punctuation already puts them on row 1.
    var commaPeriodKeys = false {
        didSet { if commaPeriodKeys != oldValue { rebuildLayout(cause: "comma_period_keys") } }
    }
    /// Settings › Labs › No comma key: the comma goes and the period stays (KeyboardLayout).
    var noCommaKey = false {
        didSet { if noCommaKey != oldValue { rebuildLayout(cause: "no_comma_key") } }
    }
    /// Settings › Labs › Quick accents (off by default): a held letter's callout opens
    /// on its language's preferred accent (`AccentCatalog.primaryVariant`, Spanish "o" → "ó"),
    /// so letting go types it; sliding into another cell still picks that one.
    var quickAccentsEnabled = false
    /// Whether the keys have the number row's band: its switch is on and this is an iPhone (the
    /// iPad keeps Apple's rows; `KeyboardMetrics.for`).
    var hasNumberRow: Bool { showsNumberRow && pad == nil }
    /// The letters, accents and spelling dictionary (Settings › Keyboard › Languages).
    var language: KeyboardLanguage = .english {
        didSet {
            guard language != oldValue else { return }
            commitHangulComposition()
            cancelAllTouches()
            retroactiveRepair.resetForLanguage()
            autocorrect.setLanguage(language)
            rebuildLayout(cause: "language")
            refreshSuggestions()
        }
    }
    /// The letters and long presses on the keys when not `language`'s (`KeyboardLanguageList.layout`).
    var layoutLanguage: KeyboardLanguage? {
        didSet { if layoutLanguage != oldValue { cancelAllTouches(); rebuildLayout(cause: "language") } }
    }
    /// How the keys' language arranges its letters (Settings › Keyboard › Languages › Layout);
    /// nil, or one it doesn't offer, is its own.
    var letterLayout: KeyboardLetterLayout? {
        didSet { if letterLayout != oldValue { cancelAllTouches(); rebuildLayout(cause: "letters") } }
    }
    /// Bilingual autocorrect's second language on these keys (`KeyboardLanguageList.partner`),
    /// or nil.
    var partnerLanguage: KeyboardLanguage? {
        get { autocorrect.partner?.language }
        set {
            guard newValue != autocorrect.partner?.language else { return }
            autocorrect.setPartner(newValue)
            refreshSuggestions()
        }
    }
    /// Settings › Keyboard › Languages has two or more: a quick swipe along the space bar
    /// switches language (`onLanguageSwipe`) and the cursor slides once the space bar is held
    /// (`trackpadHoldDelay`), as on SwiftKey. With one, a slide before the hold is still a tap.
    var switchesLanguage = false
    /// Settings › Labs › Hold space to dictate: a still hold on the space bar starts a dictation
    /// where it moves the cursor (`holdSpace`), and a slide before the hold still switches
    /// language. Off, the hold is Apple's trackpad.
    var holdSpaceDictates = false
    /// Called when a hold on the space bar should dictate (`holdSpaceDictates`), as the Hex key's
    /// own hold does.
    var onHoldSpaceDictate: (() -> Void)?
    private(set) var layout = KeyboardLayout(width: 375)
    private(set) var layoutRevision = 0
    private var batchDepth = 0
    private var needsBatchedLayoutRebuild = false
    private var batchedLayoutCause: String?
    private var needsBatchedSuggestionRefresh = false

    var clock: () -> TimeInterval = { CACurrentMediaTime() }
    /// Called whenever something visible changed (page, shift, pressed keys, suggestions, accents).
    var onChange: (() -> Void)?
    /// Called after the keys typed or deleted anything.
    var onEdit: (() -> Void)?
    /// Called when an accent cell ticks, for selection haptics.
    var onSelectionStep: (() -> Void)?
    /// Called just before the return key types its line break, so a send can be noticed.
    var onReturn: (() -> Void)?
    /// Called when the emoji key is let go.
    var onEmojiKey: (() -> Void)?
    /// The iPad's hide-keyboard key was let go on.
    var onDismissKey: (() -> Void)?
    /// Called when a swipe along the space bar switches language: 1 for the next (a swipe
    /// to the left), -1 for the one before.
    var onLanguageSwipe: ((Int) -> Void)?

    init(suggestionExecution: SuggestionWorker.Execution = .background, target: KeyboardTextTarget, autocorrect: AutocorrectEngine? = nil) {
        self.suggestionWorker = SuggestionWorker(execution: suggestionExecution)
        self.continuationWorker = SuggestionWorker(execution: suggestionExecution)
        self.target = target
        self.autocorrect = autocorrect ?? AutocorrectEngine()
        rebuildLayout()
    }

    var isUppercase: Bool { layerState.layer == .letters && shift.isUppercase }

    /// Settings › Key pop-ups. Off: pressed keys only darken, as with iOS's Character Preview off.
    var showsKeyPopups = true

    /// Settings › Keyboard › Auto-capitalization. Off, shift never turns itself on, whatever
    /// the field's `autocapitalizationType` asks, and autocorrect and swipe typing add no
    /// capitals (`AutocorrectEngine.addsCapitals`). Shift and caps lock still work.
    var autoCapitalizes = true {
        didSet {
            guard autoCapitalizes != oldValue else { return }
            autocorrect.addsCapitals = autoCapitalizes
            refreshAutoCapitalization()
            refreshSuggestions()
        }
    }

    /// What the field asks for, or no automatic capitals with Auto-capitalization off.
    var autoCapitalizationMode: AutoCapitalization.Mode {
        guard language != .korean, autoCapitalizes else { return .none }
        return AutoCapitalization.Mode(target.autocapitalizationType)
    }

    /// The key whose balloon shows: the newest character still held, or the one a 123, #+= or
    /// shift press slid onto (hidden while an accent menu is up).
    var previewKey: KeyboardKey? {
        guard activeAccentMenu == nil, !layout.isNumberPad else { return nil }
        for id in touchOrder.reversed() {
            guard let touch = touches[id] else { continue }
            if let slid = touch.slideKey { return slid }
            if touch.key.character != nil, !touch.committed {
                return touch.key
            }
        }
        return nil
    }

    // MARK: - Field

    /// Call when the keyboard appears or the field changes.
    func configureForField() {
        let route = KeyboardFieldRouting.route(for: target.keyboardType)
        if case .keys(let kind, let initialLayer) = route {
            field = kind
            layerState.reset(to: initialLayer)
        }
        activeRoute = route
        activeTakesEmoji = route.field.takesWords && target.keyboardType != .asciiCapable
        activeDocumentIdentifier = target.documentIdentifier
        shift.reset()
        korean.reset()
        lastSpaceAt = nil
        suggestionSpaceBefore = nil
        forgetTypingContext()
        tokenTaps.removeAll()
        swipedWord = nil
        swipeRetries.forget()
        finishedWord = nil
        stagedOwnWord = nil
        LearnedWordsStore.beginSession()
        retroactiveRepair.resetForField()
        autocorrect.forgetCorrection()
        adaptiveTouch?.beginSession()
        syncAdaptiveField()
        cancelAllTouches()
        trackpadSelectionState.pendingDictation = nil
        rebuildLayout(cause: "field")
        refreshAutoCapitalization()
        refreshSuggestions()
    }

    /// Call after the text or the cursor changed (including UIKit's per-keystroke echoes).
    func textDidChange() {
        adoptLazyDocumentIdentifierIfNeeded()
        commitHangulIfHostMoved()
        if isOwnEditEcho {
            let alreadyRefreshed = hostShadow?.refreshedSuggestions == true
            settleTypingContext()
            autocorrect.hostDidChange(beforeInput: typingContext)
            if !alreadyRefreshed {
                refreshAutoCapitalization()
                refreshSuggestions()
            }
            trackpadFieldChanged()
            if layout.language.isFrench, layout.key(.character(FrenchTyping.key)) != nil { onChange?() }
            return
        }
        forgetTypingContext()
        lastSpaceAt = nil
        suggestionSpaceBefore = nil
        tokenTaps.removeAll()
        swipedWord = nil
        finishedWord = nil
        stagedOwnWord = nil
        retroactiveRepair.cursorMoved()
        syncAdaptiveField()
        adaptiveTouch?.forget()
        autocorrect.hostDidChange(beforeInput: typingContext)
        refreshAutoCapitalization()
        refreshSuggestions()
        trackpadFieldChanged()
        // French's apostrophe key shows ’ or ´ by the character before the cursor.
        if layout.language.isFrench, layout.key(.character(FrenchTyping.key)) != nil { onChange?() }
    }

    /// Text moved by a path of Hex's own around the keys (a delete slide, a paste, a
    /// dictation, an undo): the host's report is the truth again, and no swipe's pending
    /// space belongs to the old text.
    func forgetTextAroundKeys() {
        forgetTypingContext()
        finishedWord = nil
        stagedOwnWord = nil
        retroactiveRepair.cursorMoved()
        swipedWord = nil
        swipeRetries.forget()
        autocorrect.clearDismantledCorrection()
    }

    func refreshAutoCapitalization() {
        let before = shift
        shift.refreshAutoCapitalization(
            AutoCapitalization.shouldCapitalize(
                mode: autoCapitalizationMode,
                before: typingContext,
                hasText: target.hasText,
                language: layout.language
            )
        )
        if shift != before {
            logState("auto")
            onChange?()
        }
    }

    var stripDecodeUs = 0
    var spaceDecodeUs = 0

    /// `neuralReady`: the typing model's odds for this boundary just arrived
    /// (`neuralBoundaryReady`). The strip keeps what it shows until the search that reads
    /// them is done, rather than borrowing the empty left slot first and flickering.
    func refreshSuggestions(neuralReady: Bool = false) {
        if batchDepth > 0 {
            needsBatchedSuggestionRefresh = true
            return
        }
        suggestionWorker.invalidate()
        syncLearning()
        if let swipeSuggestions {
            if !isSwiping { syncTypingLM(before: swipeLeftContext) }
            stripState.clear(contextPrefix: nil, layoutRevision: layoutRevision, language: autocorrect.language)
            publishSuggestions(displayed(swipeSuggestions))
            return
        }
        autocorrect.decoderTaps = currentTokenTaps
        let before = stripBefore
        syncTypingLM(before: before)
        let field = field
        let type = target.autocorrectionType
        let capitalizes = AutoCapitalization.shouldCapitalize(
            mode: autoCapitalizationMode, before: before, hasText: target.hasText, language: layout.language
        )
        let token = AutocorrectEngine.currentToken(in: before)
        // No lexical search at boundaries or in non-word fields. Commit always reads its
        // own current buffer, independently of this queued presentation work.
        guard field.takesWords, type != .no, let token,
              autocorrect.decoder != nil || letterOdds != nil || autocorrect.partner?.decoder != nil else {
            finishSuggestions(before: before, field: field, type: type, capitalizes: capitalizes)
            return
        }
        let mine = autocorrect.suggestionSearch(token: token, before: before, predictionModel: letterOdds)
        let partner = autocorrect.workingPartner
        let theirs = partner?.suggestionSearch(token: token, before: before, predictionModel: partner?.decoder?.model)
        let model = letterOdds
        let prefix = model?.encode(token.lowercased())
        let layoutRevision = layoutRevision
        // Keep slots 1–2 visually stable while the background search runs; stale tail taps are
        // rejected via `stripState` until `finishSuggestions` publishes the current buffer's results.
        if !neuralReady && suggestionWorker.execution != .immediate {
            let tail = stripState.carriedTail(
                before: before, token: token, current: suggestions,
                layoutRevision: layoutRevision, language: autocorrect.language, display: displayed
            )
            let literal = KeyboardSuggestion(displayText: "“\(token)”", replacement: token, kind: .keepLiteral)
            publishSuggestions(displayed(offeringRevert([literal] + tail)))
        }
        let needsMass = prefix != nil && continuationCache?.prefix != prefix
        suggestionWorker.submit({
            let started = DispatchTime.now().uptimeNanoseconds
            let results = (mine.run(), theirs?.run())
            let mass: [Double]?? = needsMass ? .some(prefix.flatMap { model?.continuations(after: $0) }) : nil
            return (results, mass, Int((DispatchTime.now().uptimeNanoseconds - started) / 1_000))
        }, completion: { [weak self] result in
            guard let self, self.stripBefore == before, self.layoutRevision == layoutRevision,
                  self.letterOdds === model, self.autocorrect.workingPartner === partner else { return }
            self.stripDecodeUs = result.2
            if let prefix, let computed = result.1 { self.continuationCache = (prefix, computed) }
            self.autocorrect.preparedSuggestions = result.0.0
            partner?.preparedSuggestions = result.0.1
            defer {
                self.autocorrect.preparedSuggestions = nil
                partner?.preparedSuggestions = nil
            }
            self.finishSuggestions(before: before, field: field, type: type, capitalizes: capitalizes)
        })
    }

    private func finishSuggestions(before: String?, field: KeyboardFieldKind, type: UITextAutocorrectionType?, capitalizes: Bool) {
        stripState.recordFresh(before: before, layoutRevision: layoutRevision, language: autocorrect.language)
        publishSuggestions(displayed(offeringRevert(autocorrect.suggestions(
            beforeInput: before, field: field, autocorrectionType: type,
            predictionModel: letterOdds, capitalizesNext: capitalizes
        ))))
    }

    private func publishSuggestions(_ next: [KeyboardSuggestion]) {
        guard next != suggestions else { return }
        suggestions = next
        typingLog?.suggestionsChanged(next)
        onChange?()
    }

    private func primeWordStarts() {
        continuationWorker.invalidate()
        guard let model = letterOdds else { return }
        continuationWorker.submit({ model.continuations(after: []) }, completion: { [weak self] mass in
            guard let self, self.letterOdds === model else { return }
            self.wordStartMass = .some(mass)
        })
    }

    func acceptSuggestion(_ suggestion: KeyboardSuggestion) {
        // `typeHeldSpace` asks `spacePending`, so the record stays until the pick's own insert
        // replaces it; every delete below counts the token in the host's text (`textBefore`).
        typeHeldSpace(before: suggestion)
        // A queued tap on a prediction must not replace a word started in the meantime.
        if suggestion.kind == .nextWord,
           AutocorrectEngine.currentToken(in: typingContext) != nil
            || typingContext.map({ !($0.isEmpty || $0.last == " " || $0.last!.isNewline) }) == true
            || !suggestions.contains(suggestion) { return }
        if stripState.rejects(suggestion) { return }
        // The strip shows a swipe's readings: mid-swipe they're only shown, after it one
        // takes the swiped word's place.
        if isSwiping { return }
        if suggestion.kind == .swiped {
            replaceSwipedWord(with: suggestion.replacement)
            return
        }
        if reapplyRetroactiveRepairIfNeeded(suggestion) {
            return
        }
        if suggestion.kind == .revert {
            revertCorrection()
            return
        }
        if suggestion.kind == .emoji { return acceptEmoji(suggestion) }
        // What the suggestion takes the place of: the word being typed, or a text
        // replacement's shortcut, which may hold digits or punctuation ("ad2").
        let before = textBefore
        let replacing = autocorrect.textReplacement(before: before)?.typed ?? AutocorrectEngine.currentToken(in: before)
        if let log = typingLog {
            let token = replacing ?? ""
            log.edit("suggestion", [
                TypingLogField("slot", suggestions.firstIndex(of: suggestion).map { .int($0) } ?? .null),
                TypingLogField("text", .string(suggestion.displayText)),
                TypingLogField("deleted", .string(token)),
                TypingLogField("inserted", .string(suggestion.replacement + " ")),
                TypingLogField("candidates", TypingLogger.candidates(suggestions)),
            ])
        }
        if let journal = learning {
            let token = replacing
            if let token, !token.isEmpty, token != suggestion.replacement {
                journal.record(.picked, typed: token, final: suggestion.replacement, language: autocorrect.language.rawValue)
            } else {
                journal.didFinish(word: token, language: autocorrect.language.rawValue)
                // Tapping what you typed over the autocorrection space would apply turns it down.
                if suggestion.kind == .keepLiteral, let token,
                   let autoFix = suggestions.first(where: \.willAutoReplace) {
                    let language = (autocorrect.lastFixLanguage ?? autocorrect.language).rawValue
                    journal.record(.keptTyped, typed: autoFix.replacement, final: token, language: language)
                }
            }
        }
        if let token = replacing {
            adaptiveLearning?.picked(
                token: token, replacement: suggestion.replacement,
                overCorrection: suggestion.kind == .keepLiteral && suggestions.contains(where: \.willAutoReplace),
                before: typingContext
            )
            rememberShadowDelete(before: before, count: token.count)
            withOwnEdit {
                for _ in 0..<token.count {
                    target.deleteBackward()
                }
            }
            if suggestion.kind == .keepLiteral {
                autocorrect.suppressAndKeep(token)
            }
        }
        insertPicked(suggestion.replacement)
    }

    /// Types an emoji from the emoji panel: no spacing or autocorrect around it.
    func insertEmoji(_ text: String, source: String) {
        commitHangulComposition()
        adaptiveTouch?.forget()
        learning?.didFinish(word: AutocorrectEngine.currentToken(in: typingContext), language: autocorrect.language.rawValue)
        insert(text, source: source)
    }

    // MARK: - Touches

    func commitHeldRolloverTouches() {
        for other in touchOrder {
            guard var touch = touches[other], !touch.committed else { continue }
            if touch.key.kind == .space, !touch.isLanguageSwipe {
                typeSpace(at: CGPoint(x: layout.unsplitX(touch.startPoint.x), y: touch.startPoint.y))
            } else if touch.key.character == nil {
                continue
            } else if activeAccentTouchID == other, let menu = activeAccentMenu {
                typingLog?.ui("accent_pick", [
                    TypingLogField("id", .int(other)),
                    TypingLogField("index", .int(menu.selectedIndex)),
                    TypingLogField("chosen", .string(menu.selectedOption)),
                    TypingLogField("rollover", .bool(true)),
                ])
                commitAccentSelection(menu.selectedOption)
                activeAccentMenu = nil
                activeAccentTouchID = nil
            } else if !commitFlick(touch) {
                commitCharacter(touch.key, at: touch.startPoint, down: touch.downPoint)
            }
            touch.committed = true
            touches[other] = touch
        }
    }

    func touchBegan(id: Int, at point: CGPoint, recordsTap: Bool = true) {
        // A key while a selection's actions show only dismisses them: it types nothing, and
        // neither does a third finger while both thumbs are still down.
        if selectionActionsShown {
            dismissTrackpadSelectionIfNeeded()
            return
        }
        if isSelectionActive { return }
        if isTrackpadActive {
            beginTwoThumbSelectionIfEnabled(with: id, at: point)
            return
        }
        let downPoint = point
        let point = pointOnKeys(point)
        guard let rawKey = layout.hitTest(point) else { return }
        lastKeyTouchAt = clock()
        // Read before the rollover below commits a held space: a second finger's shift press
        // must not unlock Caps Lock.
        let capsLockHolds = capsLockHoldsThroughRollover(for: rawKey)
        // Rollover: commit any held character, space or accent picker BEFORE running `key(at:)`
        // so `continuationMass` biases `letterReach` against the post-rollover context.
        commitHeldRolloverTouches()
        guard let key = key(at: point) else { return }

        var touch = ActiveTouch(
            key: key,
            startPoint: point,
            point: point,
            committed: false,
            returnLayer: nil
        )
        touch.claimed = !key.takes(point)
        touch.claimReach = touch.claimed ? Self.distance(from: point, to: key.hitFrame) : 0
        touch.downPoint = downPoint
        // A claimed key is not where the finger went down: its tap would teach the journal an
        // offset toward a neighbour instead of this key's own grip.
        if recordsTap, key.character != nil, !touch.claimed {
            learning?.recordTap(on: key, at: point)
        }
        if key.character != nil || key.kind == .delete || key.kind == .space || key.kind == .returnKey {
            noteTypedDuringHeldLayerSwitch()
        }
        switch key.kind {
        case .shift:
            if !capsLockHolds {
                shift.shiftDown(now: clock())
            }
            logState("shift_key")
        case .delete:
            deleteBackward()
        case .layerSwitch(let next):
            commitHangulComposition()
            touch.returnLayer = layerState.layer
            layerState.switchTo(next)
            if next == .letters, shift.state != .locked { shift.reset() }
            rebuildLayout(cause: "layer_key")
            if next == .letters { refreshAutoCapitalization() }
        case .character, .space, .returnKey, .hex, .globe, .emoji, .dismiss:
            break
        }
        touches[id] = touch
        touchOrder.append(id)
        onChange?()
    }

    @discardableResult
    func openAccentMenuIfEligible(forTouch id: Int) -> Bool {
        guard activeAccentMenu == nil,
              let touch = touches[id],
              !touch.committed,
              let base = touch.key.character.map(heldBase) else { return false }
        let dx = touch.point.x - touch.startPoint.x
        let dy = touch.point.y - touch.startPoint.y
        guard (dx * dx + dy * dy).squareRoot() <= Self.accentSlop else { return false }
        guard let options = AccentCatalog.options(for: base, uppercase: isUppercase, language: layout.language, letters: layout.letters),
              options.count > 1 else { return false }
        if let cell = layout.metrics.accentCellWidth {
            // Docked on an iPad: Apple's iPad menu, two rows, in place of the iPhone's arrangement.
            let arrangement = AccentMenu.padArrangement(options, opensLeft: touch.key.frame.midX > layout.width * 0.52)
            activeAccentMenu = AccentMenu.build(
                for: touch.key.frame, arrangement: arrangement, in: layout.width, horizontalInset: layout.horizontalInset,
                cellWidth: cell, cellHeight: AccentMenu.padCellHeight
            )
        } else if let arrangement = AccentCatalog.arrangement(for: base, uppercase: isUppercase, language: layout.language, letters: layout.letters) {
            activeAccentMenu = AccentMenu.build(
                for: touch.key.frame,
                arrangement: arrangement,
                in: layout.width,
                horizontalInset: layout.horizontalInset
            )
        } else {
            activeAccentMenu = AccentMenu.build(
                for: touch.key.frame,
                rawOptions: options,
                in: layout.width,
                horizontalInset: layout.horizontalInset
            )
        }
        activeAccentTouchID = id
        accentOpenCell = activeAccentMenu?.index(for: touch.point)
        preselectQuickAccent(for: base)
        typingLog?.ui("accent_open", [
            TypingLogField("id", .int(id)),
            TypingLogField("key", .string(TypingLogger.keyID(touch.key.kind))),
            TypingLogField("options", .strings(activeAccentMenu?.options ?? [])),
        ])
        onChange?()
        return true
    }

    /// Fixtures: select a callout option as sliding to it does.
    func debugSelectAccent(_ index: Int) {
        guard var menu = activeAccentMenu, menu.cellFrames.indices.contains(index), index != menu.selectedIndex else { return }
        menu.selectedIndex = index
        activeAccentMenu = menu
        accentOpenCell = nil
        onSelectionStep?()
        onChange?()
    }

    /// Settings › Labs › Quick accents: opens the callout on the held letter's main
    /// accent. Letters on the letters page only, so the 123 and #+= pages' held symbols and the
    /// mark keys ˇ and ʼ keep the key's own. `accentOpenCell` still holds the cell under the
    /// finger at opening, so only a slide into another cell changes the selection; a lift in
    /// place types the accent.
    private func preselectQuickAccent(for base: String) {
        guard quickAccentsEnabled, layerState.layer == .letters,
              base.first?.isLetter == true, base.uppercased() != base,
              var menu = activeAccentMenu,
              let primary = AccentCatalog.primaryVariant(
                  for: base, uppercase: isUppercase, language: layout.language, letters: layout.letters
              ),
              let index = menu.options.firstIndex(of: primary) else { return }
        menu.selectedIndex = index
        activeAccentMenu = menu
    }

    /// The callout's selection for a finger at `point` (`accentOpenCell`).
    private func accentIndex(in menu: AccentMenu, at point: CGPoint) -> Int {
        let under = menu.index(for: point)
        guard let open = accentOpenCell else { return under }
        if under == open { return menu.selectedIndex }
        accentOpenCell = nil
        return under
    }

    /// `time` is the touch's own (`UITouch.timestamp`), else now.
    func touchMoved(id: Int, to point: CGPoint, time: TimeInterval? = nil) {
        if moveTwoThumbSelection(id: id, to: point, time: time) { return }
        guard var touch = touches[id] else { return }
        touch.point = point

        // 1. Active long-press accent picker: horizontal drag selects the alternate character.
        if activeAccentTouchID == id, var menu = activeAccentMenu {
            // Settings › Labs › Numbers on row 1: a pull straight down leaves the callout for the
            // digit, which `moveFlick` below then takes.
            if layout.flicksHere, layout.metrics.pad == nil, touch.key.flick != nil,
               point.y - touch.startPoint.y > 4, point.y - touch.startPoint.y > abs(point.x - touch.startPoint.x) {
                activeAccentMenu = nil
                activeAccentTouchID = nil
            } else {
                let nextIndex = accentIndex(in: menu, at: point)
                touches[id] = touch
                if nextIndex != menu.selectedIndex {
                    menu.selectedIndex = nextIndex
                    activeAccentMenu = menu
                    onSelectionStep?()
                    onChange?()
                }
                return
            }
        }

        // 2. Spacebar cursor trackpad (`moveSpaceBar`): with two or more languages a slide of
        // 10 pt is a language swipe, and once held it moves the cursor.
        if touch.key.kind == .space, moveSpaceBar(&touch, id: id, to: point, time: time) {
            touches[id] = touch
            return
        }

        // 3. Holding 123, #+= or shift and sliding: the character key under the finger shows its
        // pop-up; over any other key, or off the keys, none does. Never a swipe: swipes start on
        // letters only.
        if Self.slidesToType(touch) {
            let next = slideTarget(for: touch, at: point)
            if next?.kind != touch.slideKey?.kind {
                touch.slideKey = next
                if next != nil { touch.hasSlid = true }
                touches[id] = touch
                onChange?()
                return
            }
            touches[id] = touch
            return
        }

        if moveFlick(&touch, id: id, to: point) { return }
        // 3b. A thumb that lands low on row 2 and slides onto the space bar means the space.
        if let space = rowTwoSlideToSpace(touch, at: point) {
            touches[id] = space
            onChange?()
            return
        }
        // 4. Sliding across character keys updates the active key and re-anchors the hold timer.
        // A letter the next-letter odds claimed keeps the touch while it stays within reach, and
        // every other touch keeps its key through a few points of drift across the border so a
        // thumb roll does not type the neighbour.
        let fastMidWordRoll: Bool = {
            guard allowsSwipes, isMidTappedWord,
                  touch.key.character?.first?.isLetter == true,
                  let downTime = touch.downTime, let now = time else { return false }
            let elapsed = now - downTime
            return elapsed > 0 && elapsed < 0.14
        }()
        // A touch your own centres claimed came down farther from its key than the letter
        // odds reach: it keeps the key through the same few points of drift from there.
        let borderCushion: CGFloat = touch.claimed
            ? max(letterReach, adaptiveHitTest && !hitOffsets.isEmpty ? touch.claimReach + letterReach : 0) : Self.characterBorderCushion
        if !fastMidWordRoll, touch.key.character != nil, !touch.committed,
           let under = layout.hitTest(point), under.character != nil, under.kind != touch.key.kind,
           Self.distance(from: point, to: touch.key.hitFrame) >= borderCushion {
            touch.claimed = false
            touch.key = under
            touch.startPoint = point
            touches[id] = touch
            onChange?()
            return
        }
        touches[id] = touch
    }

    /// Keeps a trackpad touch: once it `started`, a space or swiped word just typed is no
    /// longer the last thing typed. No haptic, as on Apple's.
    func trackpadUpdated(_ touch: ActiveTouch, id: Int, started: Bool = false) {
        touches[id] = touch
        guard started else { return }
        forgetTypingContext()
        lastSpaceAt = nil
        swipedWord = nil
    }

    /// The trackpad moved the cursor `offset` UTF-16 units: what the keys knew of the text
    /// by the old cursor no longer holds. No haptic per character, as on Apple's.
    func trackpadMovedCursor(by offset: Int) {
        commitHangulComposition()
        forgetTypingContext()
        tokenTaps.removeAll()
        finishedWord = nil
        stagedOwnWord = nil
        retroactiveRepair.cursorMoved()
        adaptiveTouch?.forget()
        suggestionSpaceBefore = nil
        target.adjustTextPosition(byCharacterOffset: offset)
        refreshAutoCapitalization()
        refreshSuggestions()
    }

    func touchEnded(id: Int, at point: CGPoint) {
        if endTwoThumbSelection(id: id, at: point) { return }
        guard var touch = touches.removeValue(forKey: id) else { return }
        touchOrder.removeAll { $0 == id }
        lastKeyTouchAt = clock()
        touch.point = point

        if activeAccentTouchID == id, let menu = activeAccentMenu {
            let index = accentIndex(in: menu, at: point)
            accentOpenCell = nil
            let chosen = menu.options[index]
            activeAccentMenu = nil
            activeAccentTouchID = nil
            // Let go well below the held key, the callout closes with nothing typed, as Apple's
            // does (iOS 27.2: 55 pt down types, 60 pt cancels; any distance up types).
            if point.y - menu.keyFrame.midY > Self.accentCancelDrop {
                typingLog?.ui("accent_cancel", [TypingLogField("id", .int(id))])
                onChange?()
                return
            }
            if !touch.committed {
                typingLog?.ui("accent_pick", [
                    TypingLogField("id", .int(id)),
                    TypingLogField("index", .int(index)),
                    TypingLogField("chosen", .string(chosen)),
                ])
                commitAccentSelection(chosen)
            }
            onChange?()
            return
        }

        switch touch.key.kind {
        case .character:
            if !touch.committed, !commitFlick(touch) {
                commitCharacter(touch.key, at: touch.startPoint, down: touch.downPoint)
            }
        case .shift:
            // Hold shift, slide to a letter, let go: a capital, as on Apple's keyboard.
            if let under = slideTarget(for: touch, at: point) {
                commitCharacter(under, at: point)
            }
            shift.shiftUp()
            logState("shift_key")
        case .space:
            if touch.isTrackpad {
                liftTrackpad(&touch)
                typingLog?.ui("trackpad_end", [
                    TypingLogField("id", .int(id)),
                    TypingLogField("offset", .int(touch.trackpadOffset)),
                ])
                typingLog?.context("trackpad")
            } else if touch.isLanguageSwipe, let step = Self.languageSwipeStep(from: touch.startPoint, to: point) {
                typingLog?.ui("language_swipe", [
                    TypingLogField("id", .int(id)),
                    TypingLogField("step", .int(step)),
                ])
                onLanguageSwipe?(step)
            } else if touch.heldToDictate {
                // The hold dictated instead of typing: the dictation puts its own words in.
                typingLog?.ui("space_hold_end", [TypingLogField("id", .int(id))])
            } else if !touch.committed {
                typeSpace(at: CGPoint(x: layout.unsplitX(touch.startPoint.x), y: touch.startPoint.y))
            }
        case .returnKey:
            commitHangulComposition()
            if target.enablesReturnKeyAutomatically == true && !target.hasText {
                typingLog?.edit("return", [
                    TypingLogField("returnKeyType", .string(TypingLogTraits.name(target.returnKeyType ?? .default))),
                    TypingLogField("ignored", .bool(true)),
                ])
                break
            }
            let afterSwipe = swipedWord != nil
            swipedWord = nil
            learning?.didFinish(word: AutocorrectEngine.currentToken(in: typingContext), language: autocorrect.language.rawValue)
            syncLearning()
            typingLog?.edit("return", [
                TypingLogField("inserted", .string("\n")),
                TypingLogField("returnKeyType", .string(TypingLogTraits.name(target.returnKeyType ?? .default))),
                TypingLogField("send", .bool(target.returnKeyType == .send)),
            ])
            onReturn?()
            // A text replacement and the word's own correction go in on return too, as on
            // Apple's keyboard; the new line goes in on its own, so a field's return (Send,
            // Search) still sees just "\n". finishWord respects takesWords and autocorrection.
            if !afterSwipe, !applyTextReplacement(ending: "") {
                autocorrect.decoderTaps = currentTokenTaps
                _ = finishWord(ending: "")
            }
            insert("\n", source: nil)
            typingLog?.context("return")
        case .layerSwitch:
            layerSwitchEnded(touch, at: point)
        case .emoji:
            onEmojiKey?()
        case .dismiss:
            onDismissKey?()
        case .delete, .hex, .globe:
            break
        }
        onChange?()
    }

    func touchCancelled(id: Int) {
        if cancelTwoThumbSelection(id: id) { return }
        if activeAccentTouchID == id {
            activeAccentMenu = nil
            activeAccentTouchID = nil
            typingLog?.ui("accent_cancel", [TypingLogField("id", .int(id))])
        }
        guard touches.removeValue(forKey: id) != nil else { return }
        touchOrder.removeAll { $0 == id }
        onChange?()
    }

    /// A selection finger is over: its touch goes with it, the space bar's trackpad touch too.
    func removeSelectionTouch(_ id: Int) {
        touches.removeValue(forKey: id)
        touchOrder.removeAll { $0 == id }
    }

    func cancelAllTouches() {
        let hadTouches = !touches.isEmpty || activeAccentMenu != nil || isSwiping || trackpadSelectionState.session != nil
        trackpadSelectionState.session = nil
        touches.removeAll()
        touchOrder.removeAll()
        isSwiping = false
        swipePreview = nil
        activeAccentMenu = nil
        activeAccentTouchID = nil
        if shift.isHeld {
            shift.shiftUp()
            logState("cancel")
        }
        if hadTouches { onChange?() }
    }

    // MARK: - Delete

    /// The delete key repeats after 360 ms, accelerates at 850 ms, and removes whole words after 1.4 s.
    static let repeatDelay: TimeInterval = 0.36
    static let repeatInterval: TimeInterval = 0.075
    static let fastRepeatAfter: TimeInterval = 0.85
    static let wordDeleteAfter: TimeInterval = 1.4

    /// Delete right after an autocorrection takes only the space or mark after it, as Apple's
    /// keyboard does (black box, iOS 27.2), and the strip then offers what you typed
    /// (`offeringRevert`); Adaptive touch keeps the word's taps for that revert.
    func deleteBackward(takesSwipeBack: Bool = true, source: String = "key") {
        if deleteHangulBackward() { return }
        if source == "key", undoRetroactiveRepairIfNeeded() { return }
        // The held space is a boundary question that deletes nothing: ask it before forgetting
        // what Hex typed, and keep the record when it answers, as the text has not changed.
        if takesSwipeBack, dropsHeldSpace() { return }
        retroactiveRepair.clearTransient()
        // Right after a swipe, delete takes back its whole word (and the space it added),
        // unless its experiment asks for one character at a time, as anywhere else.
        let swiped = swipedWord
        swipedWord = nil
        swipeRetries.willDelete(letterOf: takesSwipeBack && deletesSwipedWordsLetterByLetter ? swiped : nil)
        if takesSwipeBack, !deletesSwipedWordsLetterByLetter, let swiped, deleteSwipedWord(swiped) { return }
        let before = typingContext
        learning?.willErase(word: AutocorrectEngine.currentToken(in: before))
        if autocorrect.revertibleCorrection(before: before.map { String($0.dropLast()) }) == nil {
            adaptiveLearning?.willDelete(before: before)
        }
        if let log = typingLog {
            let deleted = (rawLastCharacterBeforeCursor ?? before?.last).map { String($0) }
            log.edit("delete", [
                deleted.map { TypingLogField("deleted", .string($0)) } ?? TypingLogField("deletedCount", .int(1)),
                TypingLogField("src", .string(source)),
            ])
        }
        if let last = before?.last, last.isLetter || last == "'", !tokenTaps.isEmpty {
            tokenTaps.removeLast()
        } else {
            tokenTaps.removeAll()
        }
        rememberShadowDelete(before: before, count: 1)
        withOwnEdit { target.deleteBackward() }
        autocorrect.noteDeleteAcrossCorrection(beforeDelete: before, afterDelete: typingContext)
        lastSpaceAt = nil
        didEdit()
    }

    func deleteWordBackward() {
        commitHangulComposition()
        retroactiveRepair.clearTransient()
        swipedWord = nil
        adaptiveTouch?.forget()
        guard let before = typingContext, !before.isEmpty else {
            deleteBackward(takesSwipeBack: false, source: "repeat_word")
            return
        }
        learning?.willErase(word: AutocorrectEngine.currentToken(in: before))
        var count = 0
        var index = before.endIndex
        while index > before.startIndex, before[before.index(before: index)].isWhitespace {
            index = before.index(before: index)
            count += 1
        }
        while index > before.startIndex, !before[before.index(before: index)].isWhitespace {
            index = before.index(before: index)
            count += 1
        }
        tokenTaps.removeAll()
        let deleteCount = max(1, count)
        typingLog?.edit("delete_word", [
            TypingLogField("deleted", .string(String(before.suffix(deleteCount)))),
            TypingLogField("src", .string("repeat_word")),
        ])
        rememberShadowDelete(before: before, count: deleteCount)
        withOwnEdit {
            for _ in 0..<deleteCount {
                target.deleteBackward()
            }
        }
        autocorrect.noteDeleteAcrossCorrection(beforeDelete: before, afterDelete: typingContext)
        lastSpaceAt = nil
        didEdit()
        typingLog?.context("delete_word")
    }

    // MARK: - Typing

    /// `down`: where a tap's finger went down, for Adaptive touch (nil for a slide from shift).
    private func commitCharacter(_ key: KeyboardKey, at point: CGPoint, down: CGPoint? = nil) {
        guard let character = key.character else { return }
        if typeHangul(character) {
            shift.didTypeOneShot()
            return
        }
        // The Dvorak punctuation keys' symbols follow a shift you pressed, or caps lock, not
        // auto-capitalization; the docked iPad's two-symbol keys have always followed both.
        let shifted = layout.metrics.pad?.isDocked == true || shift.isUserShift ? key.shifted : nil
        spaceBeforeNextWord(layerState.layer == .letters && shift.isUppercase ? shifted ?? character : character)
        var text = layerState.layer == .letters && shift.isUppercase ? shifted ?? character.uppercased() : character
        if layerState.layer == .letters {
            shift.didType()
        }
        if layerState.layer == .letters, typeLayoutRules(&text) { return }
        if typeEmojiShortcode(text) { return }
        if let down, layerState.layer == .letters, character.first?.isLetter == true {
            adaptiveLearning?.typed(character, down: down, slid: pointOnKeys(down) != point)
        }
        if dropsSuggestionSpace(before: text) || !correctWord(endingWith: text) {
            insert(text, source: "key", at: point)
        }
        logState("typed")
    }

    /// Punctuation that closes a word, as Apple's keyboard treats it: , . ! ? ; : ) and ".
    static let wordEnders: Set<Character> = SmartPunctuation.wordEnders

    /// Punctuation right after a word corrects it as space does ("teh," becomes "the,"), and
    /// goes in after the fix. Delete right after takes only the mark, as after a space.
    /// False when there is nothing to fix: the caller types the mark as usual. A "/" ends a
    /// word too ("teh/the"), with a sure fix only and no text replacement: it also joins
    /// paths and names in code (`AutocorrectEngine.replacementBeforeSlash`).
    func correctWord(endingWith text: String) -> Bool {
        guard text.count == 1, let mark = text.first, swipedWord == nil else { return false }
        let beforeSlash = mark == "/"
        guard beforeSlash || Self.wordEnders.contains(mark) else { return false }
        if !beforeSlash, applyTextReplacement(ending: text) { return true }
        let before = typingContext
        guard let last = before?.last, last.isLetter || last == "'", let token = AutocorrectEngine.currentToken(in: before) else { return false }
        // "approx." and "etc." are abbreviations, not typos.
        if mark == ".", AutocorrectEngine.abbreviations.contains(token.lowercased()) { return false }
        learning?.didFinish(word: token, language: autocorrect.language.rawValue)
        syncLearning()
        autocorrect.decoderTaps = currentTokenTaps
        guard finishWord(ending: text, sureOnly: beforeSlash) else { return false }
        finishedWord = nil
        lastSpaceAt = nil
        layerState.didInsert(text, field: field)
        rebuildLayoutIfNeeded()
        didEdit()
        return true
    }

    /// Puts your text replacement in place of its shortcut as `ending` (a space or a closing
    /// mark; nothing for return, whose new line follows) finishes it, as Apple's keyboard does
    /// (black box, iOS 27.2), whatever autocorrect would do. There, delete right after takes
    /// only `ending` back, never the replacement, and keeping the shortcut never turns it
    /// off: so no undo is recorded and nothing is learned. False, typing nothing, when no
    /// shortcut ends the text.
    private func applyTextReplacement(ending: String) -> Bool {
        let decodeStarted = DispatchTime.now().uptimeNanoseconds
        let before = typingContext
        guard field.takesWords, target.autocorrectionType != .no,
              let replaced = autocorrect.textReplacement(before: before) else { return false }
        let decodeUs = Int((DispatchTime.now().uptimeNanoseconds - decodeStarted) / 1_000)
        adaptiveLearning?.finish(token: replaced.typed, corrected: replaced.replacement, before: before)
        let prefix = before.map { String($0.dropLast(replaced.typed.count)) }
        ownWordEnded(nil, before: prefix)
        let rendered = replaced.replacement + smartened(ending, after: replaced.replacement.last)
        rememberTypingContext(before: prefix, inserted: rendered)
        typingLog?.edit("autocorrect", [
            TypingLogField("from", .string(replaced.typed)),
            TypingLogField("to", .string(replaced.replacement)),
            TypingLogField("deleted", .string(replaced.typed)),
            TypingLogField("inserted", .string(replaced.replacement + ending)),
            TypingLogField("textReplacement", .bool(true)),
            TypingLogField("decode_us", .int(decodeUs)),
        ] + correctionFeatures(from: replaced.typed, to: replaced.replacement))
        withOwnEdit {
            for _ in 0..<replaced.typed.count {
                target.deleteBackward()
            }
            target.insertText(rendered)
        }
        tokenTaps.removeAll()
        swipedWord = nil
        finishedWord = nil
        retroactiveRepair.clearTransient()
        lastSpaceAt = nil
        layerState.didInsert(ending, field: field)
        rebuildLayoutIfNeeded()
        didEdit()
        return true
    }

    var finishedWord: FinishedWord?
    var retroactiveRepair = RetroactiveWordRepair.State()
    /// Labs › Smart context autocorrect (`FullKeyboardEngine+NeuralLM`).
    var neuralTyping = NeuralTyping()
    /// A word typed as it is that may be your own, until the next word shows it stood
    /// (`FullKeyboardEngine+OwnWords`).
    var stagedOwnWord: StagedOwnWord?

    /// Corrects the word before the cursor as `ending` (a space or a closing mark) finishes
    /// it, and revises the word before it now that this one follows (`RetroactiveWordRepair`).
    /// `sureOnly` (a "/"): only this word, and only a sure fix; nothing joined or revised.
    private func finishWord(ending: String, sureOnly: Bool = false) -> Bool {
        let decodeStarted = DispatchTime.now().uptimeNanoseconds
        defer { spaceDecodeUs = Int((DispatchTime.now().uptimeNanoseconds - decodeStarted) / 1_000) }
        let before = typingContext ?? ""
        guard let token = AutocorrectEngine.currentToken(in: before) else { return false }
        if field.takesWords, target.autocorrectionType != .no,
           let undone = autocorrect.consumeDismantledRetype(beforeInput: before) {
            typingLog?.edit("autocorrect_undo", [TypingLogField("revertedVia", .string("retype"))])
            for change in undone {
                learning?.record(.undone, typed: change.to, final: change.from, language: change.language?.rawValue)
            }
            return false
        }
        if !sureOnly, let finished = finishedWord, before == finished.before + token,
           let taps = finished.taps, let space = finished.space, field.takesWords, target.autocorrectionType != .no,
           let merged = autocorrect.merge(
               first: finished.typed, firstTaps: taps, space: space, second: token,
               before: String(finished.before.dropLast())
           ) {
            let decodeUs = Int((DispatchTime.now().uptimeNanoseconds - decodeStarted) / 1_000)
            adaptiveTouch?.forget()
            stagedOwnWord = nil
            retroactiveRepair.clearTransient()
            let original = finished.text + " " + token
            let prefix = String(before.dropLast(original.count))
            let rendered = smartened(merged + ending, after: .some(prefix.last))
            rememberTypingContext(before: prefix, inserted: rendered)
            tokenTaps.removeAll()
            typingLog?.edit("autocorrect", [
                TypingLogField("from", .string(original)),
                TypingLogField("to", .string(merged)),
                TypingLogField("deleted", .string(original)),
                TypingLogField("inserted", .string(merged + ending)),
                TypingLogField("merged", .bool(true)),
                TypingLogField("decode_us", .int(decodeUs)),
            ] + correctionFeatures(from: original, to: merged))
            withOwnEdit {
                for _ in 0..<original.count {
                    target.deleteBackward()
                }
                target.insertText(rendered)
            }
            learning?.record(.autocorrected, typed: token, final: merged, language: autocorrect.language.rawValue)
            recordCorrection(original: original, corrected: merged, ending: ending, changes: [.init(from: token, to: merged, language: autocorrect.language)])
            swipedWord = nil
            return true
        }
        let fix = sureOnly
            ? autocorrect.replacementBeforeSlash(beforeInput: before, field: field, autocorrectionType: target.autocorrectionType)
            : autocorrect.replacementOnSpace(beforeInput: before, field: field, autocorrectionType: target.autocorrectionType)
        let fixLanguage = autocorrect.lastFixLanguage
        let word = fix?.replacement ?? token
        if !sureOnly, let finished = finishedWord,
           let revised = evaluateRetroactiveRevision(finished: finished, plainToken: token, nextWord: word, ending: ending, before: before) {
            spaceDecodeUs = Int((DispatchTime.now().uptimeNanoseconds - decodeStarted) / 1_000)
            swipedWord = nil
            stagedOwnWord = nil
            return commitRetroactiveRevision(
                revised: revised, token: token, word: word, fix: fix, fixLanguage: fixLanguage, ending: ending, before: before
            )
        }
        guard let fix else { return false }
        let decodeUs = Int((DispatchTime.now().uptimeNanoseconds - decodeStarted) / 1_000)
        retroactiveRepair.clearTransient()
        adaptiveLearning?.finish(token: token, corrected: fix.replacement, previousRevised: false, before: before)
        let inserted = word + ending
        let prefix = String(before.dropLast(fix.original.count))
        ownWordEnded(nil, before: prefix)
        let rendered = smartened(inserted, after: .some(prefix.last))
        rememberTypingContext(before: prefix, inserted: rendered)
        tokenTaps.removeAll()
        var fields = [
            TypingLogField("from", .string(fix.original)),
            TypingLogField("to", .string(word)),
            TypingLogField("deleted", .string(fix.original)),
            TypingLogField("inserted", .string(inserted)),
        ]
        fields += correctionFeatures(from: fix.original, to: word) + forwardLMFields(before: prefix, replacement: word, sureOnly: sureOnly)
        fields.append(TypingLogField("decode_us", .int(decodeUs)))
        if ending != " " { fields.append(TypingLogField("ending", .string(ending))) }
        typingLog?.edit("autocorrect", fields)
        withOwnEdit {
            for _ in 0..<fix.original.count {
                target.deleteBackward()
            }
            target.insertText(rendered)
        }
        let changes: [AutocorrectEngine.AppliedCorrection.Change] = [.init(from: fix.original, to: word, language: fixLanguage)]
        learning?.record(.autocorrected, typed: fix.original, final: word, language: fixLanguage?.rawValue)
        recordCorrection(original: fix.original, corrected: word, ending: ending, changes: changes)
        swipedWord = nil
        return true
    }

    /// Keeps the autocorrection just typed (`corrected` then `ending`) for the strip's revert.
    func recordCorrection(original: String, corrected: String, ending: String, changes: [AutocorrectEngine.AppliedCorrection.Change]) {
        let before = typingContext ?? ""
        let anchor = before.range(of: corrected, options: .backwards).map { String(before[..<$0.upperBound]) } ?? before
        autocorrect.recordAppliedCorrection(original: original, corrected: corrected, anchor: anchor, changes: changes)
    }

    /// The taps of the word being typed when every letter came from a key, else nil.
    private var currentTokenTaps: [CGPoint]? {
        let taps = tokenTaps.compactMap { $0 }
        return taps.count == tokenTaps.count && !taps.isEmpty ? taps : nil
    }

    private func commitAccentSelection(_ chosen: String) {
        spaceBeforeNextWord(chosen)
        if layerState.layer == .letters {
            shift.didType()
        }
        if layerState.layer == .letters, typeHeldMark(chosen) { return }
        insert(chosen, source: "accent")
        logState("typed")
    }

    /// `point` is where the space bar was tapped, as on the unsplit keyboard.
    private func typeSpace(at point: CGPoint? = nil) {
        spaceDecodeUs = 0
        commitHangulComposition()
        // Space never autocorrects a swiped word: it is a reading, not a typo.
        let previousSwiped = swipedWord
        let afterSwipe = previousSwiped != nil
        swipedWord = nil
        let now = clock()
        if let before = suggestionSpaceBefore {
            suggestionSpaceBefore = spacePending ? before : nil
            // Swallowing types and deletes nothing, so a host that lags is read as Hex typed.
            if before == typingContext, before.last == " " || suggestionSpaceBefore != nil {
                // Typed or held (`spacePending`) already; it counts, so a quick second press types ". ".
                typingLog?.edit("space_swallowed", [TypingLogField("after", .string("suggestion"))])
                lastSpaceAt = now
                tokenTaps.removeAll()
                layerState.didInsert(" ", field: field)
                rebuildLayoutIfNeeded()
                onChange?()
                return
            }
        }
        let beforeSpace = typingContext
        if DoubleSpacePeriod.shouldReplace(before: beforeSpace, lastSpaceAt: lastSpaceAt, now: now, field: field) {
            typingLog?.edit("double_space_period", [
                TypingLogField("deleted", .string(" ")),
                TypingLogField("inserted", .string(". ")),
            ])
            rememberTypingContext(before: beforeSpace.map { String($0.dropLast(1)) }, inserted: ". ")
            withOwnEdit {
                target.deleteBackward()
                target.insertText(". ")
            }
            tokenTaps.removeAll()
            finishedWord = nil
            retroactiveRepair.clearTransient()
            lastSpaceAt = nil
            layerState.didInsert(" ", field: field)
            rebuildLayoutIfNeeded()
            didEdit()
            typingLog?.context("space")
            return
        }
        let ending = holdsTypedSpace ? "" : " "
        defer { if ending.isEmpty { holdSpaceAfterWord(spaceBar: true) } }
        let token = AutocorrectEngine.currentToken(in: beforeSpace)
        let taps = currentTokenTaps
        learning?.didFinish(word: token, language: autocorrect.language.rawValue)
        syncLearning()
        autocorrect.decoderTaps = taps
        if !afterSwipe, applyTextReplacement(ending: ending) {
            lastSpaceAt = now
            typingLog?.context("space")
            return
        }
        if !afterSwipe, finishWord(ending: ending) {
            rememberFinishedWord(typed: token, taps: taps, space: point)
            lastSpaceAt = now
            layerState.didInsert(" ", field: field)
            rebuildLayoutIfNeeded()
            didEdit()
            typingLog?.context("space")
            return
        }
        insert(ending, source: "key")
        if !afterSwipe, let token { rememberFinishedWord(typed: token, taps: taps, space: point) }
        else if let previousSwiped, ending == " " { rememberFinishedSwipedWord(previousSwiped) }
        lastSpaceAt = now
        typingLog?.context("space")
    }

    /// `source` names the edit in typing logs; nil when the caller writes its own line.
    func insert(_ text: String, source: String?, at point: CGPoint? = nil) {
        commitHangulComposition()
        retroactiveRepair.clearTransient()
        swipedWord = nil
        // Anything but the next word's letters ends the chance to revise the word before.
        if !(text.count == 1 && (text.first?.isLetter == true || text == "'")) {
            finishedWord = nil
        }
        if text.count == 1, text.first?.isLetter == true {
            // Spatial autocorrect reads taps as on the unsplit keyboard (`KeyboardLayout.unsplitX`).
            tokenTaps.append(point.map { CGPoint(x: layout.unsplitX($0.x), y: $0.y) })
        } else {
            let taps = tokenTaps
            tokenTaps.removeAll()
            let before = typingContext
            let token = AutocorrectEngine.currentToken(in: before)
            adaptiveLearning?.finish(token: token, before: before)
            ownWordEnded(token, taps: taps, before: before)
        }
        let contextBefore = typingContext
        typeIntoField(text, source: source, before: contextBefore)
        lastSpaceAt = nil
        layerState.didInsert(text, field: field)
        rebuildLayoutIfNeeded()
        didEdit()
        if let source {
            typingLog?.edit("insert", [
                TypingLogField("inserted", .string(text)),
                TypingLogField("src", .string(source)),
                TypingLogField("decode_us", .int(stripDecodeUs + ((text.isEmpty || text == " ") ? spaceDecodeUs : 0))),
            ])
        }
    }

    /// Hands what the journal learned (typos, rejected corrections) to autocorrect;
    /// nothing while Learn how I type is off.
    private func syncLearning() {
        autocorrect.applyLearning(
            journal?.typingLearning(for: autocorrect.language) ?? TypingLearning(),
            partner: autocorrect.partner.flatMap { journal?.typingLearning(for: $0.language) }
        )
    }

    // MARK: - Swipe typing (Settings › Keyboard › Swipe typing; FullKeyboardEngine+SwipeTyping.swift)

    var swipedWord: SwipedWord?
    /// Words just taken back after swipes typed them, which the next swipe there skips.
    let swipeRetries = SwipeRetries()
    /// Settings › Labs › Delete swiped words letter by letter (off by default).
    var deletesSwipedWordsLetterByLetter = false
    /// From a touch becoming a swipe until it ends.
    var isSwiping = false
    /// What the swipe under way reads as so far, for the strip.
    var swipePreview: String?

    // MARK: - Layout

    func rebuildLayoutIfNeeded() {
        if layout.layer != layerState.layer {
            rebuildLayout(cause: "layer_auto")
        }
    }

    func performBatchUpdates(_ updates: () -> Void) {
        batchDepth += 1
        updates()
        batchDepth -= 1
        guard batchDepth == 0 else { return }
        if needsBatchedLayoutRebuild {
            let cause = batchedLayoutCause ?? "layout"
            needsBatchedLayoutRebuild = false
            batchedLayoutCause = nil
            rebuildLayout(cause: cause)
        }
        if needsBatchedSuggestionRefresh {
            needsBatchedSuggestionRefresh = false
            refreshSuggestions()
        }
    }

    func rebuildLayout(cause: String = "layout") {
        if batchDepth > 0 {
            needsBatchedLayoutRebuild = true
            if batchedLayoutCause == nil || cause != "layout" {
                batchedLayoutCause = cause
            }
            return
        }
        layoutRevision &+= 1
        layout = KeyboardLayout(
            width: width,
            orientation: orientation,
            layer: layerState.layer,
            field: field,
            showsGlobe: showsGlobe,
            showsEmoji: showsEmoji,
            horizontalInset: horizontalInset,
            language: layoutLanguage ?? language,
            letters: letterLayout,
            posture: posture,
            windowInset: windowInset,
            hexPlacement: hexPlacement,
            phoneSize: phoneSize,
            pad: pad,
            numberRow: hasNumberRow,
            joinsUnfoldedKeyboard: joinsUnfoldedKeyboard,
            dvorakPunctuation: dvorakPunctuation,
            commaPeriodKeys: commaPeriodKeys,
            noCommaKey: noCommaKey,
            availableHeight: availableHeight
        )
        autocorrect.setKeys(layout.language, letters: layout.letters)
        syncDecoderKeys()
        logState(cause)
    }
}
