import SwiftUI

/// One meeting on one screen: it records, is transcribed, and becomes its transcript in place.
struct MeetingView: View {
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    let controller: MeetingsController
    let id: String

    private enum Step: Equatable { case recording, working, transcript, gone }

    private var step: Step {
        if controller.activeID == id { return .recording }
        guard let meeting = controller.meeting(id) else { return .gone }
        if controller.stage(id) != nil, meeting.lines.isEmpty { return .working }
        // Labelling a fresh transcript stays on the progress screen; an old one stays readable.
        if case .labeling = controller.stage(id), meeting.manifest.status == .transcribing { return .working }
        return .transcript
    }

    var body: some View {
        ZStack {
            HexTheme.bgDeep.ignoresSafeArea()
            switch step {
            case .recording:
                MeetingRecordingView(controller: controller, id: id).transition(.opacity)
            case .working:
                MeetingWorkingView(controller: controller, id: id).transition(.opacity)
            case .transcript:
                MeetingTranscriptView(controller: controller, id: id).transition(.opacity)
            case .gone:
                Color.clear
            }
        }
        .animation(HexMotion.settleAnimation(reduceMotion: reduceMotion), value: step)
        .navigationBarTitleDisplayMode(.inline)
        .toolbarBackground(HexTheme.bgDeep, for: .navigationBar)
    }
}

/// The meeting's title, changed by tapping it.
struct MeetingTitleField: View {
    let controller: MeetingsController
    let id: String
    var alignment = TextAlignment.leading
    @State private var draft = ""
    @FocusState private var editing: Bool

    var body: some View {
        TextField("Title", text: $draft, axis: .vertical)
            .font(.title2.weight(.semibold))
            .multilineTextAlignment(alignment)
            .foregroundStyle(HexTheme.textBase)
            .tint(HexTheme.warmPearl)
            .lineLimit(1 ... 3)
            .submitLabel(.done)
            .focused($editing)
            .onChange(of: draft) { _, typed in
                // Return ends the title rather than adding a line to it.
                if typed.contains(where: \.isNewline) {
                    draft = typed.filter { !$0.isNewline }
                    editing = false
                }
            }
            .onChange(of: editing) { _, now in
                if !now { save() }
            }
            .onChange(of: controller.meeting(id)?.manifest.title, initial: true) { _, title in
                if !editing { draft = title ?? "" }
            }
            .onDisappear(perform: save)
            .accessibilityLabel("Title")
    }

    private func save() {
        controller.setTitle(draft, id)
        if draft.trimmingCharacters(in: .whitespaces).isEmpty {
            draft = controller.meeting(id)?.manifest.title ?? ""
        }
    }
}

/// The scratchpad, saved as it is typed.
struct MeetingNotesField: View {
    let controller: MeetingsController
    let id: String
    var minLines = 3

    var body: some View {
        TextField(
            "Agenda, decisions, follow-ups…",
            text: Binding(
                get: { controller.meeting(id)?.notes ?? "" },
                set: { controller.setNotes($0, id) }
            ),
            axis: .vertical
        )
        .font(.body)
        .lineSpacing(3)
        .lineLimit(minLines...)
        .foregroundStyle(HexTheme.textBase)
        .tint(HexTheme.warmPearl)
        .accessibilityLabel("Notes")
    }
}

// MARK: - Recording

private struct MeetingRecordingView: View {
    @Environment(\.horizontalSizeClass) private var sizeClass
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    let controller: MeetingsController
    let id: String
    @State private var showsNotes = false
    @FocusState private var typing: Bool
    @ScaledMetric(relativeTo: .largeTitle) private var clockSize: CGFloat = 68

    private var recorder: MeetingRecorder { controller.recorder }
    private var isRecording: Bool { recorder.state == .recording }

