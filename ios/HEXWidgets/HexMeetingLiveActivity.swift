import ActivityKit
import AppIntents
import SwiftUI
import WidgetKit

/// A meeting being recorded: its clock, Pause and Stop.
struct HexMeetingLiveActivity: Widget {
    var body: some WidgetConfiguration {
        ActivityConfiguration(for: HexMeetingActivityAttributes.self) { context in
            MeetingBanner(title: context.attributes.title, state: context.state)
                .activityBackgroundTint(HexTheme.bgBase)
                .activitySystemActionForegroundColor(.white)
                .widgetURL(HexMeetingActivityAttributes.url)
        } dynamicIsland: { context in
            DynamicIsland {
                DynamicIslandExpandedRegion(.bottom) {
                    MeetingBanner(title: context.attributes.title, state: context.state)
                }
            } compactLeading: {
                HexDotMatrixBadge(columns: 9, rows: 5, pitch: 2.2, cooling: context.state.runningSince == nil)
                    .padding(.leading, 2)
            } compactTrailing: {
                MeetingClock(state: context.state)
                    .font(.system(size: 13, weight: .semibold))
                    .foregroundStyle(HexTheme.warmPearl)
                    .frame(maxWidth: 52, alignment: .trailing)
                    .padding(.trailing, 3)
            } minimal: {
                HexDotMatrixBadge(columns: 7, rows: 5, pitch: 2.1, cooling: context.state.runningSince == nil)
            }
            .keylineTint(HexTheme.warmPearl)
            .widgetURL(HexMeetingActivityAttributes.url)
        }
    }
}

private struct MeetingClock: View {
    let state: HexMeetingActivityAttributes.ContentState

    var body: some View {
        Group {
            if let since = state.runningSince {
                Text(timerInterval: since...Date.distantFuture, countsDown: false)
                    .multilineTextAlignment(.trailing)
            } else {
                Text(HexTheme.formatLongClock(state.elapsed))
            }
        }
        .monospacedDigit()
    }
}

private struct MeetingBanner: View {
    let title: String
    let state: HexMeetingActivityAttributes.ContentState

    var body: some View {
        HStack(spacing: 12) {
            VStack(alignment: .leading, spacing: 2) {
                Text(title)
                    .font(.system(size: 14, weight: .semibold))
                    .foregroundStyle(HexTheme.textBase)
                    .lineLimit(1)
                HStack(spacing: 6) {
                    if state.runningSince == nil {
                        Text("Paused")
                    } else {
                        HexStatusDot(color: HexTheme.danger, size: 6)
                    }
                    MeetingClock(state: state)
                        .frame(maxWidth: 64, alignment: .leading)
                }
                .font(.system(size: 13, weight: .medium))
                .foregroundStyle(HexTheme.textMuted)
            }

            Spacer(minLength: 8)

            if state.runningSince != nil {
                Button(intent: PauseHexMeetingIntent()) {
                    Image(systemName: "pause.fill")
                        .font(.system(size: 13, weight: .semibold))
                        .foregroundStyle(HexTheme.textBase)
                        .frame(width: 34, height: 34)
                        .background(HexTheme.layer02, in: Circle())
                }
                .buttonStyle(.plain)
                .accessibilityLabel("Pause")
            }

            Button(intent: StopHexMeetingIntent()) {
                Text("Stop")
                    .font(.system(size: 13, weight: .semibold))
                    .foregroundStyle(HexTheme.textContrast)
                    .padding(.horizontal, 14)
                    .frame(height: 34)
                    .background(HexTheme.bgContrast, in: Capsule())
            }
            .buttonStyle(.plain)
            .accessibilityLabel("Stop and transcribe")
        }
        .padding(.horizontal, 16)
        .padding(.vertical, 12)
    }
}
