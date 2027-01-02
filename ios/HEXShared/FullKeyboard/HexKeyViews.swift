import UIKit

/// The Hex key right of space. Warm session: an orange core, and a hold records here.
/// Otherwise the plain mark: the keyboard dictates itself, says why it can't with Open Hex
/// (iOS 26 and later), or before iOS 26 opens Hex to record.
/// A tap dictates, a hold dictates until released (push to talk), and sliding opens the
/// style menu (`HexKeyGesture`).
@MainActor
final class HexKeyControl: UIControl {
    var palette = FullKeyboardPalette(isDark: false) { didSet { if palette != oldValue { setNeedsDisplay() } } }
    /// Sits in the suggestion strip instead of the bottom row (prototype).
    var inStrip = false { didSet { if inStrip != oldValue { setNeedsDisplay() } } }
    var isWarm = false { didSet { if isWarm != oldValue { setNeedsDisplay(); updateAccessibility() } } }
    /// A tap opens Hex to record there (before iOS 26, where the keyboard can't dictate itself).
    var opensHexToDictate = false { didSet { if opensHexToDictate != oldValue { updateAccessibility() } } }
    /// Dictations paste translated into this target (BCP 47): the key wears its code ("EN")
    /// in the corner, so a dictation never comes out in another language by surprise.
    var translatingTo: String? { didSet { if translatingTo != oldValue { setNeedsDisplay(); updateAccessibility() } } }
    var cornerRadius: CGFloat = FullKeyboardPalette.cornerRadius { didSet { if cornerRadius != oldValue { setNeedsDisplay() } } }
    /// The drawn keycap inside the control's (larger) touch target.
    var keycapFrame: CGRect = .zero { didSet { if keycapFrame != oldValue { setNeedsDisplay() } } }
    /// In the strip, the suggestions' line in this view's coordinates
    /// (`KeyboardMetrics.stripTextCenter`): the mark centres on it, beside the words.
    var markCenterY: CGFloat? { didSet { if markCenterY != oldValue { setNeedsDisplay() } } }

    /// The finger landed on the key, with when (wall clock, from the touch's own timestamp).
    var onPress: ((TimeInterval) -> Void)?
    /// The press became a slide (the menu) or was cancelled before it was a tap or a hold.
    var onPressAbandoned: (() -> Void)?
    /// A tap or still hold: dictate, or open Hex.
    var onHold: (() -> Void)?
    /// The finger lifted after a still hold: push to talk's finish.
    var onHoldRelease: (() -> Void)?
    /// Points are in this control's coordinates.
    var onMenuOpen: ((CGPoint) -> Void)?
    var onMenuDrag: ((CGPoint) -> Void)?
    var onMenuRelease: ((CGPoint) -> Void)?
    /// Yields a new touch in the strip's bottom rim to row 1 while actively typing.
    var yieldsTouch: ((CGPoint) -> Bool)?

    private var gesture = HexKeyGesture()
    private var holdWork: DispatchWorkItem?

    override init(frame: CGRect) {
        super.init(frame: frame)
        isOpaque = false
        backgroundColor = .clear
        contentMode = .redraw
        isAccessibilityElement = true
        accessibilityTraits = .button
        updateAccessibility()
        accessibilityCustomActions = [
            UIAccessibilityCustomAction(name: "Dictation styles") { [weak self] _ in
                guard let self else { return false }
                self.onMenuOpen?(CGPoint(x: self.bounds.midX, y: self.bounds.midY))
                return true
            },
        ]
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError() }

    override var isHighlighted: Bool {
        didSet { if isHighlighted != oldValue { setNeedsDisplay() } }
    }

    private func updateAccessibility() {
        let label = opensHexToDictate ? "Open Hex to dictate" : "Dictate with Hex"
        accessibilityLabel = translatingTo.map { "\(label), \(TranslationPasteChoice.translatingLabel(target: $0))" } ?? label
        accessibilityHint = "Tap to dictate, hold to talk, slide for styles"
    }

    override func accessibilityActivate() -> Bool {
        onHold?()
        return true
    }

    override func point(inside point: CGPoint, with event: UIEvent?) -> Bool {
        guard super.point(inside: point, with: event) else { return false }
        if !isTracking, yieldsTouch?(point) == true { return false }
        return true
    }

    /// The pressed strip capsule sits this far inside the 48 × 34 pt key: 44 × 30 pt.
    nonisolated static let stripChipInset: CGFloat = 2

    /// Drawn mark size: 26 pt in Apple's 34 pt strip cell, 25–26 pt on docked iPad keycaps,
    /// and 22 pt on 42–45 pt phone keycaps.
    nonisolated static func markSize(inStrip: Bool, room: CGFloat) -> CGFloat {
        if inStrip {
            return min(26, min(room, max(room * 0.85, room - 4)))
        }
        return room >= 50 ? min(26, max(25, room * 0.44)) : min(22, room * 0.53)
    }

    override func beginTracking(_ touch: UITouch, with event: UIEvent?) -> Bool {
        gesture.touchDown(at: touch.location(in: self))
        isHighlighted = true
        holdWork?.cancel()
        let work = DispatchWorkItem { [weak self] in self?.holdElapsed() }
        holdWork = work
        DispatchQueue.main.asyncAfter(deadline: .now() + HexKeyGesture.holdDuration, execute: work)
        onPress?(Date().timeIntervalSince1970 - max(0, ProcessInfo.processInfo.systemUptime - touch.timestamp))
        return true
    }

    override func continueTracking(_ touch: UITouch, with event: UIEvent?) -> Bool {
        let point = touch.location(in: self)
        switch gesture.touchMoved(to: point) {
        case .openMenu:
            stopTimer()
            isHighlighted = false
            onPressAbandoned?()
            onMenuOpen?(point)
        case .dragMenu:
            onMenuDrag?(point)
        default:
            break
        }
        return true
    }

    override func endTracking(_ touch: UITouch?, with event: UIEvent?) {
        stopTimer()
        isHighlighted = false
        switch gesture.touchUp() {
        case .releaseMenu:
            if let touch { onMenuRelease?(touch.location(in: self)) }
        case .tap:
            onHold?()
        case .release:
            onHoldRelease?()
        default:
            break
        }
    }