    var body: some View {
        GeometryReader { geo in
            ScrollView {
                VStack(spacing: 0) {
                    MeetingTitleField(controller: controller, id: id, alignment: .center)
                        .padding(.top, 8)
                    Spacer(minLength: 20)
                    clock
                    scope
                        .padding(.top, typing ? 12 : 26)
                    status
                        .padding(.top, 18)
                    Spacer(minLength: 24)
                    notes
                }
                .frame(maxWidth: HexLayout.compactColumn)
                .padding(.horizontal, HexTheme.pageMargin)
                .padding(.bottom, 16)
                .frame(maxWidth: .infinity, minHeight: geo.size.height)
            }
            .scrollBounceBehavior(.basedOnSize)
            .scrollDismissesKeyboard(.interactively)
        }
        .safeAreaInset(edge: .bottom, spacing: 0) { controls }
        .animation(HexMotion.settleAnimation(reduceMotion: reduceMotion), value: typing)
        .animation(HexMotion.settleAnimation(reduceMotion: reduceMotion), value: isRecording)
        .onChange(of: controller.meeting(id)?.notes.isEmpty == false, initial: true) { _, has in
            if has { showsNotes = true }
        }
    }

    private var clock: some View {
        Text(HexTheme.formatLongClock(TimeInterval(recorder.seconds)))
            .font(.system(size: typing ? clockSize * 0.6 : clockSize, weight: .light))
            .monospacedDigit()
            .contentTransition(.identity)
            .foregroundStyle(isRecording ? HexTheme.textBase : HexTheme.textMuted)
            .accessibilityLabel("Recorded")
            .accessibilityValue(MeetingFormat.duration(TimeInterval(recorder.seconds)))
    }

    private var scope: some View {
        DotScopeView(
            phase: isRecording ? .recording : .idle,
            tuning: .meeting,
            drawPlate: false,
            loudnessProvider: { [weak recorder] in recorder?.loudnessDB ?? -120 }
        )
        .frame(height: typing ? 56 : 104)
        .opacity(isRecording ? 1 : 0.45)
        .allowsHitTesting(false)
        .accessibilityHidden(true)
    }

    @ViewBuilder
    private var status: some View {
        if let problem = controller.problem(id) {
            Text(problem)
                .font(.footnote)
                .foregroundStyle(HexTheme.danger)
                .multilineTextAlignment(.center)
        } else {
            HStack(spacing: 6) {
                switch recorder.state {
                case .paused(.interruption):
                    Text("Paused: another app has the microphone")
                case .paused(.user):
                    Text("Paused")
                case .recording, .idle:
                    Image(systemName: "lock.fill").imageScale(.small)
                    Text("On-device · safe to lock your phone")
                }
            }
            .font(.footnote.weight(.medium))
            .foregroundStyle(HexTheme.textMuted)
        }
    }

    private var notes: some View {
        SettingsCard {
            Button {
                withAnimation(HexMotion.settleAnimation(reduceMotion: reduceMotion)) {
                    showsNotes.toggle()
                    typing = showsNotes
                }
            } label: {
                HStack(spacing: 10) {
                    Image(systemName: "square.and.pencil")
                        .foregroundStyle(HexTheme.textMuted)
                    Text("Notes")
                        .foregroundStyle(HexTheme.textBase)
                    Spacer()
                    Image(systemName: "chevron.down")
                        .font(.footnote.weight(.semibold))
                        .foregroundStyle(HexTheme.textMuted)
                        .rotationEffect(.degrees(showsNotes ? 180 : 0))
                }
                .font(.body)
                .padding(.horizontal, 16)
                .frame(minHeight: 50)
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .meetingDemoTarget("notes")
            .accessibilityValue(showsNotes ? Text("Shown") : Text("Hidden"))
            if showsNotes {
                MeetingNotesField(controller: controller, id: id)
                    .focused($typing)
                    .padding(.horizontal, 16)
                    .padding(.bottom, 14)
                    .transition(.opacity)
            }
        }
    }

    private var controls: some View {
        HStack(spacing: 12) {
            Button {
                if isRecording { recorder.pause() } else { controller.resume() }
            } label: {
                Image(systemName: isRecording ? "pause.fill" : "mic.fill")
                    .contentTransition(.symbolEffect(.replace))
                    .font(.title3.weight(.semibold))
                    .frame(width: 56)
            }
            .buttonStyle(MeetingCapsuleStyle(height: 56))
            .accessibilityLabel(isRecording ? "Pause" : "Resume")
            .sensoryFeedback(.impact(weight: .light), trigger: isRecording)

            Button {
                typing = false
                controller.stop()
            } label: {
                Text("Stop & transcribe")
                    .lineLimit(1)
                    .minimumScaleFactor(0.8)
                    .padding(.horizontal, 12)
                    .frame(maxWidth: .infinity)
            }
            .buttonStyle(MeetingCapsuleStyle(prominent: true, height: 56))
            .meetingDemoTarget("stop")
        }
        .frame(maxWidth: HexLayout.compactColumn)
        .padding(.horizontal, HexTheme.pageMargin)
        .padding(.top, 10)
        .padding(.bottom, 10)
        .frame(maxWidth: .infinity)
        .background(HexTheme.bgDeep)
    }
}

extension DotScopeTuning {
    /// Dictation's braid at the size of a meeting: taller, slower, the width of the screen.
    static let meeting: DotScopeTuning = {
        var tuning = DotScopeTuning.bar(fade: 64, spacing: 5.2)
        tuning.rows = 17
        tuning.columns = 96
        tuning.height = 96
        tuning.helixCycles = 1.7
        tuning.braidSpeed = 0.8
        // A phone on a table hears people from further away than a dictation.
        tuning.gain = 1.9
        return tuning
    }()
}

// MARK: - Transcribing

/// What is being done to the recording, how far it is, and that nobody has to watch.
private struct MeetingWorkingView: View {
    let controller: MeetingsController
    let id: String

