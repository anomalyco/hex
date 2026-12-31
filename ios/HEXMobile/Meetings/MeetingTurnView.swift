import SwiftUI

/// What one person said: their dot in the margin, their name and the time over the words.
struct MeetingTurnView: View {
    let line: MeetingLine
    let speaker: MeetingSpeaker?
    /// The same voice going on after a pause.
    let continues: Bool
    /// Being played right now.
    var isPlaying = false
    var query = ""
    /// Which of this line's matches is the one looked at.
    var current: Int?
    let rename: (MeetingSpeaker) -> Void
    /// Listens from here. Nil without a recording.
    let play: (() -> Void)?
    @ScaledMetric(relativeTo: .footnote) private var nameSize: CGFloat = 13.5
    @ScaledMetric(relativeTo: .caption) private var timeSize: CGFloat = 12

    static let gutter: CGFloat = 17

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            HStack(alignment: .firstTextBaseline, spacing: 0) {
                if let speaker, !continues {
                    Button { rename(speaker) } label: { name(speaker) }
                        .buttonStyle(MeetingPressStyle(scale: 0.98))
                        .accessibilityHint("Renames this speaker")
                        .meetingDemoTarget("speaker-\(speaker.id)")
                }
                // Without a name before it, the time takes the name's place.
                if speaker != nil { Spacer(minLength: 12) }
                time
            }
            // Selectable words take touches a good way above themselves; the name and the time come first.
            .zIndex(1)
            words
                .font(.callout)
                .lineSpacing(5)
                .foregroundStyle(MeetingInk.page)
                .textSelection(.enabled)
                .frame(maxWidth: .infinity, alignment: .leading)
        }
        .padding(.leading, speaker == nil ? 0 : Self.gutter)
        .overlay(alignment: .topLeading) {
            if let speaker, !continues {
                Circle()
                    .fill(MeetingPalette.color(speaker))
                    .frame(width: 7, height: 7)
                    .background {
                        Circle()
                            .fill(MeetingPalette.color(speaker).opacity(isPlaying ? 0.28 : 0))
                            .scaleEffect(2.1)
                    }
                    .padding(.top, nameSize * 0.36)
                    .accessibilityHidden(true)
            }
        }
        .animation(.smooth(duration: 0.25), value: isPlaying)
    }

    private func name(_ speaker: MeetingSpeaker) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: 5) {
            Text(speaker.name)
                .font(.system(size: nameSize, weight: .semibold))
                .foregroundStyle(MeetingPalette.color(speaker))
                .contentTransition(.opacity)
            if speaker.from == .voice {
                Image(systemName: "pencil")
                    .font(.system(size: nameSize * 0.74, weight: .semibold))
                    .foregroundStyle(MeetingPalette.color(speaker).opacity(0.5))
            }
        }
        .padding(.vertical, 8)
        .padding(.trailing, 14)
        .contentShape(Rectangle())
        .padding(.vertical, -8)
        .padding(.trailing, -14)
    }

    @ViewBuilder
    private var time: some View {
        let label = Text(verbatim: MeetingFormat.moment(line.startMS))
            .font(.system(size: timeSize, weight: isPlaying ? .semibold : .regular))
            .monospacedDigit()
            .foregroundStyle(isPlaying ? MeetingInk.primary : MeetingInk.tertiary)
        if let play {
            Button(action: play) {
                label
                    .padding(.vertical, 10)
                    .padding(.leading, 18)
                    .contentShape(Rectangle())
                    .padding(.vertical, -10)
                    .padding(.leading, -18)
            }
            .buttonStyle(MeetingPressStyle())
            .accessibilityLabel("Play from \(MeetingFormat.moment(line.startMS))")
        } else {
            label
        }
    }

    private var words: Text {
        guard !query.isEmpty else { return Text(line.text) }
        var text = AttributedString(line.text)
        for (order, range) in MeetingFind.ranges(of: query, in: line.text).enumerated() {
            guard let found = Range(range, in: text) else { continue }
            text[found].backgroundColor = order == current ? HexTheme.warmPearl : Color.white.opacity(0.17)
            text[found].foregroundColor = order == current ? HexTheme.textContrast : MeetingInk.primary
        }
        return Text(text)
    }
}