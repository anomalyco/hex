import SwiftUI

/// The meeting at a glance: who held the floor when, and for how much of it.
struct MeetingSpeakerOverview: View {
    let meeting: Meeting
    let shares: [MeetingTalk.Share]
    /// Where listening is, as a part of the recording; nil until something is played.
    let position: Double?
    /// Goes to a part of the recording. Nil without one to go to.
    let seek: ((Double) -> Void)?
    let rename: (MeetingSpeaker) -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            MeetingTimelineStrip(meeting: meeting, position: position, seek: seek)
            // Runs under the page's margins, so a pill is never cut where there is still screen.
            ScrollView(.horizontal) {
                HStack(spacing: 8) {
                    ForEach(shares) { share in
                        Button { rename(share.speaker) } label: { MeetingSpeakerPill(share: share) }
                            .buttonStyle(MeetingPressStyle())
                            .accessibilityHint("Renames this speaker")
                    }
                }
                .padding(.horizontal, MeetingMetric.margin)
            }
            .scrollIndicators(.hidden)
            .scrollClipDisabled()
            .padding(.horizontal, -MeetingMetric.margin)
        }
    }
}

/// Each voice's stretches along the recording, as thin as a pencil line.
struct MeetingTimelineStrip: View {
    let meeting: Meeting
    let position: Double?
    let seek: ((Double) -> Void)?

    private static let height: CGFloat = 5

    var body: some View {
        let stretches = MeetingTalk.stretches(meeting.lines, durationMS: meeting.manifest.durationMS ?? 0)
        let colors = Dictionary(meeting.manifest.speakers.map { ($0.id, MeetingPalette.color($0)) }) { first, _ in first }
        let marks = MeetingMarks.times(in: meeting.notes).map { $0 / max(1, meeting.manifest.duration) }
        GeometryReader { geo in
            Canvas { canvas, size in
                let top = (size.height - Self.height) / 2
                let track = Path(roundedRect: CGRect(x: 0, y: top, width: size.width, height: Self.height), cornerRadius: Self.height / 2)
                canvas.fill(track, with: .color(.white.opacity(0.055)))
                for stretch in stretches {
                    // A point of dark between neighbours, and never thinner than the eye can find.
                    let x = stretch.start * size.width
                    let width = max(1.75, (stretch.end - stretch.start) * size.width - 1)
                    let bar = CGRect(x: min(x, size.width - width), y: top, width: width, height: Self.height)
                    let heard = position.map { stretch.end <= $0 } ?? true
                    canvas.fill(
                        Path(roundedRect: bar, cornerRadius: min(width / 2, 1.75)),
                        with: .color((colors[stretch.speaker] ?? .gray).opacity(heard ? 0.95 : 0.45))
                    )
                }
                for mark in marks where (0 ... 1).contains(mark) {
                    let x = min(size.width - 1.5, max(1.5, mark * size.width))
                    canvas.fill(Path(ellipseIn: CGRect(x: x - 1.5, y: top - 7, width: 3, height: 3)), with: .color(MeetingInk.hold))
                }
                if let position {
                    let x = min(size.width - 1, max(1, position * size.width))
                    canvas.fill(
                        Path(roundedRect: CGRect(x: x - 1, y: top - 4, width: 2, height: Self.height + 8), cornerRadius: 1),
                        with: .color(.white)
                    )
                }
            }
            .contentShape(Rectangle())
            .gesture(
                DragGesture(minimumDistance: 0).onChanged { drag in seek?(min(1, max(0, drag.location.x / geo.size.width))) },
                isEnabled: seek != nil
            )
        }
        .frame(height: 21)
        .accessibilityHidden(true)
    }
}

/// `● Maya 38%`. One nobody has named yet has a dashed edge: there is something to fill in.
private struct MeetingSpeakerPill: View {
    let share: MeetingTalk.Share

    var body: some View {
        let isNamed = share.speaker.from != .voice
        HStack(spacing: 7) {
            Circle()
                .fill(MeetingPalette.color(share.speaker))
                .frame(width: 7, height: 7)
            Text(share.speaker.name)
                .font(.subheadline.weight(.medium))
                .foregroundStyle(isNamed ? MeetingInk.primary : MeetingInk.secondary)
                .lineLimit(1)
            Text(Double(share.percent) / 100, format: .percent.precision(.fractionLength(0)))
                .font(.footnote)
                .monospacedDigit()
                .foregroundStyle(MeetingInk.tertiary)
        }
        .padding(.leading, 11)
        .padding(.trailing, 13)
        .frame(minHeight: 32)
        .background {
            if isNamed {
                Capsule()
                    .fill(Color.white.opacity(0.07))
                    .overlay { Capsule().strokeBorder(.meetingEdge(), lineWidth: MeetingMetric.hairline) }
            } else {
                Capsule()
                    .strokeBorder(Color.white.opacity(0.24), style: StrokeStyle(lineWidth: 0.75, dash: [3, 2.5]))
            }
        }
        .contentShape(Capsule().inset(by: -6))
    }
}