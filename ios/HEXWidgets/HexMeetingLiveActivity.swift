import ActivityKit
import AppIntents
import SwiftUI
import WidgetKit

/// A meeting being recorded: its clock, what the last minute sounded like, Pause and Stop.
struct HexMeetingLiveActivity: Widget {
    var body: some WidgetConfiguration {
        ActivityConfiguration(for: HexMeetingActivityAttributes.self) { context in
            MeetingBanner(state: context.state)
                .activityBackgroundTint(HexTheme.bgDeep)
                .activitySystemActionForegroundColor(HexTheme.textBase)
                .widgetURL(HexMeetingActivityAttributes.url)
        } dynamicIsland: { context in
            let state = context.state
            return DynamicIsland {
                DynamicIslandExpandedRegion(.leading, priority: 1) {
                    MeetingHeading(state: state)
                        .padding(.leading, 6)
                        .padding(.top, 2)
                }
                DynamicIslandExpandedRegion(.trailing) {
                    MeetingClock(state: state)
                        .font(.system(size: 26, weight: .light))
                        .tracking(-0.6)
                        .foregroundStyle(HexTheme.textBase)
                        .frame(width: 92, alignment: .trailing)
                        .frame(maxHeight: .infinity)
                        .padding(.trailing, 6)
                }
                DynamicIslandExpandedRegion(.bottom) {
                    MeetingControls(state: state)
                        .padding(.horizontal, 6)
                        .padding(.top, 8)
                        .padding(.bottom, 4)
                }
            } compactLeading: {
                MeetingGlyph(isRecording: state.isRecording)
                    .padding(.leading, 5)
            } compactTrailing: {
                MeetingClock(state: state)
                    .font(.system(size: 14, weight: .medium))
                    .foregroundStyle(HexTheme.warmPearl)
                    .frame(width: 42, alignment: .trailing)
                    .padding(.trailing, 4)
            } minimal: {
                MeetingGlyph(isRecording: state.isRecording, bars: 3, hasDot: false)
            }
            .keylineTint(state.isRecording ? HexTheme.meetingLive : HexTheme.meetingHold)
            .widgetURL(HexMeetingActivityAttributes.url)
        }
    }
}

private extension HexMeetingActivityAttributes.ContentState {
    var isRecording: Bool { runningSince != nil }
    var ink: Color { isRecording ? HexTheme.meetingLive : HexTheme.meetingHold }
}

private struct MeetingClock: View {
    let state: HexMeetingActivityAttributes.ContentState

    var body: some View {
        Group {
            if let since = state.runningSince {
                Text(timerInterval: since...Date.distantFuture, countsDown: false)
            } else {
                Text(HexTheme.formatLongClock(state.elapsed))
            }
        }
        .monospacedDigit()
        .multilineTextAlignment(.trailing)
        .lineLimit(1)
        // Past the hour it takes a third number into the same room.
        .minimumScaleFactor(0.6)
    }
}

/// Three or four bars as sharp as a symbol, after the light that says it's recording.
private struct MeetingGlyph: View {
    let isRecording: Bool
    var bars = 4
    var hasDot = true

    private static let heights: [CGFloat] = [6, 13, 9, 4]

    var body: some View {
        HStack(spacing: 5) {
            if hasDot {
                Circle()
                    .fill(isRecording ? HexTheme.meetingLive : HexTheme.meetingHold)
                    .frame(width: 7, height: 7)
            }
            HStack(spacing: 2) {
                ForEach(0 ..< bars, id: \.self) { bar in
                    Capsule()
                        .fill(hasDot || !isRecording ? HexTheme.warmPearl.opacity(isRecording ? 1 : 0.5) : HexTheme.meetingLive)
                        .frame(width: 2.5, height: isRecording ? Self.heights[bar] : 3)
                }
            }
        }
        .accessibilityElement()
        .accessibilityLabel(isRecording ? "Recording" : "Paused")
    }
}

private struct MeetingHeading: View {
    let state: HexMeetingActivityAttributes.ContentState

