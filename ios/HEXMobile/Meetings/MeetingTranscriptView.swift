import SwiftUI

/// A finished meeting: who said what, the notes, and what to do with them.
struct MeetingTranscriptView: View {
    @Environment(\.dismiss) private var dismiss
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Environment(\.verticalSizeClass) private var heightClass
    let controller: MeetingsController
    let id: String
    /// Beside the list, where leaving a deleted meeting is the list's to do.
    var isPane = false
    @State private var section = Section.transcript
    @State private var renaming: MeetingSpeaker?
    @State private var confirming: Confirmation?
    @State private var player = MeetingPlayer()
    @State private var copies = 0
    @State private var showsCopied = false
    @State private var finding = false
    @State private var query = ""
    @State private var found = 0
    @State private var width: CGFloat = 0
    /// The page's own title has scrolled away, so the bar says it.
    @State private var isPastTitle = false
    @FocusState private var typing: Bool

    private enum Section: Hashable, CaseIterable {
        case transcript, notes
    }

    private enum Confirmation: Identifiable {
        case delete, deleteAudio, transcribe
        var id: Self { self }
    }

    private var isWide: Bool { width >= MeetingMetric.sideBySide }
    /// An iPhone on its side: the title moves up between the bar's buttons, to leave room to read.
    private var isLow: Bool { heightClass == .compact }

    var body: some View {
        if let meeting = controller.meeting(id) {
            page(meeting)
                .toolbar { toolbar(meeting) }
                .overlay(alignment: .bottom) { floating(meeting) }
                .overlay(alignment: .bottom) {
                    // Clear of the title and the words, just over the player.
                    copiedToast.padding(.bottom, finding || showsPlayer(meeting) ? 78 : 16)
                }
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
                .sensoryFeedback(.success, trigger: copies)
                .onDisappear { player.stop() }
                .onChange(of: meeting.hasAudio) { _, has in
                    if !has { player.stop() }
                }
                #if DEBUG
                .onChange(of: MeetingsDirector.shared.renaming) { _, speaker in
                    renaming = meeting.manifest.speaker(speaker)
                }
                .onChange(of: MeetingsDirector.shared.showsNotes, initial: true) { _, shows in
                    withAnimation(.smooth(duration: 0.32)) { section = shows ? .notes : .transcript }
                }
                .onAppear {
                    guard MeetingsFixture.scene == "detail-find" else { return }
                    query = "Thursday"
                    finding = true
                }
                #endif
        }
    }

    // MARK: Page

    private func page(_ meeting: Meeting) -> some View {
        let shares = MeetingTalk.shares(meeting)
        return ScrollViewReader { proxy in
            ScrollView {
                VStack(alignment: .leading, spacing: 0) {
                    header(meeting)
                    if meeting.isLabelled, !shares.isEmpty {
                        MeetingSpeakerOverview(
                            meeting: meeting, shares: shares,
                            position: player.hasPlace ? player.time / max(1, meeting.manifest.duration) : nil,
                            seek: meeting.hasAudio ? { player.seek(to: $0 * meeting.manifest.duration) } : nil,
                            rename: { renaming = $0 }
                        )
                        .padding(.top, 18)
                    }
                    cards(meeting)
                    if meeting.canRecover {
                        // Nothing to read yet, so nothing to switch to.
                        MeetingNotesCard(controller: controller, id: id, minLines: 6)
                            .padding(.top, 14)
                    } else if isWide {
                        HStack(alignment: .top, spacing: 28) {
                            transcript(meeting)
                                .frame(maxWidth: 640, alignment: .leading)
                            Rectangle()
                                .fill(Color.white.opacity(0.08))
                                .frame(width: MeetingMetric.hairline)
                            notesColumn(meeting)
                                .frame(width: 270)
                        }
                        .padding(.top, 24)
                    } else {
                        MeetingSwitcher(
                            isNotes: section == .notes,
                            hasNotes: !meeting.notes.isEmpty
                        ) { isNotes in
                            withAnimation(reduceMotion ? HexMotion.reducedFade : .spring(duration: 0.34, bounce: 0)) {
                                section = isNotes ? .notes : .transcript
                            }
                        }
                        .padding(.top, 20)
                        ZStack(alignment: .top) {
                            switch section {
                            case .transcript:
                                transcript(meeting)
                                    .transition(slide(from: -14))
                            case .notes:
                                notesColumn(meeting)
                                    .transition(slide(from: 14))
                            }
                        }
                        .padding(.top, 22)
                    }
                }
                .frame(maxWidth: isWide ? 990 : HexLayout.wideColumn)
                .padding(.horizontal, MeetingMetric.margin + (width >= 500 ? 8 : 0))
                // Clear of the back button it now stands beside.
                .padding(.leading, isLow && !isPane ? 24 : 0)
                .padding(.top, isLow ? -46 : 2)
                .padding(.bottom, meeting.hasAudio || finding ? 104 : 40)
                .frame(maxWidth: .infinity)
            }
            .scrollDismissesKeyboard(.interactively)
            .onGeometryChange(for: CGFloat.self) { $0.size.width } action: { width = $0 }
            .onScrollGeometryChange(for: Bool.self) { $0.contentOffset.y + $0.contentInsets.top > 38 } action: { _, past in
                withAnimation(.easeOut(duration: 0.18)) { isPastTitle = past }
            }
            .onChange(of: found) { _, _ in show(meeting, proxy) }
            .onChange(of: query) { _, _ in
                found = 0
                show(meeting, proxy)
            }
        }
    }

