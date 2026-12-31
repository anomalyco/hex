import SwiftUI

/// The levels a wave draws, and where in it something is happening.
private struct MeetingWaveShape {
    var pitch: CGFloat = 5
    /// Rows above the middle one.
    var reach: CGFloat
    /// The column that is now, in points.
    var now: CGFloat
    var live: Double = 0
    var calm: Double = 0
    /// How much of the recording has been read, in points; nil when nothing reads it.
    var progress: CGFloat?
    var fade: (left: CGFloat, right: CGFloat)
    var grid: Double = 0.085
    /// Right of now is still to come.
    var aheadIsEmpty = false

    /// Columns up to and with now, and how many follow it.
    static func columns(width: CGFloat, now: CGFloat, pitch: CGFloat) -> (behind: Int, ahead: Int) {
        (Int(now / pitch) + 1, max(0, Int((width - now) / pitch)))
    }

    func shader(size: CGSize, scale: CGFloat, levels: [Float]) -> Shader {
        ShaderLibrary.default.meetingWave(
            .float2(size),
            .float4(pitch, reach, now, 1 / scale),
            .float4(live, calm, progress ?? -1, 0),
            .float4(fade.left, fade.right, grid, aheadIsEmpty ? 1 : 0),
            .color(Color(.displayP3, red: 0.985, green: 0.965, blue: 0.922)),
            .color(MeetingInk.live),
            .color(Color(.displayP3, red: 0.690, green: 0.735, blue: 0.800)),
            .floatArray(levels.isEmpty ? [0] : levels)
        )
    }
}

// MARK: - Recording

/// The recording as an instrument: sound runs left from the needle over its own timecode, and
/// moments marked in the notes stay pinned to it.
struct MeetingInstrument: View {
    let recorder: MeetingRecorder
    var marks: [TimeInterval] = []
    var height: CGFloat = 200
    @State private var clock = MeetingScopeClock()
    /// At rest there is nothing left to draw.
    @State private var isAtRest = false
    @Environment(\.displayScale) private var scale
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    private static let pitch: CGFloat = 5
    private static let secondsPerColumn = 0.125
    private static let ruler: CGFloat = 30
    private static var pointsPerSecond: CGFloat { pitch / secondsPerColumn }

    private var isRunning: Bool { recorder.state == .recording }

    var body: some View {
        TimelineView(.animation(minimumInterval: reduceMotion ? 0.5 : nil, paused: isAtRest)) { context in
            GeometryReader { geo in
                // Whole pixels, so every dot is as round as the next.
                let now = (geo.size.width / 2 * scale).rounded() / scale
                let time = advance(to: context.date)
                let (behind, ahead) = MeetingWaveShape.columns(width: geo.size.width, now: now, pitch: Self.pitch)
                let levels = recorder.scope.levels(endingAt: time, step: Self.secondsPerColumn, count: behind)
                let wave = MeetingWaveShape(
                    pitch: Self.pitch,
                    reach: ((height / Self.pitch - 4) / 2).rounded(.down),
                    now: now,
                    live: Double(levels.suffix(3).reduce(0, +) / 3),
                    calm: clock.calm,
                    fade: (geo.size.width * 0.34, geo.size.width * 0.30),
                    aheadIsEmpty: true
                )
                VStack(spacing: 0) {
                    Rectangle()
                        .fill(wave.shader(
                            size: CGSize(width: geo.size.width, height: height), scale: scale,
                            levels: levels + [Float](repeating: 0, count: ahead)
                        ))
                        .frame(height: height)
                    Spacer(minLength: 0)
                }
                Canvas { canvas, size in
                    draw(&canvas, size: size, now: now, time: time)
                }
            }
        }
        .frame(height: height + Self.ruler)
        .task(id: isRunning) {
            isAtRest = false
            guard !isRunning else { return }
            try? await Task.sleep(for: .seconds(1.6))
            if !Task.isCancelled { isAtRest = true }
        }
        .allowsHitTesting(false)
        .accessibilityHidden(true)
    }

    private func advance(to date: Date) -> Double {
        clock.advance(to: date.timeIntervalSinceReferenceDate, reading: recorder.scope.reading, isRunning: isRunning)
        return clock.time
    }

