import SwiftUI

/// A meeting being recorded: its clock, its sound, the notes, and the dock under them.
struct MeetingRecordingView: View {
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Environment(\.verticalSizeClass) private var heightClass
    let controller: MeetingsController
    let id: String
    @State private var showsNotes = false
    @State private var marked = 0
    @FocusState private var typing: Bool

    private var recorder: MeetingRecorder { controller.recorder }
    private var isRecording: Bool { recorder.state == .recording }
    private var notes: String { controller.meeting(id)?.notes ?? "" }
    /// On its side, or over the keyboard: everything at half its size.
    private var isLow: Bool { typing || heightClass == .compact }

    var body: some View {
        GeometryReader { geo in
            let wide = geo.size.width >= MeetingMetric.sideBySide
            ScrollView {
                if wide {
                    HStack(alignment: .center, spacing: 24) {
                        stage(in: geo.size, wide: true)
                            .frame(maxWidth: .infinity)
                        pad(isOpen: true, canClose: false)
                            .frame(width: 300)
                    }
                    .padding(.trailing, MeetingMetric.margin)
                    .frame(maxWidth: 1_080, minHeight: geo.size.height)
                    .frame(maxWidth: .infinity)
                } else {
                    VStack(spacing: 0) {
                        // One part above the clock for two below it, where the eye lands.
                        Spacer(minLength: 4)
                        stage(in: geo.size, wide: false)
                        Spacer(minLength: 12)
                        Spacer(minLength: 0)
                        pad(isOpen: showsNotes, canClose: true)
                            .frame(maxWidth: HexLayout.compactColumn)
                            .padding(.horizontal, MeetingMetric.margin)
                            .padding(.bottom, 12)
                    }
                    .frame(maxWidth: .infinity, minHeight: geo.size.height)
                }
            }
            .scrollBounceBehavior(.basedOnSize)
            .scrollDismissesKeyboard(.interactively)
        }
        .safeAreaInset(edge: .bottom, spacing: 0) {
            MeetingDock(
                isRecording: isRecording,
                isCompact: isLow,
                pause: { if isRecording { recorder.pause() } else { controller.resume() } },
                stop: {
                    typing = false
                    controller.stop()
                },
                mark: {
                    marked += 1
                    withAnimation(HexMotion.settleAnimation(reduceMotion: reduceMotion)) {
                        controller.mark(id)
                        showsNotes = true
                    }
                }
            )
            .padding(.horizontal, MeetingMetric.margin)
            .padding(.bottom, 8)
            .frame(maxWidth: .infinity)
        }
        .toolbar {
            ToolbarItem(placement: .principal) { heading }
        }
        .animation(HexMotion.settleAnimation(reduceMotion: reduceMotion), value: typing)
        .animation(HexMotion.settleAnimation(reduceMotion: reduceMotion), value: isRecording)
        .sensoryFeedback(.impact(weight: .medium), trigger: isRecording)
        .sensoryFeedback(.impact(flexibility: .rigid, intensity: 0.8), trigger: marked)
        .onChange(of: notes.isEmpty, initial: true) { _, isEmpty in
            if !isEmpty { showsNotes = true }
        }
    }

    // MARK: Heading

    private var heading: some View {
        VStack(spacing: 3) {
            MeetingTitleField(controller: controller, id: id, style: .bar)
            HStack(spacing: 8) {
                MeetingDot(color: isRecording ? MeetingInk.live : MeetingInk.hold, size: 5.5, breathes: isRecording)
                Text(state)
                    .contentTransition(.opacity)
            }
            .font(.caption2.weight(.medium))
            .foregroundStyle(isRecording ? MeetingInk.secondary : MeetingInk.hold)
        }
        .frame(maxWidth: 250)
    }

    private var state: LocalizedStringKey {
        switch recorder.state {
        case .paused: "Paused"
        case .recording, .idle: "Recording"
        }
    }

    // MARK: Clock and sound

    private func stage(in size: CGSize, wide: Bool) -> some View {
        let wave: CGFloat = wide
            ? min(200, max(80, size.height * 0.40))
            : showsNotes ? min(190, max(100, size.height * 0.29)) : min(280, max(110, size.height * 0.38))
        return VStack(spacing: 0) {
            MeetingClock(seconds: recorder.seconds, isRunning: isRecording, size: isLow ? 46 : 78)
            if !typing || wide {
                MeetingInstrument(recorder: recorder, marks: MeetingMarks.times(in: notes), height: wave)
                    .padding(.top, isLow ? 6 : 20)
                    .transition(.opacity)
                caption
                    .padding(.top, isLow ? 6 : 14)
                    .transition(.opacity)
            }
        }
    }

