import SwiftUI

/// Every meeting, newest first, with Record within a thumb's reach. A wide window reads the
/// chosen one beside the list.
struct MeetingsListView: View {
    @Environment(\.horizontalSizeClass) private var sizeClass
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    let controller: MeetingsController
    @State private var query = ""
    @State private var deleting: Meeting?
    /// The meeting beside the list, in a wide window.
    @State private var chosen: String?

    private var past: [Meeting] { controller.meetings.filter { $0.id != controller.activeID } }
    private var shown: [Meeting] { query.isEmpty ? past : past.filter { $0.matches(query) } }
    private var isWide: Bool { sizeClass == .regular }

    var body: some View {
        content
            .meetingPage()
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
            .toolbar {
                ToolbarItem(placement: isWide ? .topBarLeading : .topBarTrailing) {
                    NavigationLink(value: HomeRoute.meetings(.settings)) {
                        Image(systemName: "gearshape")
                    }
                    .accessibilityLabel("Meetings settings")
                }
            }
    }

    @ViewBuilder
    private var content: some View {
        if controller.meetings.isEmpty {
            MeetingsEmptyView(controller: controller)
                .frame(maxWidth: .infinity, maxHeight: .infinity)
                .overlay(alignment: .bottom) { recordBar }
                .navigationTitle(Text(verbatim: ""))
                .navigationBarTitleDisplayMode(.inline)
        } else if isWide {
            HStack(spacing: 0) {
                VStack(spacing: 0) {
                    MeetingSearchField(query: $query)
                        .padding(.horizontal, MeetingMetric.margin)
                        .padding(.top, 4)
                        .padding(.bottom, 8)
                    list
                }
                .frame(width: 330)
                Rectangle()
                    .fill(Color.white.opacity(0.08))
                    .frame(width: MeetingMetric.hairline)
                    .ignoresSafeArea()
                pane
            }
            .navigationTitle("Meetings")
            .navigationBarTitleDisplayMode(.inline)
            // The middle of the bar is over the line between the two; the search field says where this is.
            .toolbar { ToolbarItem(placement: .principal) { Color.clear.frame(width: 1, height: 1).accessibilityHidden(true) } }
        } else {
            list
                .navigationTitle("Meetings")
                .navigationBarTitleDisplayMode(.large)
                .searchable(text: $query, placement: .navigationBarDrawer(displayMode: .always), prompt: "Search")
        }
    }

    // MARK: List

    private var list: some View {
        List {
            if let active = controller.active {
                Button { open(active.id) } label: {
                    MeetingLiveCard(title: active.manifest.title, recorder: controller.recorder)
                }
                .buttonStyle(MeetingPressStyle(scale: 0.985))
                .padding(.horizontal, MeetingMetric.margin)
                .padding(.vertical, 6)
                .meetingListRow()
            }
            ForEach(MeetingFormat.grouped(shown)) { group in
                Text(verbatim: group.title)
                    .font(.subheadline.weight(.semibold))
                    .foregroundStyle(MeetingInk.secondary)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding(.horizontal, MeetingMetric.margin + MeetingMetric.inset)
                    .padding(.top, 18)
                    .padding(.bottom, 8)
                    .accessibilityAddTraits(.isHeader)
                    .meetingListRow()
                ForEach(group.meetings) { meeting in
                    row(meeting, isFirst: meeting.id == group.meetings.first?.id, isLast: meeting.id == group.meetings.last?.id)
                }
            }
            if shown.isEmpty, !query.isEmpty {
                VStack(spacing: 6) {
                    Text("No results for “\(query)”")
                        .font(.headline)
                        .foregroundStyle(MeetingInk.primary)
                    Text("Search looks through titles, notes, names and every word that was said.")
                        .font(.subheadline)
                        .foregroundStyle(MeetingInk.secondary)
                }
                .multilineTextAlignment(.center)
                .frame(maxWidth: .infinity)
                .padding(.horizontal, 40)
                .padding(.top, 72)
                .meetingListRow()
            }
        }
        .listStyle(.plain)
        .scrollContentBackground(.hidden)
        .environment(\.defaultMinListRowHeight, 0)
        .contentMargins(.bottom, 12, for: .scrollContent)
        .scrollDismissesKeyboard(.immediately)
        .safeAreaInset(edge: .bottom, spacing: 0) {
            if controller.activeID == nil { recordBar }
        }
        .animation(HexMotion.settleAnimation(reduceMotion: reduceMotion), value: shown.map(\.id))
    }

    private func row(_ meeting: Meeting, isFirst: Bool, isLast: Bool) -> some View {
        Button { open(meeting.id) } label: {
            MeetingRow(meeting: meeting, stage: controller.stage(meeting.id)) { controller.transcribe(meeting.id) }
        }
        .buttonStyle(MeetingRowStyle(isFirst: isFirst, isLast: isLast, isChosen: isWide && meeting.id == paneID))
        .contentShape(.contextMenuPreview, RoundedRectangle(cornerRadius: MeetingMetric.cardRadius, style: .continuous))
        .contextMenu {
            if !meeting.lines.isEmpty {
                ShareLink(item: meeting.markdown, subject: Text(meeting.manifest.title))
                Button("Copy transcript", systemImage: "doc.on.doc") {
                    UIPasteboard.general.string = meeting.markdown
                }
            }
            Button("Delete meeting", systemImage: "trash", role: .destructive) { deleting = meeting }
        }
        .padding(.horizontal, MeetingMetric.margin)
        .meetingListRow()
        .swipeActions(edge: .trailing, allowsFullSwipe: false) {
            Button("Delete", systemImage: "trash") { deleting = meeting }
                .tint(MeetingInk.live)
            if !meeting.lines.isEmpty {
                ShareLink(item: meeting.markdown, subject: Text(meeting.manifest.title))
                    .tint(Color(white: 0.28))
            }
        }
    }

