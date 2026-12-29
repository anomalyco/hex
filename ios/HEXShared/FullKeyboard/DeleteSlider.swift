import UIKit

/// Settings › Labs › Delete slider: while delete is held and slid left (`DeleteWordSwipe`), its row
/// turns into a ruler with a tall mark where each word goes, and the delete key follows the finger
/// along it. It stands in for the row, whose keys the plane leaves out meanwhile, so it can take
/// them apart: they dissolve away from delete as the ruler opens, and as the finger lifts the key
/// glides home, the ruler closing behind it and the keys coming back in its wake. Takes no touches.
@MainActor
final class DeleteSliderView: UIView {
    struct Geometry: Equatable {
        /// The row on the plane, and in it the delete key's cap at rest.
        var track: CGRect
        var knob: CGRect
        /// The other keys' caps, the nearest to delete first.
        var keys: [CGRect]
        /// The finger's travel per word (`DeleteWordSwipe`).
        var step: CGFloat
        var radius: CGFloat
    }

    private enum Motion {
        /// A key's own fade, and how long after the first the furthest one starts.
        static let keyOut = 0.1, spreadOut = 0.11
        static let keyIn = 0.11
        static let grow = 0.2, turnBlue = 0.09
        /// The marks wait for the letters over them to go.
        static let marksDelay = 0.09, marksIn = 0.13
        /// The key catching up with a finger that was already sliding, then going home.
        static let catchUp = 0.16, home = 0.26
        static let turnBack = 0.13, turnBackDelay = 0.15
        static let closed = 0.34

        /// How long `home`'s spring (critically damped) takes to cover `share` of its way.
        static func homeTime(for share: CGFloat) -> TimeInterval {
            let omega = 2 * Double.pi / home
            var early = 0.0, late = closed - keyIn
            for _ in 0..<20 {
                let middle = (early + late) / 2
                if 1 - (1 + omega * middle) * exp(-omega * middle) < Double(share) { early = middle } else { late = middle }
            }
            return late
        }
    }

    private static let marksPerWord = 2

    private let rest: CGRect
    private let ruler = CALayer()
    private let rulerMask = CALayer()
    /// What the key has passed: a light tint, with its marks in the same blue.
    private let passed = CALayer()
    private let passedMarksMask = CALayer()
    private let knob = CALayer()
    private let knobCap = CALayer()
    private let knobBlue = CALayer()
    private var keyCaps: [CALayer] = []
    private var markLayers: [CALayer] = []
    private let track: CGRect

    /// `row` is the row as the plane draws it; `knobImage` the delete key in blue.
    init(geometry: Geometry, palette: FullKeyboardPalette, row: UIImage, knobImage: UIImage) {
        track = geometry.track
        rest = geometry.knob.offsetBy(dx: -geometry.track.minX, dy: -geometry.track.minY)
        super.init(frame: geometry.track)
        isUserInteractionEnabled = false
        isAccessibilityElement = false
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        defer { CATransaction.commit() }

        ruler.frame = bounds
        ruler.backgroundColor = palette.functionFill.cgColor
        rulerMask.frame = bounds
        rulerMask.backgroundColor = UIColor.black.cgColor
        rulerMask.cornerRadius = geometry.radius
        rulerMask.cornerCurve = .continuous
        ruler.mask = rulerMask
        layer.addSublayer(ruler)
        addMarks(geometry, tint: palette.textBase, tall: 0.42, short: 0.24, mask: nil)
        passed.backgroundColor = palette.sliderPassedFill.cgColor
        ruler.addSublayer(passed)
        passedMarksMask.backgroundColor = UIColor.black.cgColor
        addMarks(geometry, tint: palette.actionFill, tall: 1, short: 0.55, mask: passedMarksMask)

        for frame in geometry.keys {
            let cap = CALayer()
            cap.frame = frame.offsetBy(dx: -track.minX, dy: -track.minY)
            keyCaps.append(cap)
            layer.addSublayer(cap)
        }
        knob.frame = rest
        for cap in [knobCap, knobBlue] {
            cap.frame = CGRect(origin: .zero, size: rest.size)
            knob.addSublayer(cap)
        }
        knobBlue.contents = knobImage.cgImage
        layer.addSublayer(knob)
        setCaps(row)
        for cap in keyCaps + [knobCap] { cap.opacity = 0 }
        place(travel: 0)
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError() }

