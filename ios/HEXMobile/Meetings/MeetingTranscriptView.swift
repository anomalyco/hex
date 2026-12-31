import SwiftUI

/// A finished meeting: who said what, the notes, and what to do with them.
struct MeetingTranscriptView: View {
    @Environment(\.dismiss) private var dismiss
    @Environment(\.horizontalSizeClass) private var sizeClass
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    let controller: MeetingsController
    let id: String
    @State private var section = Section.transcript
    @State private var renaming: MeetingSpeaker?
    @State private var confirming: Confirmation?
    @State private var copied = false

    private enum Section: Hashable, CaseIterable {
        case transcript, notes

        var label: String {
            switch self {
            case .transcript: String(localized: "Transcript")
            case .notes: String(localized: "Notes")
            }
        }
    }

    private enum Confirmation: Identifiable {
        case delete, deleteAudio, transcribe
        var id: Self { self }
    }

    var body: some View {
        if let meeting = controller.meeting(id) {
            ScrollView {
                VStack(alignment: .leading, spacing: 20) {
                    header(meeting)
                    cards(meeting)
                    if sizeClass == .regular, !meeting.canRecover {
                        HStack(alignment: .top, spacing: 28) {
                            transcript(meeting)
                                .frame(maxWidth: .infinity, alignment: .leading)
                            notes
                                .frame(width: 280)
                        }
                    } else if meeting.canRecover {
                        // Nothing to read yet, so nothing to switch to.
                        notes
                    } else {
                        SettingsSegments(items: Section.allCases, selected: section, label: \.label) { section = $0 }
                        switch section {
                        case .transcript: transcript(meeting)
                        case .notes: notes
                        }
                    }
                }
                .frame(maxWidth: sizeClass == .regular ? 980 : HexLayout.compactColumn)
                .padding(.horizontal, HexTheme.pageMargin)
                .padding(.top, 4)
                .padding(.bottom, 40)
                .frame(maxWidth: .infinity)
            }
            .scrollDismissesKeyboard(.interactively)
            .toolbar { toolbar(meeting) }
            .sheet(item: $renaming) { speaker in
                MeetingRenameSheet(controller: controller, meeting: meeting, speaker: speaker)
            }
            .confirmationDialog(
                title(of: confirming),
                isPresented: Binding(get: { confirming != nil }, set: { if !$0 { confirming = nil } }),
                titleVisibility: .visible,
                presenting: confirming
            ) { choice in
                confirmButton(choice)
            } message: { choice in
                confirmMessage(choice, meeting)
            }
            #if DEBUG
            .onChange(of: MeetingsDirector.shared.renaming) { _, speaker in
                renaming = meeting.manifest.speaker(speaker)
            }
            #endif
        }
    }

    // MARK: Header

    private func header(_ meeting: Meeting) -> some View {
        VStack(alignment: .leading, spacing: 8) {
            MeetingTitleField(controller: controller, id: id)
            Text(facts(meeting))
                .font(.subheadline)
                .monospacedDigit()
                .foregroundStyle(HexTheme.textMuted)
            if controller.sync.isOn, meeting.manifest.status == .complete {
                syncChip(meeting)
            }
        }
    }

    private func facts(_ meeting: Meeting) -> String {
        let date = meeting.manifest.createdAt
        var facts = ["\(MeetingFormat.day(date)), \(MeetingFormat.time(date))"]
        if meeting.manifest.durationMS != nil { facts.append(MeetingFormat.duration(meeting.manifest.duration)) }
        if meeting.isLabelled { facts.append(MeetingFormat.speakers(meeting.manifest.speakers.count)) }
        return facts.joined(separator: " · ")
    }