    private func slide(from x: CGFloat) -> AnyTransition {
        reduceMotion ? .opacity : .opacity.combined(with: .offset(x: x))
    }

    // MARK: Header

    private func header(_ meeting: Meeting) -> some View {
        let isSyncing = controller.sync.isOn && meeting.manifest.status == .complete
        return VStack(alignment: .leading, spacing: 5) {
            MeetingTitleField(controller: controller, id: id)
                .padding(.trailing, isLow ? 110 : 0)
            HStack(alignment: .firstTextBaseline, spacing: 14) {
                Text(facts(meeting))
                    .font(.subheadline)
                    .monospacedDigit()
                    .foregroundStyle(MeetingInk.secondary)
                    .lineLimit(isLow ? 1 : 2)
                if isLow, isSyncing { syncLine(meeting) }
            }
            if !isLow, isSyncing { syncLine(meeting) }
        }
    }

    private func facts(_ meeting: Meeting) -> String {
        var facts = [MeetingFormat.when(meeting.manifest.createdAt)]
        if meeting.manifest.durationMS != nil { facts.append(MeetingFormat.duration(meeting.manifest.duration)) }
        if meeting.isLabelled { facts.append(MeetingFormat.speakers(meeting.manifest.speakers.count)) }
        return facts.joined(separator: " · ")
    }

    private func syncLine(_ meeting: Meeting) -> some View {
        NavigationLink(value: HomeRoute.meetings(.settings)) {
            HStack(alignment: .firstTextBaseline, spacing: 5) {
                if case .failed = controller.sync.state {
                    Image(systemName: "exclamationmark.circle").foregroundStyle(MeetingInk.hold)
                    Text("Not synced yet")
                } else if meeting.synced == nil {
                    MeetingProgressRing(fraction: nil, size: 10, line: 1.25)
                    Text("Syncing…")
                } else {
                    Image(systemName: "checkmark").font(.system(size: 9.5, weight: .bold))
                    Text("Synced to \(controller.sync.name ?? "")")
                }
            }
            .font(.footnote)
            .foregroundStyle(MeetingInk.tertiary)
            .contentTransition(.opacity)
            .contentShape(Rectangle().inset(by: -8))
        }
        .buttonStyle(MeetingPressStyle(scale: 0.98))
        .animation(.smooth(duration: 0.25), value: meeting.synced)
    }

    // MARK: Cards

    @ViewBuilder
    private func cards(_ meeting: Meeting) -> some View {
        // Each brings its own room above it, so without one there is none.
        Group {
            if let problem = controller.problem(id) {
                MeetingProblemCard(message: problem) {
                    Button("OK") { controller.dismissProblem(id) }
                        .buttonStyle(MeetingChipStyle())
                }
            }
            if case .labeling(let fraction) = controller.stage(id) {
                MeetingCard {
                    HStack(spacing: 12) {
                        MeetingProgressRing(fraction: fraction, size: 20)
                        Text("Labeling speakers…")
                            .font(.subheadline.weight(.medium))
                            .foregroundStyle(MeetingInk.primary)
                        Spacer(minLength: 8)
                        Button("Cancel") { controller.cancel(id) }
                            .buttonStyle(MeetingChipStyle())
                    }
                    .padding(.leading, MeetingMetric.inset)
                    .padding(.trailing, 12)
                    .padding(.vertical, 12)
                }
            } else if meeting.canRecover {
                card(
                    title: meeting.manifest.status == .failed ? String(localized: "Not transcribed yet") : String(localized: "Recording interrupted"),
                    detail: String(localized: "The audio is safe on this iPhone.")
                ) {
                    MeetingDot(color: MeetingInk.hold, size: 7)
                } action: {
                    Button("Transcribe") { controller.transcribe(id) }
                        .buttonStyle(MeetingChipStyle(prominent: true))
                }
            } else if !meeting.isLabelled, meeting.hasAudio, !meeting.lines.isEmpty {
                labelCard
            }
        }
        .padding(.top, 16)
    }