    /// Puts the key `travel` points left of where it rests, stopping at the ruler's end.
    func move(to travel: CGFloat) {
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        place(travel: travel)
        CATransaction.commit()
    }

    private func place(travel: CGFloat) {
        let x = max(0, rest.minX - travel)
        knob.position.x = x + rest.width / 2
        for follower in [passed, passedMarksMask] {
            follower.frame = CGRect(x: x + rest.width / 2, y: 0, width: bounds.width, height: bounds.height)
        }
    }

    /// Opens the ruler under a finger already `travel` points along.
    func open(travel: CGFloat) {
        move(to: travel)
        let reach = max(1, rest.minX)
        for cap in keyCaps {
            fade(cap, from: 1, to: 0, Motion.keyOut, delay: Motion.spreadOut * (rest.minX - cap.frame.midX) / reach)
        }
        fade(knobBlue, from: 0, to: 1, Motion.turnBlue)
        fade(knobCap, from: 1, to: 0, Motion.turnBlue, delay: Motion.turnBlue)
        for marks in markLayers { fade(marks, from: 0, to: 1, Motion.marksIn, delay: Motion.marksDelay) }
        animate(rulerMask, "bounds.size.width", from: rest.width, to: bounds.width, Motion.grow)
        animate(rulerMask, "position.x", from: rest.midX, to: bounds.midX, Motion.grow)
        let ahead = min(travel, rest.minX)
        for follower in [knob, passed, passedMarksMask] {
            let catchUp = CABasicAnimation(keyPath: "position.x")
            catchUp.isAdditive = true
            catchUp.fromValue = ahead
            catchUp.toValue = 0
            catchUp.duration = Motion.catchUp
            catchUp.timingFunction = CAMediaTimingFunction(name: .easeOut)
            follower.add(catchUp, forKey: "catchUp")
        }
    }

    /// Sends the key home and brings back the row, as `row` shows it now; `done` once it stands.
    func close(row: UIImage, done: @escaping @MainActor () -> Void) {
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        CATransaction.setCompletionBlock { MainActor.assumeIsolated(done) }
        let from = (knob: x(knob), passed: x(passed), width: rulerMask.presentation()?.bounds.width ?? bounds.width, middle: x(rulerMask))
        let opacities = (keyCaps + [knobCap]).map { $0.presentation()?.opacity ?? $0.opacity }
        for follower in [knob, passed, passedMarksMask] { follower.removeAnimation(forKey: "catchUp") }
        setCaps(row)
        place(travel: 0)
        spring(knob, "position.x", from: from.knob, to: knob.position.x)
        for follower in [passed, passedMarksMask] { spring(follower, "position.x", from: from.passed, to: follower.position.x) }
        rulerMask.bounds.size.width = rest.width
        rulerMask.position.x = rest.midX
        spring(rulerMask, "bounds.size.width", from: from.width, to: rest.width)
        spring(rulerMask, "position.x", from: from.middle, to: rest.midX)
        for (cap, opacity) in zip(keyCaps, opacities) {
            cap.opacity = 1
            // As the ruler's end, on its way to the key, has cleared it.
            fade(cap, from: opacity, to: 1, Motion.keyIn, delay: Motion.homeTime(for: min(1, cap.frame.maxX / max(1, rest.minX))))
        }
        knobCap.opacity = 1
        knobBlue.opacity = 0
        fade(knobCap, from: opacities.last ?? 0, to: 1, 0.01, delay: Motion.turnBackDelay)
        fade(knobBlue, from: 1, to: 0, Motion.turnBack, delay: Motion.turnBackDelay)
        // The ruler's last sliver under the key goes with the blue.
        ruler.opacity = 0
        fade(ruler, from: 1, to: 0, Motion.turnBack, delay: Motion.turnBackDelay)
        CATransaction.commit()
    }

