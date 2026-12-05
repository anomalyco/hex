#if HEX_RESEARCH
import SwiftUI
import UniformTypeIdentifiers
import UIKit

nonisolated struct ResearchPreviewItem: Identifiable, Sendable {
    enum Kind: Sendable { case round, lastMinute }
    let id = UUID()
    let bytes: Data
    let summary: ResearchSummary
    var kind: Kind = .lastMinute
    var split: PromptDrill.Split = .train
}

struct ResearchJSONDocument: FileDocument {
    static var readableContentTypes: [UTType] { [.json] }
    var bytes: Data
    init(bytes: Data) { self.bytes = bytes }
    init(configuration: ReadConfiguration) throws { bytes = configuration.file.regularFileContents ?? Data() }
    func fileWrapper(configuration: WriteConfiguration) throws -> FileWrapper { FileWrapper(regularFileWithContents: bytes) }
}

/// Review one upload. The summary and the send button come first; the exact request body is
/// one tap away. Nothing is sent until Approve & Send, and only these bytes.
struct ResearchPreview: View {
    let item: ResearchPreviewItem
    /// After a successful send.
    var onSent: () -> Void = {}
    /// Shown after sending, to go straight into the next round.
    var onKeepTraining: (() -> Void)?
    @Environment(\.dismiss) private var dismiss
    @State private var export = false
    @State private var sending = false
    @State private var sent = false
    @State private var error: String?
    @State private var receiver: ResearchFlow.Receiver?
    @State private var showJSON = false

    var body: some View {
        NavigationStack {
            List {
                Section { hero }
                Section { action } footer: {
                    if !sent && receiver != nil {
                        Text("Sends exactly the JSON below, once. Nothing else leaves this iPhone.")
                    }
                }
                Section {
                    DisclosureGroup(isExpanded: $showJSON) {
                        ScrollView(.vertical) {
                            Text(verbatim: String(decoding: item.bytes, as: UTF8.self))
                                .font(.system(.caption, design: .monospaced))
                                .textSelection(.enabled)
                                .frame(maxWidth: .infinity, alignment: .leading)
                                .padding(.vertical, 8)
                        }
                        .frame(height: 360)
                        .accessibilityIdentifier("research-json")
                    } label: {
                        LabeledContent("Inspect full JSON", value: ResearchFormat.bytes(item.bytes.count))
                    }
                } header: { Text("What’s inside") } footer: {
                    Text("Each touch’s key and position, with timing. These can reveal what you typed. No text, dictation, document IDs or suggestions.")
                }
                Section("Measurements") { ResearchSummaryView(summary: item.summary) }
            }
            .scrollContentBackground(.hidden)
            .background(HexTheme.bgDeep)
            .navigationTitle(item.kind == .round ? "Review round" : "Review last 60 seconds")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button("Done") { dismiss() } }
                ToolbarItem(placement: .primaryAction) {
                    Button { export = true } label: { Image(systemName: "square.and.arrow.up") }
                        .accessibilityLabel("Export JSON")
                }
            }
            .fileExporter(isPresented: $export, document: ResearchJSONDocument(bytes: item.bytes),
                          contentType: .json, defaultFilename: "keyboard-drop") { result in
                if case .failure = result { error = "Couldn’t export the file. Choose another location." }
            }
            .onAppear(perform: reloadReceiver)
        }
        .preferredColorScheme(.dark)
    }

    private var hero: some View {
        VStack(alignment: .leading, spacing: 16) {
            HStack(spacing: 0) {
                ResearchStat(value: "\(item.summary.touches)", label: "Touches")
                ResearchStat(value: ResearchFormat.duration(item.summary.durationMS), label: "Duration")
                ResearchStat(value: item.split == .train ? "Train" : "Holdout", label: "Prompts")
            }
            Divider().overlay(HexTheme.borderWeak)
            if let receiver {
                VStack(alignment: .leading, spacing: 2) {
                    Text("Sends to \(receiver.name)").font(.subheadline.weight(.medium))
                    // The verified host, never only the label, identifies the destination.
                    Text(verbatim: receiver.host)
                        .font(.system(.caption, design: .monospaced))
                        .foregroundStyle(HexTheme.textMuted)
                }
            } else {
                Text("Uploads aren’t connected yet.").font(.subheadline).foregroundStyle(HexTheme.textMuted)
            }
        }
        .padding(.vertical, 6)
    }

    @ViewBuilder
    private var action: some View {
        if sent {
            Label("Sent to \(receiver?.name ?? "receiver")", systemImage: "checkmark.circle.fill")
                .foregroundStyle(HexTheme.success)
            if let onKeepTraining {
                Button("Keep training") {
                    onKeepTraining()
                    dismiss()
                }
                .font(.body.weight(.semibold))
                .accessibilityIdentifier("research-keep-training")
            }
        } else if receiver == nil {
            Text("Connect uploads to send this round. You can still export the JSON.")
                .font(.callout).foregroundStyle(HexTheme.textMuted)
            ResearchConnectButtons(changed: reloadReceiver)
        } else {
            Button(action: send) {
                HStack {
                    Text("Approve & Send")
                    if sending { ProgressView().tint(HexTheme.textContrast) }
                }
            }
            .buttonStyle(ResearchPrimaryButtonStyle())
            .listRowInsets(EdgeInsets(top: 8, leading: 12, bottom: 8, trailing: 12))
            .disabled(sending)
            .accessibilityIdentifier("research-approve-send")
        }
        if let error { Text(error).font(.callout).foregroundStyle(HexTheme.danger) }
    }

    private func send() {
        sending = true
        error = nil
        Task {
            do {
                try await ResearchTransport().send(item.bytes)
                sent = true
                onSent()
            }
            catch let failure as ResearchTransport.Failure { error = failure.localizedDescription }
            catch { self.error = "Couldn’t send. Check your connection, or export the JSON." }
            sending = false
        }
    }

    private func reloadReceiver() { receiver = ResearchKeychain.receiverStatus() }
}

