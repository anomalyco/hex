import SwiftUI

/// A meeting in the list: its title and time, a line of what was in it, then how long it ran and
/// who was there. Whatever stands on the right stands on one line down the whole list.
struct MeetingRow: View {
    let meeting: Meeting
    let stage: MeetingsController.Stage?
    let transcribe: () -> Void

    var body: some View {
        HStack(alignment: .center, spacing: 12) {
            VStack(alignment: .leading, spacing: 4) {
                HStack(alignment: .firstTextBaseline, spacing: 12) {
                    Text(meeting.manifest.title)
                        .font(.body.weight(.semibold))
                        .tracking(-0.2)
                        .foregroundStyle(MeetingInk.primary)
                        .lineLimit(1)
                    Spacer(minLength: 0)
                    if !needsHand {
                        Text(MeetingFormat.time(meeting.manifest.createdAt))
                            .font(.footnote)
                            .monospacedDigit()
                            .foregroundStyle(MeetingInk.tertiary)
                    }
                }
                if let stage {
                    working(stage)
                } else if needsHand {
                    interrupted
                } else {
                    if let preview = meeting.preview {
                        Text(preview)
                            .font(.subheadline)
                            .foregroundStyle(MeetingInk.secondary)
                            .lineLimit(1)
                    }
                    footer
                }
            }
            if needsHand {
                Button("Transcribe", action: transcribe)
                    .buttonStyle(MeetingChipStyle())
            }
        }
        .padding(.horizontal, MeetingMetric.inset)
        .padding(.vertical, 13)
        .contentShape(Rectangle())
    }

    private var needsHand: Bool { stage == nil && meeting.canRecover }

    private var footer: some View {
        HStack(spacing: 8) {
            Text(MeetingFormat.duration(meeting.manifest.duration))
                .monospacedDigit()
            if meeting.isLabelled {
                MeetingSpeakerDots(speakers: meeting.manifest.speakers)
                if let people = MeetingFormat.people(meeting.manifest.speakers) {
                    Text(people)
                        .lineLimit(1)
                }
            }
            Spacer(minLength: 0)
            if meeting.synced != nil {
                Image(systemName: "laptopcomputer")
                    .font(.system(size: 12, weight: .medium))
                    .foregroundStyle(Color.white.opacity(0.34))
                    .accessibilityLabel("In your sync folder")
            }
        }
        .font(.footnote)
        .foregroundStyle(MeetingInk.tertiary)
        .padding(.top, 1)
    }

    private var interrupted: some View {
        HStack(spacing: 8) {
            MeetingDot(color: MeetingInk.hold, size: 6)
                .padding(.leading, 3)
            Text(verbatim: "\(meeting.manifest.status == .failed ? String(localized: "Not transcribed yet") : String(localized: "Recording interrupted")) · \(MeetingFormat.duration(meeting.manifest.duration))")
                .font(.subheadline)
                .monospacedDigit()
                .foregroundStyle(MeetingInk.secondary)
                .lineLimit(1)
        }
    }

    private func working(_ stage: MeetingsController.Stage) -> some View {
        HStack(spacing: 8) {
            MeetingProgressRing(fraction: stage == .waiting ? nil : stage.fraction, size: 13, line: 1.75)
            Text(stage.title)
                .font(.subheadline)
                .foregroundStyle(MeetingInk.secondary)
                .lineLimit(1)
            Spacer(minLength: 0)
            if stage != .waiting {
                Text(stage.fraction, format: .percent.precision(.fractionLength(0)))
                    .font(.footnote)
                    .monospacedDigit()
                    .foregroundStyle(MeetingInk.tertiary)
                    .contentTransition(.numericText(value: stage.fraction))
            }
        }
    }
}

/// One row's part of a card that runs over several of them.
struct MeetingRowSheet: View {
    let isFirst: Bool
    let isLast: Bool
    var isChosen = false
    var isPressed = false

    private static let past: CGFloat = 60

    var body: some View {
        ZStack(alignment: .top) {
            let outline = RoundedRectangle(cornerRadius: MeetingMetric.cardRadius, style: .continuous)
            outline
                .fill(Color(red: 0.074, green: 0.079, blue: 0.090))
                .overlay { outline.fill(Color.white.opacity(isChosen ? 0.075 : isPressed ? 0.045 : 0)) }
                .overlay {
                    outline.strokeBorder(.meetingEdge(strength: isFirst ? 1 : 0.65), lineWidth: MeetingMetric.hairline)
                }
                .padding(.top, isFirst ? 0 : -Self.past)
                .padding(.bottom, isLast ? 0 : -Self.past)
                .clipShape(Rectangle())
            if !isFirst {
                Rectangle()
                    .fill(Color.white.opacity(0.07))
                    .frame(height: MeetingMetric.hairline)
                    .padding(.leading, MeetingMetric.inset)
            }
        }
    }
}

struct MeetingRowStyle: ButtonStyle {
    let isFirst: Bool
    let isLast: Bool
    var isChosen = false

    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .background {
                MeetingRowSheet(isFirst: isFirst, isLast: isLast, isChosen: isChosen, isPressed: configuration.isPressed)
            }
            .animation(.easeOut(duration: 0.12), value: configuration.isPressed)
    }
}