    /// Quiet: the transcript is whole without it.
    @ViewBuilder
    private var labelCard: some View {
        let title = String(localized: "See who said what")
        switch controller.diarizer.state {
        case .ready:
            card(title: title, detail: String(localized: "Tells the voices apart, on this iPhone")) { voices } action: {
                Button("Label speakers") { controller.labelSpeakers(id) }
                    .buttonStyle(MeetingChipStyle())
            }
        case .downloading(let fraction):
            card(title: title, detail: String(localized: "Downloading…")) { voices } action: {
                MeetingProgressRing(fraction: fraction, size: 20)
                    .padding(.trailing, 6)
            }
        case .preparing:
            card(title: title, detail: String(localized: "Getting ready…")) { voices } action: {
                MeetingProgressRing(fraction: nil, size: 20)
                    .padding(.trailing, 6)
            }
        case .idle, .failed:
            card(
                title: title,
                detail: String(localized: "Speaker labels · \(KeyboardParakeetDownload.format(MeetingDiarizerModel.downloadBytes))")
            ) { voices } action: {
                Button("Get") { controller.diarizer.download() }
                    .buttonStyle(MeetingChipStyle())
            }
        }
    }

    /// Three voices nobody has told apart yet.
    private var voices: some View {
        HStack(spacing: 3.5) {
            ForEach(1 ..< 4) { number in
                Circle()
                    .fill(MeetingPalette.color(.voice(number)))
                    .frame(width: 6, height: 6)
            }
        }
        .accessibilityHidden(true)
    }

    private func card(
        title: String, detail: String, @ViewBuilder icon: () -> some View, @ViewBuilder action: () -> some View
    ) -> some View {
        MeetingCard {
            HStack(spacing: 13) {
                icon()
                VStack(alignment: .leading, spacing: 2) {
                    Text(title)
                        .font(.subheadline.weight(.medium))
                        .foregroundStyle(MeetingInk.primary)
                    Text(detail)
                        .font(.footnote)
                        .foregroundStyle(MeetingInk.secondary)
                }
                Spacer(minLength: 8)
                action()
            }
            .padding(.leading, MeetingMetric.inset)
            .padding(.trailing, 12)
            .padding(.vertical, 12)
        }
    }

    // MARK: Transcript

    @ViewBuilder
    private func transcript(_ meeting: Meeting) -> some View {
        if meeting.lines.isEmpty {
            Text("Nobody said anything Hex could write down.")
                .font(.subheadline)
                .foregroundStyle(MeetingInk.secondary)
                .frame(maxWidth: .infinity)
                .padding(.vertical, 48)
        } else {
            let matches = finding ? MeetingFind.matches(query, in: meeting.lines) : []
            let current = matches.indices.contains(found) ? matches[found] : nil
            let playing = player.isPlaying ? MeetingTalk.line(at: Int64(player.time * 1000), in: meeting.lines) : nil
            LazyVStack(alignment: .leading, spacing: 0) {
                ForEach(Array(meeting.lines.enumerated()), id: \.offset) { index, line in
                    let continues = index > 0 && line.speaker != nil && meeting.lines[index - 1].speaker == line.speaker
                    MeetingTurnView(
                        line: line, speaker: meeting.manifest.speaker(line.speaker), continues: continues,
                        isPlaying: playing == index,
                        query: finding ? query : "",
                        current: current?.line == index ? current?.order : nil,
                        rename: { renaming = $0 },
                        play: meeting.hasAudio ? { play(from: Double(line.startMS) / 1000) } : nil
                    )
                    .padding(.top, index == 0 ? 0 : continues ? 12 : 24)
                    .id(index)
                }
            }
        }
    }

    // MARK: Notes

    private func notesColumn(_ meeting: Meeting) -> some View {
        VStack(alignment: .leading, spacing: 12) {
            if isWide {
                Text("Notes")
                    .font(.footnote.weight(.semibold))
                    .foregroundStyle(MeetingInk.tertiary)
            }
            MeetingNotesField(
                controller: controller, id: id, typing: $typing, minLines: 8,
                play: meeting.hasAudio ? { play(from: $0) } : nil
            )
        }
    }

    // MARK: Listening