    private func draw(_ canvas: inout GraphicsContext, size: CGSize, now: CGFloat, time: Double) {
        let calm = clock.calm
        let top = height + 6
        let perSecond = Self.pointsPerSecond
        func strength(at x: CGFloat) -> Double {
            let off = abs(x - now) / (size.width / 2)
            return max(0, cos(min(1, Double(off)) * .pi / 2))
        }

        // A tick every fifth of a second, a longer one on the second, a time on every other.
        let first = Int((time - Double(now / perSecond)) * 5) - 1
        let last = Int((time + Double((size.width - now) / perSecond)) * 5) + 1
        for tick in max(0, first) ... max(0, last) {
            let x = now + CGFloat(Double(tick) / 5 - time) * perSecond
            let shown = strength(at: x) * (x > now ? 0.55 : 1)
            guard shown > 0.02 else { continue }
            let onSecond = tick % 5 == 0
            let line = CGRect(x: x - 0.25, y: top, width: 0.5, height: onSecond ? 7 : 3.5)
            canvas.fill(Path(line), with: .color(.white.opacity((onSecond ? 0.42 : 0.24) * shown)))
            if tick % 10 == 0 {
                canvas.draw(
                    Text(verbatim: HexTheme.formatLongClock(Double(tick / 5)))
                        .font(.system(size: 10, weight: .medium))
                        .monospacedDigit()
                        .foregroundStyle(Color.white.opacity(0.40 * shown)),
                    at: CGPoint(x: x, y: top + 16)
                )
            }
        }

        for mark in marks {
            let x = now + CGFloat(mark - time) * perSecond
            guard x > -4, x < size.width + 4 else { continue }
            let shown = min(1, strength(at: x) * 1.6)
            var pin = Path()
            pin.addRoundedRect(in: CGRect(x: x - 3, y: 2, width: 6, height: 6), cornerSize: CGSize(width: 3, height: 3))
            pin.addRect(CGRect(x: x - 0.5, y: 8, width: 1, height: height - 4))
            canvas.fill(pin, with: .color(MeetingInk.hold.opacity(0.85 * shown)))
        }

        // The needle: now.
        let needle = calm > 0.5 ? MeetingInk.hold : MeetingInk.live
        canvas.fill(
            Path(CGRect(x: now - 0.5, y: 6, width: 1, height: height + 7)),
            with: .linearGradient(
                Gradient(colors: [needle, needle.opacity(0.55), needle]),
                startPoint: CGPoint(x: now, y: 6), endPoint: CGPoint(x: now, y: height + 13)
            )
        )
        canvas.fill(Path(ellipseIn: CGRect(x: now - 2.5, y: 3, width: 5, height: 5)), with: .color(needle))
        canvas.fill(Path(ellipseIn: CGRect(x: now - 1.5, y: height + 11.5, width: 3, height: 3)), with: .color(needle))
    }
}

/// The last two seconds, at the size of a word.
struct MeetingMiniWave: View {
    let recorder: MeetingRecorder
    var columns = 17
    @State private var clock = MeetingScopeClock()
    @Environment(\.displayScale) private var scale
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    private static let pitch: CGFloat = 3

    var body: some View {
        let width = CGFloat(columns) * Self.pitch
        TimelineView(.animation(minimumInterval: reduceMotion ? 0.5 : 1 / 60, paused: recorder.state != .recording)) { context in
            let time = advance(to: context.date)
            let levels = recorder.scope.levels(endingAt: time, step: 0.11, count: columns)
            let wave = MeetingWaveShape(
                pitch: Self.pitch, reach: 4, now: width - Self.pitch / 2, calm: clock.calm,
                fade: (width * 0.5, 1), grid: 0.07
            )
            Rectangle()
                .fill(wave.shader(size: CGSize(width: width, height: 33), scale: scale, levels: levels))
        }
        .frame(width: width, height: 33)
        .accessibilityHidden(true)
    }

    private func advance(to date: Date) -> Double {
        clock.advance(
            to: date.timeIntervalSinceReferenceDate, reading: recorder.scope.reading, isRunning: recorder.state == .recording
        )
        return clock.time
    }
}