    private var stage: MeetingsController.Stage { controller.stage(id) ?? .waiting }
    private var labels: Bool { controller.diarizer.isReady && controller.settings.labelsAutomatically }

    private var isLabeling: Bool {
        if case .labeling = stage { return true }
        return false
    }

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 24) {
                VStack(alignment: .leading, spacing: 5) {
                    MeetingTitleField(controller: controller, id: id)
                    if let meeting = controller.meeting(id) {
                        Text(MeetingFormat.duration(meeting.manifest.duration))
                            .font(.subheadline)
                            .foregroundStyle(HexTheme.textMuted)
                    }
                }

                SettingsCard {
                    VStack(alignment: .leading, spacing: 18) {
                        step(String(localized: "Recorded"), done: true)
                        step(
                            isLabeling ? String(localized: "Transcribed") : stage.title,
                            done: isLabeling, fraction: isLabeling ? nil : stage.fraction
                        )
                        if labels {
                            step(
                                isLabeling ? stage.title : String(localized: "Label speakers"),
                                done: false, fraction: isLabeling ? stage.fraction : nil
                            )
                        }
                    }
                    .padding(16)
                    .frame(maxWidth: .infinity, alignment: .leading)
                }

                HStack(alignment: .firstTextBaseline) {
                    Text("You can leave this screen. If iOS pauses Hex in the background, it goes on when you're back.")
                        .font(.footnote)
                        .foregroundStyle(HexTheme.textMuted)
                        .fixedSize(horizontal: false, vertical: true)
                    Spacer(minLength: 16)
                    Button("Cancel") { controller.cancel(id) }
                        .buttonStyle(MeetingChipStyle())
                }
                .padding(.horizontal, 4)

                SettingsCard {
                    MeetingNotesField(controller: controller, id: id)
                        .padding(16)
                }
            }
            .frame(maxWidth: HexLayout.compactColumn)
            .padding(.horizontal, HexTheme.pageMargin)
            .padding(.vertical, 8)
            .frame(maxWidth: .infinity)
        }
        .scrollDismissesKeyboard(.interactively)
    }

    private func step(_ title: String, done: Bool, fraction: Double? = nil) -> some View {
        HStack(alignment: .top, spacing: 12) {
            Image(systemName: done ? "checkmark.circle.fill" : fraction == nil ? "circle" : "circle.dotted")
                .font(.body)
                .foregroundStyle(done ? HexTheme.success : fraction == nil ? HexTheme.textFaint : HexTheme.warmPearl)
                .contentTransition(.symbolEffect(.replace))
                .frame(width: 22)
            VStack(alignment: .leading, spacing: 9) {
                HStack {
                    Text(title)
                        .font(.body.weight(fraction == nil ? .regular : .medium))
                        .foregroundStyle(done || fraction != nil ? HexTheme.textBase : HexTheme.textMuted)
                    Spacer()
                    if let fraction {
                        Text(fraction, format: .percent.precision(.fractionLength(0)))
                            .font(.footnote.weight(.medium))
                            .monospacedDigit()
                            .foregroundStyle(HexTheme.textMuted)
                    }
                }
                if let fraction { MeetingProgressBar(fraction: fraction) }
            }
        }
        .accessibilityElement(children: .combine)
    }
}