    @ViewBuilder
    private var caption: some View {
        Group {
            if let problem = controller.problem(id) {
                Text(problem).foregroundStyle(MeetingInk.live)
            } else if recorder.state == .paused(.interruption) {
                Text("Another app has the microphone").foregroundStyle(MeetingInk.hold)
            } else {
                HStack(spacing: 6) {
                    Image(systemName: "lock.fill").font(.system(size: 9.5))
                    Text("On-device · Safe to lock your phone")
                }
                .foregroundStyle(MeetingInk.tertiary)
            }
        }
        .font(.footnote)
        .multilineTextAlignment(.center)
        .padding(.horizontal, MeetingMetric.margin)
    }

    // MARK: Notes

    private func pad(isOpen: Bool, canClose: Bool) -> some View {
        // Beside the clock it has the height for more.
        let lines = canClose ? typing ? 4 : 3 : 5
        return MeetingCard {
            Button {
                withAnimation(HexMotion.settleAnimation(reduceMotion: reduceMotion)) {
                    showsNotes.toggle()
                    typing = showsNotes
                }
            } label: {
                HStack(spacing: 10) {
                    Image(systemName: "square.and.pencil")
                        .font(.subheadline.weight(.medium))
                        .foregroundStyle(MeetingInk.secondary)
                        .frame(width: 20)
                    Text("Notes")
                        .font(.subheadline.weight(.medium))
                        .foregroundStyle(isOpen ? MeetingInk.secondary : MeetingInk.primary)
                    if !isOpen, let last = MeetingMarks.preview(of: notes) {
                        Text(last)
                            .font(.subheadline)
                            .foregroundStyle(MeetingInk.tertiary)
                            .lineLimit(1)
                    }
                    Spacer(minLength: 8)
                    if canClose {
                        Image(systemName: "chevron.up")
                            .font(.footnote.weight(.semibold))
                            .foregroundStyle(MeetingInk.tertiary)
                            .rotationEffect(.degrees(isOpen ? 180 : 0))
                    }
                }
                .padding(.horizontal, MeetingMetric.inset)
                .frame(minHeight: isOpen ? 44 : 52)
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .disabled(!canClose)
            .meetingDemoTarget("notes")
            .accessibilityValue(isOpen ? Text("Shown") : Text("Hidden"))
            if isOpen {
                MeetingNotesField(controller: controller, id: id, typing: $typing, minLines: lines)
                    .padding(.horizontal, MeetingMetric.inset)
                    .padding(.bottom, MeetingMetric.inset)
                    .transition(.opacity)
            }
        }
        .clipShape(RoundedRectangle(cornerRadius: MeetingMetric.cardRadius, style: .continuous))
    }
}

/// The recording's clock. Digits it hasn't reached yet are only outlined in the dark, so it
/// keeps its width from the first second to the last.
struct MeetingClock: View {
    let seconds: Int
    var isRunning = true
    var size: CGFloat = 78
    @ScaledMetric(relativeTo: .largeTitle) private var scale: CGFloat = 1
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        Text(face)
            .font(.system(size: size * min(scale, 1.35), weight: .light))
            .monospacedDigit()
            .tracking(-size * 0.028)
            .contentTransition(reduceMotion ? .identity : .numericText(value: Double(seconds)))
            .animation(reduceMotion ? nil : .snappy(duration: 0.32), value: seconds)
            .lineLimit(1)
            .minimumScaleFactor(0.6)
            .accessibilityLabel("Recorded")
            .accessibilityValue(MeetingFormat.duration(TimeInterval(seconds)))
    }

    /// `08:52`, or `1:04:18` past the hour.
    static func text(_ seconds: Int) -> String {
        let clock = HexTheme.formatLongClock(TimeInterval(seconds))
        return clock.count == 4 ? "0" + clock : clock
    }

    private var face: AttributedString {
        let text = Self.text(seconds)
        let waiting = text.prefix { $0 == "0" || $0 == ":" }.count
        var face = AttributedString(text)
        face.foregroundColor = isRunning ? MeetingInk.primary : MeetingInk.secondary
        // Always one digit to read: the last.
        let end = face.index(face.startIndex, offsetByCharacters: min(waiting, text.count - 1))
        face[face.startIndex ..< end].foregroundColor = Color.white.opacity(0.17)
        return face
    }
}