    var body: some View {
        VStack(alignment: .leading, spacing: 3) {
            Text(state.title)
                .font(.system(size: 16, weight: .semibold))
                .tracking(-0.2)
                .foregroundStyle(HexTheme.textBase)
                .lineLimit(1)
            HStack(spacing: 6) {
                Circle()
                    .fill(state.ink)
                    .frame(width: 6, height: 6)
                    .padding(2.5)
                    .background(state.ink.opacity(0.22), in: Circle())
                Text(state.isRecording ? "Recording" : "Paused")
                    .foregroundStyle(state.isRecording ? HexTheme.textMuted : HexTheme.meetingHold)
            }
            .font(.system(size: 13, weight: .medium))
        }
    }
}

/// The last minute's loudness, on the same dots as in Hex.
private struct MeetingTrace: View {
    let state: HexMeetingActivityAttributes.ContentState

    private static let pitch: CGFloat = 4
    private static let reach = 4

    var body: some View {
        Canvas { context, size in
            let columns = Int(size.width / Self.pitch)
            for column in 0 ..< columns {
                // The newest on the right.
                let age = columns - 1 - column
                let index = state.levels.count - 1 - age
                let height = state.levels.indices.contains(index) ? Double(state.levels[index]) / 255 * Double(Self.reach) : 0
                let edge = min(1, Double(column) / Double(max(1, columns)) * 2.2)
                for row in -Self.reach ... Self.reach {
                    let up = Double(abs(row))
                    let lit = max(row == 0 ? 0.4 : 0, min(1, max(0, height - up + 0.75)))
                    let radius = Self.pitch * (0.16 + 0.2 * lit)
                    let dot = CGRect(
                        x: (CGFloat(column) + 0.5) * Self.pitch - radius,
                        y: size.height / 2 + CGFloat(row) * Self.pitch - radius,
                        width: radius * 2, height: radius * 2
                    )
                    let strength = max(0.09 * (1 - up / 6), lit * (0.95 - 0.09 * up) * (state.isRecording ? 1 : 0.45))
                    context.fill(Path(ellipseIn: dot), with: .color(HexTheme.warmPearl.opacity(strength * edge)))
                }
            }
        }
        .frame(height: CGFloat(Self.reach * 2 + 1) * Self.pitch)
        .accessibilityHidden(true)
    }
}

private struct MeetingControls: View {
    let state: HexMeetingActivityAttributes.ContentState

    var body: some View {
        HStack(spacing: 10) {
            MeetingTrace(state: state)
                .frame(maxWidth: .infinity)
                .padding(.trailing, 6)

            if state.isRecording {
                Button(intent: PauseHexMeetingIntent()) {
                    Image(systemName: "pause.fill")
                        .font(.system(size: 15, weight: .semibold))
                        .foregroundStyle(HexTheme.textBase)
                        .frame(width: 42, height: 42)
                        .background(Color.white.opacity(0.13), in: Circle())
                }
                .buttonStyle(.plain)
                .accessibilityLabel("Pause")
            }

            Button(intent: StopHexMeetingIntent()) {
                HStack(spacing: 8) {
                    RoundedRectangle(cornerRadius: 3, style: .continuous)
                        .frame(width: 11, height: 11)
                    Text("Stop")
                        .font(.system(size: 15, weight: .semibold))
                }
                .foregroundStyle(.white)
                .padding(.leading, 16)
                .padding(.trailing, 18)
                .frame(height: 42)
                .background(HexTheme.meetingLive.gradient, in: Capsule())
            }
            .buttonStyle(.plain)
            .accessibilityLabel("Stop and transcribe")
        }
    }
}

/// On the Lock Screen.
private struct MeetingBanner: View {
    let state: HexMeetingActivityAttributes.ContentState

    var body: some View {
        VStack(spacing: 12) {
            HStack(alignment: .center) {
                MeetingHeading(state: state)
                Spacer(minLength: 12)
                MeetingClock(state: state)
                    .font(.system(size: 32, weight: .light))
                    .tracking(-0.8)
                    .foregroundStyle(HexTheme.textBase)
                    .frame(width: 124, alignment: .trailing)
            }
            MeetingControls(state: state)
        }
        .padding(.leading, 18)
        .padding(.trailing, 16)
        .padding(.top, 15)
        .padding(.bottom, 15)
    }
}