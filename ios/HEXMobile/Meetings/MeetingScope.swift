import Foundation

/// The meeting's loudness as it was recorded, a cell for every 50 ms: written on the audio
/// thread, read by the waveform. Its time is the recording's own, so pauses leave no gap.
nonisolated final class MeetingScope: @unchecked Sendable {
    static let cellSamples = MeetingWAV.sampleRate / 20
    static let cellSeconds = Double(cellSamples) / Double(MeetingWAV.sampleRate)

    /// How much was heard, and when the last of it came in.
    struct Reading: Sendable {
        var seconds: Double
        var heardAt: Double
    }

    private let lock = NSLock()
    /// Loudness, 0...255, against the room and the loudest voice lately.
    private var cells: [UInt8] = []
    private var pending: [Int16] = []
    private var samples = 0
    private var heardAt = 0.0
    private var level = DotScopeAutoLevel()

    func reset() {
        lock.withLock {
            cells = []
            pending = []
            samples = 0
            heardAt = 0
            level = DotScopeAutoLevel()
        }
    }

    func add(_ new: UnsafeBufferPointer<Int16>, at time: Double = Date.timeIntervalSinceReferenceDate) {
        lock.withLock {
            samples += new.count
            heardAt = time
            pending.append(contentsOf: new)
            var start = 0
            while pending.count - start >= Self.cellSamples {
                let rms = MeetingWAV.rms(pending[start ..< start + Self.cellSamples])
                let loudness = rms > 0 ? max(-120, 20 * log10(rms)) : -120
                let height = level.step(loudness: loudness, dt: Float(Self.cellSeconds), release: 5, noiseFloor: -58)
                // Speech stays within the top half of what an ear hears; the curve gives its syllables
                // room to rise and fall.
                cells.append(UInt8((pow(height, 1.9) * 255).rounded()))
                start += Self.cellSamples
            }
            pending.removeFirst(start)
        }
    }

    var reading: Reading {
        lock.withLock { Reading(seconds: Double(samples) / Double(MeetingWAV.sampleRate), heardAt: heardAt) }
    }

    /// `count` levels ending at `time`, `step` seconds apart, the oldest first. Each is a soft
    /// average around its moment, so a level swells and falls as time passes under it.
    func levels(endingAt time: Double, step: Double, count: Int) -> [Float] {
        lock.withLock {
            (0 ..< count).map { index in
                let moment = (time - Double(count - 1 - index) * step) / Self.cellSeconds - 0.5
                guard moment > -2 else { return 0 }
                let nearest = Int(moment.rounded(.down))
                var (sum, weight): (Float, Float) = (0, 0)
                for cell in nearest - 1 ... nearest + 2 {
                    let distance = Float(moment - Double(cell))
                    let share = exp(-distance * distance / 1.1)
                    weight += share
                    if cells.indices.contains(cell) { sum += Float(cells[cell]) / 255 * share }
                }
                return sum / weight
            }
        }
    }

    /// A whole recording in `count` levels, each from its louder moments.
    static func overview(_ envelope: [Float], count: Int) -> [Float] {
        guard !envelope.isEmpty, count > 0 else { return [Float](repeating: 0, count: max(0, count)) }
        let peaks = (0 ..< count).map { index -> Float in
            let start = index * envelope.count / count
            let end = max(start + 1, (index + 1) * envelope.count / count)
            let slice = envelope[start ..< min(end, envelope.count)].sorted(by: >)
            let loud = slice.prefix(max(1, slice.count / 4))
            return loud.reduce(0, +) / Float(max(1, loud.count))
        }
        // Quarter the loudness is still half the height, as an ear has it. One slammed door doesn't
        // flatten everybody else.
        let sorted = peaks.sorted()
        let top = max(sorted[sorted.count - 1 - sorted.count / 50], 0.002)
        return peaks.map { min(1, max(0, sqrt($0 / top))) }
    }

    #if DEBUG
    /// Simulator scenes: `seconds` of a meeting already heard.
    func show(fixture loudness: (Double) -> Float, seconds: Double) {
        lock.withLock {
            samples = Int(seconds * Double(MeetingWAV.sampleRate))
            heardAt = 0
            cells = (0 ..< Int(seconds / Self.cellSeconds)).map { UInt8(min(1, max(0, loudness(Double($0) * Self.cellSeconds))) * 255) }
        }
    }
    #endif
}

/// The time the waveform shows. The microphone delivers in bursts; this moves evenly between
/// them, and comes to rest when the recording does.
@MainActor
final class MeetingScopeClock {
    /// Shown this far behind the microphone, so its next burst is always there in time.
    private static let lag = 0.18

    private(set) var time = 0.0
    /// 1 at rest: paused, the colour gone from it.
    private(set) var calm = 0.0
    private var last: Double?

    func advance(to now: Double, reading: MeetingScope.Reading, isRunning: Bool) {
        let elapsed = min(0.1, max(0, now - (last ?? now)))
        let isFirst = last == nil
        last = now
        let target = isRunning && reading.heardAt > 0
            ? min(reading.seconds, reading.seconds - Self.lag + (now - reading.heardAt))
            : reading.seconds
        calm += ((isRunning ? 0 : 1) - calm) * (isFirst ? 1 : 1 - exp(-elapsed * 7))
        guard !isFirst, abs(target - time) < 0.8 else {
            time = max(0, target)
            return
        }
        if isRunning, reading.heardAt > 0 { time += elapsed }
        time = max(0, time + (target - time) * (1 - exp(-elapsed * (isRunning ? 5 : 9))))
    }
}