/// Type an invite link, or the receiver URL and token by hand. Saving always goes through
/// `ResearchSetupConfirmationView` for a link; manual entry saves only on an explicit Save.
struct ResearchConnectionView: View {
    @Environment(\.dismiss) private var dismiss
    @State private var endpoint = ""
    @State private var bearer = ""
    @State private var error: String?
    @State private var setupLink = ""
    @State private var setup = ResearchSetupConfirmation()
    var body: some View {
        NavigationStack {
            Form {
                Section {
                    SecureField("hexresearch://configure…", text: $setupLink)
                        .textInputAutocapitalization(.never).autocorrectionDisabled()
                        .accessibilityIdentifier("research-setup-link")
                    Button("Review invite link") {
                        guard let url = URL(string: setupLink.trimmingCharacters(in: .whitespacesAndNewlines)) else {
                            error = "Paste the complete hexresearch://configure link, then try again."
                            return
                        }
                        error = nil
                        setup.open(url)
                        setupLink = ""
                    }
                    .disabled(setupLink.isEmpty)
                    if let error = setup.error { Text(error).foregroundStyle(HexTheme.danger) }
                } header: { Text("Invite link") }
                footer: { Text("Or scan the invite QR with the iPhone Camera app. You’ll check the receiver before anything is saved.") }
                Section {
                    TextField("https://…/v1/drops/keyboard.touch", text: $endpoint)
                        .keyboardType(.URL).textInputAutocapitalization(.never).autocorrectionDisabled()
                    SecureField("Write-only token", text: $bearer)
                        .textInputAutocapitalization(.never).autocorrectionDisabled()
                } header: { Text("Or enter it by hand") }
                footer: { Text("Stored only in this app’s Keychain on this iPhone. Nothing sends until you approve a review.") }
                Section {
                    Text(ResearchDrop.policyHash).font(.system(.caption, design: .monospaced)).textSelection(.enabled)
                } header: { Text("Receiver policy") } footer: {
                    Text("The receiver must pin this digest. Holdout uploads are for evaluation only.")
                }
                if let error { Section { Text(error).foregroundStyle(HexTheme.danger) } }
            }
            .scrollContentBackground(.hidden)
            .background(HexTheme.bgDeep)
            .navigationTitle("Connect uploads")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button("Cancel") { dismiss() } }
                ToolbarItem(placement: .confirmationAction) {
                    Button("Save") {
                        do {
                            let config = try ResearchSetupLink.config(endpoint: endpoint, token: bearer).get()
                            try ResearchKeychain.saveReceiver(config)
                            dismiss()
                        } catch { self.error = "Enter the full HTTPS receiver URL and a write-only token, then save again." }
                    }
                    .disabled(endpoint.isEmpty || bearer.isEmpty)
                }
            }
            .onAppear {
                let receiver = try? ResearchKeychain.loadReceiver()
                endpoint = receiver?.endpoint ?? ""
                bearer = receiver?.token ?? ""
            }
            .sheet(item: Binding(get: { setup.pending }, set: { if $0 == nil { setup.cancel() } })) { config in
                ResearchSetupConfirmationView(config: config, confirmation: setup) { dismiss() }
            }
        }
        .preferredColorScheme(.dark)
    }
}