    private func play(from seconds: TimeInterval? = nil) {
        guard controller.canListen(id) else { return }
        if !player.play(controller.folder.audio(id), from: seconds) {
            controller.report(String(localized: "Hex couldn't play this recording."), id)
        }
    }

    // MARK: Over the page

    private func showsPlayer(_ meeting: Meeting) -> Bool {
        meeting.hasAudio && !meeting.lines.isEmpty && renaming == nil && !typing
    }

    @ViewBuilder
    private func floating(_ meeting: Meeting) -> some View {
        Group {
            if finding {
                let matches = MeetingFind.matches(query, in: meeting.lines).count
                MeetingFindBar(query: $query, current: matches == 0 ? 0 : found + 1, total: matches) { step in
                    guard matches > 0 else { return }
                    found = (found + step + matches) % matches
                } close: {
                    withAnimation(HexMotion.settleAnimation(reduceMotion: reduceMotion)) { finding = false }
                    query = ""
                }
            } else if showsPlayer(meeting) {
                MeetingPlayerBar(player: player, duration: meeting.manifest.duration) {
                    if player.isPlaying { player.pause() } else { play() }
                }
            }
        }
        .padding(.horizontal, MeetingMetric.margin)
        .padding(.top, isLow ? 24 : 44)
        .padding(.bottom, isLow ? 0 : 8)
        .frame(maxWidth: .infinity)
        .meetingBottomFade()
    }

    private var copiedToast: some View {
        HStack(spacing: 7) {
            Image(systemName: "checkmark")
                .font(.footnote.weight(.bold))
            Text("Copied")
                .font(.subheadline.weight(.medium))
        }
        .foregroundStyle(MeetingInk.primary)
        .padding(.horizontal, 18)
        .frame(height: 40)
        .meetingGlass(in: Capsule())
        .opacity(showsCopied ? 1 : 0)
        .offset(y: showsCopied || reduceMotion ? 0 : 12)
        .animation(.spring(duration: 0.32, bounce: 0), value: showsCopied)
        .accessibilityHidden(!showsCopied)
        .allowsHitTesting(false)
        .task(id: copies) {
            guard copies > 0 else { return }
            showsCopied = true
            AccessibilityNotification.Announcement(String(localized: "Copied")).post()
            try? await Task.sleep(for: .seconds(1.5))
            if !Task.isCancelled { showsCopied = false }
        }
    }

    private func show(_ meeting: Meeting, _ proxy: ScrollViewProxy) {
        let matches = MeetingFind.matches(query, in: meeting.lines)
        guard finding, matches.indices.contains(found) else { return }
        if !isWide { section = .transcript }
        withAnimation(reduceMotion ? nil : .smooth(duration: 0.3)) { proxy.scrollTo(matches[found].line, anchor: .center) }
    }

    // MARK: Actions

    @ToolbarContentBuilder
    private func toolbar(_ meeting: Meeting) -> some ToolbarContent {
        if !isPane {
            ToolbarItem(placement: .principal) {
                Text(meeting.manifest.title)
                    .font(.headline)
                    .lineLimit(1)
                    .foregroundStyle(MeetingInk.primary)
                    .opacity(isPastTitle ? 1 : 0)
                    .offset(y: isPastTitle || reduceMotion ? 0 : 5)
                    .accessibilityHidden(!isPastTitle)
            }
        }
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
                    Button("Copy", systemImage: "doc.on.doc") {
                        UIPasteboard.general.string = meeting.markdown
                        copies += 1
                    }
                    Button("Find in transcript", systemImage: "magnifyingglass") {
                        withAnimation(HexMotion.settleAnimation(reduceMotion: reduceMotion)) {
                            section = .transcript
                            finding = true
                        }
                    }
                }
                if meeting.hasAudio, controller.stage(id) == nil {
                    SwiftUI.Section {
                        if !meeting.lines.isEmpty, controller.diarizer.isReady {
                            Button(
                                meeting.isLabelled ? "Label speakers again" : "Label speakers",
                                systemImage: "person.2"
                            ) { controller.labelSpeakers(id) }
                        }
                        if !meeting.lines.isEmpty {
                            Button("Transcribe again", systemImage: "arrow.clockwise") { confirming = .transcribe }
                        }
                    }
                }
                SwiftUI.Section {
                    if meeting.hasAudio, controller.stage(id) == nil {
                        Button(
                            "Delete audio (\(KeyboardParakeetDownload.format(meeting.audioBytes)))",
                            systemImage: "waveform.slash", role: .destructive
                        ) { confirming = .deleteAudio }
                    }
                    Button("Delete meeting", systemImage: "trash", role: .destructive) { confirming = .delete }
                }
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
                if !isPane { dismiss() }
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