    override func cancelTracking(with event: UIEvent?) {
        stopTimer()
        isHighlighted = false
        if gesture.cancel() == .abandon {
            onPressAbandoned?()
        }
    }

    private func holdElapsed() {
        holdWork = nil
        guard gesture.holdElapsed() == .hold else { return }
        isHighlighted = false
        onHold?()
    }

    private func stopTimer() {
        holdWork?.cancel()
        holdWork = nil
    }

    override func draw(_ rect: CGRect) {
        guard let context = UIGraphicsGetCurrentContext() else { return }
        let cap = keycapFrame == .zero ? bounds : keycapFrame
        // In the strip the mark sits on the suggestions' line, as tall as fits evenly around it
        // there (27 pt, the height of iOS's globe and dictation glyphs below the keyboard, or less
        // where the line leaves less room), and so does its pressed chip.
        let markMidY = inStrip ? (markCenterY ?? cap.midY) : cap.midY
        let room = inStrip ? 2 * min(markMidY - cap.minY, cap.maxY - markMidY) : cap.height
        if !inStrip {
            context.fillKeycap(
                cap,
                fill: isHighlighted ? palette.keyPressedFill : palette.keyFill,
                shadow: palette.keyShadow,
                radius: cornerRadius
            )
        } else if isHighlighted {
            // In the strip the mark floats on iOS's glass at rest; draw its capsule only while pressed.
            let fill = isWarm ? palette.stripHexWarmPressedFill : palette.stripHexPressedFill
            fill.setFill()
            let chip = CGRect(x: cap.minX, y: markMidY - room / 2, width: cap.width, height: room)
                .insetBy(dx: Self.stripChipInset, dy: Self.stripChipInset)
            UIBezierPath(roundedRect: chip, cornerRadius: chip.height / 2).fill()
        }
        let markSize = Self.markSize(inStrip: inStrip, room: room)
        let markRect = CGRect(x: cap.midX - markSize / 2, y: markMidY - markSize / 2, width: markSize, height: markSize)
        if isWarm {
            HexMarkPath.draw(in: context, rect: markRect, color: ink, coreColor: palette.warmCore)
        } else {
            // A tap dictates inside the keyboard now, so no ↗ "opens Hex" badge.
            HexMarkPath.draw(in: context, rect: markRect, color: ink, coreColor: nil)
        }
        if let translatingTo {
            drawTranslationBadge(TranslationPasteChoice.badge(target: translatingTo), keycap: cap, mark: markRect)
        }
    }

    /// The mark's colour: a key's label on its keycap, the glass's ink in the strip.
    private var ink: UIColor { inStrip ? palette.textBase : palette.keyText }

    /// "EN" in a small capsule at the keycap's top trailing corner, over the mark's edge.
    private func drawTranslationBadge(_ code: String, keycap cap: CGRect, mark: CGRect) {
        let attributes: [NSAttributedString.Key: Any] = [
            .font: UIFont.systemFont(ofSize: 8.5, weight: .bold),
            .foregroundColor: (inStrip ? palette.isDark : palette.keysAreDark) ? UIColor.black : UIColor.white,
        ]
        let size = (code as NSString).size(withAttributes: attributes)
        let height: CGFloat = 12
        let width = max(height, ceil(size.width) + 6)
        // Inside the keycap, clear of its corner radius; in the strip (no keycap) beside the mark.
        let x = inStrip ? mark.maxX - width / 2 : min(cap.maxX - width - 2, mark.maxX - 3)
        let y = inStrip ? max(0, mark.minY - height / 2) : cap.minY + 2
        let badge = CGRect(x: x, y: y, width: width, height: height)
        ink.setFill()
        UIBezierPath(roundedRect: badge, cornerRadius: height / 2).fill()
        (code as NSString).draw(
            at: CGPoint(x: badge.midX - size.width / 2, y: badge.midY - size.height / 2),
            withAttributes: attributes
        )
    }
}

/// Launch arguments for the snapshot stage's motion scenes (`ios/scripts/motion-capture.sh`):
/// `--motion-slow 4` plays the strip at a quarter speed, `--motion-trace` writes per-frame
/// samples, and `--reduce-motion` plays it as Reduce Motion would.
enum MotionDebug {
    nonisolated static let slow: Double = {
        let args = ProcessInfo.processInfo.arguments
        guard let i = args.firstIndex(of: "--motion-slow"), i + 1 < args.count else { return 1 }
        return max(1, Double(args[i + 1]) ?? 1)
    }()
    nonisolated static let tracing = ProcessInfo.processInfo.arguments.contains("--motion-trace")
    nonisolated static let reduceMotion = ProcessInfo.processInfo.arguments.contains("--reduce-motion")
}

/// The recording strip's one spring family (Kit's motion tokens, no bounce): the bar, its
/// dots, ✕ and ✓, and the spinner all move on these, so nothing in the strip runs on its own clock.
enum StripMotion {
    /// Things arriving: ✕ and ✓, the Hex key coming back, the spinner, the dots cooling.
    static let settle: TimeInterval = 0.3
    /// Things leaving, a fifth quicker.
    static let settleExit: TimeInterval = 0.24
    /// The soft edge the dots come out of the Hex key behind, across the bar, and home again.
    static let grow: TimeInterval = 0.4
    static let shrink: TimeInterval = 0.32
    /// ✓'s mark handing its spot to the spinner.
    static let markExit: TimeInterval = 0.15
    /// Reduce Motion: a fade and nothing else.
    static let reducedFade: TimeInterval = 0.18
    /// ✕, ✓ and the Hex key start this much smaller and grow into place as they fade in.
    static let controlScale: CGFloat = 0.86

    /// Settings › Keyboard › Animate suggestions, as the keyboard last synced it
    /// (`FullKeyboardView.syncSettings`): off, everything here fades as under Reduce Motion.
    @MainActor static var animatesSuggestions = true

    @MainActor static var reduced: Bool {
        !animatesSuggestions || UIAccessibility.isReduceMotionEnabled || MotionDebug.reduceMotion
    }

