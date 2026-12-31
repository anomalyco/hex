import SwiftUI

/// Home's way in: the meeting under way when there is one, and the Meetings row.
struct MeetingsHomeCard: View {
    let controller: MeetingsController
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        VStack(spacing: 12) {
            if let active = controller.active {
                NavigationLink(value: HomeRoute.meetings(.meeting(active.id))) {
                    MeetingLiveCard(title: active.manifest.title, recorder: controller.recorder)
                }
                .buttonStyle(MeetingPressStyle(scale: 0.985))
                .transition(.opacity.combined(with: .scale(scale: 0.98)))
            } else if let working = controller.processing, let stage = controller.stage(working.id) {
                NavigationLink(value: HomeRoute.meetings(.meeting(working.id))) {
                    MeetingWorkingCard(title: working.manifest.title, stage: stage)
                }
                .buttonStyle(MeetingPressStyle(scale: 0.985))
                .transition(.opacity.combined(with: .scale(scale: 0.98)))
            }
            SettingsCard {
                NavigationLink(value: HomeRoute.meetings(.list)) { row }
                    .buttonStyle(.plain)
                    .meetingDemoTarget("home-meetings")
            }
        }
        .animation(HexMotion.settleAnimation(reduceMotion: reduceMotion), value: controller.activeID)
        .animation(HexMotion.settleAnimation(reduceMotion: reduceMotion), value: controller.processing?.id)
    }

    /// `SettingsLinkLabel` with how many there are.
    private var row: some View {
        SettingsLinkLabel(title: String(localized: "Meetings"), icon: "person.2.wave.2")
            .overlay(alignment: .trailing) {
                let count = controller.meetings.count { $0.id != controller.activeID }
                if count > 0 {
                    Text(count, format: .number)
                        .font(.body)
                        .monospacedDigit()
                        .foregroundStyle(MeetingInk.tertiary)
                        .padding(.trailing, 40)
                }
            }
    }
}

/// The meeting being recorded, wherever it isn't on screen itself: lit at the edge, listening.
struct MeetingLiveCard: View {
    let title: String
    let recorder: MeetingRecorder

    private var isRecording: Bool { recorder.state == .recording }

    var body: some View {
        HStack(spacing: 16) {
            MeetingDot(color: isRecording ? MeetingInk.live : MeetingInk.hold, size: 8, breathes: isRecording)
                .frame(width: 24)
            VStack(alignment: .leading, spacing: 2) {
                Text(title)
                    .font(.body.weight(.medium))
                    .foregroundStyle(MeetingInk.primary)
                    .lineLimit(1)
                Text(isRecording ? "Recording" : "Paused")
                    .font(.footnote)
                    .foregroundStyle(isRecording ? MeetingInk.secondary : MeetingInk.hold)
            }
            .layoutPriority(1)
            Spacer(minLength: 0)
            MeetingMiniWave(recorder: recorder)
            Text(verbatim: HexTheme.formatLongClock(TimeInterval(recorder.seconds)))
                .font(.title3.weight(.regular))
                .monospacedDigit()
                .tracking(-0.3)
                .foregroundStyle(MeetingInk.primary)
                .fixedSize()
        }
        .padding(.leading, 12)
        .padding(.trailing, MeetingMetric.inset)
        .frame(minHeight: 70)
        .background {
            MeetingSheet(
                outline: RoundedRectangle(cornerRadius: HexTheme.cardRadius, style: .continuous),
                edge: isRecording ? MeetingInk.live : MeetingInk.hold, strength: 3
            )
        }
        .contentShape(RoundedRectangle(cornerRadius: HexTheme.cardRadius, style: .continuous))
        .accessibilityElement(children: .combine)
        .accessibilityAddTraits(.isButton)
    }
}

/// The one being transcribed, on Home.
private struct MeetingWorkingCard: View {
    let title: String
    let stage: MeetingsController.Stage

    var body: some View {
        HStack(spacing: 14) {
            MeetingProgressRing(fraction: stage == .waiting ? nil : stage.fraction, size: 20)
                .frame(width: 24)
            VStack(alignment: .leading, spacing: 2) {
                Text(title)
                    .font(.body.weight(.medium))
                    .foregroundStyle(MeetingInk.primary)
                    .lineLimit(1)
                Text(stage.title)
                    .font(.footnote)
                    .foregroundStyle(MeetingInk.secondary)
                    .lineLimit(1)
            }
            Spacer(minLength: 8)
            if stage != .waiting {
                Text(stage.fraction, format: .percent.precision(.fractionLength(0)))
                    .font(.subheadline.weight(.medium))
                    .monospacedDigit()
                    .foregroundStyle(MeetingInk.secondary)
                    .contentTransition(.numericText(value: stage.fraction))
                    .animation(.snappy(duration: 0.3), value: stage.fraction)
            }
        }
        .padding(.leading, 12)
        .padding(.trailing, MeetingMetric.inset)
        .frame(minHeight: 66)
        .background { MeetingSheet(outline: RoundedRectangle(cornerRadius: HexTheme.cardRadius, style: .continuous)) }
        .contentShape(RoundedRectangle(cornerRadius: HexTheme.cardRadius, style: .continuous))
    }
}

/// In place of Home's Ready while a meeting has the microphone, when dictation has to wait.
struct MeetingHomeStatus: View {
    let recorder: MeetingRecorder

    var body: some View {
        HStack(spacing: 9) {
            MeetingDot(color: recorder.state == .recording ? MeetingInk.live : MeetingInk.hold, size: 6)
            Text("In a meeting")
                .font(.subheadline.weight(.medium))
                .foregroundStyle(MeetingInk.secondary)
        }
        .accessibilityElement(children: .combine)
    }
}