struct ResearchSummaryView: View {
    let summary: ResearchSummary
    var body: some View {
        VStack(spacing: 12) {
            LabeledContent("Mean distance from key center", value: summary.offsetPoints.map { String(format: "%.1f pt", $0) } ?? "Not measured")
            LabeledContent("Swipe first / top-4 guess", value: summary.swipeCount > 0
                           ? "\(summary.swipeTop1) / \(summary.swipeTop4) of \(summary.swipeCount)" : "No swipes")
            LabeledContent("Autocorrect undone", value: "\(summary.undos)")
            LabeledContent("Decode time p50 / p95", value: latency)
        }
        .font(.subheadline).monospacedDigit()
    }
    private var latency: String {
        guard let p50 = summary.p50Us, let p95 = summary.p95Us else { return "Not measured" }
        return String(format: "%.2f / %.2f ms", Double(p50) / 1000, Double(p95) / 1000)
    }
}

enum ResearchSession {
    nonisolated static func readLogs() throws -> Data {
        // Yesterday is needed when the last minute crosses local midnight.
        let days = TypingLogStore.days().prefix(2)
        var data = Data()
        for day in days.reversed() {
            let bytes = try Data(contentsOf: day.url)
            guard data.count + bytes.count <= 64 * 1024 * 1024 else { throw ResearchSieve.Failure.tooLarge }
            data.append(bytes)
            data.append(10)
        }
        return data
    }

    @MainActor static func currentDevice() -> KeyboardTouchPayload.Device {
        KeyboardTouchPayload.Device(family: UIDevice.current.userInterfaceIdiom == .pad ? .tablet : .phone,
                                    hz: UIScreen.main.maximumFramesPerSecond)
    }

    @MainActor static func lastMinute(split: PromptDrill.Split) async throws -> ResearchPreviewItem {
        let now = Date().timeIntervalSince1970 * 1000
        let participant = try ResearchKeychain.participant()
        let device = currentDevice()
        return try await Task.detached(priority: .userInitiated) {
            let data = try readLogs()
            let options = ResearchSieve.Options(device: device, startMS: now - 60_000, endMS: now, latestSession: true)
            let all = try ResearchSieve.rows(data)
            let payload = try ResearchSieve.convert(all, options: options)
            let rows = try ResearchSieve.selected(all, options: options)
            let latency = rows.filter { $0.type == "edit" && $0.op == "insert" && $0.src == "key" }.compactMap(\.decode_us)
            return try ResearchPreviewItem(bytes: ResearchDrop.encode(payload, split: split, participantHash: participant),
                                           summary: ResearchSummary(payload, tapDecodeUs: latency),
                                           kind: .lastMinute, split: split)
        }.value
    }

    /// Reads a finished round's touches from the flushed log and encodes its upload.
    @MainActor static func round(_ round: ResearchFlow.Round,
                                 vocabulary: PromptDrill.Vocabulary) async throws -> ResearchPreviewItem {
        let participant = try ResearchKeychain.participant()
        let device = currentDevice()
        let attempts = round.attempts, split = round.split
        return try await Task.detached(priority: .userInitiated) {
            let rows = try ResearchSieve.rows(readLogs())
            let payload = try PromptDrill.encode(rows, attempts: attempts, vocabulary: vocabulary, device: device)
            let latencies = rows.filter { row in
                row.type == "edit" && row.op == "insert" && row.src == "key"
                    && attempts.contains { (row.t ?? 0) >= $0.startMS && (row.t ?? .infinity) <= $0.endMS }
            }.compactMap(\.decode_us)
            return try ResearchPreviewItem(
                bytes: ResearchDrop.encode(payload, split: split, participantHash: participant),
                summary: ResearchSummary(payload, vocabulary: vocabulary, tapDecodeUs: latencies),
                kind: .round, split: split
            )
        }.value
    }
}
#endif