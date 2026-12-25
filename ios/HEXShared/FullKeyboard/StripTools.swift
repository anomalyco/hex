import SwiftUI
import UIKit

/// One tool in the bar's rail (Settings › Labs › Tools in the bar), in the order it shows from
/// the arrow outward.
enum StripTool: String, CaseIterable {
    case clipboard, style, translate, undo, hideKeyboard, settings

    var symbol: String {
        switch self {
        case .clipboard: "doc.on.clipboard"
        case .style: "sparkles"
        case .translate: "character.bubble"
        case .undo: "arrow.uturn.backward"
        case .hideKeyboard: "keyboard.chevron.compact.down"
        case .settings: "gearshape"
        }
    }
}

/// How the bar changes hands between the words and the tools: one glide with no bounce, the
/// words out of the way before the tools arrive, so the two never show through each other.
/// Every value comes from one spring's progress, sampled into keyframes the render server plays,
/// so a busy main thread doesn't drop a frame of it.
struct StripToolsMotion {
    static let open = Spring(duration: 0.21, bounce: 0)
    static let close = Spring(duration: 0.16, bounce: 0)
    /// Turning back midway: how long what showed takes to join the new direction's curve.
    private static let join: TimeInterval = 0.08

    /// What the bar shows at one moment, each from 0 to 1.
    struct Pose {
        /// How far the words have gone.
        var wordsGone: Double
        /// How much of the tools shows.
        var tools: Double
        /// How far the tools have glided to their places.
        var glide: Double
        /// How far the arrow has turned to point back.
        var turn: Double

        static let closed = Pose(wordsGone: 0, tools: 0, glide: 0, turn: 0)
        static let open = Pose(wordsGone: 1, tools: 1, glide: 1, turn: 1)

        init(wordsGone: Double, tools: Double, glide: Double, turn: Double) {
            self.wordsGone = wordsGone
            self.tools = tools
            self.glide = glide
            self.turn = turn
        }

        init(progress: Double, opening: Bool) {
            let p = min(1, max(0, progress))
            func smooth(_ from: Double, _ to: Double) -> Double {
                let t = min(1, max(0, (p - from) / (to - from)))
                return t * t * (3 - 2 * t)
            }
            wordsGone = opening ? smooth(0, 0.34) : smooth(0.12, 0.44)
            tools = opening ? smooth(0.30, 0.84) : smooth(0.42, 0.86)
            glide = 1 - pow(1 - p, 3)
            turn = p
        }

        func adding(_ other: Pose, _ share: Double) -> Pose {
            Pose(
                wordsGone: wordsGone + other.wordsGone * share,
                tools: tools + other.tools * share,
                glide: glide + other.glide * share,
                turn: turn + other.turn * share
            )
        }
    }

    let opening: Bool
    let duration: TimeInterval
    private let from: Double
    private let velocity: Double
    private let offset: Pose

    /// Carries on from where `previous` had got to `elapsed` seconds in, at the speed it had.
    init(opening: Bool, after previous: StripToolsMotion? = nil, elapsed: TimeInterval = 0) {
        self.opening = opening
        let running = previous.flatMap { elapsed < $0.duration ? $0 : nil }
        let from = running?.progress(at: elapsed) ?? (opening ? 0 : 1)
        self.from = from
        velocity = running?.speed(at: elapsed) ?? 0
        let start = Pose(progress: from, opening: opening)
        offset = running.map { $0.pose(at: elapsed).adding(start, -1) } ?? Pose(wordsGone: 0, tools: 0, glide: 0, turn: 0)
        let spring = opening ? Self.open : Self.close
        duration = max(Self.join, spring.settlingDuration(target: (opening ? 1 : 0) - from, initialVelocity: velocity, epsilon: 0.002))
    }

    private var spring: Spring { opening ? Self.open : Self.close }
    private var distance: Double { (opening ? 1 : 0) - from }

    private func progress(at time: TimeInterval) -> Double {
        from + spring.value(target: distance, initialVelocity: velocity, time: time)
    }

    private func speed(at time: TimeInterval) -> Double {
        spring.velocity(target: distance, initialVelocity: velocity, time: time)
    }

    func pose(at time: TimeInterval) -> Pose {
        guard time < duration else { return opening ? .open : .closed }
        let left = max(0, 1 - time / Self.join)
        return Pose(progress: progress(at: time), opening: opening).adding(offset, left * left)
    }