// MARK: - A whole recording

/// The recording from end to end, lit as far as it has been read.
struct MeetingReadingWave: View {
    /// The recording's levels, empty while they are being read from it.
    let levels: [Float]
    let fraction: Double
    var height: CGFloat = 112
    @State private var began = Date()
    @State private var shown = 0.0
    @Environment(\.displayScale) private var scale
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    nonisolated static let columns = 96
    private static let pitch: CGFloat = 5

    var body: some View {
        TimelineView(.animation(minimumInterval: reduceMotion ? 0.5 : 1 / 60)) { context in
            GeometryReader { geo in
                let now = (geo.size.width / 2 * scale).rounded() / scale
                let (behind, ahead) = MeetingWaveShape.columns(width: geo.size.width, now: now, pitch: Self.pitch)
                let count = behind + ahead
                let age = context.date.timeIntervalSince(began)
                let wave = MeetingWaveShape(
                    pitch: Self.pitch,
                    reach: ((height / Self.pitch - 3) / 2).rounded(.down),
                    now: now,
                    progress: geo.size.width * fraction,
                    fade: (geo.size.width * 0.16, geo.size.width * 0.16)
                )
                Rectangle()
                    .fill(wave.shader(
                        size: geo.size, scale: scale,
                        levels: (0 ..< count).map { level($0, of: count, age: age) }
                    ))
            }
        }
        .frame(height: height)
        .onChange(of: levels.isEmpty, initial: true) { _, _ in began = Date() }
        .allowsHitTesting(false)
        .accessibilityHidden(true)
    }

    /// Rises from the line, left to right, and sways a little where it is being read.
    private func level(_ column: Int, of count: Int, age: Double) -> Float {
        guard !levels.isEmpty else { return 0 }
        let place = Double(column) / Double(max(1, count - 1))
        let at = place * Double(levels.count - 1)
        let low = Int(at)
        let value = levels[low] + (levels[min(low + 1, levels.count - 1)] - levels[low]) * Float(at - Double(low))
        guard !reduceMotion else { return value * 0.9 }
        let grown = min(1, max(0, (age - place * 0.35) / 0.5))
        let near = exp(-pow((place - fraction) / 0.05, 2))
        let sway = 1 + 0.22 * near * sin(age * 7 + Double(column) * 0.9)
        return min(1, value * 0.9 * Float(grown * grown * (3 - 2 * grown) * sway))
    }
}

/// Nothing recorded yet: a slow breath, the width of the screen.
struct MeetingBreathingWave: View {
    var height: CGFloat = 132
    @Environment(\.displayScale) private var scale
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        TimelineView(.animation(minimumInterval: 1 / 60, paused: reduceMotion)) { context in
            GeometryReader { geo in
                let pitch: CGFloat = 5
                let now = (geo.size.width / 2 * scale).rounded() / scale
                let (behind, ahead) = MeetingWaveShape.columns(width: geo.size.width, now: now, pitch: pitch)
                let time = reduceMotion ? 1.5 : context.date.timeIntervalSinceReferenceDate.truncatingRemainder(dividingBy: 10_000)
                let wave = MeetingWaveShape(
                    pitch: pitch,
                    reach: ((height / pitch - 3) / 2).rounded(.down),
                    now: now,
                    fade: (geo.size.width * 0.36, geo.size.width * 0.36)
                )
                Rectangle()
                    .fill(wave.shader(
                        size: geo.size, scale: scale,
                        levels: (0 ..< behind + ahead).map { Self.level(Double($0 - behind), time) }
                    ))
            }
        }
        .frame(height: height)
        .allowsHitTesting(false)
        .accessibilityHidden(true)
    }

    /// Fullest in the middle, with ripples running out to both sides.
    private static func level(_ column: Double, _ time: Double) -> Float {
        let breath = 0.80 + 0.20 * sin(time * 0.9)
        let body = exp(-pow(column / 25, 2))
        let ripple = 0.5 + 0.5 * cos(abs(column) * 0.46 - time * 1.1)
        let grain = 0.5 + 0.5 * sin(column * 0.93 + time * 0.7)
        return Float(breath * body * (0.22 + 0.62 * ripple + 0.14 * grain))
    }
}