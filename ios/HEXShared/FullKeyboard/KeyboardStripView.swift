import UIKit

/// The 3-slot top bar above the keys, drawn as Apple's iOS 26 predictive bar is (measured in
/// the iOS 27.2 simulator): SF 17 pt regular in muted ink, slots a third of the keyboard wide,
/// 1 × 24 pt dividers ending on the thirds, and a pending autocorrection as a full-slot
/// capsule with the dividers beside it hidden. On an iPhone the strip is Apple's whole 44 pt
/// bar (`KeyboardMetrics.appleBar`): words, dividers and the cell-wide 38 pt bubble on Apple's
/// line, 25 pt below the keyboard's top edge (`KeyboardMetrics.stripTextCenter`). Before it was
/// measured (iOS 18) it is the bar from its pill's top down (38 pt), with a small chip around a
/// word instead of the capsule. The centred
/// `Undo dictation` chip or a status message replaces the slots when needed.
@MainActor
final class KeyboardStripView: UIView {
    var palette = FullKeyboardPalette(isDark: false) { didSet { if palette != oldValue { applyPalette() } } }
    /// Hosted in iOS's platter (not a snapshot scene's own backdrop).
    var inSystemPlatter = true {
        didSet {
            guard inSystemPlatter != oldValue else { return }
            for button in slotButtons { button.inSystemPlatter = inSystemPlatter }
            setNeedsLayout()
        }
    }
    /// Each slot's frame in this view, from `KeyboardLayout.stripSlotFrames`; thirds of the
    /// view until the keyboard lays it out.
    var slotFrames: [CGRect]? { didSet { if slotFrames != oldValue { setNeedsLayout(); setNeedsDisplay() } } }
    /// Where the words and dividers centre, from the strip's top (`KeyboardMetrics.stripTextCenter`).
    var textCenterY: CGFloat? {
        didSet {
            guard textCenterY != oldValue else { return }
            for button in slotButtons { button.textCenterY = textCenterY }
            setNeedsLayout()
        }
    }
    /// A suggestion's chip and the dividers' height (`KeyboardMetrics.stripChipHeight`).
    var chipHeight: CGFloat? {
        didSet {
            guard chipHeight != oldValue else { return }
            for button in slotButtons { button.chipHeight = chipHeight }
            setNeedsLayout()
        }
    }
    /// The strip is Apple's bar (`KeyboardMetrics.appleBar`): a pending word gets Apple's bubble,
    /// its cell's width, and the dividers beside it hide, as Apple's do.
    var appleBar = false {
        didSet {
            guard appleBar != oldValue else { return }
            for button in slotButtons { button.fillsCell = appleBar }
            setNeedsLayout()
        }
    }
    /// The Hex key has a cell of its own at the strip's end (Apple's bar): a divider stands
    /// between it and the slot beside it, as between Apple's icon and its first cell.
    var dividerBesideHex = false { didSet { if dividerBesideHex != oldValue { setNeedsLayout() } } }
    /// How far the pills sit in from the strip's top and bottom (`KeyboardMetrics.stripInset`).
    var pillInset: CGFloat = 0.5 {
        didSet {
            guard pillInset != oldValue else { return }
            for button in slotButtons { button.pillInset = pillInset }
            setNeedsLayout()
        }
    }
    var onSelectSuggestion: ((KeyboardSuggestion) -> Void)?
    /// A slot was held (half a second): the word you typed offers Add to vocabulary.
    var onHoldSuggestion: ((KeyboardSuggestion) -> Void)?
    var onUndoDictation: (() -> Void)?
    var onPaste: (() -> Void)?
    /// Paste chip was held (~0.35 s) while Clipboard history Lab is enabled.
    var onHoldPaste: (() -> Void)?
    /// Compact clipboard history icon chip tapped while Clipboard history Lab is enabled.
    var onOpenClipboardHistory: (() -> Void)?
    var onNextKeyboard: (() -> Void)?
    /// Code from Messages' and Passwords' touches where they open iOS's keyboard list (`opensList`).
    var onKeyboardListTouch: ((UIButton, UIEvent) -> Void)?
    /// The Full Access hint's Open Hex was tapped (it opens Hex's setup).
    var onOpenHexFromHint: (() -> Void)?
    /// The notice's chip was tapped (`KeyboardStripNotice`).
    var onOpenNotice: (() -> Void)?
    /// The notice's ✕ was tapped (a `dismissible` notice).
    var onDismissNotice: (() -> Void)?