    /// The poses from start to end, one per frame of a 120 Hz screen.
    func frames() -> [Pose] {
        let count = max(2, Int((duration * 120).rounded(.up)))
        return (0...count).map { pose(at: duration * Double($0) / Double(count)) }
    }
}

/// The arrow at the bar's end away from the Hex key and the tools it opens over the words.
/// Collapsed it is only the arrow; the words, chips and dividers live in `words`, which this
/// moves out of the way as one piece.
@MainActor
final class StripToolsView: UIView {
    /// The arrow's cell and the circle in it.
    static let cellWidth: CGFloat = 52
    private static let circle: CGFloat = 32
    /// On a wide bar (a turned iPhone, an iPad) the tools stay together beside the arrow.
    private static let widestTool: CGFloat = 72

    /// What a tool offers now.
    struct Offer: Equatable {
        var label: String
        var value: String?
        var isEnabled = true
        /// Something new is behind it (a fresh copy).
        var isNew = false
    }

    var palette = FullKeyboardPalette(isDark: false) { didSet { if palette != oldValue { applyPalette() } } }
    /// The Hex key is on the left: the arrow sits at the right end and everything mirrors.
    var mirrored = false { didSet { if mirrored != oldValue { setNeedsLayout() } } }
    var centerY: CGFloat = 25 { didSet { if centerY != oldValue { setNeedsLayout() } } }
    var pillHeight: CGFloat = 38 { didSet { if pillHeight != oldValue { setNeedsLayout() } } }
    var onToggle: (() -> Void)?
    var onTool: ((StripTool) -> Void)?
    /// The rest of the bar, which gives way to the tools.
    let words: UIView
    private(set) var isOpen = false
    /// A tool whose menu is up stays lit.
    var litTool: StripTool? {
        didSet { for (tool, button) in tools { button.isLit = tool == litTool } }
    }
    /// The arrow wears a dot: a fresh copy waits behind it.
    var showsDot = false {
        didSet {
            guard showsDot != oldValue else { return }
            arrow.setDot(showsDot, animated: window != nil)
        }
    }

    private let arrow = ArrowButton()
    private let tools: [(StripTool, ToolButton)] = StripTool.allCases.map { ($0, ToolButton(tool: $0)) }
    private var motion: (run: StripToolsMotion, began: CFTimeInterval)?

    init(words: UIView) {
        self.words = words
        super.init(frame: .zero)
        backgroundColor = .clear
        for (tool, button) in tools {
            button.alpha = 0
            button.addAction(UIAction { [weak self] _ in self?.onTool?(tool) }, for: .touchUpInside)
            addSubview(button)
        }
        arrow.addAction(UIAction { [weak self] _ in self?.onToggle?() }, for: .touchUpInside)
        addSubview(arrow)
        applyPalette()
        syncAccessibility()
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError() }

    private func toolWidth(in width: CGFloat) -> CGFloat {
        min(Self.widestTool, max(0, width - Self.cellWidth) / CGFloat(tools.count))
    }

    /// A tool's cell, in this view's coordinates.
    func frame(of tool: StripTool) -> CGRect {
        let index = CGFloat(StripTool.allCases.firstIndex(of: tool) ?? 0)
        let width = toolWidth(in: bounds.width)
        let x = Self.cellWidth + index * width
        return CGRect(x: mirrored ? bounds.width - x - width : x, y: 0, width: width, height: bounds.height)
    }

    func update(_ offers: [StripTool: Offer]) {
        for (tool, button) in tools {
            if let offer = offers[tool] { button.show(offer) }
        }
    }

    /// Only the arrow and, while open, the tools take touches; the rest of the bar keeps its own.
    override func hitTest(_ point: CGPoint, with event: UIEvent?) -> UIView? {
        let hit = super.hitTest(point, with: event)
        return hit === self ? nil : hit
    }

    // MARK: - Motion

    func setOpen(_ open: Bool, animated: Bool) {
        guard open != isOpen else {
            if !animated { settle() }
            return
        }
        isOpen = open
        words.isUserInteractionEnabled = !open
        for (_, button) in tools { button.isUserInteractionEnabled = open }
        syncAccessibility()
        guard animated, window != nil else { return settle() }
        guard !StripMotion.reduced else { return fade() }
        let now = layer.convertTime(CACurrentMediaTime(), from: nil)
        let run = StripToolsMotion(opening: open, after: motion?.run, elapsed: motion.map { now - $0.began } ?? 0)
        motion = (run, now)
        place(open ? .open : .closed)
        play(run)
    }