    /// A no-bounce spring. Durations stretch with `--motion-slow` through the window's layer
    /// speed; UIKit counts delays in real time, so those are stretched here. `fresh`: the values
    /// were only just set (nothing on screen yet), so the spring starts from them, not from what
    /// the layer last showed.
    @MainActor static func animate(
        _ duration: TimeInterval,
        delay: TimeInterval = 0,
        fresh: Bool = false,
        _ changes: @escaping @MainActor @Sendable () -> Void,
        completion: (@MainActor @Sendable (Bool) -> Void)? = nil
    ) {
        UIView.animate(
            springDuration: duration, bounce: 0, initialSpringVelocity: 0, delay: delay * MotionDebug.slow,
            options: fresh ? [.allowUserInteraction] : [.beginFromCurrentState, .allowUserInteraction],
            animations: changes, completion: completion
        )
    }
}

/// While recording, this replaces the suggestion strip only, so the keys stay put: a Dot
/// Scope well that takes the rest of the strip, then ✕ and Done, ✓ where the Hex key was.
/// With the Hex key on the left it mirrors: ✓, ✕, then the well.
@MainActor
final class HexKeyRecordingPanel: UIView {
    var palette = FullKeyboardPalette(isDark: false) { didSet { if palette != oldValue { applyPalette() } } }
    var onDone: (() -> Void)?
    var onCancel: (() -> Void)?

    let scope: DotScopeHostView
    private let well = UIView()
    private let cancelButton = PanelKeyButton()
    private let doneButton = PanelKeyButton()
    private let doneSpinner = UIActivityIndicatorView(style: .medium)
    private var currentPhase: DotScopePhase?
    private var showsSpinner = false
    /// Width of one modifier key, so ✕ lines up with 123 + space's start.
    var sideKeyWidth: CGFloat = 50 { didSet { setNeedsLayout() } }
    var horizontalInset: CGFloat = 0 { didSet { setNeedsLayout() } }
    var metrics = KeyboardMetrics.portrait { didSet { setNeedsLayout() } }
    /// The Hex key sits on the left (Settings › Keyboard › Hex key): ✓ and ✕ lead.
    var hexOnLeading = false { didSet { if hexOnLeading != oldValue { setNeedsLayout() } } }
    /// The x's a live dictation keeps to on the split keyboard (`KeyboardLayout.liveColumn`):
    /// the well, ✕ and ✓ stay between them. nil: the keys' own edges.
    var column: ClosedRange<CGFloat>? { didSet { if column != oldValue { setNeedsLayout() } } }

