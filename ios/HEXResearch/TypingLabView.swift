#if HEX_RESEARCH
import SwiftUI
import UIKit

/// A real system text input. No replica keyboard or synthesized touch measurements.
struct TypingLabView: View {
    @Environment(\.scenePhase) private var scenePhase
    @State private var keyboardSetup = KeyboardSetupMonitor()
    @State private var split = PromptDrill.Split.train
    @State private var packID = PromptDrill.packs[0].id
    @State private var vocabulary: PromptDrill.Vocabulary?
    @State private var prompts: [String] = []
    @State private var attempts: [PromptDrill.Attempt] = []
    @State private var input = ""
    @State private var startedMS = 0.0
    @State private var running = false
    @State private var loading = false
    @State private var logsEnabled = TypingLogSettings().isEnabled
    @State private var sheet: Sheet?
    @State private var setupLink = ResearchSetupConfirmation()
    @State private var completed: ResearchPreviewItem?
    @State private var error: String?
    @FocusState private var focused: Bool

    private enum Sheet: Identifiable {
        case preview(ResearchPreviewItem), logs, connection, setup(ResearchSetupLink.Config)
        var id: String {
            switch self {
            case .preview(let item): "preview-\(item.id)"
            case .logs: "logs"
            case .connection: "connection"
            case .setup(let config): "setup-\(config.id)"
            }
        }
    }

    private var pack: PromptDrill.Pack { PromptDrill.packs.first { $0.id == packID }! }
    private var target: String { attempts.count < prompts.count ? prompts[attempts.count] : "" }

    var body: some View {
        NavigationStack {
            ScrollView {
                VStack(alignment: .leading, spacing: 24) {
                    VStack(alignment: .leading, spacing: 8) {
                        Text("Typing lab").font(.largeTitle.bold())
                        Text("Real keyboard. Small, known-word sprints.")
                            .font(.subheadline).foregroundStyle(.secondary)
                    }
                    if running {
                        sprint
                    } else if let completed {
                        VStack(alignment: .leading, spacing: 20) {
                            Label("Sprint complete", systemImage: "checkmark.circle")
                                .font(.title2.weight(.semibold))
                            ResearchSummaryView(summary: completed.summary)
                            Button("Preview & drop to Crucible") { sheet = .preview(completed) }
                                .buttonStyle(.borderedProminent).controlSize(.large)
                            Button("Start another sprint") { self.completed = nil; attempts = [] }
                        }
                        .padding(20).background(.thinMaterial, in: RoundedRectangle(cornerRadius: 20))
                    } else {
                        setup.disabled(loading)
                    }
                    if let error {
                        Text(error).font(.callout).foregroundStyle(.red)
                        if !attempts.isEmpty, !running {
                            Button("Read sprint again") { finishSprint() }
                        }
                    }
                    if loading { ProgressView("Reading local touches…") }
                    if !running {
                        Divider()
                        VStack(alignment: .leading, spacing: 16) {
                            Button("Drop last 60s session") { dropLastMinute() }
                            NavigationLink("Keyboard settings") {
                                KeyboardSettingsPage(fullAccessOn: keyboardSetup.fullAccessOn)
                            }
                            Button("Open typing logs") { sheet = .logs }
                            Button("Configure Crucible") { sheet = .connection }
                        }
                        .frame(maxWidth: .infinity, alignment: .leading)
                        Text("Internal research build. Every upload needs a JSON preview and your approval. Drops omit string context, dictation transcripts, document IDs and candidate words. Per-touch key codes and coordinates are included and can reveal what you typed.")
                            .font(.footnote).foregroundStyle(.secondary)
                    }
                }
                .padding(24)
            }
            .background(HexTheme.bgDeep)
            .sheet(item: $sheet) { destination in
                switch destination {
                case .preview(let item): ResearchPreview(item: item)
                case .logs: TypingLogsView(researchSplit: split)
                case .connection: ResearchConnectionView()
                case .setup(let config):
                    ResearchSetupConfirmationView(config: config, confirmation: setupLink) { sheet = nil }
                }
            }
            .onOpenURL { url in
                // This entire root compiles only in HEXMobileResearch.
                guard url.scheme == "hexresearch" else { return }
                setupLink.open(url)
                if let config = setupLink.pending {
                    focused = false
                    sheet = .setup(config)
                } else {
                    error = setupLink.error
                }
            }
            .onChange(of: scenePhase) { _, phase in
                if phase != .active, running {
                    focused = false
                    running = false
                    attempts = []
                    input = ""
                    error = "Sprint paused when you left the app. Start a fresh sprint."
                }
                if phase == .active { logsEnabled = TypingLogSettings().isEnabled }
            }
        }
        .preferredColorScheme(.dark)
    }