    /// Puts everything where it ends, at once.
    private func settle() {
        motion = nil
        for layer in [words.layer, arrow.chevron] + tools.map(\.1.layer) { layer.removeAllAnimations() }
        place(isOpen ? .open : .closed)
    }

    private func place(_ pose: StripToolsMotion.Pose) {
        UIView.performWithoutAnimation {
            // With Reduce Motion they fade where they stand.
            let still = StripMotion.reduced
            words.alpha = 1 - pose.wordsGone
            words.transform = isOpen || still ? .identity : wordsTransform(pose)
            for (_, button) in tools {
                button.alpha = pose.tools
                button.transform = still ? .identity : toolTransform(pose, width: button.bounds.width)
            }
        }
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        arrow.chevron.transform = arrowTransform(pose)
        arrow.chevron.strokeColor = arrowInk(pose)
        CATransaction.commit()
    }

    private func play(_ run: StripToolsMotion) {
        let poses = run.frames()
        func keyframes(_ keyPath: String, _ values: [Any]) -> CAKeyframeAnimation {
            let animation = CAKeyframeAnimation(keyPath: keyPath)
            animation.values = values
            animation.duration = run.duration
            animation.calculationMode = .linear
            animation.preferredFrameRateRange = CAFrameRateRange(minimum: 60, maximum: 120, preferred: 120)
            return animation
        }
        func transforms(_ values: [CGAffineTransform]) -> [Any] {
            values.map { NSValue(caTransform3D: CATransform3DMakeAffineTransform($0)) }
        }
        words.layer.add(keyframes("opacity", poses.map { 1 - $0.wordsGone }), forKey: "opacity")
        words.layer.add(keyframes("transform", transforms(poses.map(wordsTransform))), forKey: "transform")
        for (_, button) in tools {
            let width = button.bounds.width
            button.layer.add(keyframes("opacity", poses.map(\.tools)), forKey: "opacity")
            button.layer.add(keyframes("transform", transforms(poses.map { toolTransform($0, width: width) })), forKey: "transform")
        }
        arrow.chevron.add(keyframes("transform.rotation.z", poses.map { arrowAngle($0) }), forKey: "turn")
        arrow.chevron.add(keyframes("strokeColor", poses.map(arrowInk)), forKey: "ink")
    }

    /// Reduce Motion: the words and the tools crossfade where they are.
    private func fade() {
        motion = nil
        let layers = [words.layer] + tools.map(\.1.layer)
        let shown = layers.map { ($0.presentation() ?? $0).opacity }
        settle()
        for (layer, from) in zip(layers, shown) {
            let fade = CABasicAnimation(keyPath: "opacity")
            fade.fromValue = from
            fade.toValue = layer.opacity
            fade.duration = StripMotion.reducedFade
            fade.timingFunction = CAMediaTimingFunction(name: .easeInEaseOut)
            layer.add(fade, forKey: "opacity")
        }
    }

    /// The words draw back a little toward the Hex key.
    private func wordsTransform(_ pose: StripToolsMotion.Pose) -> CGAffineTransform {
        let scale = 1 - 0.03 * pose.wordsGone
        let shift = 5 * pose.wordsGone + words.bounds.width / 2 * (1 - scale)
        return CGAffineTransform(translationX: mirrored ? -shift : shift, y: 0).scaledBy(x: scale, y: scale)
    }

    /// The tools come out from the arrow's side, growing from it.
    private func toolTransform(_ pose: StripToolsMotion.Pose, width: CGFloat) -> CGAffineTransform {
        let scale = 0.95 + 0.05 * pose.glide
        let shift = -9 * (1 - pose.glide) - width / 2 * (1 - scale)
        return CGAffineTransform(translationX: mirrored ? -shift : shift, y: 0).scaledBy(x: scale, y: scale)
    }

    private func arrowAngle(_ pose: StripToolsMotion.Pose) -> CGFloat {
        (mirrored ? .pi : 0) + .pi * pose.turn * (mirrored ? -1 : 1)
    }

