import SwiftUI

/// Every meeting, newest first, with Record within a thumb's reach.
struct MeetingsListView: View {
    @Environment(\.horizontalSizeClass) private var sizeClass
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    let controller: MeetingsController
    @State private var query = ""
    @State private var deleting: Meeting?

    private var shown: [Meeting] {
        let past = controller.meetings.filter { $0.id != controller.activeID }
        return query.isEmpty ? past : past.filter { $0.matches(query) }
    }

    var body: some View {
        content
            .background(HexTheme.bgDeep.ignoresSafeArea())
            .navigationTitle("Meetings")
            .navigationBarTitleDisplayMode(.inline)
            .toolbarBackground(HexTheme.bgDeep, for: .navigationBar)
            .toolbar {
                ToolbarItem(placement: .topBarTrailing) {
                    NavigationLink(value: HomeRoute.meetings(.settings)) {
                        Image(systemName: "gearshape")
                    }
                    .accessibilityLabel("Meetings settings")
                }
            }
            .safeAreaInset(edge: .bottom, spacing: 0) {
                if controller.activeID == nil { recordBar }
            }
            .confirmationDialog(
                "Delete “\(deleting?.manifest.title ?? "")”?",
                isPresented: Binding(get: { deleting != nil }, set: { if !$0 { deleting = nil } }),
                titleVisibility: .visible,
                presenting: deleting
            ) { meeting in
                Button("Delete meeting", role: .destructive) {
                    withAnimation(HexMotion.settleAnimation(reduceMotion: reduceMotion)) { controller.delete(meeting.id) }
                }
            } message: { meeting in
                MeetingDeleteMessage(meeting: meeting)
            }
    }

    @ViewBuilder
    private var content: some View {
        if controller.meetings.isEmpty {
            empty
        } else {
            ScrollView {
                LazyVStack(alignment: .leading, spacing: 10) {
                    if let active = controller.active {
                        SettingsCard {
                            NavigationLink(value: HomeRoute.meetings(.meeting(active.id))) {
                                MeetingActiveRow(title: active.manifest.title, recorder: controller.recorder)
                            }
                            .buttonStyle(.plain)
                        }
                    }
                    ForEach(MeetingFormat.grouped(shown)) { group in
                        SettingsSectionHeader(title: LocalizedStringKey(group.title))
                        SettingsCard {
                            ForEach(Array(group.meetings.enumerated()), id: \.element.id) { index, meeting in
                                if index > 0 { SettingsDivider() }
                                row(meeting)
                            }
                        }
                    }
                    if shown.isEmpty, !query.isEmpty {
                        Text("No meetings match “\(query)”.")
                            .font(.subheadline)
                            .foregroundStyle(HexTheme.textMuted)
                            .frame(maxWidth: .infinity)
                            .padding(.top, 48)
                    }
                }
                .frame(maxWidth: HexLayout.column(for: sizeClass))
                .padding(.horizontal, HexTheme.pageMargin)
                .padding(.top, 4)
                .padding(.bottom, 24)
                .frame(maxWidth: .infinity)
            }
            .scrollDismissesKeyboard(.immediately)
            .searchable(text: $query, placement: .navigationBarDrawer(displayMode: .always), prompt: "Search")
        }
    }

    private func row(_ meeting: Meeting) -> some View {
        NavigationLink(value: HomeRoute.meetings(.meeting(meeting.id))) {
            MeetingRow(meeting: meeting, stage: controller.stage(meeting.id))
        }
        .buttonStyle(.plain)
        .contextMenu {
            if !meeting.lines.isEmpty {
                ShareLink(item: meeting.markdown, subject: Text(meeting.manifest.title))
                Button("Copy transcript", systemImage: "doc.on.doc") {
                    UIPasteboard.general.string = meeting.markdown
                }
            }
            Button("Delete meeting", systemImage: "trash", role: .destructive) { deleting = meeting }
        }
    }

