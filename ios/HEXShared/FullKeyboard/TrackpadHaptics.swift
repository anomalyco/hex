import UIKit

/// A discrete haptic event emitted by the space bar's trackpad.
nonisolated struct TrackpadHapticEvent: Equatable, Sendable {
    enum Kind: Equatable, Sendable {
        /// Crisp Haptic Touch pop when the 0.35 s space bar hold activates the trackpad.
        case latch
        /// Selection detent when crossing a word start (`!isWord -> isWord`).
        case wordBoundary
        /// Selection detent when crossing an explicit line break (`\n`).
        case lineBoundary
        /// Single impact stop when pushing against the confirmed start or end of the text.
        case wallStop
    }

    static let latchIntensity: CGFloat = 0.55
    static let wallStopIntensity: CGFloat = 0.85

    var kind: Kind
    var timestamp: TimeInterval
}

/// Shadow-buffer boundary and wall-stop state machine inside `TrackpadCursor.State`.
///
/// Reads only the gesture's laid-out shadow buffer rather than diffing live proxy strings per
/// frame, so lagging hosts and `catchUp` rebases never emit phantom ticks.
nonisolated struct TrackpadBoundaryDetector: Equatable, Sendable {
    /// Minimum time between movement detents (~18.2 Hz ceiling), so fast flicks coalesce cleanly.
    static let minTickInterval: TimeInterval = 0.055
    /// Spatial deadband around each glyph midpoint, preventing 120 Hz micro-jitter oscillation.
    static let hysteresisPoints: CGFloat = 1.75

    enum Wall: UInt8, Equatable, Sendable {
        case none
        case start
        case end
    }

    var isEnabled = false
    var epoch: UInt64 = 0
    var hasAfterContext = false
    var committedCursor = 0
    var lastRow = 0
    var lastBoundary: Int?
    var lastDirection = 0
    var armedForReverse = false
    var lastTickAt: TimeInterval = -.infinity
    var lastWallAt: TimeInterval = -.infinity
    var wall: Wall = .none
    var pendingEvents: [TrackpadHapticEvent] = []

    static func isWordCharacter(_ character: Character) -> Bool {
        character.isLetter || character.isNumber || character == "'" || character == "\u{2019}"
    }

    /// Classifies half-open character boundary `index` in `1...text.count`:
    /// - `.lineBoundary` when `text[index - 1]` is a newline.
    /// - `.wordBoundary` when `index < text.count` and `!isWord(text[index - 1]) && isWord(text[index])`.
    static func boundaryKind(in text: [Character], at index: Int) -> TrackpadHapticEvent.Kind? {
        guard index > 0, index <= text.count else { return nil }
        let left = text[index - 1]
        if left.isNewline { return .lineBoundary }
        guard index < text.count else { return nil }
        let right = text[index]
        if !isWordCharacter(left), isWordCharacter(right) { return .wordBoundary }
        return nil
    }

    mutating func seed(cursor: Int, row: Int, hasAfterContext: Bool, isEnabled: Bool) {
        self.isEnabled = isEnabled
        self.hasAfterContext = hasAfterContext
        committedCursor = cursor
        lastRow = row
        lastBoundary = nil
        lastDirection = 0
        armedForReverse = false
        wall = .none
        pendingEvents.removeAll()
    }

    /// Silent rebase when `catchUp` prepends (`shift > 0`) or appends host context.
    mutating func rebase(shift: Int, cursor: Int, row: Int, textCount: Int, hasAfterContext: Bool) {
        epoch &+= 1
        self.hasAfterContext = hasAfterContext
        committedCursor = cursor
        lastRow = row
        if let previous = lastBoundary {
            let shifted = previous + shift
            lastBoundary = (1...max(1, textCount)).contains(shifted) ? shifted : nil
        }
    }

    /// Keeps the detector aligned with non-user cursor settles without emitting ticks.
    mutating func syncAfterSettle(cursor: Int, row: Int) {
        committedCursor = cursor
        lastRow = row
    }

    mutating func drainEvents() -> [TrackpadHapticEvent] {
        guard !pendingEvents.isEmpty else { return [] }
        let drained = pendingEvents
        pendingEvents.removeAll(keepingCapacity: true)
        return drained
    }

    mutating func recordMove(
        delta: CGVector,
        time: TimeInterval,
        appliedOffset: Int,
        layout: TrackpadCursor.Layout,
        cursor: Int,
        point: CGPoint,
        knowsStart: Bool,
        knowsEnd: Bool,
        endsLine: Bool,
        crossing: TimeInterval?,
        waiting: Bool
    ) {
        guard isEnabled else { return }
        if appliedOffset != 0 {
            wall = .none
        }
        guard crossing == nil, !waiting else { return }

        if delta != .zero, appliedOffset == 0, !layout.text.isEmpty {
            let currentRow = layout.row(of: cursor)
            let atStart = knowsStart && cursor == 0
                && ((delta.dx < 0 && point.x <= 0) || (delta.dy < 0 && currentRow == 0))
            if atStart {
                committedCursor = 0
                lastRow = 0
                if wall != .start {
                    wall = .start
                    lastBoundary = nil
                    if time - lastWallAt >= Self.minTickInterval {
                        lastWallAt = time
                        pendingEvents.append(TrackpadHapticEvent(kind: .wallStop, timestamp: time))
                    }
                }
                return
            }

            let lastRowIndex = layout.rows.count - 1
            let rightEdge = min(layout.rows[lastRowIndex].width, layout.wrapWidth)
            let horizontalEnd = (knowsEnd || (hasAfterContext && endsLine))
                && delta.dx > 0 && point.x >= rightEdge
            let verticalEnd = knowsEnd && delta.dy > 0 && currentRow == lastRowIndex
            if cursor == layout.text.count, horizontalEnd || verticalEnd {
                committedCursor = cursor
                lastRow = currentRow
                if wall != .end {
                    wall = .end
                    lastBoundary = nil
                    if time - lastWallAt >= Self.minTickInterval {
                        lastWallAt = time
                        pendingEvents.append(TrackpadHapticEvent(kind: .wallStop, timestamp: time))
                    }
                }
                return
            }
        }

        let newRow = layout.row(of: cursor)
        let confirmed = confirmedCursor(
            layout: layout,
            cursor: cursor,
            newRow: newRow,
            point: point
        )
        guard confirmed != committedCursor else { return }

        let direction = confirmed > committedCursor ? 1 : -1
        let indices: StrideThrough<Int> = direction > 0
            ? stride(from: committedCursor + 1, through: confirmed, by: 1)
            : stride(from: committedCursor, through: confirmed + 1, by: -1)

        var chosenBoundary: Int?
        var chosenKind: TrackpadHapticEvent.Kind?
        for boundary in indices {
            guard let kind = Self.boundaryKind(in: layout.text, at: boundary) else { continue }
            if lastBoundary == boundary {
                if direction == lastDirection || !armedForReverse { continue }
            }
            chosenBoundary = boundary
            if chosenKind == .lineBoundary || kind == .lineBoundary {
                chosenKind = .lineBoundary
            } else {
                chosenKind = kind
            }
        }

        committedCursor = confirmed
        lastRow = layout.row(of: confirmed)

        if let boundary = chosenBoundary, let kind = chosenKind {
            lastBoundary = boundary
            lastDirection = direction
            armedForReverse = isArmedForReverse(
                boundary: boundary,
                direction: direction,
                confirmed: confirmed,
                pointX: point.x,
                textCount: layout.text.count
            )
            if time - lastTickAt >= Self.minTickInterval {
                lastTickAt = time
                pendingEvents.append(TrackpadHapticEvent(kind: kind, timestamp: time))
            }
        } else if let boundary = lastBoundary, !armedForReverse {
            armedForReverse = isArmedForReverse(
                boundary: boundary,
                direction: lastDirection,
                confirmed: confirmed,
                pointX: point.x,
                textCount: layout.text.count
            )
        }
    }

    private func confirmedCursor(
        layout: TrackpadCursor.Layout,
        cursor: Int,
        newRow: Int,
        point: CGPoint
    ) -> Int {
        guard cursor != committedCursor else { return committedCursor }
        if newRow != lastRow {
            // Reversing across the exact newline seam just ticked still clears a 1.75 pt deadband.
            if let last = lastBoundary, !armedForReverse {
                let seamY = CGFloat(max(newRow, lastRow)) * layout.lineHeight
                if abs(point.y - seamY) < Self.hysteresisPoints,
                   Self.boundaryKind(in: layout.text, at: last) == .lineBoundary {
                    return committedCursor
                }
            }
            return cursor
        }
        let row = layout.rows[newRow]
        var confirmed = committedCursor
        if cursor > committedCursor {
            while confirmed < cursor {
                let next = confirmed + 1
                let local = next - row.start
                guard local > 0, local < row.x.count else { break }
                let mid = 0.5 * (row.x[local - 1] + row.x[local])
                guard point.x - mid >= Self.hysteresisPoints else { break }
                confirmed = next
            }
        } else {
            while confirmed > cursor {
                let prev = confirmed - 1
                let local = confirmed - row.start
                guard local > 0, local < row.x.count else { break }
                let mid = 0.5 * (row.x[local - 1] + row.x[local])
                guard mid - point.x >= Self.hysteresisPoints else { break }
                confirmed = prev
            }
        }
        return confirmed
    }

    private func isArmedForReverse(
        boundary: Int,
        direction: Int,
        confirmed: Int,
        pointX: CGFloat,
        textCount: Int
    ) -> Bool {
        if direction > 0 {
            return confirmed >= min(textCount, boundary + 1)
        }
        return confirmed <= max(0, boundary - 2) || (boundary == 1 && pointX <= 0)
    }
}

