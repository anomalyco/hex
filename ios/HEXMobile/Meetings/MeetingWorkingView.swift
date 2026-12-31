import SwiftUI

/// What is being done to the recording and how far it is, read off the recording itself. Nobody
/// has to stay and watch.
struct MeetingWorkingView: View {
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    let controller: MeetingsController
    let id: String
    @State private var levels: [Float] = []

    private var stage: MeetingsController.Stage { controller.stage(id) ?? .waiting }
    private var labels: Bool { controller.diarizer.isReady && controller.settings.labelsAutomatically }

    private var isLabeling: Bool {
        if case .labeling = stage { return true }
        return false
    }

    var body: some View {
        ScrollView {
            VStack(spacing: 0) {
                VStack(alignment: .leading, spacing: 6) {
                    MeetingTitleField(controller: controller, id: id)
                    if let meeting = controller.meeting(id) {
                        Text(verbatim: "\(MeetingFormat.when(meeting.manifest.createdAt)) · \(MeetingFormat.duration(meeting.manifest.duration))")
                            .font(.subheadline)
                            .monospacedDigit()
                            .foregroundStyle(MeetingInk.secondary)
                    }
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                .frame(maxWidth: HexLayout.compactColumn)
                .padding(.horizontal, MeetingMetric.margin)

                MeetingReadingWave(levels: levels, fraction: stage.fraction)
                    .frame(maxWidth: 620)
                    .padding(.top, 22)
                    .padding(.bottom, 18)
                    .animation(reduceMotion ? nil : .smooth(duration: 0.5), value: stage.fraction)

                VStack(spacing: 14) {
                    MeetingCard {
                        VStack(alignment: .leading, spacing: 0) {
                            ForEach(steps) { step in
                                MeetingStepRow(step: step, isLast: step.id == steps.last?.id)
                            }
                        }
                        .padding(.horizontal, MeetingMetric.inset)
                        .padding(.vertical, 18)
                    }

                    MeetingFootnote(text: String(localized: "Safe to leave this screen. If iOS pauses Hex, it picks up where it left off."))
                        .frame(maxWidth: .infinity, alignment: .leading)

                    MeetingNotesCard(controller: controller, id: id)
                        .padding(.top, 10)
                }
                .frame(maxWidth: HexLayout.compactColumn)
                .padding(.horizontal, MeetingMetric.margin)
            }
            .padding(.top, 6)
            .padding(.bottom, 28)
            .frame(maxWidth: .infinity)
        }
        .scrollDismissesKeyboard(.interactively)
        .toolbar {
            ToolbarItem(placement: .topBarTrailing) {
                Button("Cancel") { controller.cancel(id) }
            }
        }
        .task { levels = await controller.wave(id) }
        .sensoryFeedback(.impact(weight: .light), trigger: isLabeling)
    }

    private var steps: [MeetingStep] {
        var steps = [
            MeetingStep(id: 0, title: String(localized: "Recorded"), state: .done),
            isLabeling
                ? MeetingStep(id: 1, title: String(localized: "Transcribed"), state: .done)
                : MeetingStep(id: 1, title: stage.title, state: .underWay(stage == .waiting ? nil : stage.fraction)),
        ]
        if labels || isLabeling {
            steps.append(isLabeling
                ? MeetingStep(id: 2, title: stage.title, state: .underWay(stage.fraction))
                : MeetingStep(id: 2, title: String(localized: "Label speakers"), state: .ahead))
        }
        return steps
    }
}

struct MeetingStep: Identifiable, Equatable {
    enum State: Equatable {
        case done
        /// Nil when there is no telling how far.
        case underWay(Double?)
        case ahead
    }

    let id: Int
    let title: String
    let state: State

    var fraction: Double? {
        if case .underWay(let fraction) = state { return fraction }
        return nil
    }
}

/// One step on a line that runs through all of them.
private struct MeetingStepRow: View {
    let step: MeetingStep
    let isLast: Bool
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @ScaledMetric(relativeTo: .body) private var height: CGFloat = 22

    private static let node: CGFloat = 20

    var body: some View {
        HStack(alignment: .top, spacing: 14) {
            VStack(spacing: 5) {
                node.frame(width: Self.node, height: height)
                if !isLast {
                    Capsule()
                        .fill(Color.white.opacity(step.state == .done ? 0.26 : 0.10))
                        .frame(width: 1)
                        .frame(maxHeight: .infinity)
                }
            }
            VStack(alignment: .leading, spacing: 11) {
                HStack(alignment: .firstTextBaseline) {
                    Text(step.title)
                        .font(.body.weight(isUnderWay ? .medium : .regular))
                        .foregroundStyle(ink)
                        .contentTransition(.opacity)
                    Spacer(minLength: 8)
                    if let fraction = step.fraction {
                        Text(fraction, format: .percent.precision(.fractionLength(0)))
                            .font(.subheadline.weight(.medium))
                            .monospacedDigit()
                            .foregroundStyle(MeetingInk.secondary)
                            .contentTransition(reduceMotion ? .identity : .numericText(value: fraction))
                            .animation(reduceMotion ? nil : .snappy(duration: 0.3), value: fraction)
                    }
                }
                .frame(minHeight: height)
                if let fraction = step.fraction {
                    MeetingProgressBar(fraction: fraction)
                        .transition(.opacity)
                }
            }
            .padding(.bottom, isLast ? 0 : 20)
        }
        .fixedSize(horizontal: false, vertical: true)
        .animation(HexMotion.settleAnimation(reduceMotion: reduceMotion), value: step.state == .done)
        .accessibilityElement(children: .combine)
    }

    private var isUnderWay: Bool {
        if case .underWay = step.state { return true }
        return false
    }

    private var ink: Color {
        switch step.state {
        case .done: MeetingInk.secondary
        case .underWay: MeetingInk.primary
        case .ahead: MeetingInk.tertiary
        }
    }

    @ViewBuilder
    private var node: some View {
        switch step.state {
        case .done:
            Image(systemName: "checkmark")
                .font(.system(size: 9.5, weight: .bold))
                .foregroundStyle(HexTheme.warmPearl.opacity(0.9))
                .frame(width: 18, height: 18)
                .background { Circle().fill(Color.white.opacity(0.11)) }
                .overlay { Circle().strokeBorder(.meetingEdge(), lineWidth: MeetingMetric.hairline) }
                .transition(.scale(scale: 0.7).combined(with: .opacity))
        case .underWay(let fraction):
            MeetingProgressRing(fraction: fraction, size: 18)
                .transition(.opacity)
        case .ahead:
            Circle()
                .strokeBorder(Color.white.opacity(0.18), lineWidth: 1)
                .frame(width: 14, height: 14)
                .transition(.opacity)
        }
    }
}
