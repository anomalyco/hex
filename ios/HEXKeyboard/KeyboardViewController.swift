import os
import SwiftUI
import UIKit

@MainActor
final class KeyboardViewController: UIInputViewController {
    private let bridge = KeyboardBridge()
    let viewModel = KeyboardViewModel()
    private let localDictation = KeyboardLocalDictation()
    private var pollTimer: Timer?
    private var coldStartJobID = UUID().uuidString
    private var lastURLRefreshBucket: Int = 0
    private var lastFullAccessReport: KeyboardFullAccessReport?
    /// When this keyboard process started (its first load): its Full Access reports' generation.
    private static let processLaunchedAt = Date().timeIntervalSince1970
    private var surface: UIView?
    private var fullKeyboard: FullKeyboardView?
    /// The dictation bar's emoji panel, at the full keyboard's height while it's open, and
    /// the index it reads (kept while the keyboard runs, as the full keyboard's).
    private var barEmojiPanel: EmojiPanelView?
    private var barEmojiLibrary: EmojiLibrary?
    private var heightConstraint: NSLayoutConstraint?
    /// The dictation bar's top edge, `barTopInset` below the keyboard's.
    private var barTopConstraint: NSLayoutConstraint?
    /// A thin material under the surface, mounted only when iOS kept an earlier Hex keyboard on
    /// screen in this field (`KeyboardsOnScreen`): then Apple's keys may be under this one, and
    /// through the material they have no shapes. Otherwise Hex allocates no blur view and sits
    /// clear on iOS's glass panel.
    private var backdrop: KeyboardBackdropView?
    private var didConfigureView = false
    /// Hex's keyboards on screen in this process, and this one's name among them.
    private static var onScreen = KeyboardsOnScreen() {
        didSet {
            guard onScreen != oldValue else { return }
            NotificationCenter.default.post(name: onScreenDidChange, object: nil)
        }
    }
    private static let onScreenDidChange = Notification.Name("anomaly.hex.mobile.keyboard.onScreenDidChange")
    private final class WeakInputView {
        weak var view: KeyboardInputView?
        init(_ view: KeyboardInputView) { self.view = view }
    }
    private static var inputViews: [Int: WeakInputView] = [:]
    private static var lastKeyboardID = 0
    private let keyboardID: Int = {
        KeyboardViewController.lastKeyboardID += 1
        return KeyboardViewController.lastKeyboardID
    }()
    private var pollInterval: TimeInterval = 0
    private var lastSettingsSyncAt: TimeInterval = 0
    private var didWarmLexicon = false
    /// Learn how I type: what becomes of each dictation Hex inserts.
    private let dictationEdits = DictationEditTracker()
    private lazy var documentTarget = DocumentProxyTextTarget { [weak self] in self?.textDocumentProxy }
    /// Type as I speak: the live words in the field while recording.
    private lazy var liveTyping = KeyboardLiveTyping(target: documentTarget)
    /// Record typing logs: the process's logger while the experiment is on.
    private var typingLog: TypingLogger?
    /// The field the current typing log session is for.
    private var typingLogTraits: TypingLogTraits?
    /// Follows dictations for typing logs' outcomes, apart from Learn how I type's tracker.
    private let logDictationEdits = DictationEditTracker()
    private var pendingHostContext: DispatchWorkItem?
    /// Hides the translation note (`showTranslationNote`).
    private var translationNoteWork: DispatchWorkItem?
    /// How long the note that a dictation went in as spoken stays up.
    static let translationNoteDuration: TimeInterval = 8
    private var isShown = false
    private var isSyncingFromBridge = false
    /// Retired while a newer Hex keyboard sits over this one in the same field (`KeyboardsOnScreen`):
    /// keeps listening and restores its surface if the newer one goes away.
    private var isRetired = false
    /// This appearance hasn't yet checked Settings › Keyboard › Auto-start, which waits until
    /// its keys are up (and UIKit has named the field).
    private var autoStartPending = false
    private let switchGuess = KeyboardSwitchGuessStore()
    /// Notes when the field's app goes to the background, for `KeyboardSwitchGuess`; one per process.
    private static let hostLeaveObserver: NSObjectProtocol = NotificationCenter.default.addObserver(
        forName: .NSExtensionHostDidEnterBackground,
        object: nil,
        queue: .main
    ) { _ in
        KeyboardSwitchGuessStore().hostLeft(at: Date().timeIntervalSince1970)
    }
    /// The dictation bar's key haptic; the full keyboard has its own generator.
    private lazy var barHaptics = UIImpactFeedbackGenerator(style: FullKeyboardView.keyTickStyle(hapticStrength))
    private var barCoreHaptics: CoreHapticsKeyTickDriver?
    /// Settings › Labs › Steadier key haptics as of the last bridge sync.
    private var usesCoreHapticsKeyTicks = true
    /// Settings › Keyboard › Strength as of the last bridge sync.
    private var hapticStrength = KeyHapticStrength.light {
        didSet {
            if hapticStrength != oldValue { barHaptics = UIImpactFeedbackGenerator(style: FullKeyboardView.keyTickStyle(hapticStrength)) }
        }
    }
    /// The dictation bar's selection ticks, as the full keyboard's.
    private lazy var barSelectionHaptics = UISelectionFeedbackGenerator()
    /// The Hex key's last touch-down (wall clock), where a start's probe timeline begins.
    private var hexKeyPressedAt: TimeInterval?
    private var warmStartTimeline: WarmStartTimeline?
    /// What `scheduleLaunchWork` will still run once the keys are up.
    private var launchWork: [DispatchWorkItem] = []
    /// iOS warned this keyboard about memory: optional work stays off.
    private var memoryWarned = false
    /// The launch's optional work ran: Translation's languages may be listed from now on.
    var mayRunOptionalWork = false
    var languageSignature: String?

    /// Haptics need Full Access, and Settings › Keyboard › Haptics covers both keyboards.
    private var allowsKeyHaptics: Bool {
        hasFullAccess && hapticsSetting
    }

    /// Settings › Keyboard › Haptics as of the last bridge sync (on appearing and every poll),
    /// so a key press doesn't open the App Group's settings to ask.
    private var hapticsSetting = true

    /// UIKit's own input view, as a `KeyboardInputView` so the keys can click.
    override func loadView() {
        super.loadView()
        let system = inputView
        let input = KeyboardInputView(frame: system?.frame ?? .zero, inputViewStyle: system?.inputViewStyle ?? .keyboard)
        input.allowsSelfSizing = system?.allowsSelfSizing ?? false
        input.autoresizingMask = system?.autoresizingMask ?? []
        input.translatesAutoresizingMaskIntoConstraints = system?.translatesAutoresizingMaskIntoConstraints ?? true
        inputView = input
        if viewIfLoaded !== input { view = input }
        Self.inputViews[keyboardID] = WeakInputView(input)
    }

    deinit {
        // iOS frees a keyboard it never said disappeared without another word.
        let id = keyboardID
        Task { @MainActor in
            KeyboardViewController.onScreen.disappeared(id)
            KeyboardViewController.inputViews.removeValue(forKey: id)?.view?.unmountHexViews()
        }
    }

    override func viewDidLoad() {
        super.viewDidLoad()
        reportFullAccess(force: true)
        // Before any typing log starts: the keyboard may update before Hex is opened.
        TypingLogSettings().turnOffOnce()
        KeyboardLocalDictation.allowHapticsWhileRecording()
        _ = Self.hostLeaveObserver
        configureView()
        lastSettingsSyncAt = 0
        syncFromBridge(animated: false)
    }

    override func viewWillAppear(_ animated: Bool) {
        super.viewWillAppear(animated)
        reportFullAccess(force: true)
        isRetired = false
        autoStartPending = true
        coldStartJobID = UUID().uuidString
        lastSettingsSyncAt = 0
        // The keyboard may come back for another field: settle on where the dictation was last seen.
        dictationEdits.finish(nil)
        mountSurface()
        fullKeyboard?.prepareForField()
        isShown = true
        Self.onScreen.appeared(keyboardID, in: currentDocument)
        updateBackdrop()
        beginTypingLogSession(trigger: "appear")
        syncFromBridge(animated: false)
        schedulePoll(force: true)
    }