    private func arrowTransform(_ pose: StripToolsMotion.Pose) -> CATransform3D {
        CATransform3DMakeRotation(arrowAngle(pose), 0, 0, 1)
    }

    private func arrowInk(_ pose: StripToolsMotion.Pose) -> CGColor {
        let turn = min(1, max(0, pose.turn))
        guard turn > 0, turn < 1 else { return (turn == 0 ? palette.textMuted : palette.textBase).cgColor }
        func parts(_ color: UIColor) -> [CGFloat] {
            var r: CGFloat = 0, g: CGFloat = 0, b: CGFloat = 0, a: CGFloat = 0
            color.getRed(&r, green: &g, blue: &b, alpha: &a)
            return [r, g, b, a]
        }
        let mixed = zip(parts(palette.textMuted), parts(palette.textBase)).map { $0 + ($1 - $0) * turn }
        return UIColor(red: mixed[0], green: mixed[1], blue: mixed[2], alpha: mixed[3]).cgColor
    }

    // MARK: - Layout

    override func layoutSubviews() {
        super.layoutSubviews()
        func place(_ view: UIView, _ rect: CGRect) {
            view.bounds = CGRect(origin: .zero, size: rect.size)
            view.center = CGPoint(x: rect.midX, y: rect.midY)
        }
        place(arrow, CGRect(x: mirrored ? bounds.width - Self.cellWidth : 0, y: 0, width: Self.cellWidth, height: bounds.height))
        arrow.lay(circle: min(Self.circle, pillHeight), centerY: centerY)
        for (tool, button) in tools {
            place(button, frame(of: tool))
            button.lay(pill: min(Self.circle, pillHeight), centerY: centerY)
        }
        let running = motion.map { layer.convertTime(CACurrentMediaTime(), from: nil) - $0.began < $0.run.duration } ?? false
        if !running { self.place(isOpen ? .open : .closed) }
    }

    private func applyPalette() {
        arrow.palette = palette
        for (_, button) in tools { button.palette = palette }
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        arrow.chevron.strokeColor = arrowInk(isOpen ? .open : .closed)
        CATransaction.commit()
    }

    private func syncAccessibility() {
        words.accessibilityElementsHidden = isOpen
        for (_, button) in tools { button.isAccessibilityElement = isOpen }
        arrow.accessibilityLabel = isOpen ? String(localized: "Hide tools") : String(localized: "Show tools")
    }

    /// The arrow was used: VoiceOver goes to the first tool, or back to the arrow.
    func moveVoiceOver() {
        UIAccessibility.post(notification: .layoutChanged, argument: isOpen ? tools.first?.1 : arrow)
    }

    /// What shows this frame, for `--motion-trace`.
    func debugMotionSample() -> [String: Double] {
        let tool = tools[0].1.layer
        let shown = tool.presentation() ?? tool
        let gone = words.layer.presentation() ?? words.layer
        let turn = (arrow.chevron.presentation() ?? arrow.chevron).value(forKeyPath: "transform.rotation.z") as? Double ?? 0
        return [
            "words": Double(gone.opacity), "wordsX": Double(gone.transform.m41),
            "tools": Double(shown.opacity), "toolsX": Double(shown.transform.m41), "arrow": turn,
        ]
    }

    // MARK: - Buttons

    /// Dips a little under the finger: quickly down, a touch slower back.
    private static func dip(_ view: UIView, _ pressed: Bool) {
        UIView.animate(
            withDuration: pressed ? 0.07 : 0.14, delay: 0,
            options: [.curveEaseOut, .beginFromCurrentState, .allowUserInteraction]
        ) {
            view.transform = pressed && !StripMotion.reduced ? CGAffineTransform(scaleX: 0.9, y: 0.9) : .identity
        }
    }

    private static func dot(_ size: CGFloat) -> UIView {
        let dot = UIView(frame: CGRect(x: 0, y: 0, width: size, height: size))
        dot.layer.cornerRadius = size / 2
        dot.isUserInteractionEnabled = false
        dot.alpha = 0
        return dot
    }

    private final class ArrowButton: UIControl {
        let chevron = CAShapeLayer()
        private let knob = UIView()
        private let dot = StripToolsView.dot(5)
        var palette = FullKeyboardPalette(isDark: false) {
            didSet {
                knob.backgroundColor = palette.functionFill
                dot.backgroundColor = palette.actionFill
            }
        }