    private var setup: some View {
        VStack(alignment: .leading, spacing: 20) {
            Picker("Dataset split", selection: $split) {
                Text("Train").tag(PromptDrill.Split.train)
                Text("Holdout").tag(PromptDrill.Split.holdout)
            }
            .pickerStyle(.segmented)
            Text(split == .train ? "Practice words for training." : "Separate words for evaluation only.")
                .font(.caption).foregroundStyle(.secondary)
            ForEach(PromptDrill.packs) { candidate in
                Button {
                    packID = candidate.id
                } label: {
                    HStack(spacing: 12) {
                        Image(systemName: packID == candidate.id ? "checkmark.circle.fill" : "circle")
                        VStack(alignment: .leading, spacing: 4) {
                            Text(candidate.title).font(.headline)
                            Text("\(candidate.words(split).count) words").font(.caption).foregroundStyle(.secondary)
                        }
                        Spacer()
                    }
                    .frame(minHeight: 44).contentShape(Rectangle())
                }
                .buttonStyle(.plain)
            }
            Text("Enable Hex Research Keyboard in Settings → General → Keyboard → Keyboards, allow Full Access for local log sharing, then choose it with the globe key.")
                .font(.callout).foregroundStyle(.secondary)
            if !logsEnabled {
                Button("Enable local typing logs") {
                    TypingLogSettings().isEnabled = true
                    logsEnabled = true
                }
                .buttonStyle(.borderedProminent).controlSize(.large)
            } else {
                Button("Start sprint") {
                    do {
                        vocabulary = try PromptDrill.vocabulary()
                        prompts = pack.words(split)
                        attempts = []
                        input = ""
                        error = nil
                        startedMS = Date().timeIntervalSince1970 * 1000
                        running = true
                        focused = true
                    } catch { self.error = "Couldn’t load the committed vocabulary." }
                }
                .buttonStyle(.borderedProminent).controlSize(.large)
                Button("Turn off local logging") {
                    TypingLogSettings().isEnabled = false
                    logsEnabled = false
                }
                .font(.footnote)
            }
        }
    }

    private var sprint: some View {
        VStack(alignment: .leading, spacing: 16) {
            HStack {
                Text(pack.title).font(.headline)
                Spacer()
                Text("\(attempts.count + 1) / \(prompts.count)").monospacedDigit().foregroundStyle(.secondary)
            }
            ProgressView(value: Double(attempts.count), total: Double(prompts.count))
            Text(target).font(.system(.largeTitle, design: .rounded, weight: .semibold))
                .accessibilityLabel("Type \(target)")
            Text(pack.hint).font(.callout).foregroundStyle(.secondary)
            TextEditor(text: $input)
                .focused($focused)
                .textInputAutocapitalization(.never)
                .font(.title2)
                .frame(minHeight: 90, maxHeight: 120)
                .padding(8)
                .background(.thinMaterial, in: RoundedRectangle(cornerRadius: 12))
                .accessibilityLabel("Type the prompt with the Hex keyboard")
            HStack {
                Button(attempts.count + 1 == prompts.count ? "Finish sprint" : "Finish word") {
                    guard let vocabulary, !input.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else { return }
                    let now = Date().timeIntervalSince1970 * 1000
                    attempts.append(.init(targetIdx: vocabulary.index(target), committedIdx: vocabulary.index(input),
                                          startMS: startedMS, endMS: now))
                    input = ""
                    startedMS = now
                    if attempts.count == prompts.count {
                        focused = false
                        running = false
                        finishSprint()
                    }
                }
                .buttonStyle(.borderedProminent).controlSize(.large)
                .disabled(input.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                Button("Cancel") { focused = false; running = false; attempts = []; input = "" }
            }
        }
    }

    private func finishSprint() {
        guard let vocabulary, !loading else { return }
        loading = true
        error = nil
        let attempts = attempts, split = split
        let device = KeyboardTouchPayload.Device(family: UIDevice.current.userInterfaceIdiom == .pad ? .tablet : .phone,
                                                 hz: UIScreen.main.maximumFramesPerSecond)
        Task {
            do {
                // Resigning the real field flushes its extension logger. Give the serial writer
                // a turn; incomplete writes fail closed and expose the explicit read-again action.
                try await Task.sleep(for: .milliseconds(350))
                let participant = try ResearchKeychain.participant()
                completed = try await Task.detached(priority: .userInitiated) {
                    let data = try ResearchSession.readLogs()
                    let rows = try ResearchSieve.rows(data)
                    let payload = try PromptDrill.encode(rows, attempts: attempts, vocabulary: vocabulary, device: device)
                    let latencies = rows.filter { row in
                        row.type == "edit" && row.op == "insert" && row.src == "key"
                            && attempts.contains { (row.t ?? 0) >= $0.startMS && (row.t ?? .infinity) <= $0.endMS }
                    }.compactMap(\.decode_us)
                    return try ResearchPreviewItem(
                        bytes: ResearchDrop.encode(payload, split: split, participantHash: participant),
                        summary: ResearchSummary(payload, vocabulary: vocabulary, tapDecodeUs: latencies)
                    )
                }.value
            } catch let failure as ResearchSieve.Failure { error = failure.localizedDescription }
            catch { self.error = "Couldn’t read the local session. Dismiss the keyboard and try again." }
            loading = false
        }
    }

    private func dropLastMinute() {
        guard !loading else { return }
        loading = true
        error = nil
        Task {
            do {
                let item = try await ResearchSession.lastMinute(split: split)
                // An in-flight log read must not replace a receiver confirmation.
                if setupLink.pending == nil { sheet = .preview(item) }
            }
            catch let failure as ResearchSieve.Failure { error = failure.localizedDescription }
            catch { self.error = "Couldn’t read the local session. Try again after dismissing the keyboard." }
            loading = false
        }
    }
}
#endif