    private func syncChip(_ meeting: Meeting) -> some View {
        HStack(spacing: 6) {
            if case .failed = controller.sync.state {
                Image(systemName: "exclamationmark.circle").foregroundStyle(HexTheme.warmMic)
                Text("Not synced yet")
            } else if meeting.synced == nil {
                Image(systemName: "arrow.triangle.2.circlepath")
                Text("Syncing…")
            } else {
                Image(systemName: "laptopcomputer")
                Text("Synced to \(controller.sync.name ?? "")")
            }
        }
        .font(.footnote.weight(.medium))
        .foregroundStyle(HexTheme.textMuted)
        .padding(.horizontal, 10)
        .frame(minHeight: 26)
        .background(Color.white.opacity(0.06), in: Capsule())
    }

    // MARK: Cards

    @ViewBuilder
    private func cards(_ meeting: Meeting) -> some View {
        if let problem = controller.problem(id) {
            MeetingProblemCard(message: problem) {
                Button("OK") { controller.dismissProblem(id) }
                    .buttonStyle(MeetingChipStyle())
            }
        }
        if case .labeling(let fraction) = controller.stage(id) {
            SettingsCard {
                VStack(alignment: .leading, spacing: 10) {
                    HStack {
                        Text("Labeling speakers…")
                            .font(.subheadline.weight(.medium))
                            .foregroundStyle(HexTheme.textBase)
                        Spacer()
                        Button("Cancel") { controller.cancel(id) }
                            .buttonStyle(MeetingChipStyle())
                    }
                    MeetingProgressBar(fraction: fraction)
                }
                .padding(14)
            }
        } else if meeting.canRecover {
            card(
                title: meeting.manifest.status == .failed ? String(localized: "Not transcribed yet") : String(localized: "Interrupted"),
                detail: String(localized: "The recording is safe on this iPhone.")
            ) {
                Button("Transcribe") { controller.transcribe(id) }
                    .buttonStyle(MeetingChipStyle())
            }
        } else if !meeting.isLabelled, meeting.hasAudio, !meeting.lines.isEmpty {
            labelCard
        }
    }

    /// Quiet: the transcript is whole without it.
    @ViewBuilder
    private var labelCard: some View {
        switch controller.diarizer.state {
        case .ready:
            card(title: String(localized: "Label speakers"), detail: String(localized: "Tell the voices apart, on this iPhone")) {
                Button("Label") { controller.labelSpeakers(id) }
                    .buttonStyle(MeetingChipStyle())
            }
        case .downloading(let fraction):
            card(title: String(localized: "Label speakers"), detail: String(localized: "Downloading…")) {
                MeetingProgressBar(fraction: fraction).frame(width: 90)
            }
        case .preparing:
            card(title: String(localized: "Label speakers"), detail: String(localized: "Getting ready…")) {
                ProgressView()
            }
        case .idle, .failed:
            card(
                title: String(localized: "Label speakers"),
                detail: String(localized: "A \(KeyboardParakeetDownload.format(MeetingDiarizerModel.downloadBytes)) download tells the voices apart")
            ) {
                Button("Get") { controller.diarizer.download() }
                    .buttonStyle(MeetingChipStyle())
            }
        }
    }

    private func card(title: String, detail: String, @ViewBuilder action: () -> some View) -> some View {
        SettingsCard {
            HStack(spacing: 12) {
                SettingsRowLabel(title: title, detail: detail)
                Spacer(minLength: 8)
                action()
            }
            .padding(.horizontal, 16)
            .padding(.vertical, 12)
        }
    }

    // MARK: Transcript and notes

    @ViewBuilder
    private func transcript(_ meeting: Meeting) -> some View {
        if meeting.lines.isEmpty {
            if !meeting.canRecover {
                Text("Nobody said anything Hex could write down.")
                    .font(.subheadline)
                    .foregroundStyle(HexTheme.textMuted)
                    .frame(maxWidth: .infinity)
                    .padding(.vertical, 40)
            }
        } else {
            LazyVStack(alignment: .leading, spacing: 0) {
                ForEach(Array(meeting.lines.enumerated()), id: \.offset) { index, line in
                    let continues = index > 0 && meeting.lines[index - 1].speaker == line.speaker
                    MeetingLineView(line: line, speaker: meeting.manifest.speaker(line.speaker), continues: continues) {
                        renaming = $0
                    }
                    .padding(.top, index == 0 ? 0 : continues && meeting.isLabelled ? 12 : 22)
                }
            }
        }
    }