    override func viewDidAppear(_ animated: Bool) {
        super.viewDidAppear(animated)
        // iOS holds back touches near the screen's side edges in a keyboard's window while it
        // waits to see whether they start a system gesture: on an iPhone they reached the keys
        // about 80 ms late (Record typing logs), so q, a, p, l, shift and delete lagged and
        // could land after the next key. Apple's own keyboard has no such delay.
        view.window?.gestureRecognizers?.forEach { $0.delaysTouchesBegan = false }
        fullKeyboard?.keyboardDidAppear()
        fullKeyboard?.offerModelNotice()
        // Onboarding's practice tells Hex's keyboard on screen from another one, or iOS's
        // dictation, by these.
        bridge.recordKeyboardShown(at: Date().timeIntervalSince1970)
        scheduleLaunchWork()
    }

    /// The work a keyboard needs only once its keys are up waits for its first frame
    /// (`KeyboardLaunchWork`): the text checker and lexicon, then, while memory allows, Apple
    /// Speech's and Translation's languages and the capture page. Until that frame iOS shows
    /// an empty panel, and it goes back to the previous keyboard when a keyboard is slow to
    /// draw or ends while it starts.
    private func scheduleLaunchWork() {
        launchWork.forEach { $0.cancel() }
        let lexicon = DispatchWorkItem { [weak self] in
            guard let self, self.isShown else { return }
            self.warmFullKeyboardLexiconIfNeeded()
        }
        let optional = DispatchWorkItem { [weak self] in
            guard let self, self.isShown,
                  KeyboardLaunchWork.allowsOptionalWork(
                      headroom: os_proc_available_memory(),
                      memoryWarned: self.memoryWarned
                  ) else { return }
            self.mayRunOptionalWork = true
            self.listDictationLanguagesIfNeeded()
            self.listTranslationLanguagesIfNeeded()
            self.prepareLocalDictationIfNeeded()
        }
        // After the optional work's turn: opening the microphone is the heaviest thing the
        // keyboard does, and iOS gives up on a keyboard slow to draw.
        let autoStart = DispatchWorkItem { [weak self] in
            self?.autoStartDictationIfPending()
            // Settings › Dictation › Speech model in keyboard: last, and it loads off the main thread.
            // After a memory warning it loads nothing, and says so.
            if let self, self.isShown, self.hasFullAccess {
                if KeyboardCohereNano.wantsTakeover() {
                    KeyboardParakeet.shared.releaseForOtherModel()
                    KeyboardCohereNano.shared.warmUp(memoryWarned: self.memoryWarned)
                } else {
                    KeyboardCohereNano.shared.releaseIfUnused()
                    KeyboardParakeet.shared.warmUp(memoryWarned: self.memoryWarned)
                }
            }
        }
        launchWork = [lexicon, optional, autoStart]
        DispatchQueue.main.asyncAfter(deadline: .now() + KeyboardLaunchWork.afterFirstFrame, execute: lexicon)
        DispatchQueue.main.asyncAfter(deadline: .now() + KeyboardLaunchWork.optionalWorkDelay, execute: optional)
        DispatchQueue.main.asyncAfter(deadline: .now() + KeyboardLaunchWork.autoStartDelay, execute: autoStart)
    }

    /// Settings › Keyboard › Auto-start for this appearance: Always, or When switching if you
    /// seem to have switched back to Hex in this field (`KeyboardSwitchGuess`).
    private func wantsAutoStart() -> Bool {
        switch FullKeyboardSettings().dictationBarAutoStart {
        case .never: false
        case .always: true
        case .whenSwitching: switchGuess.guess.isSwitchBack(to: currentDocument)
        }
    }

    /// Starts dictating as Dictate's tap would, only on the dictation bar, idle, and where it
    /// dictates without leaving the field: a warm Hex session or in-keyboard dictation, never
    /// by opening Hex.
    private func autoStartDictationIfPending() {
        guard autoStartPending, isShown else { return }
        autoStartPending = false
        guard wantsAutoStart(), fullKeyboard == nil, barEmojiPanel == nil, viewModel.hasFullAccess,
              viewModel.stagePhase == .idle,
              !KeyboardFieldRouting.route(for: textDocumentProxy.keyboardType).field.isNumberPad
        else { return }
        switch viewModel.route {
        case .warm:
            startWarmDictation()
        case .inKeyboard:
            viewModel.onLocalDictateTap?()
        case .setUp, .needsModel, .opensHex:
            break
        }
    }

    override func viewWillDisappear(_ animated: Bool) {
        super.viewWillDisappear(animated)
        bridge.recordKeyboardHidden(at: Date().timeIntervalSince1970)
        switchGuess.keyboardHid(in: currentDocument, at: Date().timeIntervalSince1970)
        KeyboardNeuralLM.shared.clearPrefetch()
        autoStartPending = false
        isRetired = false
        if dictationEdits.isTracking { dictationEdits.finish(editContext) }
        TypingJournal.sharedIfEnabled()?.flush()
        AdaptiveTouch.current?.save()
        isShown = false
        Self.onScreen.disappeared(keyboardID)
        launchWork.forEach { $0.cancel() }
        launchWork = []
        viewModel.dismissDictationBlock()
        fullKeyboard?.engine.commitHangulComposition()
        fullKeyboard?.tearDownKeyHaptics()
        barCoreHaptics?.tearDown()
        barCoreHaptics = nil
        closeBarEmojiPanel()
        // A dictation under way finishes without the keyboard, and the next one delivers it.
        liveTyping.keyboardWillHide()
        localDictation.keyboardWillHide()
        endTypingLogSession(reason: "disappear", settleDictation: editContext)
        pollTimer?.invalidate()
        pollTimer = nil
    }

    override func viewDidDisappear(_ animated: Bool) {
        super.viewDidDisappear(animated)
        guard !isShown else { return }
        fullKeyboard?.keyboardDidDisappear()
        backdrop?.removeFromSuperview()
        backdrop = nil
    }

    override func didReceiveMemoryWarning() {
        super.didReceiveMemoryWarning()
        memoryWarned = true
        // First: it is the cheapest of the keyboard's models to load again.
        KeyboardNeuralLM.shared.handleMemoryWarning()
        fullKeyboard?.handleMemoryWarning()
        barCoreHaptics?.tearDown()
        barCoreHaptics = nil
        closeBarEmojiPanel()
        barEmojiLibrary = nil
        EmojiLibrary.evictCached()
        localDictation.handleMemoryWarning()
        typingLog?.flush()
        TypingJournal.sharedIfEnabled()?.flush()
        if !isShown { tearDownSurface() }
    }

    override func viewWillLayoutSubviews() {
        super.viewWillLayoutSubviews()
        if let fullKeyboard {
            applyHeight(fullKeyboard.preferredHeight)
        } else {
            applyBarInset()
        }
    }

    /// The dictation bar's own height, under `barTopInset`: 4 pt top padding, the 40 pt
    /// top row (44 pt tap areas around 26 pt pills), a 2 pt gap, the 44 pt stage well, an
    /// 8 pt gap, the 42 pt keys, and 6 pt bottom padding.
    private static let barHeight: CGFloat = 146

    /// On an iPad, iPadOS adds its shortcut bar (undo, redo, paste, and the app's own buttons)
    /// to a custom keyboard. It sits above the keyboard, but on iPadOS 26 some apps drew it over
    /// the keyboard's top instead: in Notes on an iPad mini (iPadOS 26.6, TestFlight) its buttons
    /// reached about 40 pt down and covered the bar's top row and its language and style trays.
    /// The keyboard can't tell which an app does, so on iPadOS 26 the bar keeps that strip clear
    /// (`KeyboardMetrics.padKeepsShortcutBarClear`); iPadOS 27 draws the bar above the keyboard.
    /// A floating keyboard is iPhone-wide and has no shortcut bar; before the first layout
    /// (no width yet) the keyboard is taken to be docked, as it mostly is.
    private var barTopInset: CGFloat {
        let width = view.bounds.width
        let docked = width == 0 || width >= 500
        return UIDevice.current.userInterfaceIdiom == .pad && docked && KeyboardMetrics.padKeepsShortcutBarClear ? 44 : 0
    }

