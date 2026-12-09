import SwiftUI
import UIKit

/// Record typing logs: each day's file, to share (AirDrop it to a Mac) or delete.
struct TypingLogsView: View {
    @Environment(\.dismiss) private var dismiss
    @State private var days: [TypingLogDay] = []
    /// Event counts by day and size, counted off the main thread when a row shows.
    @State private var counts: [String: Int] = [:]
    @State private var diagnosticLog: (url: URL, bytes: Int)?
    @State private var confirmingDelete = false

    #if HEX_RESEARCH
    @State var researchSplit = PromptDrill.Split.train
    @State private var researchPreview: ResearchPreviewItem?
    @State private var researchError: String?
    @State private var readingResearch = false
    #endif

    var body: some View {
        NavigationStack {
            List {
                #if HEX_RESEARCH
                Section {
                    Picker("Dataset split", selection: $researchSplit) {
                        Text("Train").tag(PromptDrill.Split.train)
                        Text("Holdout").tag(PromptDrill.Split.holdout)
                    }
                    Button("Drop last 60s session") {
                        readingResearch = true
                        researchError = nil
                        Task {
                            do { researchPreview = try await ResearchSession.lastMinute(split: researchSplit) }
                            catch let failure as ResearchSieve.Failure { researchError = failure.localizedDescription }
                            catch { researchError = "Couldn’t read the local session. Dismiss the keyboard and try again." }
                            readingResearch = false
                        }
                    }
                    .disabled(readingResearch)
                    if readingResearch { ProgressView("Reading local touches…") }
                    if let researchError { Text(researchError).foregroundStyle(.red) }
                } footer: {
                    Text("Preview the latest research keyboard session. Key codes and coordinates can reveal what you typed.")
                }
                #endif
                Section {
                    if days.isEmpty {
                        Text("No logs yet")
                            .foregroundStyle(.secondary)
                    }
                    ForEach(days) { day in
                        row(day)
                            .task(id: countKey(day)) { await count(day) }
                    }
                } footer: {
                    Text("One file per day, kept for 14 days. Password, code and card fields are never logged.")
                }

                if let diagnostic = diagnosticLog {
                    Section {
                        diagnosticRow(diagnostic)
                    }
                }

                if !days.isEmpty {
                    Section {
                        Button("Delete all", role: .destructive) {
                            confirmingDelete = true
                        }
                    }
                }
            }
            .navigationTitle("Typing logs")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Done") { dismiss() }
                }
                ToolbarItem(placement: .primaryAction) {
                    Button("Share all") {
                        ShareSheet.present(days.map(\.url))
                    }
                    .disabled(days.isEmpty)
                }
            }
            .confirmationDialog("Delete all typing logs?", isPresented: $confirmingDelete, titleVisibility: .visible) {
                Button("Delete all", role: .destructive) {
                    TypingLogStore.deleteAll()
                    reload()
                }
            } message: {
                Text("All logs are deleted from this iPhone.")
            }
            .refreshable { reload() }
        }
        .preferredColorScheme(.dark)
        .onAppear(perform: reload)
        #if HEX_RESEARCH
        .sheet(item: $researchPreview) { ResearchPreview(item: $0) }
        #endif
    }

    private func row(_ day: TypingLogDay) -> some View {
        HStack {
            VStack(alignment: .leading, spacing: 2) {
                Text(title(day))
                Text(detail(day))
                    .font(.caption)
                    .monospacedDigit()
                    .foregroundStyle(.secondary)
            }
            Spacer()
            Button {
                ShareSheet.present([day.url])
            } label: {
                Image(systemName: "square.and.arrow.up")
            }
            .buttonStyle(.borderless)
            .accessibilityLabel("Share \(title(day))")
        }
    }

    private func title(_ day: TypingLogDay) -> String {
        guard let date = day.date else { return day.day }
        if Calendar.current.isDateInToday(date) { return String(localized: "Today") }
        if Calendar.current.isDateInYesterday(date) { return String(localized: "Yesterday") }
        return date.formatted(.dateTime.weekday(.wide).month(.abbreviated).day())
    }

    private func detail(_ day: TypingLogDay) -> String {
        let size = ByteCountFormatter.string(fromByteCount: Int64(day.bytes), countStyle: .file)
        guard let count = counts[countKey(day)] else { return size }
        return count == 1
            ? String(localized: "\(size) · 1 event")
            : String(localized: "\(size) · \(count.formatted()) events")
    }

    private func countKey(_ day: TypingLogDay) -> String {
        "\(day.day)|\(day.bytes)"
    }

    private func count(_ day: TypingLogDay) async {
        let key = countKey(day)
        guard counts[key] == nil else { return }
        let url = day.url
        let count = await Task.detached(priority: .utility) { TypingLogStore.countEvents(in: url) }.value
        counts[key] = count
    }

    private func diagnosticRow(_ diagnostic: (url: URL, bytes: Int)) -> some View {
        let size = ByteCountFormatter.string(fromByteCount: Int64(diagnostic.bytes), countStyle: .file)
        return Button {
            ShareSheet.present([diagnostic.url])
        } label: {
            HStack {
                VStack(alignment: .leading, spacing: 2) {
                    Text("Share diagnostic log")
                        .foregroundStyle(.primary)
                    Text("\(size) · Model load and memory events (no typed text)")
                        .font(.caption)
                        .monospacedDigit()
                        .foregroundStyle(.secondary)
                }
                Spacer()
                Image(systemName: "square.and.arrow.up")
                    .foregroundStyle(.secondary)
            }
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityLabel("Share diagnostic log")
    }

    private func reload() {
        TypingLogStore.prune(in: TypingLogStore.defaultDirectory)
        days = TypingLogStore.days()
        diagnosticLog = TypingLogStore.diagnosticLog()
    }
}

/// The system share sheet for files, over whatever is showing.
@MainActor
enum ShareSheet {
    /// `completion` runs once the sheet closes, shared or not.
    static func present(_ urls: [URL], completion: ((Bool) -> Void)? = nil) {
        guard !urls.isEmpty else { return }
        let scene = UIApplication.shared.connectedScenes
            .compactMap { $0 as? UIWindowScene }
            .first { $0.activationState == .foregroundActive }
        guard var top = scene?.keyWindow?.rootViewController else { return }
        while let presented = top.presentedViewController, !presented.isBeingDismissed {
            top = presented
        }
        let controller = UIActivityViewController(activityItems: urls, applicationActivities: nil)
        if let completion {
            controller.completionWithItemsHandler = { _, completed, _, _ in completion(completed) }
        }
        controller.popoverPresentationController?.sourceView = top.view
        controller.popoverPresentationController?.sourceRect = CGRect(x: top.view.bounds.midX, y: 60, width: 1, height: 1)
        top.present(controller, animated: true)
    }
}

#if DEBUG
/// `--snap-state experiments` (Settings › Labs) and `--snap-state typing-logs`
/// (the Typing logs screen) on Simulator; pass `--experiment-typing-logs` to show it on.
struct ExperimentsSnapshotStage: View {
    let scene: String

    static var requestedScene: String? {
        let args = ProcessInfo.processInfo.arguments
        guard let idx = args.firstIndex(of: "--snap-state"), idx + 1 < args.count else { return nil }
        let value = args[idx + 1]
        return value == "experiments" || value == "typing-logs" ? value : nil
    }

    var body: some View {
        if scene == "typing-logs" {
            TypingLogsView()
        } else {
            NavigationStack {
                ExperimentsSettingsPage()
            }
            .tint(HexTheme.textBase)
            .preferredColorScheme(.dark)
        }
    }
}
#endif