    private var notes: some View {
        SettingsCard {
            VStack(alignment: .leading, spacing: 8) {
                if sizeClass == .regular {
                    Text("Notes")
                        .font(.subheadline.weight(.medium))
                        .foregroundStyle(HexTheme.textMuted)
                }
                MeetingNotesField(controller: controller, id: id, minLines: 8)
            }
            .padding(16)
        }
    }

    // MARK: Actions

    @ToolbarContentBuilder
    private func toolbar(_ meeting: Meeting) -> some ToolbarContent {
        if !meeting.lines.isEmpty {
            ToolbarItem(placement: .topBarTrailing) {
                ShareLink(item: meeting.markdown, subject: Text(meeting.manifest.title)) {
                    Image(systemName: "square.and.arrow.up")
                }
                .accessibilityLabel("Share")
            }
        }
        ToolbarItem(placement: .topBarTrailing) {
            Menu {
                if !meeting.lines.isEmpty {
                    Button(copied ? "Copied" : "Copy", systemImage: copied ? "checkmark" : "doc.on.doc") {
                        UIPasteboard.general.string = meeting.markdown
                        copied = true
                    }
                }
                if meeting.hasAudio, controller.stage(id) == nil {
                    if !meeting.lines.isEmpty, controller.diarizer.isReady {
                        Button(
                            meeting.isLabelled ? "Label speakers again" : "Label speakers",
                            systemImage: "person.2"
                        ) { controller.labelSpeakers(id) }
                    }
                    if !meeting.lines.isEmpty {
                        Button("Transcribe again", systemImage: "arrow.clockwise") { confirming = .transcribe }
                    }
                    SwiftUI.Section {
                        Button(
                            "Delete audio (\(KeyboardParakeetDownload.format(meeting.audioBytes)))",
                            systemImage: "waveform.slash", role: .destructive
                        ) { confirming = .deleteAudio }
                    }
                }
                Button("Delete meeting", systemImage: "trash", role: .destructive) { confirming = .delete }
            } label: {
                Image(systemName: "ellipsis")
            }
            .accessibilityLabel("More")
        }
    }

    private func title(of choice: Confirmation?) -> LocalizedStringKey {
        switch choice {
        case .delete, nil: "Delete this meeting?"
        case .deleteAudio: "Delete the audio?"
        case .transcribe: "Transcribe again?"
        }
    }

    @ViewBuilder
    private func confirmButton(_ choice: Confirmation) -> some View {
        switch choice {
        case .delete:
            Button("Delete meeting", role: .destructive) {
                dismiss()
                controller.delete(id)
            }
        case .deleteAudio:
            Button("Delete audio", role: .destructive) { controller.deleteAudio(id) }
        case .transcribe:
            Button("Transcribe again") { controller.transcribe(id) }
        }
    }

    @ViewBuilder
    private func confirmMessage(_ choice: Confirmation, _ meeting: Meeting) -> some View {
        switch choice {
        case .delete: MeetingDeleteMessage(meeting: meeting)
        case .deleteAudio: Text("The transcript stays. Its speakers can't be labeled again without the audio.")
        case .transcribe: Text("The new transcript replaces this one, and its speaker names.")
        }
    }
}