    private var empty: some View {
        VStack(spacing: 14) {
            HexDotMatrixBadge(columns: 33, rows: 11, pitch: 4.4)
                .padding(.bottom, 10)
            Text("Write down who said what")
                .font(.title3.weight(.semibold))
                .foregroundStyle(HexTheme.textBase)
            Text("Put your iPhone on the table and record. The transcript is made on this iPhone.")
                .font(.subheadline)
                .foregroundStyle(HexTheme.textMuted)
                .multilineTextAlignment(.center)
                .frame(maxWidth: 290)
        }
        .padding(.horizontal, 32)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }

    private var recordBar: some View {
        VStack(spacing: 10) {
            if let problem = controller.problem() {
                MeetingProblemCard(message: problem) {
                    Button("OK") { controller.dismissProblem() }
                        .buttonStyle(MeetingChipStyle())
                }
            }
            Button {
                Task {
                    if let id = await controller.start() { controller.go(to: [.list, .meeting(id)]) }
                }
            } label: {
                HStack(spacing: 9) {
                    HexStatusDot(color: HexTheme.danger, size: 10)
                    Text("Record meeting")
                }
                .frame(maxWidth: .infinity)
            }
            .buttonStyle(MeetingCapsuleStyle(prominent: true))
            .meetingDemoTarget("record")
        }
        .frame(maxWidth: HexLayout.compactColumn)
        .padding(.horizontal, HexTheme.pageMargin)
        .padding(.top, 18)
        .padding(.bottom, 10)
        .frame(maxWidth: .infinity)
        .background {
            // The list fades out under the button instead of ending at an edge.
            LinearGradient(colors: [HexTheme.bgDeep.opacity(0), HexTheme.bgDeep], startPoint: .top, endPoint: .init(x: 0.5, y: 0.35))
                .ignoresSafeArea()
        }
        .animation(HexMotion.settleAnimation(reduceMotion: reduceMotion), value: controller.problem())
    }
}

/// What deleting takes with it, said before it does.
struct MeetingDeleteMessage: View {
    let meeting: Meeting

    var body: some View {
        if meeting.synced != nil {
            Text("Its transcript, notes and recording leave this iPhone. The copy in your sync folder stays.")
        } else {
            Text("Its transcript, notes and recording leave this iPhone.")
        }
    }
}

private struct MeetingRow: View {
    let meeting: Meeting
    let stage: MeetingsController.Stage?

    var body: some View {
        HStack(spacing: 12) {
            VStack(alignment: .leading, spacing: 3) {
                Text(meeting.manifest.title)
                    .font(.body)
                    .foregroundStyle(HexTheme.textBase)
                    .lineLimit(1)
                detail
            }
            Spacer(minLength: 8)
            if stage == nil {
                if meeting.synced != nil {
                    Image(systemName: "laptopcomputer")
                        .font(.footnote)
                        .foregroundStyle(HexTheme.textFaint)
                        .accessibilityLabel("In your sync folder")
                }
                if meeting.isLabelled { MeetingSpeakerDots(speakers: meeting.manifest.speakers) }
            }
            Image(systemName: "chevron.right")
                .font(.footnote.weight(.semibold))
                .foregroundStyle(HexTheme.textFaint)
        }
        .padding(.horizontal, 16)
        .padding(.vertical, 11)
        .frame(minHeight: 64)
        .contentShape(Rectangle())
    }

    @ViewBuilder
    private var detail: some View {
        if let stage {
            HStack(spacing: 10) {
                Text(stage.title)
                    .font(.footnote)
                    .foregroundStyle(HexTheme.textMuted)
                    .lineLimit(1)
                    .layoutPriority(1)
                MeetingProgressBar(fraction: stage.fraction, height: 3)
                    .frame(maxWidth: 110)
            }
        } else if meeting.canRecover {
            Text(meeting.manifest.status == .failed ? "Not transcribed — tap to try again" : "Interrupted — tap to transcribe")
                .font(.footnote)
                .foregroundStyle(HexTheme.warmMic)
        } else {
            Text(verbatim: "\(MeetingFormat.time(meeting.manifest.createdAt)) · \(MeetingFormat.duration(meeting.manifest.duration))")
                .font(.footnote)
                .monospacedDigit()
                .foregroundStyle(HexTheme.textMuted)
        }
    }
}
