import SwiftUI

/// One meeting on one screen: it records, is transcribed, and becomes its transcript in place.
struct MeetingView: View {
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    let controller: MeetingsController
    let id: String
    /// Beside the list in a wide window, rather than pushed over it.
    var isPane = false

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
            switch step {
            case .recording:
                MeetingRecordingView(controller: controller, id: id).transition(.opacity)
            case .working:
                MeetingWorkingView(controller: controller, id: id).transition(.opacity)
            case .transcript:
                MeetingTranscriptView(controller: controller, id: id, isPane: isPane).transition(.opacity)
            case .gone:
                Color.clear
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        // Behind the stack, not in it: a step on its way out is drawn under its siblings, and would
        // be gone at once instead of fading.
        .background { HexTheme.bgDeep.ignoresSafeArea() }
        .animation(reduceMotion ? HexMotion.reducedFade : .smooth(duration: 0.42), value: step)
        .navigationBarTitleDisplayMode(.inline)
        .meetingPage()
    }
}

/// The meeting's title, changed by tapping it.
struct MeetingTitleField: View {
    enum Style {
        /// At the head of a page, over as many as three lines.
        case page
        /// In the middle of the bar.
        case bar
    }

    let controller: MeetingsController
    let id: String
    let style: Style
    @State private var draft: String
    @FocusState private var editing: Bool

    init(controller: MeetingsController, id: String, style: Style = .page) {
        self.controller = controller
        self.id = id
        self.style = style
        // There from the first frame, so the bar makes room for all of it.
        _draft = State(initialValue: controller.meeting(id)?.manifest.title ?? "")
    }

    var body: some View {
        Group {
            switch style {
            case .page:
                TextField("Title", text: $draft, axis: .vertical)
                    .font(.title.weight(.bold))
                    .tracking(-0.5)
                    .lineLimit(1 ... 3)
            case .bar:
                // The words take the room they need, so the pencil stays beside them.
                HStack(spacing: 5) {
                    Text(draft.isEmpty ? " " : draft)
                        .lineLimit(1)
                        .opacity(0)
                        .frame(minWidth: 60)
                        .overlay {
                            TextField("Title", text: $draft)
                                .multilineTextAlignment(.center)
                        }
                    Image(systemName: "pencil")
                        .font(.system(size: 11, weight: .semibold))
                        .foregroundStyle(MeetingInk.tertiary)
                        .opacity(editing ? 0 : 1)
                        .accessibilityHidden(true)
                }
                .padding(.leading, 16)
                .font(.headline)
            }
        }
        .foregroundStyle(MeetingInk.primary)
        .tint(HexTheme.warmPearl)
        .submitLabel(.done)
        .focused($editing)
        .onSubmit { editing = false }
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