/// What one person said, under their name and the time.
private struct MeetingLineView: View {
    let line: MeetingLine
    let speaker: MeetingSpeaker?
    let continues: Bool
    let rename: (MeetingSpeaker) -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 5) {
            HStack(alignment: .firstTextBaseline, spacing: 8) {
                if let speaker, !continues {
                    Button { rename(speaker) } label: {
                        Text(speaker.name)
                            .font(.subheadline.weight(.semibold))
                            .foregroundStyle(MeetingPalette.color(speaker))
                            .contentTransition(.opacity)
                            .padding(.vertical, 6)
                            .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .padding(.vertical, -6)
                    .accessibilityHint("Renames this speaker")
                    .meetingDemoTarget("speaker-\(speaker.id)")
                }
                Text(MeetingMarkdown.clock(line.startMS))
                    .font(.footnote)
                    .monospacedDigit()
                    .foregroundStyle(HexTheme.textMuted)
            }
            Text(line.text)
                .font(.body)
                .lineSpacing(4)
                .foregroundStyle(HexTheme.textBase)
                .textSelection(.enabled)
                .frame(maxWidth: .infinity, alignment: .leading)
        }
    }
}

/// Who a voice belongs to. Every line they said follows.
private struct MeetingRenameSheet: View {
    @Environment(\.dismiss) private var dismiss
    let controller: MeetingsController
    let meeting: Meeting
    let speaker: MeetingSpeaker
    @State private var name = ""
    @FocusState private var typing: Bool

    /// `You`, then the names given in other meetings, newest first, without the ones taken here.
    private var suggestions: [String] {
        let taken = Set(meeting.manifest.speakers.filter { $0.id != speaker.id }.map(\.name))
        let known = controller.meetings.flatMap(\.manifest.speakers).filter { $0.from == .user }.map(\.name)
        var seen = taken
        return ([MeetingSpeakerName.you] + known).filter { seen.insert($0).inserted }.prefix(8).map { $0 }
    }

    /// Something they said, to know them by.
    private var quote: String? {
        meeting.lines.filter { $0.speaker == speaker.id }.max { min($0.text.count, 160) < min($1.text.count, 160) }?.text
    }

    var body: some View {
        NavigationStack {
            VStack(alignment: .leading, spacing: 16) {
                TextField(speaker.renamed("").name, text: $name)
                    .font(.title3)
                    .foregroundStyle(HexTheme.textBase)
                    .tint(MeetingPalette.color(speaker))
                    .textContentType(.name)
                    .textInputAutocapitalization(.words)
                    .autocorrectionDisabled()
                    .submitLabel(.done)
                    .focused($typing)
                    .onSubmit(save)
                    .padding(.horizontal, 14)
                    .frame(minHeight: 52)
                    .background(HexTheme.layer02, in: RoundedRectangle(cornerRadius: 14, style: .continuous))

                ScrollView(.horizontal) {
                    HStack(spacing: 8) {
                        ForEach(suggestions, id: \.self) { suggestion in
                            Button(suggestion) {
                                name = suggestion
                                save()
                            }
                            .buttonStyle(MeetingChipStyle())
                        }
                    }
                }
                .scrollIndicators(.hidden)
                .scrollClipDisabled()

                if let quote {
                    Text(verbatim: "“\(quote)”")
                        .font(.subheadline)
                        .foregroundStyle(HexTheme.textMuted)
                        .lineLimit(3)
                }
                Spacer(minLength: 0)
            }
            .padding(.horizontal, HexTheme.pageMargin)
            .padding(.top, 8)
            .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
            .background(HexTheme.layer01.ignoresSafeArea())
            .navigationTitle("Who is this?")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button("Cancel") { dismiss() } }
                ToolbarItem(placement: .confirmationAction) { Button("Save", action: save) }
            }
        }
        .presentationDetents([.height(264)])
        .presentationBackground(HexTheme.layer01)
        .preferredColorScheme(.dark)
        .tint(HexTheme.textBase)
        .onAppear {
            if speaker.from != .voice { name = speaker.name }
            typing = true
        }
        #if DEBUG
        .onChange(of: MeetingsDirector.shared.typed) { _, typed in name = typed }
        .onChange(of: MeetingsDirector.shared.renaming) { _, speaker in
            if speaker == nil { save() }
        }
        #endif
    }

    private func save() {
        controller.rename(speaker: speaker.id, to: name, in: meeting.id)
        dismiss()
    }
}
