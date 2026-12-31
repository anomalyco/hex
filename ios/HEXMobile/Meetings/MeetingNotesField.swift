import SwiftUI

/// The scratchpad, saved as it is typed. At rest its marked times are chips to press; under the
/// cursor they are the plain text they are kept as.
struct MeetingNotesField: View {
    let controller: MeetingsController
    let id: String
    var typing: FocusState<Bool>.Binding
    var minLines = 3
    /// Listens from a marked time. Nil while there is nothing to listen to.
    var play: ((TimeInterval) -> Void)?

    private var notes: String { controller.meeting(id)?.notes ?? "" }

    var body: some View {
        let lines = typing.wrappedValue ? [] : MeetingMarks.lines(in: notes)
        let isAtRest = lines.contains { $0.seconds != nil }
        ZStack(alignment: .topLeading) {
            TextField(
                "Agenda, decisions, follow-ups…",
                text: Binding(get: { notes }, set: { controller.setNotes($0, id) }),
                axis: .vertical
            )
            .lineSpacing(5)
            .monospacedDigit()
            .lineLimit(minLines...)
            .tint(HexTheme.warmPearl)
            .focused(typing)
            .opacity(isAtRest ? 0 : 1)
            .accessibilityHidden(isAtRest)
            .accessibilityLabel("Notes")
            if isAtRest {
                VStack(alignment: .leading, spacing: 7) {
                    ForEach(lines) { line in
                        HStack(alignment: .firstTextBaseline, spacing: 9) {
                            if let seconds = line.seconds { MeetingTimeChip(seconds: seconds, play: play) }
                            Text(line.text.isEmpty ? " " : line.text)
                                .lineSpacing(5)
                        }
                    }
                }
                .frame(maxWidth: .infinity, alignment: .topLeading)
                .contentShape(Rectangle())
                .onTapGesture { typing.wrappedValue = true }
                .accessibilityAction(named: "Edit") { typing.wrappedValue = true }
            }
        }
        .font(.callout)
        .foregroundStyle(MeetingInk.page)
    }
}

/// A moment marked while it was recorded, and the way back to it.
private struct MeetingTimeChip: View {
    let seconds: TimeInterval
    let play: ((TimeInterval) -> Void)?

    var body: some View {
        let clock = HexTheme.formatLongClock(seconds)
        if let play {
            Button { play(seconds) } label: { face(clock) }
                .buttonStyle(MeetingPressStyle())
                .accessibilityLabel("Play from \(clock)")
        } else {
            face(clock)
        }
    }

    private func face(_ clock: String) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: 4) {
            if play != nil {
                Image(systemName: "play.fill")
                    .font(.system(size: 8))
                    .baselineOffset(1)
            }
            Text(verbatim: clock)
                .monospacedDigit()
        }
        .font(.footnote.weight(.semibold))
        .foregroundStyle(MeetingInk.hold)
        .padding(.horizontal, 7)
        .padding(.vertical, 2.5)
        .background { Capsule().fill(MeetingInk.hold.opacity(0.13)) }
        // The lines keep their rhythm, with a chip on them or not.
        .padding(.vertical, -2.5)
        .contentShape(Rectangle().inset(by: -8))
    }
}

/// The notes on a card of their own, saying so.
struct MeetingNotesCard: View {
    let controller: MeetingsController
    let id: String
    var minLines = 3
    @FocusState private var typing: Bool

    var body: some View {
        MeetingCard {
            VStack(alignment: .leading, spacing: 10) {
                HStack(spacing: 8) {
                    Text("Notes")
                    Spacer()
                    Image(systemName: "square.and.pencil")
                        .opacity(typing ? 0 : 1)
                        .accessibilityHidden(true)
                }
                .font(.footnote.weight(.semibold))
                .foregroundStyle(MeetingInk.tertiary)
                MeetingNotesField(controller: controller, id: id, typing: $typing, minLines: minLines)
            }
            .padding(MeetingMetric.inset)
        }
        .contentShape(RoundedRectangle(cornerRadius: MeetingMetric.cardRadius, style: .continuous))
        .onTapGesture { typing = true }
    }
}