    /// Keeps the dictation bar's top inset, and with it the keyboard's height, right for the
    /// keyboard's width (it changes as an iPad keyboard floats or docks).
    private func applyBarInset() {
        guard fullKeyboard == nil, barEmojiPanel == nil, let barTopConstraint else { return }
        let inset = barTopInset
        if barTopConstraint.constant != inset { barTopConstraint.constant = inset }
        applyHeight(Self.barHeight + inset)
    }

    /// The keyboard's height. Set once before the first layout (the surface's own height), then
    /// only when the surface asks for another (the emoji search's row), and never animated:
    /// iOS sizes the panel from it while it swaps keyboards.
    private func applyHeight(_ height: CGFloat) {
        guard let heightConstraint else {
            let constraint = view.heightAnchor.constraint(equalToConstant: height)
            constraint.priority = UILayoutPriority(999)
            constraint.isActive = true
            heightConstraint = constraint
            preferredContentSize.height = height
            return
        }
        guard heightConstraint.constant != height else { return }
        UIView.performWithoutAnimation {
            heightConstraint.constant = height
            preferredContentSize.height = height
        }
    }

    override func textDidChange(_ textInput: UITextInput?) {
        super.textDidChange(textInput)
        if isShown || isRetired { Self.onScreen.moved(keyboardID, to: currentDocument) }
        updateKeyboardTraits()
        followTypingLogField()
        fullKeyboard?.textDidChange()
        liveTyping.checkSent()
        observeDictationEdits(fromKeys: false)
        noteHostTextChange()
    }

    /// The cursor moved or a selection changed: a Hangul run that is no longer right before
    /// the cursor commits, as its text is already in the field.
    override func selectionDidChange(_ textInput: UITextInput?) {
        super.selectionDidChange(textInput)
        fullKeyboard?.engine.commitHangulIfHostMoved()
    }

    // MARK: - Record typing logs

    /// Starts a session for the field the keyboard is in, while the experiment is on. A
    /// field that must not be logged gets a `skipped` line and nothing else.
    private func beginTypingLogSession(trigger: String) {
        guard let log = TypingLogger.sharedIfEnabled() else {
            typingLog = nil
            TypingLogger.observeTypingModel(nil, on: .shared)
            return
        }
        typingLog = log
        log.contextSource = { [weak self] in
            self?.typingLogContext ?? TypingLogContext(before: nil, after: nil, hasText: false)
        }
        let traits = TypingLogTraits(textDocumentProxy, document: TypingLogTraits.documentIdentifier(of: textDocumentProxy))
        typingLogTraits = traits
        log.beginSession(typingLogSessionInfo(trigger: trigger, traits: traits))
        TypingLogger.observeTypingModel(log, on: .shared)
        attachTypingLog()
    }

    /// `settleDictation` is the text the last dictation's outcome is judged on (nil: where
    /// it was last seen, for a field the keyboard already left).
    private func endTypingLogSession(reason: String, settleDictation context: DictationEditTracker.Context?) {
        pendingHostContext?.cancel()
        pendingHostContext = nil
        guard let log = typingLog else { return }
        TypingLogger.observeTypingModel(nil, on: .shared)
        if logDictationEdits.isTracking { logDictationEdits.finish(context) }
        fullKeyboard?.typingLog = nil
        log.endSession(reason: reason)
        typingLogTraits = nil
    }

    private func attachTypingLog() {
        guard let fullKeyboard else { return }
        let log = typingLog?.isRecording == true ? typingLog : nil
        guard fullKeyboard.typingLog !== log || log != nil else { return }
        fullKeyboard.typingLog = log
        fullKeyboard.typingLogSessionBegan()
    }

    /// Turned on or off while the keyboard is shown.
    private func syncTypingLogEnabled() {
        let enabled = TypingLogSettings().isEnabled
        if enabled, typingLog == nil, isShown {
            beginTypingLogSession(trigger: "enabled")
        } else if !enabled, typingLog != nil {
            endTypingLogSession(reason: "disabled", settleDictation: nil)
            typingLog = nil
            _ = TypingLogger.sharedIfEnabled()
        }
    }

    /// Another field, or the same field with new traits: a new session (which may be skipped).
    private func followTypingLogField() {
        guard typingLog != nil, isShown else { return }
        let traits = TypingLogTraits(textDocumentProxy, document: TypingLogTraits.documentIdentifier(of: textDocumentProxy))
        if let current = typingLogTraits, !current.isOtherField(than: traits) {
            // The same field: keep its document once UIKit names it.
            if current.document == nil { typingLogTraits?.document = traits.document }
            return
        }
        endTypingLogSession(reason: "field_changed", settleDictation: nil)
        beginTypingLogSession(trigger: "field")
    }