/// Hardware or test sink driving trackpad impact and selection generators.
@MainActor
protocol TrackpadHapticDriver: AnyObject {
    var hasAllocatedImpactGenerator: Bool { get }
    func impact(intensity: CGFloat)
    func prepareImpact()
    func selectionChanged()
    func prepareSelection()
    func tearDownImpact()
}

/// Production UIKit driver: allocates the `.rigid` impact generator lazily on trackpad latch or
/// wall stop and releases it on teardown so idle memory and Taptic power stay zero.
@MainActor
final class UIKitTrackpadHapticDriver: TrackpadHapticDriver {
    private var impactGenerator: UIImpactFeedbackGenerator?
    private let selectionGenerator: UISelectionFeedbackGenerator

    init(selectionGenerator: UISelectionFeedbackGenerator) {
        self.selectionGenerator = selectionGenerator
    }

    var hasAllocatedImpactGenerator: Bool {
        impactGenerator != nil
    }

    func impact(intensity: CGFloat) {
        let generator: UIImpactFeedbackGenerator
        if let existing = impactGenerator {
            generator = existing
        } else {
            let created = UIImpactFeedbackGenerator(style: .rigid)
            impactGenerator = created
            generator = created
        }
        generator.impactOccurred(intensity: intensity)
    }

    func prepareImpact() {
        impactGenerator?.prepare()
    }