    init(loudness: @escaping () -> Float) {
        var tuning = DotScopeTuning.bar(leadingInset: 0, trailingInset: 0, fade: 24, spacing: 2.7)
        tuning.height = Float(KeyboardMetrics.portrait.stripPillHeight)
        tuning.transition = Float(StripMotion.settle)
        // Cap drawables at 2 inside the keyboard extension to save ~2.2 MB of IOSurface RAM.
        scope = DotScopeHostView(tuning: tuning, maximumDrawableCount: 2)
        super.init(frame: .zero)
        scope.drawPlate = false
        scope.look = .strip
        scope.loudnessProvider = loudness
        scope.reduceMotion = StripMotion.reduced
        scope.hostFades = true
        scope.useDemoVoice = ProcessInfo.processInfo.arguments.contains("--snap-state")

        well.layer.cornerRadius = 20
        well.layer.cornerCurve = .continuous
        well.clipsToBounds = true
        well.addSubview(scope)

        cancelButton.symbol = "xmark"
        cancelButton.accessibilityLabel = "Cancel dictation"
        cancelButton.addTarget(self, action: #selector(cancel), for: .touchUpInside)
        doneButton.symbol = "checkmark"
        doneButton.isPrimary = true
        doneButton.accessibilityLabel = "Done"
        doneButton.addTarget(self, action: #selector(done), for: .touchUpInside)

        doneSpinner.hidesWhenStopped = true
        doneSpinner.color = palette.keyText
        doneSpinner.isUserInteractionEnabled = false
        for view in [well, cancelButton, doneButton, doneSpinner] {
            addSubview(view)
        }
        applyPalette()
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError() }

    func tearDown() {
        scope.phase = .hidden
        scope.tearDown()
    }

    func update(phase: DotScopePhase, style _: DictationStyle = .polished) {
        guard phase != currentPhase else { return }
        let wasShowingSpinner = showsSpinner
        let firstUpdate = currentPhase == nil
        currentPhase = phase
        showsSpinner = phase == .processing
        scope.phase = phase
        // The scope, then two round buttons, ✕ and ✓, both there from the tap: while starting
        // (waiting for the first audio buffer) only the dots, still at rest, say the mic isn't
        // live yet. While transcribing, ✓'s spot shows the spinner.
        doneButton.isPrimary = true
        doneButton.isEnabled = !showsSpinner
        doneButton.accessibilityLabel = switch phase {
        case .processing: String(localized: "Transcribing")
        default: String(localized: "Done")
        }
        doneButton.accessibilityValue = phase == .starting ? String(localized: "Starting microphone") : nil
        if firstUpdate {
            doneButton.symbol = showsSpinner ? nil : "checkmark"
            if showsSpinner {
                doneSpinner.alpha = 1
                doneSpinner.transform = .identity
                doneSpinner.startAnimating()
            } else {
                doneSpinner.alpha = 0
                doneSpinner.stopAnimating()
            }
        } else if showsSpinner != wasShowingSpinner {
            swapDone(toSpinner: showsSpinner)
        } else {
            doneButton.symbol = showsSpinner ? nil : "checkmark"
        }
    }

    /// ✕ and ✓ at rest (shown), or gone: ✓ a little smaller in the Hex key's spot, and ✕ tucked
    /// under it, so ✕ slides out from ✓ as it comes. With Reduce Motion they only fade.
    func setControls(shown: Bool) {
        let moves = !StripMotion.reduced
        let s = StripMotion.controlScale
        let small = CGAffineTransform(scaleX: s, y: s)
        doneButton.alpha = shown ? 1 : 0
        cancelButton.alpha = shown ? 1 : 0
        doneButton.transform = shown || !moves ? .identity : small
        let tuck = doneButton.center.x - cancelButton.center.x
        cancelButton.transform = shown || !moves ? .identity : CGAffineTransform(translationX: tuck, y: 0).scaledBy(x: s, y: s)
        // The spinner in ✓'s spot leaves with it, into the Hex key's spot.
        doneSpinner.alpha = shown && showsSpinner ? 1 : 0
        doneSpinner.transform = shown || !moves ? .identity : small
    }

    /// The well's frame in the panel: where the dots are.
    var wellFrame: CGRect { well.frame }

    /// The dots' side of the soft edge they come out of the Hex key behind.
    var dotsMask: StripRevealMask? {
        get { well.mask as? StripRevealMask }
        set { well.mask = newValue }
    }

    /// ✓ hands its spot to the spinner (and back) on the scope's own spring: the mark fades
    /// and shrinks a little as the spinner grows in, so the button never stands empty.
    private func swapDone(toSpinner: Bool) {
        let animated = window != nil
        let moves = animated && !StripMotion.reduced
        let small = CGAffineTransform(scaleX: 0.6, y: 0.6)
        if toSpinner {
            doneSpinner.alpha = 0
            doneSpinner.transform = moves ? small : .identity
            doneSpinner.startAnimating()
        }
        let changes = {
            self.doneSpinner.alpha = toSpinner ? 1 : 0
            self.doneSpinner.transform = toSpinner || !moves ? .identity : small
        }
        guard animated else {
            doneButton.symbol = toSpinner ? nil : "checkmark"
            changes()
            if !toSpinner { doneSpinner.stopAnimating() }
            return
        }
        UIView.transition(
            with: doneButton,
            duration: toSpinner ? StripMotion.markExit : StripMotion.settle,
            options: [.transitionCrossDissolve, .allowUserInteraction, .beginFromCurrentState]
        ) {
            self.doneButton.symbol = toSpinner ? nil : "checkmark"
        }
        UIView.animate(
            springDuration: StripMotion.settle, bounce: 0, initialSpringVelocity: 0,
            delay: (toSpinner ? 0.06 : 0) * MotionDebug.slow,
            options: [.beginFromCurrentState, .allowUserInteraction], animations: changes
        ) { _ in
            if !toSpinner, !self.showsSpinner { self.doneSpinner.stopAnimating() }
        }
    }

    private func applyPalette() {
        scope.isDark = palette.isDark
        cancelButton.palette = palette
        doneButton.palette = palette
        // On the Done key, in a key's label colour.
        doneSpinner.color = palette.keyText
    }

    override func layoutSubviews() {
        super.layoutSubviews()
        let innerLeft = column?.lowerBound ?? horizontalInset + metrics.side
        let innerRight = column?.upperBound ?? bounds.width - horizontalInset - metrics.side
        // The strip's pill height, as far below its top as its pills are (on the words' line).
        let rowH = metrics.stripPillHeight
        let rowY = metrics.stripInset

        doneButton.cornerRadius = rowH / 2
        cancelButton.cornerRadius = rowH / 2
        // Bounds and centre, not frames: ✕ and ✓ may be mid-scale as they come and go.
        let doneRect: CGRect
        let cancelRect: CGRect
        if hexOnLeading {
            doneRect = CGRect(x: innerLeft, y: rowY, width: rowH, height: rowH)
            cancelRect = CGRect(x: doneRect.maxX + 6, y: rowY, width: rowH, height: rowH)
        } else {
            doneRect = CGRect(x: innerRight - rowH, y: rowY, width: rowH, height: rowH)
            cancelRect = CGRect(x: doneRect.minX - 6 - rowH, y: rowY, width: rowH, height: rowH)
        }
        for (button, rect) in [(doneButton, doneRect), (cancelButton, cancelRect)] {
            button.bounds = CGRect(origin: .zero, size: rect.size)
            button.center = CGPoint(x: rect.midX, y: rect.midY)
        }
        let hitTop = max(0, rowY)
        let hitBottom = max(0, bounds.height - (rowY + rowH))
        let innerHit: CGFloat = 2
        let outerHit = max(6, 44 - rowH - innerHit)
        if hexOnLeading {
            doneButton.hitOutsets = UIEdgeInsets(top: hitTop, left: outerHit, bottom: hitBottom, right: innerHit)
            cancelButton.hitOutsets = UIEdgeInsets(top: hitTop, left: innerHit, bottom: hitBottom, right: outerHit)
        } else {
            doneButton.hitOutsets = UIEdgeInsets(top: hitTop, left: innerHit, bottom: hitBottom, right: outerHit)
            cancelButton.hitOutsets = UIEdgeInsets(top: hitTop, left: outerHit, bottom: hitBottom, right: innerHit)
        }
        doneSpinner.center = CGPoint(x: doneRect.midX, y: doneRect.midY)

        let wellLeft = hexOnLeading ? cancelRect.maxX + 6 : innerLeft
        let wellRight = hexOnLeading ? innerRight : cancelRect.minX - 6
        well.frame = CGRect(x: wellLeft, y: rowY, width: max(24, wellRight - wellLeft), height: rowH)
        scope.frame = well.bounds
    }

    @objc private func done() { onDone?() }
    @objc private func cancel() { onCancel?() }

    func debugMotionSample() -> [String: Double] {
        func layer(_ view: UIView) -> CALayer { view.layer.presentation() ?? view.layer }
        let pose = scope.debugPose
        return [
            "cancel": view(cancelButton),
            "cancelX": layer(cancelButton).frame.midX,
            "cancelScale": Double(layer(cancelButton).transform.m11),
            "done": view(doneButton),
            "doneScale": Double(layer(doneButton).transform.m11),
            "spinner": doneSpinner.isAnimating ? view(doneSpinner) : 0,
            "doneSymbol": showsSpinner ? 0 : 1,
            "scopeOpacity": Double(pose.opacity),
            "scopeLive": Double(pose.live),
            "scopeCool": Double(pose.cool),
            "scopeGrid": Double(pose.grid),
            "scopeGlow": Double(pose.glow),
        ]
    }

    private func view(_ v: UIView) -> Double {
        v.isHidden ? 0 : Double((v.layer.presentation() ?? v.layer).opacity)
    }
}

/// A keycap-styled button for the recording panel.
@MainActor
final class PanelKeyButton: UIControl {
    var palette = FullKeyboardPalette(isDark: false) { didSet { setNeedsDisplay() } }
    var title: String? { didSet { setNeedsDisplay() } }
    var symbol: String? { didSet { setNeedsDisplay() } }
    var isPrimary = false { didSet { setNeedsDisplay() } }
    var cornerRadius: CGFloat = FullKeyboardPalette.cornerRadius { didSet { setNeedsDisplay() } }
    /// Draws its title and symbol as the letter keys' 123 and delete do (the emoji panel's
    /// ABC and delete), not the recording panel's bolder ones.
    var drawsLikeKeys = false { didSet { setNeedsDisplay() } }
    /// Only the title or symbol, with a keycap only while pressed (the emoji panel's ABC and
    /// delete, which the system emoji keyboard draws without keys).
    var isPlain = false { didSet { setNeedsDisplay() } }
    /// How far past its edges a touch still counts as on the key (the emoji panel's bar).
    var hitOutsets: UIEdgeInsets = .zero

    override init(frame: CGRect) {
        super.init(frame: frame)
        isOpaque = false
        backgroundColor = .clear
        contentMode = .redraw
        isAccessibilityElement = true
        accessibilityTraits = .button
        addTarget(self, action: #selector(redraw), for: [.touchDown, .touchDragEnter, .touchDragExit, .touchCancel, .touchUpInside, .touchUpOutside])
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError() }

    override var isEnabled: Bool { didSet { setNeedsDisplay() } }
    @objc private func redraw() { setNeedsDisplay() }

    override func point(inside point: CGPoint, with event: UIEvent?) -> Bool {
        bounds.inset(by: UIEdgeInsets(top: -hitOutsets.top, left: -hitOutsets.left, bottom: -hitOutsets.bottom, right: -hitOutsets.right)).contains(point)
    }

    override func draw(_ rect: CGRect) {
        guard let context = UIGraphicsGetCurrentContext() else { return }
        if isHighlighted {
            // A plain one (the emoji panel's ABC and delete) is on the glass, not a key.
            context.fillKeycap(bounds, fill: isPlain ? palette.systemPressedFill : palette.keyPressedFill, radius: cornerRadius)
        } else if !isPlain {
            context.fillKeycap(bounds, fill: isPrimary ? palette.keyFill : palette.functionFill, radius: cornerRadius)
        }
        // A label on a key's own fill takes the keys' label colour; on the glass, or the
        // secondary fill over it, the glass's ink.
        let onKey = !isPlain && (isHighlighted || isPrimary)
        let ink = isEnabled
            ? (onKey ? palette.keyText : palette.textBase)
            : (onKey ? palette.keyTextMuted : palette.textMuted)
        if let symbol {
            let config = drawsLikeKeys
                ? UIImage.SymbolConfiguration(pointSize: bounds.height < 34 ? 16 : 18, weight: .regular)
                : UIImage.SymbolConfiguration(pointSize: 16.5, weight: .medium)
            if let image = UIImage(systemName: symbol, withConfiguration: config)?
                .withTintColor(ink, renderingMode: .alwaysOriginal) {
                image.draw(at: CGPoint(x: bounds.midX - image.size.width / 2, y: bounds.midY - image.size.height / 2))
            }
        } else if let title {
            let font: UIFont = drawsLikeKeys
                ? .systemFont(ofSize: bounds.height < 34 ? 14.5 : 15.5)
                : .systemFont(ofSize: 16.5, weight: .semibold)
            let attributes: [NSAttributedString.Key: Any] = [
                .font: font,
                .foregroundColor: ink,
            ]
            let size = (title as NSString).size(withAttributes: attributes)
            (title as NSString).draw(
                at: CGPoint(x: bounds.midX - size.width / 2, y: bounds.midY - size.height / 2),
                withAttributes: attributes
            )
        }
    }
}

/// Holding the Hex key: dictation styles, then the dictation language when there are choices,
/// then Translate to <language> (on or off) and the target to translate into, and last Open Hex,
/// which opens the app at Home (a tap that says Open Hex, the one way the keyboard opens it).
/// The language page takes a language off with a long press and Remove, and adds one from More
/// languages….
@MainActor
final class HexStyleMenuView: UIView {
    enum Page { case styles, languages, moreLanguages, translation }
    /// The whole menu from the Hex key, or one part of it from its tool in the bar.
    enum Scope { case all, style, translation }

    var scope: Scope = .all {
        didSet {
            page = scope == .translation ? .translation : .styles
            rebuild()
        }
    }

    var palette = FullKeyboardPalette(isDark: false) { didSet { rebuild() } }
    var style: DictationStyle = .polished { didSet { rebuild() } }
    /// Settings › Dictation language (nil for Automatic), what Automatic resolves to, and the
    /// quick choices; with no choices the menu has no Language row.
    var dictationLanguage: String? { didSet { if dictationLanguage != oldValue { rebuild() } } }
    var automaticLanguage: String? { didSet { if automaticLanguage != oldValue { rebuild() } } }
    var languageChoices: [String] = [] { didSet { if languageChoices != oldValue { rebuild() } } }
    /// Every other language Apple Speech has (`KeyboardViewModel.moreLanguages`).
    var moreLanguages: [String] = [] { didSet { if moreLanguages != oldValue { rebuild() } } }
    /// Translate what I say's target, on or off; nil hides its rows
    /// (`KeyboardViewModel.showsTranslationSwitch`).
    var translationTarget: String? { didSet { if translationTarget != oldValue { rebuild() } } }
    var isTranslating = false { didSet { if isTranslating != oldValue { rebuild() } } }
    /// The targets the Translate to page lists; with one or none it has no row.
    var translationTargets: [String] = [] { didSet { if translationTargets != oldValue { rebuild() } } }
    var onStyle: ((DictationStyle) -> Void)?
    var onLanguage: ((String?) -> Void)?
    var onRemoveLanguage: ((String) -> Void)?
    /// Translate to <language> switched on (true) or off.
    var onTranslationToggle: ((Bool) -> Void)?
    var onTranslationTarget: ((String) -> Void)?
    /// The last row, Open Hex: shown while set.
    var onOpenHex: (() -> Void)? { didSet { if (onOpenHex == nil) != (oldValue == nil) { rebuild() } } }
    var onDismiss: (() -> Void)?
    var onHoverChanged: (() -> Void)?
    /// The Hex key's keycap, in this view's coordinates; the panel opens above it.
    var anchor: CGRect = .zero { didSet { setNeedsLayout() } }

    private var page: Page = .styles
    private let panel = UIView()
    /// More languages… scrolls its long list inside the panel.
    private let scroller = MenuScrollView()
    private var rows: [MenuRow] = []
    private var hoveredIndex: Int?
    /// The language a long press offered to remove, with Remove on its row.
    private var removingLanguage: String?
    private static let rowHeight: CGFloat = 36

    override init(frame: CGRect) {
        super.init(frame: frame)
        backgroundColor = .clear
        panel.layer.cornerRadius = 13
        panel.layer.cornerCurve = .continuous
        panel.layer.borderWidth = 1 / 3.0
        panel.layer.shadowOffset = CGSize(width: 0, height: 4)
        panel.layer.shadowRadius = 12
        panel.layer.shadowOpacity = 1
        addSubview(panel)
        scroller.showsVerticalScrollIndicator = false
        scroller.delaysContentTouches = false
        scroller.alwaysBounceVertical = true
        panel.addSubview(scroller)
        accessibilityViewIsModal = true
        rebuild()
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError() }

    func show(page: Page) {
        self.page = page
        hoveredIndex = nil
        removingLanguage = nil
        scroller.contentOffset = .zero
        rebuild()
    }

    /// Fixtures: the language page with Remove on a language's row.
    func debugOfferRemove(_ language: String) {
        show(page: .languages)
        removingLanguage = language
        rebuild()
    }

    /// Updates row highlight while the user holds the Hex key and slides into the menu.
    func updateDrag(at point: CGPoint) {
        let nextIndex = rows.firstIndex { $0.bounds.contains(convert(point, to: $0)) }
        guard nextIndex != hoveredIndex else { return }
        hoveredIndex = nextIndex
        for (idx, row) in rows.enumerated() {
            row.isSlideHovered = (idx == nextIndex)
        }
        if nextIndex != nil {
            onHoverChanged?()
        }
    }

    /// Commits a hovered row if the hold-and-slide ended inside the panel; otherwise leaves the menu open for a tap.
    func finishDrag(at point: CGPoint) {
        if let idx = rows.firstIndex(where: { $0.bounds.contains(convert(point, to: $0)) }) {
            hoveredIndex = nil
            rows[idx].trigger()
        } else {
            hoveredIndex = nil
            rows.forEach { $0.isSlideHovered = false }
        }
    }

    override func touchesEnded(_ touches: Set<UITouch>, with event: UIEvent?) {
        // A tap outside the panel closes the menu.
        if let touch = touches.first, !panel.frame.contains(touch.location(in: self)) {
            onDismiss?()
        }
    }

    private func rebuild() {
        // Apple Speech's languages here, for labels: More languages holds every one the
        // switch doesn't, so the two together name a language's region where it has several.
        let supported = languageChoices + moreLanguages
        panel.backgroundColor = palette.popupFill
        panel.layer.borderColor = palette.popupBorder.cgColor
        panel.layer.borderWidth = 1 / max(1, traitCollection.displayScale)
        panel.layer.shadowColor = palette.popupShadow.cgColor
        rows.forEach { $0.removeFromSuperview() }
        rows = []
        switch page {
        case .styles:
            for option in DictationStyle.allCases {
                rows.append(makeRow(title: option.label, selected: option == style) { [weak self] in
                    self?.onStyle?(option)
                })
            }
            if !languageChoices.isEmpty || !moreLanguages.isEmpty {
                let current = (dictationLanguage ?? automaticLanguage).map {
                    DictationLanguageSwitch.nativeName(for: $0, supported: supported)
                }
                rows.append(makeRow(title: String(localized: "Language"), detail: current ?? String(localized: "Automatic"), chevron: true, selected: false, showsTopDivider: true) { [weak self] in
                    self?.show(page: .languages)
                })
            }
            if scope == .style { break }
            if let translationTarget {
                // A switch: lit with a checkmark while on, like a picked style.
                let on = isTranslating
                let toggle = makeRow(title: TranslationPasteChoice.toggleTitle(target: translationTarget), selected: on, showsTopDivider: true) { [weak self] in
                    self?.onTranslationToggle?(!on)
                }
                toggle.accessibilityValue = on ? String(localized: "On") : String(localized: "Off")
                toggle.accessibilityTraits = on ? [.button, .selected] : .button
                rows.append(toggle)
                if translationTargets.count > 1 {
                    rows.append(makeRow(title: String(localized: "Translation language"), chevron: true, selected: false) { [weak self] in
                        self?.show(page: .translation)
                    })
                }
            }
            if onOpenHex != nil {
                rows.append(makeRow(title: String(localized: "Open Hex"), selected: false, showsTopDivider: true) { [weak self] in
                    self?.onOpenHex?()
                })
            }
        case .languages:
            let automatic = automaticLanguage.map {
                DictationLanguageSwitch.nativeName(for: $0, supported: supported)
            }
            rows.append(makeRow(title: String(localized: "Automatic"), detail: automatic, selected: dictationLanguage == nil) { [weak self] in
                self?.onLanguage?(nil)
            })
            let names = DictationLanguageSwitch.nativeNames(for: languageChoices, supported: supported)
            for id in languageChoices {
                let name = names[id] ?? id
                let removing = id == removingLanguage
                let row = makeRow(title: name, selected: id == dictationLanguage) { [weak self] in
                    guard let self else { return }
                    if removing {
                        // A tap on the row, beside Remove, keeps the language.
                        self.removingLanguage = nil
                        self.rebuild()
                    } else {
                        self.onLanguage?(id)
                    }
                }
                if removing {
                    row.addRemoveButton(title: String(localized: "Remove"), accessibilityLabel: String(localized: "Remove \(name)")) { [weak self] in
                        self?.removingLanguage = nil
                        self?.onRemoveLanguage?(id)
                    }
                }
                row.onLongPress = { [weak self] in
                    guard let self, self.removingLanguage != id else { return }
                    self.onHoverChanged?()
                    self.removingLanguage = id
                    self.rebuild()
                }
                row.accessibilityCustomActions = [
                    UIAccessibilityCustomAction(name: String(localized: "Remove")) { [weak self] _ in
                        self?.onRemoveLanguage?(id)
                        return true
                    },
                ]
                rows.append(row)
            }
            if !moreLanguages.isEmpty {
                rows.append(makeRow(title: String(localized: "More languages…"), chevron: true, selected: false, showsTopDivider: true) { [weak self] in
                    self?.show(page: .moreLanguages)
                })
            }
        case .moreLanguages:
            let names = DictationLanguageSwitch.nativeNames(for: languageChoices + moreLanguages, supported: supported)
            for id in moreLanguages {
                rows.append(makeRow(title: names[id] ?? id, selected: false) { [weak self] in
                    self?.onLanguage?(id)
                })
            }
        case .translation:
            // Picking a target turns translation on: that's why you'd pick one here.
            let isOff = scope == .translation && !isTranslating
            if scope == .translation {
                rows.append(makeRow(title: String(localized: "Off"), selected: isOff) { [weak self] in
                    self?.onTranslationToggle?(false)
                })
            }
            let targets = translationTargets.isEmpty && scope == .translation ? [translationTarget].compactMap { $0 } : translationTargets
            for id in targets {
                let name = TranslationPasteChoice.name(of: id)
                let current = translationTarget.map { Locale.Language(identifier: $0).minimalIdentifier }
                rows.append(makeRow(title: name, selected: id == current && !isOff) { [weak self] in
                    self?.onTranslationTarget?(id)
                })
            }
        }
        let container: UIView = page == .moreLanguages ? scroller : panel
        scroller.isHidden = page != .moreLanguages
        rows.forEach(container.addSubview)
        setNeedsLayout()
    }

    private func makeRow(
        title: String,
        detail: String? = nil,
        chevron: Bool = false,
        selected: Bool,
        showsTopDivider: Bool = false,
        action: @escaping () -> Void
    ) -> MenuRow {
        let row = MenuRow(
            palette: palette,
            title: title,
            detail: detail,
            chevron: chevron,
            selected: selected,
            showsTopDivider: showsTopDivider,
            onTrigger: action
        )
        return row
    }

    override func layoutSubviews() {
        super.layoutSubviews()
        let width: CGFloat = 224
        let padding: CGFloat = 5
        // Opens away from the edge the Hex key sits on: down from the strip, up from the keys.
        let opensDown = anchor.midY < bounds.midY
        let available = opensDown ? max(80, bounds.height - anchor.maxY - 6 - 4) : max(80, anchor.minY - 6 - 4)
        // More languages… scrolls: its rows keep their height in a panel as tall as there is room.
        let scrolls = page == .moreLanguages
        let rowH = scrolls ? Self.rowHeight : min(Self.rowHeight, (available - 2 * padding) / CGFloat(max(1, rows.count)))
        let height = scrolls
            ? min(available, CGFloat(rows.count) * rowH + 2 * padding)
            : CGFloat(rows.count) * rowH + 2 * padding
        // Toward the screen's middle: from the key's right edge leftward on the right, from its
        // left edge rightward on the left.
        let towardRight = anchor.midX < bounds.midX
        let x = min(bounds.width - 6 - width, max(6, towardRight ? anchor.minX : anchor.maxX - width))
        let y = opensDown ? anchor.maxY + 6 : max(2, anchor.minY - 6 - height)
        panel.frame = CGRect(x: x, y: y, width: width, height: height)
        if scrolls {
            scroller.frame = panel.bounds
            scroller.layer.cornerRadius = panel.layer.cornerRadius
            scroller.contentSize = CGSize(width: width, height: CGFloat(rows.count) * rowH + 2 * padding)
        }
        for (i, row) in rows.enumerated() {
            row.frame = CGRect(x: padding, y: padding + CGFloat(i) * rowH, width: width - 2 * padding, height: rowH)
        }
    }

    /// Lets a drag that starts on a row scroll the list, as a table does.
    private final class MenuScrollView: UIScrollView {
        override func touchesShouldCancel(in view: UIView) -> Bool { true }
    }

    private final class MenuRow: UIControl {
        private let palette: FullKeyboardPalette
        private let title: String
        private let detail: String?
        private let chevron: Bool
        private let isChosen: Bool
        private let showsTopDivider: Bool
        private let onTrigger: () -> Void
        private var removeButton: UIButton?
        var isSlideHovered = false { didSet { if isSlideHovered != oldValue { setNeedsDisplay() } } }
        /// A long press on the row (a language's: Remove shows on it).
        var onLongPress: (() -> Void)? {
            didSet {
                guard onLongPress != nil, longPress == nil else { return }
                let recognizer = UILongPressGestureRecognizer(target: self, action: #selector(longPressed(_:)))
                recognizer.minimumPressDuration = 0.45
                addGestureRecognizer(recognizer)
                longPress = recognizer
            }
        }
        private var longPress: UILongPressGestureRecognizer?

        init(
            palette: FullKeyboardPalette,
            title: String,
            detail: String?,
            chevron: Bool,
            selected: Bool,
            showsTopDivider: Bool,
            onTrigger: @escaping () -> Void
        ) {
            self.palette = palette
            self.title = title
            self.detail = detail
            self.chevron = chevron
            self.isChosen = selected
            self.showsTopDivider = showsTopDivider
            self.onTrigger = onTrigger
            super.init(frame: .zero)
            isOpaque = false
            backgroundColor = .clear
            contentMode = .redraw
            isAccessibilityElement = true
            accessibilityLabel = detail.map { "\(title), \($0)" } ?? title
            accessibilityTraits = isChosen ? [.button, .selected] : .button
            addAction(UIAction { [weak self] _ in self?.onTrigger() }, for: .touchUpInside)
            addTarget(self, action: #selector(redraw), for: [.touchDown, .touchDragEnter, .touchDragExit, .touchCancel, .touchUpInside, .touchUpOutside])
        }

        @available(*, unavailable)
        required init?(coder: NSCoder) { fatalError() }

        func trigger() { onTrigger() }

        @objc private func longPressed(_ recognizer: UILongPressGestureRecognizer) {
            guard recognizer.state == .began else { return }
            onLongPress?()
        }

        /// Remove, at the row's trailing end, in place of its checkmark.
        func addRemoveButton(title: String, accessibilityLabel: String, action: @escaping () -> Void) {
            var config = UIButton.Configuration.plain()
            config.attributedTitle = AttributedString(title, attributes: AttributeContainer([
                .font: UIFont.systemFont(ofSize: 14.5, weight: .medium),
                .foregroundColor: UIColor(HexTheme.danger),
            ]))
            config.contentInsets = NSDirectionalEdgeInsets(top: 0, leading: 10, bottom: 0, trailing: 10)
            config.background.backgroundColor = palette.functionFill
            config.background.cornerRadius = 7
            let button = UIButton(configuration: config, primaryAction: UIAction { _ in action() })
            button.accessibilityLabel = accessibilityLabel
            addSubview(button)
            removeButton = button
            setNeedsLayout()
        }

        override func layoutSubviews() {
            super.layoutSubviews()
            guard let removeButton else { return }
            let size = removeButton.sizeThatFits(bounds.size)
            let height = min(bounds.height - 6, 28)
            removeButton.frame = CGRect(x: bounds.maxX - 4 - size.width, y: bounds.midY - height / 2, width: size.width, height: height)
        }

        @objc private func redraw() { setNeedsDisplay() }

        override var isHighlighted: Bool {
            didSet { if isHighlighted != oldValue { setNeedsDisplay() } }
        }

        override func draw(_ rect: CGRect) {
            if showsTopDivider {
                let hairline = 1 / max(1, traitCollection.displayScale)
                palette.separator.setFill()
                UIRectFill(CGRect(x: 10, y: 0, width: bounds.width - 20, height: hairline))
            }
            let activeHover = isHighlighted || isSlideHovered
            let lit = isChosen || activeHover
            if lit {
                // The menu is on the system look, so its pressed row is the system's grey.
                let fill = activeHover ? palette.systemPressedFill : palette.selectFill
                fill.setFill()
                UIBezierPath(roundedRect: bounds, cornerRadius: 8.5).fill()
            }
            let ink = isChosen ? palette.selectText : palette.textBase
            let font = UIFont.systemFont(ofSize: 15.5, weight: isChosen ? .medium : .regular)
            let attributes: [NSAttributedString.Key: Any] = [.font: font, .foregroundColor: ink]
            let size = (title as NSString).size(withAttributes: attributes)
            (title as NSString).draw(at: CGPoint(x: 12, y: bounds.midY - size.height / 2), withAttributes: attributes)

            var trailing = bounds.maxX - 12
            if removeButton != nil { return }
            if isChosen || chevron {
                let config = UIImage.SymbolConfiguration(pointSize: 12, weight: .semibold)
                let name = chevron ? "chevron.right" : "checkmark"
                if let image = UIImage(systemName: name, withConfiguration: config)?
                    .withTintColor(chevron ? palette.textMuted : ink, renderingMode: .alwaysOriginal) {
                    trailing -= image.size.width
                    image.draw(at: CGPoint(x: trailing, y: bounds.midY - image.size.height / 2))
                    trailing -= 6
                }
            }
            if let detail {
                let detailAttributes: [NSAttributedString.Key: Any] = [
                    .font: UIFont.systemFont(ofSize: 14),
                    .foregroundColor: palette.textMuted,
                ]
                let detailSize = (detail as NSString).size(withAttributes: detailAttributes)
                guard trailing - detailSize.width > 12 + size.width + 8 else { return }
                (detail as NSString).draw(
                    at: CGPoint(x: trailing - detailSize.width, y: bounds.midY - detailSize.height / 2),
                    withAttributes: detailAttributes
                )
            }
        }
    }
}
/// A mask with one soft vertical edge: clear on one side, opaque on the other, and a
/// `feather`-wide ramp between, so whatever it uncovers comes in behind a soft edge, never a
/// hard crop. Move the edge with `place(bandStart:)` inside an animation.
final class StripRevealMask: UIView {
    static let feather: CGFloat = 44
    /// How far the mask reaches either side of its edge, past anything it covers.
    static let reach: CGFloat = 2000
    let opaqueAfter: Bool

    override class var layerClass: AnyClass { CAGradientLayer.self }

    init(opaqueAfter: Bool) {
        self.opaqueAfter = opaqueAfter
        super.init(frame: CGRect(x: 0, y: -200, width: Self.reach * 2 + Self.feather, height: 600))
        let gradient = layer as! CAGradientLayer
        let clear = UIColor.clear.cgColor
        let solid = UIColor.black.cgColor
        gradient.colors = opaqueAfter ? [clear, clear, solid, solid] : [solid, solid, clear, clear]
        let w = bounds.width
        gradient.locations = [0, NSNumber(value: Double(Self.reach / w)), NSNumber(value: Double((Self.reach + Self.feather) / w)), 1]
        gradient.startPoint = CGPoint(x: 0, y: 0.5)
        gradient.endPoint = CGPoint(x: 1, y: 0.5)
        isUserInteractionEnabled = false
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError() }

    /// Puts the ramp's start at `x` in the masked view's coordinates.
    func place(bandStart x: CGFloat) {
        center = CGPoint(x: x - Self.reach + bounds.width / 2, y: center.y)
    }
}