    private func open(_ id: String) {
        if isWide, id != controller.activeID {
            chosen = id
        } else {
            controller.go(to: [.list, .meeting(id)])
        }
    }

    // MARK: Beside the list

    private var paneID: String? {
        chosen.flatMap { id in past.contains { $0.id == id } ? id : nil } ?? past.first?.id
    }

    @ViewBuilder
    private var pane: some View {
        if let id = paneID {
            MeetingView(controller: controller, id: id, isPane: true)
                .id(id)
                .frame(maxWidth: .infinity, maxHeight: .infinity)
        } else {
            Color.clear
        }
    }

    // MARK: Record

    private var recordBar: some View {
        VStack(spacing: 12) {
            if let problem = controller.problem() {
                MeetingProblemCard(message: problem) {
                    Button("OK") { controller.dismissProblem() }
                        .buttonStyle(MeetingChipStyle())
                }
                .transition(.opacity.combined(with: .offset(y: 8)))
            }
            MeetingRecordButton {
                Task {
                    if let id = await controller.start() { controller.go(to: [.list, .meeting(id)]) }
                }
            }
            .meetingDemoTarget("record")
        }
        .frame(maxWidth: HexLayout.compactColumn)
        .padding(.horizontal, MeetingMetric.margin)
        .padding(.top, 44)
        .padding(.bottom, 8)
        .frame(maxWidth: .infinity)
        .meetingBottomFade()
        .animation(HexMotion.settleAnimation(reduceMotion: reduceMotion), value: controller.problem())
    }
}

private extension View {
    /// A list row that is only what it draws.
    func meetingListRow() -> some View {
        listRowInsets(EdgeInsets())
            .listRowSeparator(.hidden)
            .listRowBackground(Color.clear)
    }
}

/// Before the first meeting.
private struct MeetingsEmptyView: View {
    @Environment(\.verticalSizeClass) private var heightClass
    let controller: MeetingsController

    var body: some View {
        let isLow = heightClass == .compact
        VStack(spacing: 0) {
            Spacer(minLength: 0)
            MeetingBreathingWave(height: isLow ? 82 : 132)
                .padding(.bottom, isLow ? 10 : 30)
            Text("No meetings yet")
                .font(.title2.weight(.semibold))
                .tracking(-0.4)
                .foregroundStyle(MeetingInk.primary)
                .padding(.bottom, 8)
            Text("Set your iPhone on the table and record. Everything is transcribed right here on your phone.")
                .font(.callout)
                .lineSpacing(3)
                .foregroundStyle(MeetingInk.secondary)
                .multilineTextAlignment(.center)
                .frame(maxWidth: isLow ? 420 : 268)
                .fixedSize(horizontal: false, vertical: true)
            NavigationLink(value: HomeRoute.meetings(.settings)) {
                HStack(spacing: 5) {
                    Text("Speaker labels and sync")
                    Image(systemName: "chevron.right")
                        .font(.caption2.weight(.semibold))
                }
                .font(.subheadline)
                .foregroundStyle(MeetingInk.tertiary)
                .padding(12)
                .contentShape(Rectangle())
            }
            .buttonStyle(MeetingPressStyle())
            .padding(.top, isLow ? 0 : 10)
            Spacer(minLength: 0)
            // Room for Record, so the middle is the middle of what's left.
            Color.clear.frame(height: isLow ? 70 : 96)
        }
        .frame(maxWidth: .infinity)
    }
}

/// Search over a sidebar, where the bar has no drawer to hold it.
private struct MeetingSearchField: View {
    @Binding var query: String
    @FocusState private var typing: Bool

    var body: some View {
        HStack(spacing: 7) {
            Image(systemName: "magnifyingglass")
                .font(.system(size: 14, weight: .medium))
                .foregroundStyle(MeetingInk.tertiary)
            TextField("Search meetings", text: $query)
                .font(.callout)
                .foregroundStyle(MeetingInk.primary)
                .tint(HexTheme.warmPearl)
                .autocorrectionDisabled()
                .submitLabel(.search)
                .focused($typing)
            if !query.isEmpty {
                Button {
                    query = ""
                } label: {
                    Image(systemName: "xmark.circle.fill")
                        .foregroundStyle(MeetingInk.tertiary)
                }
                .buttonStyle(.plain)
                .accessibilityLabel("Clear")
            }
        }
        .padding(.horizontal, 11)
        .frame(minHeight: 36)
        .background {
            Capsule()
                .fill(Color.white.opacity(0.06))
                .overlay { Capsule().strokeBorder(.meetingEdge(strength: 0.7), lineWidth: MeetingMetric.hairline) }
        }
        .contentShape(Capsule())
        .onTapGesture { typing = true }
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