    private func x(_ layer: CALayer) -> CGFloat { (layer.presentation() ?? layer).position.x }

    /// Each cap shows its own part of the row.
    private func setCaps(_ row: UIImage) {
        for cap in keyCaps { crop(row, to: cap.frame, into: cap) }
        crop(row, to: rest, into: knobCap)
    }

    private func crop(_ row: UIImage, to frame: CGRect, into cap: CALayer) {
        cap.contents = row.cgImage
        cap.contentsRect = CGRect(
            x: frame.minX / bounds.width, y: frame.minY / bounds.height,
            width: frame.width / bounds.width, height: frame.height / bounds.height
        )
    }

    private func fade(_ layer: CALayer, from: Float, to: Float, _ duration: TimeInterval, delay: TimeInterval = 0) {
        animate(layer, "opacity", from: CGFloat(from), to: CGFloat(to), duration, delay: delay)
    }

    private func animate(_ layer: CALayer, _ path: String, from: CGFloat, to: CGFloat, _ duration: TimeInterval, delay: TimeInterval = 0) {
        let animation = CABasicAnimation(keyPath: path)
        animation.fromValue = from
        animation.toValue = to
        animation.duration = duration
        animation.beginTime = layer.convertTime(CACurrentMediaTime(), from: nil) + max(0, delay)
        animation.fillMode = .backwards
        animation.timingFunction = CAMediaTimingFunction(name: .easeOut)
        layer.add(animation, forKey: path)
    }

    private func spring(_ layer: CALayer, _ path: String, from: CGFloat, to: CGFloat) {
        let spring = CASpringAnimation(perceptualDuration: Motion.home, bounce: 0)
        spring.keyPath = path
        spring.fromValue = from
        spring.toValue = to
        spring.duration = Motion.closed
        layer.add(spring, forKey: path)
    }

    /// A tall mark where the key's middle stands as each word goes, a short one between.
    private func addMarks(_ geometry: Geometry, tint: UIColor, tall: CGFloat, short: CGFloat, mask: CALayer?) {
        let holder = CALayer()
        holder.frame = bounds
        holder.mask = mask
        markLayers.append(holder)
        ruler.addSublayer(holder)
        let spacing = geometry.step / CGFloat(Self.marksPerWord)
        let edge = geometry.radius * 0.75
        let paths = (tall: UIBezierPath(), short: UIBezierPath())
        var index = 0
        while rest.midX - CGFloat(index) * spacing > edge {
            let x = rest.midX - CGFloat(index) * spacing
            let isWord = index.isMultiple(of: Self.marksPerWord)
            let height: CGFloat = isWord ? 13 : 5
            let mark = CGRect(x: x - 0.5, y: (bounds.height - height) / 2, width: 1, height: height)
            (isWord ? paths.tall : paths.short).append(UIBezierPath(roundedRect: mark, cornerRadius: 0.5))
            index += 1
        }
        for (path, alpha) in [(paths.tall, tall), (paths.short, short)] {
            let marks = CAShapeLayer()
            marks.frame = holder.bounds
            marks.path = path.cgPath
            marks.fillColor = tint.withAlphaComponent(alpha).cgColor
            marks.contentsScale = max(1, traitCollection.displayScale)
            holder.addSublayer(marks)
        }
    }
}

extension FullKeyboardPalette {
    /// The ruler behind the delete key: the key's blue, light over a light keyboard and deep over a dark one.
    var sliderPassedFill: UIColor {
        guard !isDark else { return actionFill.withAlphaComponent(0.34) }
        var (r, g, b, a): (CGFloat, CGFloat, CGFloat, CGFloat) = (0, 0, 0, 0)
        actionFill.getRed(&r, green: &g, blue: &b, alpha: &a)
        let ink: CGFloat = 0.22
        return UIColor(red: 1 - ink * (1 - r), green: 1 - ink * (1 - g), blue: 1 - ink * (1 - b), alpha: 1)
    }
}