        override init(frame: CGRect) {
            super.init(frame: frame)
            isAccessibilityElement = true
            accessibilityTraits = .button
            knob.isUserInteractionEnabled = false
            addSubview(knob)
            // SF's 13 pt semibold chevron, as a line so it turns and changes ink in one go.
            let path = UIBezierPath()
            path.move(to: CGPoint(x: 0, y: 0))
            path.addLine(to: CGPoint(x: 5, y: 5))
            path.addLine(to: CGPoint(x: 0, y: 10))
            chevron.path = path.cgPath
            chevron.bounds = CGRect(x: 0, y: 0, width: 5, height: 10)
            chevron.fillColor = nil
            chevron.lineWidth = 2
            chevron.lineCap = .round
            chevron.lineJoin = .round
            knob.layer.addSublayer(chevron)
            knob.addSubview(dot)
        }

        @available(*, unavailable)
        required init?(coder: NSCoder) { fatalError() }

        override var isHighlighted: Bool {
            didSet { if isHighlighted != oldValue { StripToolsView.dip(knob, isHighlighted) } }
        }

        func lay(circle: CGFloat, centerY: CGFloat) {
            knob.bounds = CGRect(x: 0, y: 0, width: circle, height: circle)
            knob.center = CGPoint(x: bounds.midX, y: centerY)
            knob.layer.cornerRadius = circle / 2
            CATransaction.begin()
            CATransaction.setDisableActions(true)
            chevron.position = CGPoint(x: circle / 2, y: circle / 2)
            CATransaction.commit()
            // On the circle's edge, up and to the side away from the bar's end.
            let reach = circle / 2 * 0.7
            dot.center = CGPoint(x: circle / 2 + reach, y: circle / 2 - reach)
        }

        func setDot(_ shown: Bool, animated: Bool) {
            UIView.animate(withDuration: animated ? 0.12 : 0, delay: 0, options: [.beginFromCurrentState]) {
                self.dot.alpha = shown ? 1 : 0
            }
        }
    }

    private final class ToolButton: UIControl {
        private let pill = UIView()
        private let icon = UIImageView()
        private let dot = StripToolsView.dot(4.5)
        var isLit = false { didSet { if isLit != oldValue { refresh() } } }
        var palette = FullKeyboardPalette(isDark: false) {
            didSet {
                pill.backgroundColor = palette.stripPillFill
                icon.tintColor = palette.textBase
                dot.backgroundColor = palette.actionFill
            }
        }

        init(tool: StripTool) {
            super.init(frame: .zero)
            isUserInteractionEnabled = false
            accessibilityTraits = .button
            icon.image = UIImage(systemName: tool.symbol, withConfiguration: UIImage.SymbolConfiguration(pointSize: 17, weight: .regular))
            icon.contentMode = .center
            pill.alpha = 0
            for view in [pill, icon] {
                view.isUserInteractionEnabled = false
                addSubview(view)
            }
            icon.addSubview(dot)
        }

        @available(*, unavailable)
        required init?(coder: NSCoder) { fatalError() }

        override var isHighlighted: Bool { didSet { if isHighlighted != oldValue { refresh() } } }

        private func refresh() {
            StripToolsView.dip(icon, isHighlighted)
            UIView.animate(withDuration: 0.1, delay: 0, options: [.curveEaseOut, .beginFromCurrentState, .allowUserInteraction]) {
                self.pill.alpha = self.isHighlighted || self.isLit ? 1 : 0
            }
        }

        func show(_ offer: Offer) {
            isEnabled = offer.isEnabled
            icon.alpha = offer.isEnabled ? 1 : 0.3
            dot.alpha = offer.isNew ? 1 : 0
            accessibilityLabel = offer.label
            accessibilityValue = offer.value
            accessibilityTraits = offer.isEnabled ? .button : [.button, .notEnabled]
        }

        func lay(pill height: CGFloat, centerY: CGFloat) {
            pill.frame = CGRect(x: 3, y: centerY - height / 2, width: max(0, bounds.width - 6), height: height)
            pill.layer.cornerRadius = min(pill.bounds.width, height) / 2
            icon.bounds = CGRect(x: 0, y: 0, width: 24, height: 24)
            icon.center = CGPoint(x: bounds.midX, y: centerY)
            dot.center = CGPoint(x: 24, y: 1.5)
        }
    }
}