/// Pause, Stop and Mark on one piece of glass.
struct MeetingDock: View {
    let isRecording: Bool
    /// One row, without words: the keyboard is up, or the phone lies on its side.
    let isCompact: Bool
    let pause: () -> Void
    let stop: () -> Void
    let mark: () -> Void

    var body: some View {
        HStack(alignment: .top, spacing: 0) {
            control(isRecording ? "Pause" : "Resume", action: pause) {
                key {
                    if isRecording {
                        Image(systemName: "pause.fill")
                            .font(.system(size: 19, weight: .semibold))
                            .foregroundStyle(MeetingInk.primary)
                            .transition(.scale(scale: 0.6).combined(with: .opacity))
                    } else {
                        Circle()
                            .fill(MeetingInk.live.gradient)
                            .frame(width: 18, height: 18)
                            .transition(.scale(scale: 0.6).combined(with: .opacity))
                    }
                }
            }
            .meetingDemoTarget("pause")

            control("Stop & transcribe", isMain: true, action: stop) {
                MeetingStopFace(size: isCompact ? 52 : 68)
            }
            .meetingDemoTarget("stop")

            control("Mark", action: mark) {
                key {
                    Image(systemName: "bookmark.fill")
                        .font(.system(size: 17, weight: .semibold))
                        .foregroundStyle(MeetingInk.primary)
                }
            }
            .accessibilityHint("Adds the time to your notes")
            .meetingDemoTarget("mark")
        }
        .padding(.horizontal, isCompact ? 6 : 14)
        .padding(.top, isCompact ? 8 : 14)
        .padding(.bottom, isCompact ? 8 : 13)
        .frame(maxWidth: isCompact ? 300 : 420)
        .meetingGlass(in: RoundedRectangle(cornerRadius: MeetingMetric.dockRadius, style: .continuous))
    }

    private func control(
        _ title: LocalizedStringKey, isMain: Bool = false, action: @escaping () -> Void, @ViewBuilder face: () -> some View
    ) -> some View {
        Button(action: action) {
            VStack(spacing: 7) {
                face()
                    .frame(height: isCompact ? 52 : 68)
                if !isCompact {
                    Text(title)
                        .font(.caption2.weight(.medium))
                        .foregroundStyle(isMain ? MeetingInk.primary : MeetingInk.secondary)
                        .lineLimit(1)
                        .fixedSize()
                        .transition(.opacity)
                }
            }
            .frame(maxWidth: .infinity)
            .contentShape(Rectangle())
        }
        .buttonStyle(MeetingPressStyle(scale: 0.93))
        .accessibilityLabel(title)
    }

    private func key(@ViewBuilder glyph: () -> some View) -> some View {
        ZStack {
            Circle()
                .fill(LinearGradient(
                    colors: [Color.white.opacity(0.125), Color.white.opacity(0.07)], startPoint: .top, endPoint: .bottom
                ))
                .overlay { Circle().strokeBorder(.meetingEdge(strength: 1.5), lineWidth: MeetingMetric.hairline) }
            glyph()
        }
        .frame(width: isCompact ? 44 : 54, height: isCompact ? 44 : 54)
    }
}

/// Stop: a crimson block set in a turned ring.
struct MeetingStopFace: View {
    var size: CGFloat = 68

    var body: some View {
        ZStack {
            Circle()
                .fill(Color.black.opacity(0.28))
            Circle()
                .strokeBorder(
                    LinearGradient(
                        colors: [Color.white.opacity(0.62), Color.white.opacity(0.24), Color.white.opacity(0.40)],
                        startPoint: .top, endPoint: .bottom
                    ),
                    lineWidth: 2
                )
            RoundedRectangle(cornerRadius: size * 0.115, style: .continuous)
                .fill(LinearGradient(
                    colors: [
                        Color(.displayP3, red: 0.985, green: 0.400, blue: 0.360),
                        Color(.displayP3, red: 0.850, green: 0.235, blue: 0.225),
                    ],
                    startPoint: .top, endPoint: .bottom
                ))
                .overlay {
                    RoundedRectangle(cornerRadius: size * 0.115, style: .continuous)
                        .strokeBorder(
                            LinearGradient(colors: [Color.white.opacity(0.55), .clear], startPoint: .top, endPoint: .center),
                            lineWidth: 0.75
                        )
                }
                .frame(width: size * 0.40, height: size * 0.40)
                .shadow(color: MeetingInk.live.opacity(0.42), radius: 9)
        }
        .frame(width: size, height: size)
    }
}