    /// Everything the bar shows but the tools (`StripToolsView`), which moves it aside as one.
    let words: UIView = StripWordsView()
    /// Settings › Labs › Tools in the bar: the arrow and its tools; nil while it's off.
    private(set) var tools: StripToolsView?
    /// What a slide on delete has taken, crossed out (`showDeletedWords`).
    let deletedWords = DeletedWordsView()
    var showsDeletedWords = false
    /// Counts the swaps between the two, so only the last one tidies up.
    var deletedWordsSwaps = 0
    var hidesTools: Bool { showsFullAccessHint || notice != nil }
    private let statusLabel = UILabel()
    private let undoChip = UIButton(type: .custom)
    private let slotButtons: [SlotButton] = [SlotButton(), SlotButton(), SlotButton()]
    private var currentSuggestions: [KeyboardSuggestion] = []
    private var showsUndo = false
    private var statusText: String?
    private var clipboard: KeyboardClipboardOffer?
    private var showsClipboardHistory = false
    private var showsFullAccessHint = false
    /// Built the first time the Hex key is tapped without Full Access.
    private var fullAccessHintView: FullAccessHintView?
    private var notice: KeyboardStripNotice?
    /// Built for the first notice, in the Full Access hint's shape.
    private var noticeView: FullAccessHintView?
    /// The Hex key sits left of the strip (Settings › Keyboard › Hex key): the Full Access
    /// hint's Open Hex leads, beside the key.
    var hexOnLeading = false {
        didSet {
            guard hexOnLeading != oldValue else { return }
            fullAccessHintView?.chipLeads = hexOnLeading
            noticeView?.chipLeads = hexOnLeading
            tools?.mirrored = hexOnLeading
            setNeedsLayout()
        }
    }
    /// Where the bar's middle slot centres, from this view's leading edge: the keyboard's middle,
    /// not this view's, which leaves out the Hex key. Undo dictation, Paste and Next keyboard centre on it.
    var barMidX: CGFloat? { didSet { if barMidX != oldValue { setNeedsLayout() } } }
    /// Where the Full Access hint's two lines may run, in this view's coordinates
    /// (`KeyboardLayout.stripHintBand`): the strip, and on a split keyboard the whole band above
    /// the keys, so both lines read whole. Its Open Hex chip keeps the strip's end.
    var hintBand: CGRect? { didSet { if hintBand != oldValue { setNeedsLayout() } } }
    /// The bar around this view, in its coordinates: from the keyboard's top to the bar's bottom
    /// and across it up to the Hex key's cell. While Paste (or Paste dictation) is the only chip,
    /// a tap anywhere on it pastes; beside Code from Messages each chip keeps its own frame. The
    /// Hex key and row 1's reach, laid over it, keep theirs.
    var barTouchFrame: CGRect? { didSet { if barTouchFrame != oldValue { setNeedsLayout() } } }
    /// Plain text on the words' line, as a suggestion is: `UIPasteControl` renders as an empty
    /// blue box inside a keyboard extension (TestFlight build 4), so this reads the clipboard on
    /// tap instead, once, which iOS asks about until Paste from Other Apps is Allow
    /// (`KeyboardClipboardTracker`).
    private let pasteControl = StripChip()
    private lazy var pasteHoldGesture: UILongPressGestureRecognizer = {
        let recognizer = UILongPressGestureRecognizer(target: self, action: #selector(handlePasteHold(_:)))
        recognizer.minimumPressDuration = 0.35
        recognizer.cancelsTouchesInView = true
        recognizer.isEnabled = false
        return recognizer
    }()
    private let clipboardHistoryButton = UIButton(type: .custom)
    private let nextKeyboardChip = UIButton(type: .custom)
    /// Between slots 0 and 1, slots 1 and 2, beside the Hex key, and beside the tools' arrow.
    private let dividers: [CALayer] = [CALayer(), CALayer(), CALayer(), CALayer()]

    override init(frame: CGRect) {
        super.init(frame: frame)
        isOpaque = false
        backgroundColor = .clear
        contentMode = .redraw
        addSubview(words)

        statusLabel.font = .systemFont(ofSize: 13.5)
        statusLabel.textAlignment = .center
        statusLabel.adjustsFontSizeToFitWidth = true
        statusLabel.minimumScaleFactor = 0.8
        statusLabel.isHidden = true
        words.addSubview(statusLabel)
        for (index, divider) in dividers.enumerated() {
            divider.opacity = 0
            // The one beside the Hex key stands beside the open tools too.
            (index == 2 ? layer : words.layer).addSublayer(divider)
        }

        var chip = UIButton.Configuration.plain()
        chip.image = UIImage(
            systemName: "arrow.uturn.backward",
            withConfiguration: UIImage.SymbolConfiguration(pointSize: 12.5, weight: .medium)
        )
        chip.imagePadding = 6
        chip.title = String(localized: "Undo dictation")
        chip.contentInsets = NSDirectionalEdgeInsets(top: 0, leading: 13, bottom: 0, trailing: 13)
        chip.background.cornerRadius = 15
        undoChip.configuration = chip
        undoChip.isHidden = true
        undoChip.addTarget(self, action: #selector(handleUndo), for: .touchUpInside)
        // Apple's bar words: SF 17 pt regular in the bar's ink, no chip.
        var paste = UIButton.Configuration.plain()
        paste.image = UIImage(
            systemName: "doc.on.clipboard",
            withConfiguration: UIImage.SymbolConfiguration(font: Self.pasteFont, scale: .small)
        )
        paste.imagePadding = 5
        paste.title = String(localized: "Paste")
        paste.titleTextAttributesTransformer = UIConfigurationTextAttributesTransformer { attributes in
            var attributes = attributes
            attributes.font = Self.pasteFont
            return attributes
        }
        paste.contentInsets = NSDirectionalEdgeInsets(top: 0, leading: 8, bottom: 0, trailing: 8)
        paste.background.backgroundColor = .clear
        pasteControl.configuration = paste
        pasteControl.isHidden = true
        pasteControl.addTarget(self, action: #selector(handlePaste), for: .touchUpInside)
        pasteControl.addGestureRecognizer(pasteHoldGesture)
        words.addSubview(pasteControl)

        var historyConfig = UIButton.Configuration.plain()
        historyConfig.image = UIImage(
            systemName: "list.clipboard",
            withConfiguration: UIImage.SymbolConfiguration(pointSize: 14, weight: .medium)
        )
        historyConfig.contentInsets = NSDirectionalEdgeInsets(top: 0, leading: 6, bottom: 0, trailing: 6)
        historyConfig.cornerStyle = .capsule
        clipboardHistoryButton.configuration = historyConfig
        clipboardHistoryButton.accessibilityLabel = String(localized: "Clipboard history")
        clipboardHistoryButton.accessibilityHint = String(localized: "Opens recent copies and dictations")
        clipboardHistoryButton.isHidden = true
        clipboardHistoryButton.addTarget(self, action: #selector(handleOpenClipboardHistory), for: .touchUpInside)
        words.addSubview(clipboardHistoryButton)
        words.addSubview(undoChip)

        var next = UIButton.Configuration.plain()
        next.image = UIImage(
            systemName: "keyboard",
            withConfiguration: UIImage.SymbolConfiguration(pointSize: 12.5, weight: .medium)
        )
        next.imagePadding = 6
        next.title = String(localized: "Code from Messages")
        next.contentInsets = NSDirectionalEdgeInsets(top: 0, leading: 13, bottom: 0, trailing: 13)
        next.background.cornerRadius = 15
        nextKeyboardChip.configuration = next
        nextKeyboardChip.isHidden = true
        nextKeyboardChip.addTarget(self, action: #selector(handleNextKeyboard), for: .touchUpInside)
        nextKeyboardChip.addTarget(self, action: #selector(keyboardListTouch(_:with:)), for: .allTouchEvents)
        words.addSubview(nextKeyboardChip)

        for (index, button) in slotButtons.enumerated() {
            button.tag = index
            button.addTarget(self, action: #selector(handleSlotTap(_:)), for: .touchUpInside)
            button.addGestureRecognizer(UILongPressGestureRecognizer(target: self, action: #selector(handleSlotHold(_:))))
            words.addSubview(button)
        }
        deletedWords.isHidden = true
        addSubview(deletedWords)
        applyPalette()
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError() }

    private static let pasteFont = UIFont.systemFont(ofSize: 17, weight: .regular)

    /// While the recording bar covers the strip (and as it hands the strip back), changes just
    /// show: the edge running across the bar is the motion, and words rolling behind it would
    /// read as the old state coming back first.
    var holdsStill = false

    /// Until the keyboard is on screen (`FullKeyboardView.keyboardDidAppear`), changes just show
    /// too. iOS hands the field's traits over as it brings the keyboard in, after its first words
    /// were chosen without them: rolled, "the" turned into "The" and "I'm" into "I’m" in front of
    /// the person on every switch to Hex (iPhone and iPad, iOS 26 and 27).
    var appearing = true

    private var animates: Bool { window != nil && !holdsStill && !appearing }

    /// `fullAccessHint`, while true, replaces everything else in the strip with what
    /// dictation needs (`FullAccessHintView`); `notice` does the same after it.
    func update(
        suggestions: [KeyboardSuggestion],
        showsUndo: Bool,
        statusText: String?,
        clipboard: KeyboardClipboardOffer? = nil,
        fullAccessHint: Bool = false,
        notice: KeyboardStripNotice? = nil,
        showsClipboardHistory: Bool = false
    ) {
        let changed = suggestions != currentSuggestions || showsUndo != self.showsUndo
            || statusText != self.statusText || clipboard != self.clipboard
            || fullAccessHint != showsFullAccessHint || notice != self.notice
            || showsClipboardHistory != self.showsClipboardHistory
        guard changed else { return }
        currentSuggestions = suggestions
        self.showsUndo = showsUndo
        self.statusText = statusText
        self.clipboard = clipboard
        self.showsClipboardHistory = showsClipboardHistory
        showsFullAccessHint = fullAccessHint
        self.notice = notice

        if fullAccessHint, fullAccessHintView == nil { _ = makeFullAccessHintView() }
        if let hint = fullAccessHintView { show(hint, fullAccessHint) }
        if let notice, noticeView == nil { _ = makeNoticeView() }
        if let notice { noticeView?.show(notice) }
        if let noticeView { show(noticeView, notice != nil && !fullAccessHint) }
        let showsHint = fullAccessHint || notice != nil
        if let tools {
            // A hint or notice takes the whole bar.
            if showsHint { setToolsOpen(false) }
            show(tools, !showsHint && !showsDeletedWords)
        }
        show(undoChip, showsUndo && !showsHint)
        let showsClipboard = showsClipboard
        var paste = pasteControl.configuration
        let pasteTitle = clipboard == .dictation ? String(localized: "Paste dictation") : String(localized: "Paste")
        if paste?.title != pasteTitle {
            paste?.title = pasteTitle
            pasteControl.configuration = paste
        }
        show(pasteControl, showsPasteChip)
        let showsHistoryChip = showsClipboardHistoryChip
        show(clipboardHistoryButton, showsHistoryChip)
        pasteHoldGesture.isEnabled = showsClipboardHistory && showsPasteChip && clipboard?.leadsToAppleKeyboard != true
        pasteControl.accessibilityHint = pasteHoldGesture.isEnabled
            ? String(localized: "Hold for clipboard history")
            : nil
        show(nextKeyboardChip, showsNextKeyboardChip)
        var next = nextKeyboardChip.configuration
        let logins = if case .passwords? = clipboard { true } else { false }
        let nextTitle = logins ? String(localized: "Passwords") : String(localized: "Code from Messages")
        if next?.title != nextTitle {
            next?.title = nextTitle
            next?.image = UIImage(
                systemName: logins ? "key" : "keyboard",
                withConfiguration: UIImage.SymbolConfiguration(pointSize: 12.5, weight: .medium)
            )
            nextKeyboardChip.configuration = next
        }
        nextKeyboardChip.accessibilityHint = switch (logins, chipOpensList) {
        case (true, true): String(localized: "Shows your keyboards: pick Apple's, where iOS offers your saved passwords")
        case (true, false): String(localized: "Switches to the next keyboard, where iOS offers your saved passwords")
        case (false, true): String(localized: "Shows your keyboards: pick Apple's, where iOS offers codes from Messages and Mail")
        case (false, false): String(localized: "Switches to the next keyboard, where iOS offers codes from Messages and Mail")
        }
        // Words swap letter by letter (and leave the same way when a chip or status takes the
        // strip); the strip being shown for the first time just draws them.
        let animated = animates
        if showsHint || showsUndo || showsClipboard {
            show(statusLabel, false)
            slotButtons.forEach { $0.configure(with: nil, palette: palette, animated: animated) }
        } else if let statusText, suggestions.isEmpty {
            statusLabel.text = statusText
            show(statusLabel, true)
            slotButtons.forEach { $0.configure(with: nil, palette: palette, animated: animated) }
        } else {
            show(statusLabel, false)
            let slots = Self.slots(for: suggestions)
            for (idx, button) in slotButtons.enumerated() {
                let item = slots.firstIndex(of: idx).map { suggestions[$0] }
                button.configure(with: item, palette: palette, animated: animated)
            }
        }
        setNeedsLayout()
        updateDividers(animated: animated)
    }

    /// Shows or hides a chip in place, on the same frame the words roll out or in: it grows
    /// from 0.96 as it fades in on the settle spring and goes back to 0.96 a fifth quicker. At
    /// first paint it just shows; with Reduce Motion it only fades.
    func show(_ view: UIView, _ shown: Bool) {
        let target: CGFloat = shown ? 1 : 0
        guard view.isHidden == shown || view.alpha != target else { return }
        guard animates else {
            view.layer.removeAllAnimations()
            view.alpha = target
            view.transform = .identity
            view.isHidden = !shown
            return
        }
        let moves = !StripMotion.reduced
        let small = CGAffineTransform(scaleX: Self.chipScale, y: Self.chipScale)
        let fresh = shown && view.isHidden
        if fresh {
            view.alpha = 0
            view.transform = moves ? small : .identity
            view.isHidden = false
        }
        let duration = moves ? (shown ? StripMotion.settle : StripMotion.settleExit) : StripMotion.reducedFade
        StripMotion.animate(duration, fresh: fresh, {
            view.alpha = target
            view.transform = shown || !moves ? .identity : small
        }, completion: { _ in
            guard view.alpha == 0 else { return }
            view.isHidden = true
            view.transform = .identity
        })
    }

    /// How small a chip is as it arrives and leaves (Kit's motion: in-place enters from 0.96).
    private static let chipScale: CGFloat = 0.96

    /// Which slot shows each suggestion: in order, except a lone emoji, swiped word or reading
    /// of one, which takes the centre. A revert keeps the left slot.
    static func slots(for suggestions: [KeyboardSuggestion]) -> [Int] {
        if suggestions.count == 1, ![.keepLiteral, .secondary, .revert].contains(suggestions[0].kind) { return [1] }
        return Array(suggestions.indices.prefix(3))
    }

    /// Clipboard chips replace the empty strip; suggestions and status win.
    private var showsClipboard: Bool {
        guard let clipboard, !showsUndo, statusText == nil, !showsFullAccessHint, notice == nil else { return false }
        if clipboard.leadsToAppleKeyboard { return true }
        return currentSuggestions.isEmpty
    }

    private var showsPasteChip: Bool {
        if clipboard?.canPaste == false { return false }
        return showsClipboard
    }

    private var chipOpensList: Bool {
        clipboard?.opensList == true
    }

    private var showsNextKeyboardChip: Bool {
        showsClipboard && clipboard?.leadsToAppleKeyboard == true
    }

    private var showsClipboardHistoryChip: Bool {
        showsClipboardHistory && tools == nil && !showsUndo && statusText == nil && !showsFullAccessHint
            && notice == nil && currentSuggestions.isEmpty && clipboard?.leadsToAppleKeyboard != true
    }

    // MARK: - Tools in the bar

    /// Adds or takes away the arrow and its tools. The arrow's cell comes off the words'
    /// slots in `KeyboardLayout.stripSlotFrames`.
    func setHasTools(_ on: Bool) {
        guard on != (tools != nil) else { return }
        if on {
            let view = StripToolsView(words: words)
            view.palette = palette
            view.mirrored = hexOnLeading
            addSubview(view)
            tools = view
            view.isHidden = hidesTools
        } else {
            tools?.setOpen(false, animated: false)
            tools?.removeFromSuperview()
            tools = nil
        }
        show(clipboardHistoryButton, showsClipboardHistoryChip)
        setNeedsLayout()
    }

    func setToolsOpen(_ open: Bool, animated: Bool = true) {
        guard let tools, open != tools.isOpen || !animated else { return }
        tools.setOpen(open, animated: animated && animates)
        setNeedsLayout()
        updateDividers(animated: animated)
    }

    /// The room for words and chips: the bar without the arrow's cell.
    private var wordsRange: ClosedRange<CGFloat> {
        guard tools != nil else { return 0...max(0, bounds.width) }
        let room = max(0, bounds.width - StripToolsView.cellWidth)
        return hexOnLeading ? 0...room : (bounds.width - room)...bounds.width
    }

    @objc private func handlePaste() {
        onPaste?()
    }

    @objc private func handlePasteHold(_ recognizer: UILongPressGestureRecognizer) {
        guard recognizer.state == .began else { return }
        onHoldPaste?()
    }

    @objc private func handleOpenClipboardHistory() {
        onOpenClipboardHistory?()
    }

    @objc private func handleNextKeyboard() {
        guard !chipOpensList else { return }
        onNextKeyboard?()
    }

    @objc private func keyboardListTouch(_ sender: UIButton, with event: UIEvent) {
        guard chipOpensList else { return }
        onKeyboardListTouch?(sender, event)
    }

    private func makeFullAccessHintView() -> FullAccessHintView {
        let hint = FullAccessHintView()
        hint.chipLeads = hexOnLeading
        hint.onOpenHex = { [weak self] in self?.onOpenHexFromHint?() }
        hint.isHidden = true
        words.addSubview(hint)
        fullAccessHintView = hint
        applyPalette()
        setNeedsLayout()
        return hint
    }

    private func makeNoticeView() -> FullAccessHintView {
        let view = FullAccessHintView()
        view.chipLeads = hexOnLeading
        view.onOpenHex = { [weak self] in self?.onOpenNotice?() }
        view.onDismiss = { [weak self] in self?.onDismissNotice?() }
        view.isHidden = true
        words.addSubview(view)
        noticeView = view
        applyPalette()
        setNeedsLayout()
        return view
    }

    private func applyPalette() {
        statusLabel.textColor = palette.textMuted
        var paste = pasteControl.configuration
        paste?.baseForegroundColor = palette.stripText
        pasteControl.configuration = paste
        var history = clipboardHistoryButton.configuration
        history?.baseForegroundColor = palette.stripText
        history?.background.backgroundColor = palette.chipFill
        clipboardHistoryButton.configuration = history
        var next = nextKeyboardChip.configuration
        next?.baseForegroundColor = palette.textMuted
        next?.background.backgroundColor = palette.chipFill
        nextKeyboardChip.configuration = next
        var chip = undoChip.configuration
        chip?.baseForegroundColor = palette.textMuted
        chip?.background.backgroundColor = palette.chipFill
        undoChip.configuration = chip
        fullAccessHintView?.palette = palette
        noticeView?.palette = palette
        tools?.palette = palette
        for (item, slot) in Self.slots(for: currentSuggestions).enumerated() {
            slotButtons[slot].configure(with: currentSuggestions[item], palette: palette, animated: false)
        }
        updateDividers(animated: false)
    }

    private var contentCenterY: CGFloat {
        textCenterY ?? bounds.height * 0.5
    }

    override func layoutSubviews() {
        super.layoutSubviews()
        let midY = contentCenterY
        place(words, bounds)
        if let tools {
            place(tools, bounds)
            tools.centerY = midY
            tools.pillHeight = chipHeight ?? bounds.height - 2 * pillInset
        }
        place(deletedWords, CGRect(x: 16, y: max(0, midY - 12), width: max(0, bounds.width - 32), height: 24))
        let range = wordsRange
        place(statusLabel, CGRect(x: range.lowerBound + 16, y: max(0, midY - 12), width: max(0, range.upperBound - range.lowerBound - 32), height: 24))
        let chipH = min(34, max(18, min(bounds.height - 2 * pillInset, chipHeight ?? .infinity)))
        // On the keyboard's middle, as Paste and Next keyboard, kept inside the strip.
        let midX = barMidX ?? bounds.width / 2
        let chipSize = undoChip.sizeThatFits(CGSize(width: bounds.width, height: chipH))
        place(undoChip, CGRect(
            x: max(range.lowerBound, min(range.upperBound - chipSize.width, midX - chipSize.width / 2)),
            y: max(0, midY - chipH / 2),
            width: chipSize.width,
            height: chipH
        ))
        let pasteW = pasteControl.sizeThatFits(CGSize(width: bounds.width, height: chipH)).width
        let nextSize = nextKeyboardChip.sizeThatFits(CGSize(width: bounds.width, height: chipH))
        // Laid out for what is shown, not what is still fading out.
        let pasteShown = showsPasteChip
        let nextShown = showsNextKeyboardChip
        let pair = pasteShown && nextShown
        let gap: CGFloat = 8
        let chipY = max(0, midY - chipH / 2)
        let historyShown = showsClipboardHistoryChip
        let historyH = min(28, chipH)
        let historyW: CGFloat = 34
        let historyInset: CGFloat = 6
        let historyX = hexOnLeading ? max(0, bounds.width - historyInset - historyW) : historyInset
        let historyFrame = CGRect(x: historyX, y: max(0, midY - historyH / 2), width: historyW, height: historyH)
        place(clipboardHistoryButton, historyFrame)

        let total = pair ? pasteW + gap + nextSize.width : (pasteShown ? pasteW : nextSize.width)
        let minChipX: CGFloat = historyShown && !hexOnLeading ? historyFrame.maxX + 6 : range.lowerBound
        let maxChipX: CGFloat = historyShown && hexOnLeading ? historyFrame.minX - 6 : range.upperBound
        // On the keyboard's middle, as the middle slot's word, kept inside the strip.
        let startX = max(minChipX, min(max(minChipX, maxChipX - total), midX - total / 2))
        place(pasteControl, CGRect(x: startX, y: chipY, width: pasteW, height: chipH))
        place(nextKeyboardChip, CGRect(
            x: pair ? startX + pasteW + gap : startX,
            y: chipY,
            width: nextSize.width,
            height: chipH
        ))
        if pasteShown && !nextShown {
            var area = barTouchFrame ?? bounds
            if tools != nil {
                let minX = hexOnLeading ? area.minX : max(area.minX, range.lowerBound)
                let maxX = hexOnLeading ? min(area.maxX, range.upperBound) : area.maxX
                area = CGRect(x: minX, y: area.minY, width: max(0, maxX - minX), height: area.height)
            }
            if historyShown {
                if hexOnLeading {
                    area.size.width = max(0, min(area.maxX, historyFrame.minX - 4) - area.minX)
                } else {
                    let cut = max(area.minX, historyFrame.maxX + 4)
                    area = CGRect(x: cut, y: area.minY, width: max(0, area.maxX - cut), height: area.height)
                }
            }
            pasteControl.touchArea = area
        } else {
            pasteControl.touchArea = nil
        }
        // The hint's two lines and chip centre on the words' line, as everything in the strip.
        let hintHalf = min(midY, bounds.height - midY)
        let hintY = midY - hintHalf
        let noticeFrame = CGRect(x: 12, y: hintY, width: max(0, bounds.width - 24), height: 2 * hintHalf)
        // The hint's words run across its band, the whole keyboard's on a split one, its chip
        // still at this strip's end.
        let band = hintBand ?? CGRect(origin: .zero, size: bounds.size)
        let hintFrame = CGRect(x: band.minX + 12, y: hintY, width: max(0, band.width - 24), height: 2 * hintHalf)
        if let fullAccessHintView { place(fullAccessHintView, hintFrame) }
        fullAccessHintView?.chipHeight = chipH
        if let noticeView { place(noticeView, noticeFrame) }
        noticeView?.chipHeight = chipH
        let slots = currentSlotFrames
        for (idx, button) in slotButtons.enumerated() {
            button.inSystemPlatter = inSystemPlatter
            button.frame = slots[idx]
        }
        updateDividers(animated: false)
    }

    /// Bounds and centre, not a frame: the chips may be mid-scale as they come and go.
    private func place(_ view: UIView, _ rect: CGRect) {
        view.bounds = CGRect(origin: .zero, size: rect.size)
        view.center = CGPoint(x: rect.midX, y: rect.midY)
    }

    override func point(inside point: CGPoint, with event: UIEvent?) -> Bool {
        if pasteControl.touchArea != nil, let barTouchFrame, barTouchFrame.contains(point) { return true }
        return super.point(inside: point, with: event)
    }

    private var currentSlotFrames: [CGRect] {
        if let slotFrames, slotFrames.count == 3 { return slotFrames }
        let slotW = bounds.width / 3
        return (0..<3).map { CGRect(x: CGFloat($0) * slotW, y: 0, width: slotW, height: bounds.height) }
    }

    /// Apple's dividers: 1 pt wide, ending on the slot boundary, centred on the words' line, no
    /// taller than a chip (24 pt where there's room), and only between two filled slots (nothing
    /// to show, no dividers, as Apple's bar in a field it offers nothing for). Apple's bar hides
    /// both beside its bubble, and the one beside a revert. The last stands beside the Hex key.
    private var dividerFrames: [CGRect?] {
        var none: [CGRect?] = [nil, nil, nil, nil]
        let lineH: CGFloat = min(24, bounds.height - 2, chipHeight ?? .infinity, 2 * contentCenterY)
        let y = contentCenterY - lineH / 2
        let besideHexFrame = CGRect(x: hexOnLeading ? 0 : bounds.width - 1, y: y, width: 1, height: lineH)
        if tools?.isOpen == true, dividerBesideHex { none[2] = besideHexFrame }
        guard !showsUndo, !showsClipboard, !showsFullAccessHint, notice == nil, statusText == nil || !currentSuggestions.isEmpty,
              bounds.width > 60 else { return none }
        let reverting = currentSuggestions.first?.kind == .revert
        let slots = Self.slots(for: currentSuggestions)
        let filled = Set(slots)
        let bubbled: Set<Int> = appleBar ? Set(zip(currentSuggestions, slots).filter { $0.0.willAutoReplace || $0.0.kind == .revert }.map(\.1)) : []
        var frames = none
        for (index, slot) in currentSlotFrames.prefix(2).enumerated()
        where slot.maxX < bounds.width - 1 && filled.contains(index) && filled.contains(index + 1) && !(reverting && index == 0)
            && !bubbled.contains(index) && !bubbled.contains(index + 1) {
            frames[index] = CGRect(x: slot.maxX - 1, y: y, width: 1, height: lineH)
        }
        let besideHex = hexOnLeading ? 0 : 2
        if dividerBesideHex, filled.contains(besideHex), !bubbled.contains(besideHex) {
            frames[2] = besideHexFrame
        }
        let besideArrow = 2 - besideHex
        if tools != nil, filled.contains(besideArrow), !bubbled.contains(besideArrow) {
            let edge = hexOnLeading ? wordsRange.upperBound : wordsRange.lowerBound
            frames[3] = CGRect(x: edge - 0.5, y: y, width: 1, height: lineH)
        }
        return frames
    }

    /// Each divider fades in and out with the words beside it (at once at first paint).
    private func updateDividers(animated: Bool) {
        let frames = dividerFrames
        let fades = animated && animates
        for (layer, frame) in zip(dividers, frames) {
            CATransaction.begin()
            CATransaction.setDisableActions(true)
            if let frame { layer.frame = frame }
            layer.backgroundColor = palette.stripDivider.cgColor
            CATransaction.commit()
            let target: Float = frame == nil ? 0 : 1
            guard layer.opacity != target else { continue }
            if fades {
                let fade = CABasicAnimation(keyPath: "opacity")
                fade.fromValue = (layer.presentation() ?? layer).opacity
                fade.toValue = target
                fade.duration = StripMotion.reduced ? StripMotion.reducedFade : (target == 1 ? SlotButton.letterIn : SlotButton.letterOut)
                fade.timingFunction = CAMediaTimingFunction(name: .easeOut)
                layer.add(fade, forKey: "opacity")
            }
            CATransaction.begin()
            CATransaction.setDisableActions(true)
            layer.opacity = target
            CATransaction.commit()
        }
    }

    /// What the bar shows this frame, for `--motion-trace`.
    func debugMotionSample() -> [String: Double] {
        func alpha(_ view: UIView) -> Double { view.isHidden ? 0 : Double((view.layer.presentation() ?? view.layer).opacity) }
        var s: [String: Double] = [
            "undo": alpha(undoChip),
            "undoScale": Double((undoChip.layer.presentation() ?? undoChip.layer).transform.m11),
        ]
        for (i, button) in slotButtons.enumerated() {
            let (progress, x) = button.debugSample()
            s["slot\(i)"] = progress
            s["slot\(i)X"] = x
        }
        if let tools { s.merge(tools.debugMotionSample()) { a, _ in a } }
        return s
    }

    @objc private func handleUndo() {
        onUndoDictation?()
    }

    @objc private func handleSlotTap(_ sender: SlotButton) {
        guard let item = Self.slots(for: currentSuggestions).firstIndex(of: sender.tag) else { return }
        onSelectSuggestion?(currentSuggestions[item])
    }

    @objc private func handleSlotHold(_ recognizer: UILongPressGestureRecognizer) {
        guard recognizer.state == .began, let slot = recognizer.view?.tag,
              let item = Self.slots(for: currentSuggestions).firstIndex(of: slot) else { return }
        onHoldSuggestion?(currentSuggestions[item])
    }

    /// A chip whose touch can reach past its frame (`touchArea`, in the strip's coordinates): it
    /// lights wherever there the finger lands, follows it in and out, and acts only if it lifts
    /// inside, so a finger slid off the bar cancels. Without one, a plain button.
    private final class StripChip: UIButton {
        var touchArea: CGRect?
        private var trackedTouch: UITouch?

        private func inArea(_ touch: UITouch) -> Bool {
            guard let touchArea, let superview else { return false }
            return touchArea.contains(touch.location(in: superview))
        }

        override func point(inside point: CGPoint, with event: UIEvent?) -> Bool {
            guard let touchArea, let superview else { return super.point(inside: point, with: event) }
            return touchArea.contains(convert(point, to: superview))
        }

        override func touchesBegan(_ touches: Set<UITouch>, with event: UIEvent?) {
            guard touchArea != nil, trackedTouch == nil, let touch = touches.first else {
                super.touchesBegan(touches, with: event)
                return
            }
            trackedTouch = touch
            isHighlighted = true
            sendActions(for: .touchDown)
        }

        override func touchesMoved(_ touches: Set<UITouch>, with event: UIEvent?) {
            guard let touch = trackedTouch, touches.contains(touch) else {
                super.touchesMoved(touches, with: event)
                return
            }
            let inside = inArea(touch)
            guard inside != isHighlighted else { return }
            isHighlighted = inside
            sendActions(for: inside ? .touchDragEnter : .touchDragExit)
        }

        override func touchesEnded(_ touches: Set<UITouch>, with event: UIEvent?) {
            guard let touch = trackedTouch, touches.contains(touch) else {
                super.touchesEnded(touches, with: event)
                return
            }
            trackedTouch = nil
            let inside = inArea(touch)
            isHighlighted = false
            sendActions(for: inside ? .touchUpInside : .touchUpOutside)
        }

        override func touchesCancelled(_ touches: Set<UITouch>, with event: UIEvent?) {
            guard let touch = trackedTouch, touches.contains(touch) else {
                super.touchesCancelled(touches, with: event)
                return
            }
            trackedTouch = nil
            isHighlighted = false
            sendActions(for: .touchCancel)
        }
    }

    /// One suggestion slot backed by a crisp static `UILabel` and capsule `UIView` (zero
    /// `CADisplayLink`s or per-frame CoreGraphics glyph layout).
    private final class SlotButton: UIControl {
        var inSystemPlatter = true { didSet { if inSystemPlatter != oldValue { updateVisuals() } } }
        var pillInset: CGFloat = 0.5 { didSet { if pillInset != oldValue { setNeedsLayout() } } }
        var textCenterY: CGFloat? { didSet { if textCenterY != oldValue { setNeedsLayout() } } }
        var chipHeight: CGFloat? { didSet { if chipHeight != oldValue { setNeedsLayout() } } }
        /// Apple's bar: the bubble fills the slot across, from `pillInset` down `chipHeight`.
        var fillsCell = false { didSet { if fillsCell != oldValue { setNeedsLayout() } } }

        static let letterIn: CFTimeInterval = 0.25
        static let letterOut: CFTimeInterval = 0.2
        private static let chipPadding: CGFloat = 12
        private static let revertArrowSize: CGFloat = 13
        private static let revertArrowGap: CGFloat = 5
        private static let wordFont = UIFont.systemFont(ofSize: 17, weight: .regular)
        private static let smallWordFont = UIFont.systemFont(ofSize: 15, weight: .regular)
        private static let emojiFont = UIFont.systemFont(ofSize: 22, weight: .regular)
        private static let revertArrowImage = UIImage(
            systemName: "arrow.uturn.backward",
            withConfiguration: UIImage.SymbolConfiguration(pointSize: revertArrowSize, weight: .medium)
        )?.withRenderingMode(.alwaysTemplate)

        private var suggestion: KeyboardSuggestion?
        private var palette = FullKeyboardPalette(isDark: false)
        private let pillView = UIView()
        private let label = UILabel()
        private var revertArrowView: UIImageView?

        override init(frame: CGRect) {
            super.init(frame: frame)
            isOpaque = false
            backgroundColor = .clear
            isAccessibilityElement = false
            isUserInteractionEnabled = false
            accessibilityTraits = .button

            pillView.isUserInteractionEnabled = false
            pillView.isHidden = true
            pillView.layer.cornerCurve = .circular
            addSubview(pillView)

            label.isUserInteractionEnabled = false
            label.textAlignment = .center
            label.lineBreakMode = .byTruncatingTail
            label.isHidden = true
            addSubview(label)
        }

        @available(*, unavailable)
        required init?(coder: NSCoder) { fatalError() }

        override var isHighlighted: Bool {
            didSet {
                guard isHighlighted != oldValue else { return }
                updateVisuals()
                setNeedsLayout()
            }
        }

        func configure(with suggestion: KeyboardSuggestion?, palette: FullKeyboardPalette, animated _: Bool) {
            self.suggestion = suggestion
            self.palette = palette
            isAccessibilityElement = suggestion != nil
            isUserInteractionEnabled = suggestion != nil
            accessibilityLabel = suggestion?.displayText
            accessibilityHint = suggestion?.kind == .revert ? String(localized: "Undoes the autocorrection") : nil
            label.text = suggestion?.displayText
            label.isHidden = suggestion == nil
            if suggestion?.kind == .revert, revertArrowView == nil {
                let arrow = UIImageView(image: Self.revertArrowImage)
                arrow.isUserInteractionEnabled = false
                addSubview(arrow)
                revertArrowView = arrow
            }
            revertArrowView?.isHidden = suggestion?.kind != .revert
            updateVisuals()
            setNeedsLayout()
        }

        private static func bubbled(_ suggestion: KeyboardSuggestion) -> Bool {
            suggestion.willAutoReplace || suggestion.kind == .revert
        }

        private func updateVisuals() {
            guard let suggestion else {
                pillView.isHidden = true
                revertArrowView?.isHidden = true
                return
            }
            let showsPill = Self.bubbled(suggestion) || isHighlighted
            pillView.isHidden = !showsPill
            if showsPill {
                pillView.backgroundColor = isHighlighted ? palette.stripPillPressedFill : palette.stripPillFill
            }
            let ink = showsPill ? palette.stripPillText : palette.stripText
            label.textColor = ink
            revertArrowView?.tintColor = ink
        }

        override func layoutSubviews() {
            super.layoutSubviews()
            guard let suggestion, bounds.width > 0 else { return }
            let midY = textCenterY ?? bounds.height * 0.5
            let isRevert = suggestion.kind == .revert
            let arrowRoom = isRevert ? Self.revertArrowSize + Self.revertArrowGap : 0
            let textMidX = (bounds.width - arrowRoom) / 2
            let maxTextW = max(20, bounds.width - 12 - arrowRoom)

            let primaryFont = suggestion.kind == .emoji ? Self.emojiFont : Self.wordFont
            label.font = primaryFont
            var measured = label.sizeThatFits(CGSize(width: .greatestFiniteMagnitude, height: bounds.height))
            if suggestion.kind != .emoji, measured.width > maxTextW {
                label.font = Self.smallWordFont
                measured = label.sizeThatFits(CGSize(width: .greatestFiniteMagnitude, height: bounds.height))
            }
            let wordW = min(maxTextW, ceil(measured.width))
            let wordH = ceil(measured.height)
            let wordX = textMidX - wordW / 2
            label.frame = CGRect(x: wordX, y: midY - wordH / 2, width: wordW, height: wordH)

            if isRevert, let arrow = revertArrowView {
                let size = arrow.intrinsicContentSize
                arrow.frame = CGRect(
                    x: wordX + wordW + Self.revertArrowGap,
                    y: midY - size.height / 2,
                    width: size.width,
                    height: size.height
                )
            }

            if !pillView.isHidden {
                let chipH = chipHeight ?? max(22, bounds.height - 2 * pillInset)
                let chipW = min(bounds.width, wordW + arrowRoom + 2 * Self.chipPadding)
                let chip = fillsCell
                    ? CGRect(x: 0, y: midY - chipH / 2, width: bounds.width, height: chipH)
                    : CGRect(
                        x: max(0, min(bounds.width - chipW, wordX - (chipW - wordW - arrowRoom) / 2)),
                        y: midY - chipH / 2,
                        width: chipW,
                        height: chipH
                    )
                pillView.frame = chip
                pillView.layer.cornerRadius = chip.height / 2
            }
        }

        func debugSample() -> (Double, Double) {
            let x = suggestion == nil ? -1 : Double(label.frame.minX + frame.minX)
            return (1, x)
        }
    }
}

/// Holds what the bar shows beside its tools, and takes no touch of its own: one between the
/// words is the strip's, and a chip's may reach past these bounds (`StripChip.touchArea`).
private final class StripWordsView: UIView {
    override func hitTest(_ point: CGPoint, with event: UIEvent?) -> UIView? {
        let hit = super.hitTest(point, with: event)
        return hit === self ? nil : hit
    }

    override func point(inside point: CGPoint, with event: UIEvent?) -> Bool { true }
}

/// A two-line message with a chip that replaces the strip for a few seconds, in the Full Access
/// hint's shape: "Couldn't translate, pasted as spoken" over its fix, and Open Hex.
struct KeyboardStripNotice: Equatable {
    let title: String
    let detail: String
    let button: String
    /// An ✕ at the end away from the chip that puts the notice away for good (`onDismissNotice`).
    var dismissible = false
}

/// What the Hex key shows without Full Access: dictation needs Allow Full Access, where to
/// turn it on, and an Open Hex chip, the only part that opens Hex, on the Hex key's side.
@MainActor
final class FullAccessHintView: UIView {
    static let title = String(localized: "Allow Full Access to dictate")
    static let path = String(localized: "Settings › Apps › Hex › Keyboards")
    static let spokenPath = String(localized: "Settings, Apps, Hex, Keyboards")

    var palette = FullKeyboardPalette(isDark: false) { didSet { applyPalette() } }
    var chipHeight: CGFloat = 30 { didSet { setNeedsLayout() } }
    /// The Hex key is on the left: Open Hex sits at the leading end, the text after it.
    var chipLeads = false { didSet { if chipLeads != oldValue { setNeedsLayout() } } }
    var onOpenHex: (() -> Void)?
    var onDismiss: (() -> Void)?

    private let titleLabel = UILabel()
    private let pathLabel = UILabel()
    private let openButton = UIButton(type: .custom)
    /// A dismissible notice's ✕, drawn as Home's cards draw theirs, its touch area the notice's
    /// height and `dismissWidth` wide at the end away from the chip, so a miss lands on the words.
    private let dismissButton = UIButton(type: .custom)
    private static let dismissWidth: CGFloat = 34

    override init(frame: CGRect) {
        super.init(frame: frame)
        backgroundColor = .clear
        titleLabel.text = Self.title
        titleLabel.font = .systemFont(ofSize: 13, weight: .medium)
        pathLabel.text = Self.path
        pathLabel.font = .systemFont(ofSize: 11.5)
        pathLabel.accessibilityLabel = Self.spokenPath
        for label in [titleLabel, pathLabel] {
            label.adjustsFontSizeToFitWidth = true
            label.minimumScaleFactor = 0.8
            label.lineBreakMode = .byTruncatingTail
            addSubview(label)
        }
        // A title beside a ✕ (the translation note's) fits whole.
        titleLabel.minimumScaleFactor = 0.7
        var open = UIButton.Configuration.plain()
        open.title = String(localized: "Open Hex")
        open.contentInsets = NSDirectionalEdgeInsets(top: 0, leading: 13, bottom: 0, trailing: 13)
        open.background.cornerRadius = 15
        openButton.configuration = open
        openButton.accessibilityHint = String(localized: "Opens Hex's setup")
        openButton.addTarget(self, action: #selector(handleOpen), for: .touchUpInside)
        addSubview(openButton)
        dismissButton.setImage(UIImage(systemName: "xmark", withConfiguration: UIImage.SymbolConfiguration(pointSize: 11, weight: .semibold)), for: .normal)
        dismissButton.accessibilityLabel = String(localized: "Dismiss")
        dismissButton.isHidden = true
        dismissButton.addTarget(self, action: #selector(handleDismiss), for: .touchUpInside)
        addSubview(dismissButton)
        applyPalette()
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError() }

    @objc private func handleOpen() {
        onOpenHex?()
    }

    @objc private func handleDismiss() {
        onDismiss?()
    }

    /// Shows `notice` in place of the Full Access words.
    func show(_ notice: KeyboardStripNotice) {
        titleLabel.text = notice.title
        // A notice without a second line may take two for its one.
        titleLabel.numberOfLines = notice.detail.isEmpty ? 2 : 1
        pathLabel.text = notice.detail
        pathLabel.accessibilityLabel = nil
        var open = openButton.configuration
        open?.title = notice.button
        openButton.configuration = open
        openButton.accessibilityHint = nil
        // A notice that can't offer anything (no button) keeps only its ✕.
        openButton.isHidden = notice.button.isEmpty
        dismissButton.isHidden = !notice.dismissible
        setNeedsLayout()
    }

    private func applyPalette() {
        titleLabel.textColor = palette.textBase
        pathLabel.textColor = palette.textMuted
        var open = openButton.configuration
        open?.baseForegroundColor = palette.textBase
        open?.background.backgroundColor = palette.chipFill
        openButton.configuration = open
        dismissButton.tintColor = palette.textMuted
    }

    override func layoutSubviews() {
        super.layoutSubviews()
        let buttonWidth = openButton.isHidden ? 0 : openButton.sizeThatFits(CGSize(width: bounds.width, height: chipHeight)).width
        openButton.frame = CGRect(
            x: chipLeads ? 0 : bounds.width - buttonWidth,
            y: (bounds.height - chipHeight) / 2,
            width: buttonWidth,
            height: chipHeight
        )
        let dismiss = dismissButton.isHidden ? 0 : Self.dismissWidth
        dismissButton.frame = CGRect(x: chipLeads ? bounds.width - dismiss : 0, y: 0, width: dismiss, height: bounds.height)
        let textX = chipLeads ? openButton.frame.maxX + 10 : dismiss
        let textWidth = chipLeads ? max(0, bounds.width - textX - dismiss) : max(0, openButton.frame.minX - 10 - textX)
        // A notice without a second line (`KeyboardDictationBlock`): its one line on the words' line.
        if pathLabel.text?.isEmpty ?? true {
            titleLabel.frame = CGRect(x: textX, y: 0, width: textWidth, height: bounds.height)
            pathLabel.frame = .zero
            return
        }
        // Two lines, even above and below the strip's words' line.
        let lineHeight: CGFloat = min(16, (bounds.height + 1) / 2)
        let top = (bounds.height - 2 * lineHeight) / 2
        titleLabel.frame = CGRect(x: textX, y: top, width: textWidth, height: lineHeight)
        pathLabel.frame = CGRect(x: textX, y: top + lineHeight, width: textWidth, height: lineHeight)
    }
}

/// The strip's geometry: Apple's prediction bar on an iPhone (`appleBar`), the 38 pt strip before
/// it was measured, and the Duo's and iPad's bars.
nonisolated extension KeyboardMetrics {
    /// The suggestion strip is Apple's predictive bar from the top of its suggestion pill down.
    /// Apple's bar is 44 pt from its panel's edge, the pill around a suggested word starts 6 pt
    /// down, and row 1's keycaps start about 8 pt under the bar (51.7 pt down, iPhone 17 Pro,
    /// iOS 27.2). So the strip is 38 pt, then the same 8 pt gap, and row 1 starts 46 pt down.
    /// iOS 26 and later draw about 17 pt of their own panel above a third-party keyboard in some
    /// presentations and nothing in others (Hex, Gboard and SwiftKey alike on an iPhone 17 Pro,
    /// iOS 27.2: Notes has it, a Safari form's first focus doesn't), and a keyboard can't tell
    /// which, so the strip carries its own room above the words. It was 27 pt, the part of
    /// Apple's bar below that band: without the band the words sat 9 pt under the keyboard's top
    /// edge and a chip touched it. Everything the strip shows (suggestions, Undo dictation, the
    /// Full Access hint, the recording bar, the emoji panel's top row) lives in those 38 pt,
    /// centred on the words' line (`stripTextCenter`).
    static let stripBarHeight: CGFloat = 38
    static let stripGap: CGFloat = 8
    /// On the iPhone Duo iOS sets the keyboard in a platter with its own band above, and the
    /// strip is Apple's whole 44 pt bar, right on the keys.
    static let insetStripHeight: CGFloat = 44
    /// The Duo folded and upright: iOS's band there is 8.7 pt and Apple's keycaps start 48.7 pt
    /// below the panel's edge (iOS 27.2), so the strip is 32 pt with the iPhone's 8 pt gap.
    static let coverStripHeight: CGFloat = 32

    /// How far below the strip's top its pills (the Hex key, the recording bar) start: they
    /// centre on the words' line, 6 pt down in the phone's portrait strip, in the Duo's 44 pt
    /// bar 4 pt.
    var stripInset: CGFloat { stripTextCenter - stripPillHeight / 2 }
    /// Apple's pill starts 6 pt below its panel's edge (iOS 27.2, iPhone 17 Pro); Hex's pills
    /// start as far below the keyboard's own top edge, which is the panel's edge whenever iOS
    /// draws nothing above the keyboard.
    static let barPillTop: CGFloat = 6
    /// The pills' height. In the phone's portrait strip, even above and below the words' line
    /// from `barPillTop` down (28 pt), inside the strip. Elsewhere it's the strip less half a
    /// point above and below, at most 36 pt.
    var stripPillHeight: CGFloat {
        if appleBar { return min(Self.appleBubbleHeight, 2 * min(stripTextCenter, stripHeight - stripTextCenter)) }
        guard stripHeight == Self.stripBarHeight else { return min(stripHeight - 1, 36) }
        return 2 * min(stripTextCenter - Self.barPillTop, stripHeight - stripTextCenter)
    }

    /// Where the strip's words, dividers, chips and Hex mark centre. Apple's words sit midway
    /// between the panel's edge and row 1's keycaps (25.3 pt down, keycaps at 52 pt, iPhone 17
    /// Pro, iOS 27.2), so in the phone's portrait strip they're 26 pt above row 1, 20 pt below
    /// the keyboard's top edge. Elsewhere the strip is Apple's bar and they centre in it.
    static let barTextAboveKeys: CGFloat = 26
    var stripTextCenter: CGFloat {
        if appleBar { return stripHeight - Self.appleBarTextAboveBottom }
        return stripHeight == Self.stripBarHeight ? stripHeight + stripBottom - Self.barTextAboveKeys : stripHeight / 2
    }
    /// A suggestion's chip (an autocorrection, a pressed word, a revert) and the dividers: in
    /// the phone's portrait strip a small chip around the word, 18 pt, even above and below the
    /// words' line (not Apple's slot-wide 38 pt pill). Elsewhere the pill height.
    static let barChipHeight: CGFloat = 18
    var stripChipHeight: CGFloat {
        !appleBar && stripHeight == Self.stripBarHeight ? Self.barChipHeight : stripPillHeight
    }

    /// Apple's prediction bar, measured beside Hex on iOS 26.5 and 27.2 (iPhone 17 Pro, Air, 17 Pro
    /// Max and SE, upright and turned, light and dark, black box): 44 pt from the keyboard's top
    /// edge on every iPhone, row 1's keycaps 8 pt under it upright and 6 pt turned. Its words, its
    /// dividers and the bubble behind a pending autocorrection all centre 25 pt down (19 pt above
    /// the bar's bottom); the bubble fills its cell from 6 pt down to the bar's bottom, a 38 pt
    /// capsule, and the dividers are 1 × 24 pt, hidden beside the bubble.
    static let appleBarHeight: CGFloat = 44
    static let appleBarTurnedGap: CGFloat = 6
    static let appleBarTextAboveBottom: CGFloat = 19
    static let appleBubbleHeight: CGFloat = 38
    /// Apple's bar leads with a 59 pt cell for its writing tools icon, then a divider, then three
    /// equal cells (iPhone 17 Pro Max, iOS 27.2.1, a TestFlight tester's screenshot; the simulator
    /// shows no icon). Hex's key takes that cell at its own end of the bar.
    static let appleIconCellWidth: CGFloat = 59
    /// Hex's key in Apple's 59 pt cell: a 48 × 34 pt capsule with a 4 pt buffer beside the words.
    static let barHexKeyWidth: CGFloat = 48
    static let barHexKeyHeight: CGFloat = 34
    static let stripHexDeadBuffer: CGFloat = 4
    /// Apple's bar was measured on iOS 26 and 27 (`KeyboardLanguage.systemMajorVersion`); iOS 18
    /// is unmeasured (no simulator runtime) and keeps the 38 pt strip it always had.
    static var appleBarIsMeasured: Bool { KeyboardLanguage.systemMajorVersion >= 26 }

    /// These metrics with Apple's prediction bar for a strip: 44 pt, then 8 pt to row 1 upright or
    /// 6 pt turned. Upright the keyboard grows 6 pt upward (rows stay put) and its top edge is
    /// Apple's; turned it was already Apple's height (42 + 8 pt), and only the strip changes.
    func withAppleBar(turned: Bool) -> KeyboardMetrics {
        var m = rebuilt(stripHeight: Self.appleBarHeight, stripBottom: turned ? Self.appleBarTurnedGap : Self.stripGap)
        m.appleBar = true
        return m
    }
    /// The tallest band of the strip that is even above and below the words' line, from the
    /// strip's top: what fills the strip (the Full Access hint, the emoji panel's top row, the
    /// emoji search field) centres in it, so it sits on the line too. The whole strip where the
    /// words centre in it.
    var stripLineBand: (top: CGFloat, height: CGFloat) {
        let half = min(stripTextCenter, stripHeight - stripTextCenter)
        return (stripTextCenter - half, 2 * half)
    }
}