    /// The host changed the text or moved the cursor. Hosts call this in bursts (and some
    /// after Hex's own edits), so the context is written once things settle, at once when
    /// the field was emptied.
    private func noteHostTextChange() {
        guard let log = typingLog, log.isRecording else { return }
        pendingHostContext?.cancel()
        guard textDocumentProxy.hasText else {
            pendingHostContext = nil
            log.context("text_did_change")
            return
        }
        let work = DispatchWorkItem { [weak self] in
            MainActor.assumeIsolated {
                self?.pendingHostContext = nil
                self?.typingLog?.context("text_did_change")
            }
        }
        pendingHostContext = work
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.3, execute: work)
    }

    private var typingLogContext: TypingLogContext {
        TypingLogContext(
            before: textDocumentProxy.documentContextBeforeInput,
            after: textDocumentProxy.documentContextAfterInput,
            hasText: textDocumentProxy.hasText
        )
    }

    private func typingLogSessionInfo(trigger: String, traits: TypingLogTraits) -> TypingLogSessionInfo {
        let bundle = Bundle.main.infoDictionary
        let orientation = fullKeyboard?.orientation ?? FullKeyboardView.orientation(for: traitCollection)
        let dark = textDocumentProxy.keyboardAppearance == .dark || traitCollection.userInterfaceStyle == .dark
        let kbSettings = FullKeyboardSettings()
        let adaptiveActive = fullKeyboard?.engine.adaptiveTouch?.isActive ?? AdaptiveTouch.current?.isActive ?? false
        return TypingLogSessionInfo(
            trigger: trigger,
            surface: fullKeyboard == nil ? "bar" : "full",
            traits: traits,
            bounds: view.bounds.size,
            safeArea: view.safeAreaInsets,
            orientation: orientation == .landscape ? "landscape" : "portrait",
            appearance: dark ? "dark" : "light",
            device: TypingLogSessionInfo.deviceModel,
            system: "\(UIDevice.current.systemName) \(UIDevice.current.systemVersion)",
            version: bundle?["CFBundleShortVersionString"] as? String ?? "",
            build: bundle?["CFBundleVersion"] as? String ?? "",
            locale: Locale.current.identifier,
            languages: Array(Locale.preferredLanguages.prefix(4)),
            keyboardLanguage: primaryLanguage,
            inputMode: textDocumentProxy.documentInputMode?.primaryLanguage,
            fullAccess: hasFullAccess,
            settings: [
                TypingLogField("autocorrect", .bool(kbSettings.autocorrect)),
                TypingLogField("spatialAutocorrect", .bool(kbSettings.spatialAutocorrect)),
                TypingLogField("liveWords", .bool(kbSettings.liveWords)),
                TypingLogField("barTools", .bool(kbSettings.barTools)),
                TypingLogField("deleteSlider", .bool(kbSettings.deleteSlider)),
                TypingLogField("swipeTyping", .bool(kbSettings.swipeTyping)),
                TypingLogField("emoji", .bool(kbSettings.emojiKey)),
                TypingLogField("emojiSuggestions", .bool(kbSettings.emojiSuggestions)),
                TypingLogField("key_popups", .bool(kbSettings.keyPopups)),
                TypingLogField("haptics", .bool(kbSettings.haptics)),
                TypingLogField("learnHowIType", .bool(TypingJournalSettings().isEnabled)),
                TypingLogField("cleanupTagger", .bool(CleanupTaggerSettings().isEnabled)),
                TypingLogField("hexKeyPlacement", .string(HexKeyPlacement.current.rawValue)),
                TypingLogField("keyboardLayout", .string(fullKeyboard?.engine.language.rawValue ?? "")),
                TypingLogField("dictationLanguage", .string(LanguageSettings().dictationLanguage ?? "automatic")),
                TypingLogField("style", .string(bridge.style.rawValue)),
            ] + TypingLogSessionInfo.adaptiveAndSmartContextSettings(
                adaptiveTouch: AdaptiveTouchSettings().isEnabled(fullAccess: hasFullAccess),
                adaptiveTouchActive: adaptiveActive,
                adaptiveTouchHitTest: kbSettings.adaptiveTouchHitTest,
                smartContextAutocorrect: kbSettings.smartContextAutocorrect,
                smartContextModelInstalled: TypingLMModelStore.installed() != nil,
                smartContextEligible: TypingLMHardwareGate.isEligible(),
                smartContextStatus: KeyboardNeuralLM.shared.status
            )
        )
    }

    // MARK: - Learn how I type

    /// Dictations are followed only while Learn how I type is on, in text and web search
    /// fields that allow autocorrect.
    private var learnsFromDictation: Bool {
        guard TypingJournalSettings().isEnabled,
              case .keys(let kind, _) = KeyboardFieldRouting.route(for: textDocumentProxy.keyboardType)
        else { return false }
        return TypingJournal.allows(field: kind, target: documentTarget)
    }

    private var editContext: DictationEditTracker.Context {
        DictationEditTracker.Context(
            before: textDocumentProxy.documentContextBeforeInput,
            after: textDocumentProxy.documentContextAfterInput,
            hasText: textDocumentProxy.hasText
        )
    }

    private func observeDictationEdits(fromKeys: Bool) {
        guard dictationEdits.isTracking || logDictationEdits.isTracking else { return }
        let context = editContext
        if logDictationEdits.isTracking { logDictationEdits.observe(context, fromKeys: fromKeys) }
        if dictationEdits.isTracking { dictationEdits.observe(context, fromKeys: fromKeys) }
    }

    /// Type as I speak's words went out with the app's Send: a dictation kept as typed (the host
    /// emptying the field, as `DictationEditTracker` reads a send), out of Undo's reach, and
    /// the capture goes on as a fresh dictation.
    private func liveWordsSent(_ sent: KeyboardLiveTyping.Sent?) {
        guard let sent else { return localDictation.releaseSend(sent: false) }
        if learnsFromDictation {
            let before = sent.before ?? ""
            dictationEdits.willInsert(heard: sent.heard, inserted: sent.typed, context: .init(before: before, after: "", hasText: !before.isEmpty))
            dictationEdits.observe(.init(before: before + sent.typed, after: "", hasText: true), fromKeys: true)
            dictationEdits.observe(.init(before: "", after: "", hasText: false), fromKeys: false)
        }
        if !sent.typed.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
            bridge.recordSuccessfulDictation()
            recordClipboardDictationIfEnabled(sent.typed)
        }
        fullKeyboard?.hideUndo()
        localDictation.releaseSend(sent: true)
    }

    /// A return key labelled Send ends the dictation's edit window: what is there is sent.
    private func returnKeyWillInsert() {
        guard textDocumentProxy.returnKeyType == .send else { return }
        if logDictationEdits.isTracking { logDictationEdits.finish(editContext) }
        guard dictationEdits.isTracking else { return }
        dictationEdits.finish(editContext)
    }


    private func warmFullKeyboardLexiconIfNeeded() {
        guard let fullKeyboard else { return }
        fullKeyboard.warmUpTextCheckerAsync()
        guard !didWarmLexicon else { return }
        didWarmLexicon = true
        // UIKit calls back on its lexicon-request queue. A main-actor closure here trips
        // Swift's runtime isolation check (EXC_BREAKPOINT, TestFlight build 3), so the
        // callback is nonisolated and hops to the main actor itself.
        requestSupplementaryLexicon { @Sendable [weak self] lexicon in
            Task { @MainActor in
                self?.fullKeyboard?.loadLexicon(lexicon)
            }
        }
    }

    /// The backdrop shows only over an earlier Hex keyboard iOS never took off screen; a keyboard
    /// superseded under a newer one in the same field retires its views and poll timer, and wakes
    /// back up if the newer one disappears while iOS still keeps this one on screen.
    @objc private func updateBackdrop() {
        if isShown, Self.onScreen.isSuperseded(keyboardID) {
            retireSupersededKeyboard()
            return
        }
        if isRetired, !Self.onScreen.isSuperseded(keyboardID) {
            restoreRetiredKeyboard()
        }
        guard isShown else { return }
        if Self.onScreen.isOverAnother(keyboardID) {
            if backdrop == nil {
                let created = KeyboardBackdropView()
                created.translatesAutoresizingMaskIntoConstraints = false
                (view as? KeyboardInputView)?.noteHexSubview(created)
                view.insertSubview(created, at: 0)
                NSLayoutConstraint.activate([
                    created.leadingAnchor.constraint(equalTo: view.leadingAnchor),
                    created.trailingAnchor.constraint(equalTo: view.trailingAnchor),
                    created.topAnchor.constraint(equalTo: view.topAnchor),
                    created.bottomAnchor.constraint(equalTo: view.bottomAnchor),
                ])
                backdrop = created
            }
        } else if let backdrop {
            backdrop.removeFromSuperview()
            self.backdrop = nil
        }
    }

    private func tearDownSurface() {
        closeBarEmojiPanel()
        barEmojiLibrary = nil
        children.forEach { child in
            child.willMove(toParent: nil)
            child.viewIfLoaded?.removeFromSuperview()
            child.removeFromParent()
        }
        surface?.removeFromSuperview()
        surface = nil
        fullKeyboard = nil
        barTopConstraint = nil
        didWarmLexicon = false
        backdrop?.removeFromSuperview()
        backdrop = nil
        (viewIfLoaded as? KeyboardInputView)?.unmountHexViews()
    }

    private func retireSupersededKeyboard() {
        autoStartPending = false
        if dictationEdits.isTracking { dictationEdits.finish(nil) }
        TypingJournal.sharedIfEnabled()?.flush()
        AdaptiveTouch.current?.save()
        fullKeyboard?.engine.commitHangulComposition()
        fullKeyboard?.tearDownKeyHaptics()
        barCoreHaptics?.tearDown()
        barCoreHaptics = nil
        isShown = false
        isRetired = true
        launchWork.forEach { $0.cancel() }
        launchWork = []
        liveTyping.keyboardWillHide()
        localDictation.keyboardWillHide()
        endTypingLogSession(reason: "superseded", settleDictation: nil)
        pollTimer?.invalidate()
        pollTimer = nil
        tearDownSurface()
    }

    private func restoreRetiredKeyboard() {
        isRetired = false
        autoStartPending = false
        lastSettingsSyncAt = 0
        mountSurface()
        fullKeyboard?.prepareForField()
        isShown = true
        syncFromBridge(animated: false)
        schedulePoll(force: true)
        if viewIfLoaded?.window != nil {
            scheduleLaunchWork()
        }
    }

    private func configureView() {
        guard !didConfigureView else { return }
        didConfigureView = true
        view.backgroundColor = .clear
        NotificationCenter.default.addObserver(self, selector: #selector(updateBackdrop), name: Self.onScreenDidChange, object: nil)

        viewModel.inputViewController = self
        dictationEdits.onResult = { result in
            let language = LanguageLearning.dictationCode(LanguageSettings().effectiveDictationLanguage)
            TypingJournal.sharedIfEnabled()?.recordDictation(result, language: language)
        }
        logDictationEdits.onResult = { [weak self] result in
            self?.typingLog?.dictationOutcome(result)
        }
        localDictation.corrections = {
            let language = LanguageLearning.dictationCode(LanguageSettings().effectiveDictationLanguage)
            return TypingJournal.sharedIfEnabled()?.dictationCorrections(language: language) ?? []
        }
        localDictation.currentDocument = { [weak self] in self?.currentDocument }
        localDictation.liveText = viewModel.liveText
        localDictation.onPhaseChange = { [weak self] in
            guard let self, self.isShown, !self.isSyncingFromBridge else { return }
            self.syncFromBridge(animated: true)
        }
        localDictation.onCaptureUnavailable = { [weak self] in
            guard let self else { return }
            // Lockdown Mode: the tap says why, with Open Hex, and the next one goes to Hex.
            self.syncLocalDictationAvailability(access: self.dictationAccess(now: Date().timeIntervalSince1970))
            self.viewModel.showDictationBlock(.webCapture)
        }
        liveTyping.attach(viewModel.liveText)
        liveTyping.mayType = { [weak self] in self?.fullKeyboard?.engine.hasPendingSelectionDictation != true }
        viewModel.liveText.fieldTakesTyping = { [weak self] in self?.liveTyping.takesTyping ?? true }
        liveTyping.didEdit = { [weak self] in
            self?.fullKeyboard?.engine.forgetTextAroundKeys()
            self?.fullKeyboard?.engine.textDidChange()
        }
        liveTyping.willSend = { [weak self] in self?.localDictation.holdForSend() }
        liveTyping.didSettleSend = { [weak self] sent in self?.liveWordsSent(sent) }
        viewModel.onPasteDictation = { [weak self] in self?.pasteOfferedDictation() }
        viewModel.onDictateTap = { [weak self] in self?.startWarmDictation() }
        viewModel.onHexKeyPress = { [weak self] at in self?.hexKeyPressed(at: at) }
        viewModel.onHexKeyAbandon = { [weak self] in self?.localDictation.discard() }
        viewModel.onKeyFeedback = { [weak self] in
            UIDevice.current.playInputClick()
            guard let self, self.allowsKeyHaptics else { return }
            if self.usesCoreHapticsKeyTicks {
                let driver = self.barCoreHaptics ?? CoreHapticsKeyTickDriver()
                self.barCoreHaptics = driver
                driver.tick(strength: self.hapticStrength)
            } else {
                self.barHaptics.impactOccurred(intensity: FullKeyboardView.keyTickIntensity(self.hapticStrength))
                self.barHaptics.prepare()
            }
        }
        viewModel.onSelectionStep = { [weak self] in
            guard let self, self.allowsKeyHaptics else { return }
            self.barSelectionHaptics.selectionChanged()
            self.barSelectionHaptics.prepare()
        }
        viewModel.onStopTap = { [weak self] in
            guard let self else { return }
            if self.localDictation.isActive {
                self.localDictation.stop()
            } else {
                self.stopWarmDictation()
            }
        }
        viewModel.onCancelTap = { [weak self] in
            guard let self else { return }
            if self.localDictation.isActive { self.localDictation.cancel() } else { self.cancelWarmDictation() }
        }
        syncLocalDictationAvailability(access: dictationAccess(now: Date().timeIntervalSince1970))
        viewModel.onStyleSelected = { [weak self] style in
            guard let self else { return }
            self.bridge.style = style
            self.localDictation.updateActiveStyle(style)
            if self.viewModel.style != style {
                self.viewModel.style = style
            }
            self.refreshColdStartURL(now: Date().timeIntervalSince1970, force: true)
        }
        viewModel.onLanguageSelected = { [weak self] language in
            LanguageSettings().chooseDictationLanguage(language)
            self?.languageSignature = nil
            self?.syncLanguageState()
        }
        viewModel.onLanguageRemoved = { [weak self] language in
            self?.typingLog?.ui("dictation_language_removed", [TypingLogField("language", .string(language))])
            LanguageSettings().removeDictationLanguage(language)
            self?.languageSignature = nil
            self?.syncLanguageState()
        }
        viewModel.onTranslationToggled = { [weak self] on in
            DictationTranslationSettings().isEnabled = on
            self?.languageSignature = nil
            self?.syncLanguageState()
        }
        viewModel.onTranslationTargetSelected = { [weak self] target in
            let settings = DictationTranslationSettings()
            settings.targetLanguage = target
            settings.isEnabled = true
            self?.languageSignature = nil
            self?.syncLanguageState()
        }
        viewModel.onSpace = { [weak self] in
            self?.typingLog?.edit("insert", [
                TypingLogField("inserted", .string(" ")),
                TypingLogField("src", .string("bar")),
            ])
            self?.textDocumentProxy.insertText(" ")
            self?.observeDictationEdits(fromKeys: true)
            self?.typingLog?.context("space")
        }
        viewModel.onMoveCursor = { [weak self] offset in
            self?.typingLog?.edit("cursor", [
                TypingLogField("offset", .int(offset)),
                TypingLogField("src", .string("bar")),
            ])
            self?.textDocumentProxy.adjustTextPosition(byCharacterOffset: offset)
        }
        viewModel.onInsertText = { [weak self] text in
            self?.typingLog?.edit("insert", [
                TypingLogField("inserted", .string(text)),
                TypingLogField("src", .string("bar")),
            ])
            self?.textDocumentProxy.insertText(text)
            self?.observeDictationEdits(fromKeys: true)
        }
        viewModel.onEmojiTap = { [weak self] in self?.openBarEmojiPanel() }
        viewModel.onDelete = { [weak self] in
            if let self, let log = self.typingLog {
                let deleted = self.textDocumentProxy.documentContextBeforeInput?.last.map { String($0) }
                log.edit("delete", [
                    deleted.map { TypingLogField("deleted", .string($0)) } ?? TypingLogField("deletedCount", .int(1)),
                    TypingLogField("src", .string("bar")),
                ])
            }
            self?.textDocumentProxy.deleteBackward()
            self?.observeDictationEdits(fromKeys: true)
        }
        viewModel.onReturn = { [weak self] in
            if let self {
                self.typingLog?.edit("return", [
                    TypingLogField("inserted", .string("\n")),
                    TypingLogField("returnKeyType", .string(TypingLogTraits.name(self.textDocumentProxy.returnKeyType ?? .default))),
                    TypingLogField("send", .bool(self.textDocumentProxy.returnKeyType == .send)),
                    TypingLogField("src", .string("bar")),
                ])
            }
            self?.returnKeyWillInsert()
            self?.textDocumentProxy.insertText("\n")
            self?.observeDictationEdits(fromKeys: true)
            self?.typingLog?.context("return")
        }
        viewModel.onOpenURL = { [weak self] url in
            guard let self else { return }
            let openedColdStart = url == self.viewModel.coldStartURL
            if openedColdStart, case .opensHex(let reason?) = self.viewModel.route {
                KeyboardSelfDictation().recordHandedToHex(reason)
            }
            ContainingAppOpener.open(url, from: self)
            if openedColdStart {
                self.coldStartJobID = UUID().uuidString
                self.refreshColdStartURL(now: Date().timeIntervalSince1970, force: true)
            }
        }
        viewModel.onDismissTranslationNote = { [weak self] in self?.showTranslationNote(nil) }

        mountSurface()
    }

    /// The full keyboard, or the dictation bar once it was chosen, on an iPhone and an iPad alike.
    /// Without Full Access always the full keyboard: the bar types nothing but spaces and line
    /// breaks, and its Dictate needs Full Access. Only switches while idle.
    private func mountSurface() {
        let wantsFull = FullKeyboardSettings().isEnabled || !hasFullAccess
        guard surface == nil || wantsFull != (fullKeyboard != nil) else { return }
        guard surface == nil || viewModel.stagePhase == .idle || viewModel.stagePhase == .failed else { return }
        closeBarEmojiPanel()

        // Hex's own views only (UIKit may keep views of its own here): the surface, and any
        // keyboard or bar an earlier mount left behind.
        children.forEach { child in
            child.willMove(toParent: nil)
            child.viewIfLoaded?.removeFromSuperview()
            child.removeFromParent()
        }
        surface?.removeFromSuperview()
        fullKeyboard = nil
        barTopConstraint = nil
        didWarmLexicon = false

        let mounted: UIView
        var topInset: CGFloat = 0
        if wantsFull {
            let keyboard = FullKeyboardView(
                model: viewModel,
                target: DocumentProxyTextTarget { [weak self] in self?.textDocumentProxy }
            )
            keyboard.hostController = self
            keyboard.onPreferredHeightChange = { [weak self, weak keyboard] in
                guard let self, let keyboard else { return }
                self.applyHeight(keyboard.preferredHeight)
            }
            keyboard.allowsHaptics = { [weak self] in
                self?.allowsKeyHaptics ?? false
            }
            keyboard.onTextEdit = { [weak self] in self?.observeDictationEdits(fromKeys: true) }
            keyboard.onUndoDictation = { [weak self] in
                self?.dictationEdits.didUndo()
                self?.logDictationEdits.didUndo()
            }
            keyboard.onReturnKey = { [weak self] in self?.returnKeyWillInsert() }
            fullKeyboard = keyboard
            mounted = keyboard
            applyHeight(keyboard.preferredHeight)
        } else {
            let hosting = UIHostingController(
                rootView: KeyboardSurfaceView(model: viewModel, defersDotScopeUntilActive: true)
            )
            hosting.view.backgroundColor = .clear
            addChild(hosting)
            hosting.didMove(toParent: self)
            mounted = hosting.view
            topInset = barTopInset
            applyHeight(Self.barHeight + topInset)
        }
        mounted.translatesAutoresizingMaskIntoConstraints = false
        (view as? KeyboardInputView)?.noteHexSubview(mounted)
        if let backdrop {
            view.insertSubview(mounted, aboveSubview: backdrop)
        } else {
            view.addSubview(mounted)
        }
        let top = mounted.topAnchor.constraint(equalTo: view.topAnchor, constant: topInset)
        NSLayoutConstraint.activate([
            mounted.leadingAnchor.constraint(equalTo: view.leadingAnchor),
            mounted.trailingAnchor.constraint(equalTo: view.trailingAnchor),
            top,
            mounted.bottomAnchor.constraint(equalTo: view.bottomAnchor),
        ])
        if !wantsFull { barTopConstraint = top }
        surface = mounted
        attachTypingLog()
        schedulePoll(force: false)
    }

    /// The dictation bar polls at 25 Hz; the full keyboard at 4 Hz, and 30 Hz while recording.
    private func schedulePoll(force: Bool) {
        let busy = viewModel.stagePhase == .starting || viewModel.stagePhase == .recording || viewModel.stagePhase == .transcribing
            || viewModel.pendingCommand != nil
        let interval: TimeInterval = fullKeyboard == nil ? 0.04 : (busy ? 1.0 / 30 : 0.25)
        guard force || (pollTimer != nil && interval != pollInterval) else { return }
        pollInterval = interval
        pollTimer?.invalidate()
        pollTimer = Timer.scheduledTimer(withTimeInterval: interval, repeats: true) { [weak self] _ in
            MainActor.assumeIsolated {
                self?.syncFromBridge(animated: true)
            }
        }
    }

    /// Full Access, which dictation needs (Hex's App Group, the microphone). In the simulator
    /// a live Hex session stands in for it.
    private func dictationAccess(now: TimeInterval) -> Bool {
        #if targetEnvironment(simulator)
        return hasFullAccess || bridge.snapshot().isAvailable(at: now)
        #else
        return hasFullAccess
        #endif
    }

    /// Tells Hex what this keyboard sees of Full Access, which only a keyboard can see: as it
    /// loads and each time it appears, before anything else runs, then every 5 s while it's
    /// shown. One small App Group write; it reads nothing from the field.
    private func reportFullAccess(force: Bool) {
        let now = Date().timeIntervalSince1970
        let isOn = hasFullAccess
        if let last = lastFullAccessReport, last.isOn == isOn, now - last.at < (force ? 1 : 5) { return }
        let report = KeyboardFullAccessReport(isOn: isOn, at: now, launchedAt: Self.processLaunchedAt)
        lastFullAccessReport = report
        bridge.recordFullAccess(report)
    }

    private func syncFromBridge(animated: Bool) {
        isSyncingFromBridge = true
        defer { isSyncingFromBridge = false }
        let now = Date().timeIntervalSince1970
        reportFullAccess(force: false)
        let isRecordingOrStarting = localDictation.isActive
            || viewModel.stagePhase == .starting || viewModel.stagePhase == .recording || viewModel.stagePhase == .transcribing
        let shouldSyncSettings = lastSettingsSyncAt == 0 || (!isRecordingOrStarting && now - lastSettingsSyncAt >= 1.0)
        if shouldSyncSettings {
            lastSettingsSyncAt = now
            updateKeyboardTraits()
            let kbSettings = FullKeyboardSettings()
            hapticsSetting = kbSettings.haptics
            hapticStrength = kbSettings.hapticStrength
            let coreTicks = kbSettings.coreHapticsKeyTicks
            if coreTicks != usesCoreHapticsKeyTicks {
                usesCoreHapticsKeyTicks = coreTicks
                if !coreTicks {
                    barCoreHaptics?.tearDown()
                    barCoreHaptics = nil
                }
            }
            fullKeyboard?.syncSettings()
            syncTypingLogEnabled()
            syncTypingLM(shown: isShown, memoryWarned: memoryWarned)
        }
        // The keyboard's own dictation is over: a typing model set aside for it comes back.
        if !localDictation.isActive { KeyboardNeuralLM.shared.resumeAfterDictation(memoryWarned: memoryWarned) }
        let effectiveFullAccess = dictationAccess(now: now)
        syncLocalDictationAvailability(access: effectiveFullAccess)

        guard effectiveFullAccess else {
            localDictation.endWarmDucking()
            viewModel.applyBridgeState(
                hasFullAccess: false,
                snapshot: .offline,
                isModelInstalled: false,
                style: viewModel.style,
                now: now,
                clearPending: true,
                animated: animated
            )
            return
        }

        if dictationEdits.isTracking {
            dictationEdits.tick { editContext }
        }
        if logDictationEdits.isTracking {
            logDictationEdits.tick { editContext }
        }

        localDictation.healIfStalled(now: now)
        let localSnapshot = localDictation.snapshot(now: now)
        let appSnapshot = bridge.snapshot()
        localDictation.syncWarmDucking(snapshot: appSnapshot,
            eligible: isShown && !isRetired && viewModel.pendingCommand?.kind != .stop
                && viewModel.pendingCommand?.kind != .cancel, now: now)
        let snap = localSnapshot ?? appSnapshot
        if let timeline = warmStartTimeline, timeline.observe(snap, now: now) { warmStartTimeline = nil }
        var insertedResult = false

        // The keyboard's own dictation, and Hex's even while one of the keyboard's is on screen.
        // Only while shown: a keyboard iOS starts afresh as you come back from Hex syncs in
        // viewDidLoad, before its field is connected, and text inserted then never reaches the
        // field though the proxy takes it (iPad, TestFlight build 115: nothing went in).
        if isShown {
            if let localSnapshot, insertResult(of: localSnapshot, source: "keyboard", now: now) {
                insertedResult = true
            }
            if insertResult(of: appSnapshot, source: "app", now: now) {
                insertedResult = true
            }
            if insertHeldDictation(now: now) {
                insertedResult = true
            }
        }
        if insertedResult {
            coldStartJobID = UUID().uuidString
        }
        refreshOfferedDictation(app: appSnapshot, now: now)

        if shouldSyncSettings || languageSignature == nil {
            syncLanguageState()
        }

        viewModel.applyBridgeState(
            hasFullAccess: true,
            snapshot: snap,
            isModelInstalled: bridge.isModelInstalled,
            style: bridge.style,
            now: now,
            clearPending: insertedResult,
            animated: animated
        )

        if viewModel.stagePhase == .starting || viewModel.stagePhase == .recording || viewModel.stagePhase == .transcribing {
            closeBarEmojiPanel()
        }
        refreshColdStartURL(now: now, force: false)
        schedulePoll(force: false)
    }

    // MARK: - Delivering dictations

    /// The field the keyboard is in, when UIKit names it.
    private var currentDocument: UUID? {
        TypingLogTraits.documentIdentifier(of: textDocumentProxy)
    }

    /// Inserts `snap`'s finished dictation once, while it's deliverable.
    private func insertResult(of snap: KeyboardSnapshot, source: String, now: TimeInterval) -> Bool {
        guard snap.hasDeliverableResult(at: now),
              let resultID = snap.resultID,
              let transcript = snap.transcript,
              bridge.lastInsertedResultID != resultID else { return false }
        insertDictation(
            transcript,
            resultID: resultID,
            heard: snap.heard,
            stages: snap.stages,
            translationFailure: snap.translationFailure,
            source: source
        )
        if source == "keyboard" {
            localDictation.markDelivered(resultID: resultID)
            KeyboardSelfDictation().clearHandedToHex()
        }
        return true
    }

    /// A dictation the keyboard finished after it hid goes into its own field while fresh;
    /// elsewhere or later the strip offers it (`refreshOfferedDictation`).
    private func insertHeldDictation(now: TimeInterval) -> Bool {
        guard let held = bridge.heldDictation, bridge.lastInsertedResultID != held.id,
              held.delivery(in: currentDocument, at: now) == .insert else { return false }
        bridge.heldDictation = nil
        insertDictation(held.text, resultID: held.id, heard: held.heard, stages: nil, source: "keyboard")
        return true
    }

    private struct OfferedDictation {
        let id: String
        let text: String
        let heard: String?
        let held: Bool
    }

    /// What the strip's Paste dictation inserts.
    private var offeredDictation: OfferedDictation?

    /// A held dictation for another field or past its moment, else Hex's result that came
    /// too late to go in by itself (the keyboard wasn't up, or came back after it). Never one
    /// already inserted.
    private func refreshOfferedDictation(app: KeyboardSnapshot, now: TimeInterval) {
        var offer: OfferedDictation?
        if let held = bridge.heldDictation {
            if bridge.lastInsertedResultID == held.id {
                bridge.heldDictation = nil
            } else {
                switch held.delivery(in: currentDocument, at: now) {
                case .offer: offer = OfferedDictation(id: held.id, text: held.text, heard: held.heard, held: true)
                case .expired: bridge.heldDictation = nil
                case .insert: break
                }
            }
        }
        if offer == nil, !app.hasDeliverableResult(at: now), app.hasOfferableResult(at: now),
           let id = app.resultID, let text = app.transcript, bridge.lastInsertedResultID != id {
            offer = OfferedDictation(id: id, text: text, heard: app.heard, held: false)
        }
        if offer?.id != offeredDictation?.id { viewModel.showStoppedNote(offer?.held == true ? bridge.heldDictation?.stoppedAfter : nil) }
        offeredDictation = offer
        if viewModel.offeredDictation != offer?.text {
            viewModel.offeredDictation = offer?.text
        }
    }

    private func pasteOfferedDictation() {
        guard let offer = offeredDictation else { return }
        if offer.held { bridge.heldDictation = nil }
        insertDictation(offer.text, resultID: offer.id, heard: offer.heard, stages: nil, source: offer.held ? "keyboard" : "app")
        offeredDictation = nil
        viewModel.offeredDictation = nil
    }

    private func insertDictation(
        _ transcript: String,
        resultID: String,
        heard: String?,
        stages: DictationStages?,
        translationFailure: TranslationFailure? = nil,
        source: String
    ) {
        // A two-thumb Dictate's words replace the range it picked, if the field still shows
        // it; either way, the context below is read after that, so spacing sees the result.
        fullKeyboard?.engine.commitHangulComposition()
        fullKeyboard?.applyPendingSelectionDictation()
        // Type as I speak's words come out first: the text goes in where and as it would without them.
        let context = liveTyping.handOver() ?? editContext
        // Labs › Signature, read now so a toggle or text changed while it transcribed applies
        // to this dictation. Hex's own dictations are signed here as they go in, and a text the
        // app signed is left as it is.
        let signature = SignatureSettings()
        let signed = Signature.append(transcript, signature: signature.signedText, enabled: signature.isEnabled)
        let delivered = signed ?? transcript
        let isSigned = signature.isSigned(delivered)
        let insertion = TranscriptFormatter.insertionText(
            for: delivered,
            beforeContext: context.before,
            afterContext: context.after,
            // A signed dictation is a message of its own: its first word keeps its case.
            isWord: isSigned ? nil : dictationWordCheck()
        )
        // A signed dictation carries a line Hex added, not just what was said: it is never
        // learned from, as on Android.
        if learnsFromDictation && !isSigned {
            dictationEdits.willInsert(heard: heard, inserted: insertion, context: context)
        } else {
            dictationEdits.finish(context)
        }
        if let log = typingLog, log.isRecording {
            // A translation can't be compared with what was heard.
            let logHeard = stages?.translated == nil ? (heard ?? stages?.raw) : nil
            logDictationEdits.willInsert(heard: logHeard, inserted: insertion, context: context)
        } else if logDictationEdits.isTracking {
            logDictationEdits.finish(context)
        }
        textDocumentProxy.insertText(insertion)
        fullKeyboard?.didInsertDictation(insertion, before: context.before ?? "", after: context.after ?? "")
        typingLog?.dictation(
            source: source,
            resultID: resultID,
            style: bridge.style.rawValue,
            stages: stages,
            delivered: delivered,
            inserted: insertion
        )
        observeDictationEdits(fromKeys: true)
        bridge.lastInsertedResultID = resultID
        if !transcript.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
            bridge.recordSuccessfulDictation()
            recordClipboardDictationIfEnabled(transcript)
        }
        showTranslationNote(translationFailure)
    }

    private func recordClipboardDictationIfEnabled(_ text: String) {
        guard hasFullAccess, ClipboardHistorySettings().isEnabled else { return }
        let sensitive = ClipboardPrivacy.isSensitiveField(
            isSecureTextEntry: textDocumentProxy.isSecureTextEntry,
            textContentType: textDocumentProxy.textContentType,
            keyboardType: textDocumentProxy.keyboardType,
            autocorrectionType: textDocumentProxy.autocorrectionType
        )
        guard !sensitive else { return }
        ClipboardHistoryStore.shared.addDictation(text)
        fullKeyboard?.refreshClipboardPanelIfOpen()
    }

    /// Translate what I say pasted a dictation as spoken: both keyboards say so with the fix
    /// (Open Hex goes to Settings › Dictation) for a few seconds, or until the next dictation.
    private func showTranslationNote(_ failure: TranslationFailure?) {
        translationNoteWork?.cancel()
        translationNoteWork = nil
        if viewModel.translationNote != failure {
            viewModel.translationNote = failure
            fullKeyboard?.refreshStrip()
        }
        guard let failure else { return }
        UIAccessibility.post(notification: .announcement, argument: "\(TranslationFailure.note). \(failure.fix)")
        let work = DispatchWorkItem { [weak self] in self?.showTranslationNote(nil) }
        translationNoteWork = work
        DispatchQueue.main.asyncAfter(deadline: .now() + Self.translationNoteDuration, execute: work)
    }

    // MARK: - The dictation bar's emoji panel

    /// The full keyboard's emoji panel in place of the dictation bar, at the full keyboard's
    /// height (the bar's 146 pt can't hold its grid); its back key (in place of ABC) goes back to the bar. No
    /// search: its query is typed on letter keys the bar doesn't have.
    private func openBarEmojiPanel() {
        guard barEmojiPanel == nil, fullKeyboard == nil, let surface else { return }
        let language = viewModel.effectiveLanguage
            .flatMap { Locale(identifier: $0).language.languageCode?.identifier } ?? "en"
        guard let library = barEmojiLibrary?.language == language ? barEmojiLibrary
            : EmojiLibrary.bundled(language: language, bundle: Bundle(for: FullKeyboardView.self)) else { return }
        barEmojiLibrary = library
        typingLog?.ui("emoji_open")
        let orientation = FullKeyboardView.orientation(for: traitCollection)
        let panel = EmojiPanelView(library: library, usage: EmojiUsageStore())
        panel.metrics = KeyboardMetrics.for(orientation, innerWidth: view.bounds.width)
        panel.palette = FullKeyboardPalette(isDark: FullKeyboardPalette.isDark(traits: traitCollection))
        panel.showsKeyPopups = FullKeyboardSettings().keyPopups
        panel.showsSearch = false
        panel.returnsToBar = true
        panel.onKeyDown = { [weak self] in self?.viewModel.onKeyFeedback?() }
        panel.onSelectionStep = { [weak self] in self?.viewModel.onKeyFeedback?() }
        panel.onInsert = { [weak self, weak panel] text, entry, source in
            guard let self else { return }
            self.typingLog?.edit("insert", [
                TypingLogField("inserted", .string(text)),
                TypingLogField("src", .string("emoji_\(source)")),
            ])
            self.textDocumentProxy.insertText(text)
            self.observeDictationEdits(fromKeys: true)
            if let panel, entry < panel.library.entries.count {
                panel.usage.record(panel.library.entries[entry].emoji)
            }
        }
        panel.onDelete = { [weak self] in self?.viewModel.onDelete?() }
        panel.onDeleteRepeat = { [weak self] _ in self?.viewModel.onDelete?() }
        panel.onLetters = { [weak self] in
            self?.typingLog?.ui("emoji_close")
            self?.closeBarEmojiPanel()
        }
        panel.translatesAutoresizingMaskIntoConstraints = false
        (view as? KeyboardInputView)?.noteHexSubview(panel)
        view.insertSubview(panel, aboveSubview: surface)
        NSLayoutConstraint.activate([
            panel.leadingAnchor.constraint(equalTo: view.leadingAnchor),
            panel.trailingAnchor.constraint(equalTo: view.trailingAnchor),
            panel.topAnchor.constraint(equalTo: view.topAnchor),
            panel.bottomAnchor.constraint(equalTo: view.bottomAnchor),
        ])
        surface.isHidden = true
        barEmojiPanel = panel
        applyHeight(KeyboardLayout.height(for: orientation))
        panel.fill(before: textDocumentProxy.documentContextBeforeInput)
    }

    private func closeBarEmojiPanel() {
        guard let panel = barEmojiPanel else { return }
        panel.tearDown()
        panel.removeFromSuperview()
        barEmojiPanel = nil
        surface?.isHidden = false
        applyBarInset()
    }

    // MARK: - In-keyboard dictation

    /// Whether the Dictate and Hex keys dictate in the keyboard; nil until first decided.
    private var localDictationAvailable: Bool?
    private var lastAvailabilityNote: TimeInterval = 0

    /// Feeds in-keyboard dictation availability and any handoff reason into `viewModel` so
    /// `viewModel.route` stays the single source of truth for every tap and hold.
    private func syncLocalDictationAvailability(access: Bool) {
        guard KeyboardLocalDictation.isSupported else { return }
        guard access || localDictation.isActive else {
            if viewModel.onLocalDictateTap != nil { viewModel.onLocalDictateTap = nil }
            viewModel.opensHexReason = nil
            localDictationAvailable = nil
            return
        }
        let reason: KeyboardSelfDictation.Reason? = localDictation.isActive
            ? nil
            : KeyboardSelfDictation().handoffReason(
                hasMemoryToStart: localDictation.hasMemoryToStart,
                includeRecentHandoff: false
            )
        let available = reason == nil
        viewModel.opensHexReason = reason
        guard available != localDictationAvailable else { return }
        // Noted at most every 5 s, as the footprint can hover at the line.
        let now = Date().timeIntervalSince1970
        if localDictationAvailable != nil || !available, now - lastAvailabilityNote >= 5 {
            lastAvailabilityNote = now
            let change: String = switch reason {
            case nil: "dictating in the keyboard"
            case .speechModel, .languageUnavailable: "speech model missing here, Dictate says so"
            case .webCapture: "no WebKit microphone here (Lockdown Mode), Dictate says so with Open Hex"
            case .memory, .openedHex: "short of memory, Dictate says so with Open Hex"
            }
            KeyboardProbeLog.shared.write("\(change) \(KeyboardProbeLog.memory())")
        }
        let wasAvailable = localDictationAvailable
        localDictationAvailable = available
        viewModel.onLocalDictateTap = available ? { [weak self] in
            guard let self else { return }
            // Where the keyboard's memory is tight, the typing model makes room for dictation.
            KeyboardNeuralLM.shared.yieldForDictation()
            self.localDictation.start(
                in: self.view,
                microphone: self.bridge.microphone,
                pressedAt: self.takeHexKeyPress()
            )
        } : nil
        viewModel.localDictationChanged(available: available, was: wasAvailable, reason: reason)
    }

    /// Loads in-keyboard dictation's capture page once the keyboard has shown
    /// (`scheduleLaunchWork`, after its first frame), so the Hex key only waits for the
    /// microphone. Only when the route dictates in the keyboard; `prepare` checks memory.
    private func prepareLocalDictationIfNeeded() {
        guard viewModel.route == .inKeyboard else { return }
        localDictation.prepare(in: view)
    }


    private func refreshColdStartURL(now: TimeInterval, force: Bool) {
        let bucket = Int(now / 2.0)
        guard force || bucket != lastURLRefreshBucket else { return }
        lastURLRefreshBucket = bucket
        mountSurface()

        let request: KeyboardLaunchRequest
        if bridge.isModelInstalled {
            request = .startRecording(
                jobID: coldStartJobID,
                requestedAt: now,
                style: bridge.style
            )
        } else {
            request = .startSession(requestedAt: now)
        }
        viewModel.coldStartURL = request.url
    }

    private func updateKeyboardTraits() {
        let globe = needsInputModeSwitchKey
        if viewModel.needsGlobeKey != globe {
            viewModel.needsGlobeKey = globe
        }
        // No interface style override: iOS already gives the keyboard the field's appearance
        // (a field that asks for a dark keyboard gets dark traits in light mode, like the system
        // keyboard), while the document proxy's `keyboardAppearance` can go stale.
        let nextReturn = ReturnKeyStyle(textDocumentProxy.returnKeyType)
        if viewModel.returnKey != nextReturn {
            viewModel.returnKey = nextReturn
        }
        let returnOn = ReturnKeyStyle.isEnabled(
            automatically: textDocumentProxy.enablesReturnKeyAutomatically,
            hasText: textDocumentProxy.hasText
        )
        if viewModel.returnKeyEnabled != returnOn {
            viewModel.returnKeyEnabled = returnOn
        }
        // As the full keyboard's emoji key: fields that take any text.
        let takesEmoji: Bool = {
            guard case .keys(let kind, _) = KeyboardFieldRouting.route(for: textDocumentProxy.keyboardType), kind.takesWords else { return false }
            return textDocumentProxy.keyboardType != .asciiCapable
        }()
        let showsEmoji = FullKeyboardSettings().emojiKey && takesEmoji
        if viewModel.showsEmojiKey != showsEmoji {
            viewModel.showsEmojiKey = showsEmoji
        }
    }

    /// Records the Hex key's touch-down timestamp and silently pre-warms the HTML capture page
    /// without opening the audio session or `getUserMedia` until a tap or hold commits, so
    /// sliding onto the Hex menu never pauses music or flashes the microphone indicator.
    private func hexKeyPressed(at time: TimeInterval) {
        hexKeyPressedAt = time
        guard viewModel.route == .inKeyboard,
              viewModel.stagePhase == .idle || viewModel.stagePhase == .failed else { return }
        prepareLocalDictationIfNeeded()
    }

    /// The touch-down that led to this start, if it was the Hex key's in the last 2 s.
    private func takeHexKeyPress() -> TimeInterval? {
        defer { hexKeyPressedAt = nil }
        guard let at = hexKeyPressedAt, Date().timeIntervalSince1970 - at < 2 else { return nil }
        return at
    }

    private func startWarmDictation() {
        let now = Date().timeIntervalSince1970
        guard viewModel.hasFullAccess, viewModel.currentSnapshot.isAvailable(at: now) else { return }
        // A warm session that came up since touch-down records instead.
        localDictation.discard(reason: "warm session")
        let jobID = UUID().uuidString
        warmStartTimeline = WarmStartTimeline(jobID: jobID, pressedAt: takeHexKeyPress() ?? now, sentAt: now)
        viewModel.setPendingCommand(
            KeyboardViewModel.PendingCommand(kind: .start, jobID: jobID, sentAt: now),
            now: now,
            animated: true
        )
        bridge.send(.start, jobID: jobID, style: viewModel.style, sentAt: now)
    }

    private func stopWarmDictation() {
        localDictation.endWarmDucking()
        let now = Date().timeIntervalSince1970
        guard let jobID = viewModel.currentSnapshot.jobID ?? viewModel.pendingCommand?.jobID else { return }
        viewModel.setPendingCommand(
            KeyboardViewModel.PendingCommand(kind: .stop, jobID: jobID, sentAt: now),
            now: now,
            animated: true
        )
        bridge.send(.stop, jobID: jobID, style: viewModel.style, sentAt: now)
    }

    private func cancelWarmDictation() {
        localDictation.endWarmDucking()
        let now = Date().timeIntervalSince1970
        guard let jobID = viewModel.currentSnapshot.jobID ?? viewModel.pendingCommand?.jobID else { return }
        viewModel.setPendingCommand(
            KeyboardViewModel.PendingCommand(kind: .cancel, jobID: jobID, sentAt: now),
            now: now,
            animated: true
        )
        bridge.send(.cancel, jobID: jobID, style: viewModel.style, sentAt: now)
    }
}