    func selectionChanged() {
        selectionGenerator.selectionChanged()
    }

    func prepareSelection() {
        selectionGenerator.prepare()
    }

    func tearDownImpact() {
        impactGenerator = nil
    }
}

/// Coordinates trackpad haptic triggers, Full Access + Haptics gating, Labs boundary gating,
/// capped keep-warm `prepare()` calls (at most 3 unfired warmups at 1.0 s intervals), and
/// generator teardown when the trackpad ends.
@MainActor
final class TrackpadHapticFeedback {
    static let maxWarmupsWithoutTrigger = 3
    static let minWarmupInterval: TimeInterval = 1.0

    static func allows(hasFullAccess: Bool, hapticsEnabled: Bool) -> Bool {
        hasFullAccess && hapticsEnabled
    }

    var allowsHaptics: () -> Bool = { false }
    var boundaryHapticsEnabled: () -> Bool = { false }
    var driver: TrackpadHapticDriver

    private(set) var warmupsSinceTrigger = 0
    private var lastWarmupAt: TimeInterval = -.infinity

    var hasAllocatedLatchGenerator: Bool {
        driver.hasAllocatedImpactGenerator
    }

    init(driver: TrackpadHapticDriver) {
        self.driver = driver
    }

    func handle(_ event: TrackpadHapticEvent) {
        guard allowsHaptics() else { return }
        switch event.kind {
        case .latch:
            driver.impact(intensity: TrackpadHapticEvent.latchIntensity)
            driver.prepareImpact()
            if boundaryHapticsEnabled() {
                driver.prepareSelection()
            }
        case .wordBoundary, .lineBoundary:
            guard boundaryHapticsEnabled() else { return }
            driver.selectionChanged()
            driver.prepareSelection()
        case .wallStop:
            guard boundaryHapticsEnabled() else { return }
            driver.impact(intensity: TrackpadHapticEvent.wallStopIntensity)
            driver.prepareImpact()
        }
        warmupsSinceTrigger = 0
        lastWarmupAt = event.timestamp
    }

    func keepWarmDuringMovement(at timestamp: TimeInterval) {
        guard allowsHaptics(), boundaryHapticsEnabled() else { return }
        guard warmupsSinceTrigger < Self.maxWarmupsWithoutTrigger,
              timestamp - lastWarmupAt >= Self.minWarmupInterval else { return }
        warmupsSinceTrigger += 1
        lastWarmupAt = timestamp
        driver.prepareSelection()
        driver.prepareImpact()
    }

    func tearDown() {
        driver.tearDownImpact()
        warmupsSinceTrigger = 0
        lastWarmupAt = -.infinity
    }
}