extension KeyboardLayout {
    /// The delete key and the keys running on from it to the left in its row, which the slider
    /// covers: the whole row, or on a split keyboard its half. Nil on a number pad.
    var deleteSliderKeys: [KeyboardKey]? {
        guard !isNumberPad, let delete = key(.delete) else { return nil }
        var run = [delete]
        for key in keys.filter({ $0.row == delete.row && $0.kind != .hex && $0.frame.minX < delete.frame.minX })
            .sorted(by: { $0.frame.minX > $1.frame.minX }) {
            guard run[run.count - 1].frame.minX - key.frame.maxX < letterWidth else { break }
            run.append(key)
        }
        return run.count > 1 ? run : nil
    }
}

extension KeyboardKeyPlaneView {
    private var slidesInMotion: Bool { window != nil && !StripMotion.reduced }

    /// The slide moved: shows the slider, or moves its key.
    func updateDeleteSlider(for swipe: DeleteWordSwipe) {
        guard deleteSliderEnabled else { return }
        if deleteSlider == nil {
            guard let keys = engine.layout.deleteSliderKeys else { return }
            finishClosingDeleteSlider()
            let caps = keys.map { pixelAligned($0.frame) }
            let track = caps.dropFirst().reduce(caps[0]) { $0.union($1) }
            let slider = DeleteSliderView(
                geometry: .init(
                    track: track, knob: caps[0], keys: Array(caps.dropFirst()),
                    step: engine.layout.letterWidth, radius: engine.layout.metrics.cornerRadius
                ),
                palette: palette,
                row: rowImage(track, deleteLifted: false),
                knobImage: deleteSliderKnobImage(caps[0])
            )
            deleteSlider = slider
            deleteSliderKeys = keys.map(\.frame)
            addSubview(slider)
            setNeedsDisplay()
            if slidesInMotion { slider.open(travel: swipe.travel) }
        }
        deleteSlider?.move(to: swipe.travel)
        // Never a password's letters.
        onDeleteSlide?(engine.target.isSecureTextEntry == true ? [] : swipe.deletedWords)
    }

    func endDeleteSlider() {
        guard let slider = deleteSlider else { return }
        deleteSlider = nil
        closingDeleteSlider = slider
        onDeleteSlide?(nil)
        guard slidesInMotion else { return finishClosingDeleteSlider() }
        slider.close(row: rowImage(slider.frame, deleteLifted: true)) { [weak self, weak slider] in
            guard let self, let slider, self.closingDeleteSlider === slider else { return }
            self.finishClosingDeleteSlider()
        }
    }

    /// The plane draws the row again: once the key is home, or as the next touch lands.
    func finishClosingDeleteSlider() {
        guard let slider = closingDeleteSlider else { return }
        closingDeleteSlider = nil
        slider.removeFromSuperview()
        deleteSliderKeys = []
        setNeedsDisplay()
    }
}

#if DEBUG
extension FullKeyboardView {
    /// Fixtures: a finger on delete, `words` key widths left of it at each time, moving evenly between.
    func debugSlideDelete(_ stops: [(seconds: TimeInterval, words: CGFloat)], lifts: Bool = false) {
        guard let delete = engine.layout.key(.delete), let last = stops.last else { return }
        let step = engine.layout.letterWidth
        func sample(_ words: CGFloat) -> TypingLogTouchSample {
            TypingLogTouchSample(point: CGPoint(x: delete.frame.midX - words * step, y: delete.frame.midY), timestamp: CACurrentMediaTime())
        }
        let start = CACurrentMediaTime()
        Task { @MainActor [weak self] in
            try? await Task.sleep(for: .seconds(stops[0].seconds))
            self?.plane.began(id: 940, sample: sample(0))
            while let self {
                let now = CACurrentMediaTime() - start
                var words = last.words
                for (from, to) in zip(stops, stops.dropFirst()) where now < to.seconds {
                    words = from.words + (to.words - from.words) * (now - from.seconds) / (to.seconds - from.seconds)
                    break
                }
                self.plane.moved(id: 940, sample: sample(words))
                if now >= last.seconds { break }
                try? await Task.sleep(for: .milliseconds(16))
            }
            if lifts { self?.plane.ended(id: 940, sample: sample(last.words)) }
        }
    }
}
#endif
