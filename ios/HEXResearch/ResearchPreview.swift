#if HEX_RESEARCH
import SwiftUI
import UniformTypeIdentifiers
import UIKit

nonisolated struct ResearchPreviewItem: Identifiable, Sendable {
    let id = UUID()
    let bytes: Data
    let summary: ResearchSummary
}

struct ResearchJSONDocument: FileDocument {
    static var readableContentTypes: [UTType] { [.json] }
    var bytes: Data
    init(bytes: Data) { self.bytes = bytes }
    init(configuration: ReadConfiguration) throws { bytes = configuration.file.regularFileContents ?? Data() }
    func fileWrapper(configuration: WriteConfiguration) throws -> FileWrapper { FileWrapper(regularFileWithContents: bytes) }
}

struct ResearchPreview: View {
    let item: ResearchPreviewItem
    @Environment(\.dismiss) private var dismiss
    @State private var export = false
    @State private var settings = false
    @State private var sending = false
    @State private var sent = false
    @State private var error: String?
    @State private var endpoint = ""

    var body: some View {
        NavigationStack {
            List {
                Section {
                    ResearchSummaryView(summary: item.summary)
                } header: { Text("Measured on this iPhone") }
                Section {
                    Text("String context, dictation transcripts, document IDs and candidate words are omitted. Per-touch key codes and coordinates are included and can reveal what you typed. The JSON below is the complete request body.")
                        .font(.callout).foregroundStyle(.secondary)
                    ScrollView(.vertical) {
                        Text(String(decoding: item.bytes, as: UTF8.self))
                            .font(.system(.caption, design: .monospaced))
                            .textSelection(.enabled)
                            .frame(maxWidth: .infinity, alignment: .leading)
                            .padding(.vertical, 8)
                    }
                    .frame(height: 240)
                    LabeledContent("Payload", value: "\(item.bytes.count) bytes")
                } header: { Text("Preview before sending") }
                Section {
                    if sent {
                        Label("Drop accepted", systemImage: "checkmark.circle.fill")
                    } else if endpoint.isEmpty {
                        Button("Configure Crucible") { settings = true }
                    } else {
                        Text(endpoint).font(.caption).foregroundStyle(.secondary)
                        Button {
                            sending = true
                            error = nil
                            Task {
                                do { try await ResearchTransport().send(item.bytes); sent = true }
                                catch let failure as ResearchTransport.Failure { error = failure.localizedDescription }
                                catch { self.error = "Couldn’t send the drop. Check your connection or export the JSON." }
                                sending = false
                            }
                        } label: {
                            HStack {
                                Text("Approve & send to Crucible")
                                Spacer()
                                if sending { ProgressView() }
                            }
                        }
                        .disabled(sending)
                    }
                    if let error { Text(error).font(.callout).foregroundStyle(.red) }
                    Button("Export JSON…") { export = true }
                    Button("Edit connection") { settings = true }
                }
            }
            .navigationTitle("Preview & drop")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar { ToolbarItem(placement: .cancellationAction) { Button("Done") { dismiss() } } }
            .sheet(isPresented: $settings, onDismiss: reloadEndpoint) { ResearchConnectionView() }
            .fileExporter(isPresented: $export, document: ResearchJSONDocument(bytes: item.bytes),
                          contentType: .json, defaultFilename: "keyboard-drop") { result in
                if case .failure = result { error = "Couldn’t export the file. Choose another location." }
            }
            .onAppear(perform: reloadEndpoint)
        }
        .preferredColorScheme(.dark)
    }

    private func reloadEndpoint() { endpoint = (try? ResearchKeychain.loadReceiver())?.endpoint ?? "" }
}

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
                    SecureField("Paste hexresearch://configure link", text: $setupLink)
                        .textInputAutocapitalization(.never).autocorrectionDisabled()
                        .accessibilityIdentifier("research-setup-link")
                    Button("Review setup link") {
                        guard let url = URL(string: setupLink.trimmingCharacters(in: .whitespacesAndNewlines)) else {
                            error = "Paste the complete hexresearch://configure link, then try again."
                            return
                        }
                        error = nil
                        setup.open(url)
                        setupLink = ""
                    }
                    if let error = setup.error { Text(error).foregroundStyle(.red) }
                } header: { Text("Setup link") }
                footer: { Text("Or scan the setup QR with the iPhone Camera app. Review the receiver before saving.") }
                Section {
                    TextField("https://…/v1/drops/keyboard.touch", text: $endpoint)
                        .keyboardType(.URL).textInputAutocapitalization(.never).autocorrectionDisabled()
                    SecureField("Write-only Bearer token", text: $bearer)
                        .textInputAutocapitalization(.never).autocorrectionDisabled()
                } footer: { Text("Stored only in this app’s Keychain. Nothing sends until you approve a preview.") }
                Section("Receiver policy") {
                    Text(ResearchDrop.policyHash).font(.system(.caption, design: .monospaced)).textSelection(.enabled)
                    Text("The Crucible receiver must pin this zero-prose policy digest. Holdout drops permit evaluation only.")
                        .font(.caption).foregroundStyle(.secondary)
                }
                if let error { Section { Text(error).foregroundStyle(.red) } }
            }
            .navigationTitle("Crucible connection")
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button("Cancel") { dismiss() } }
                ToolbarItem(placement: .confirmationAction) {
                    Button("Save") {
                        do {
                            let config = try ResearchSetupLink.config(endpoint: endpoint, token: bearer).get()
                            try ResearchKeychain.saveReceiver(config)
                            dismiss()
                        } catch { self.error = "Enter the full HTTPS drop URL and a write-only token, then save again." }
                    }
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
            LabeledContent("Mean target offset", value: summary.offsetPoints.map { String(format: "%.1f pt", $0) } ?? "Not measured")
            LabeledContent("Swipe top-1 / top-4", value: summary.swipeCount > 0
                           ? "\(summary.swipeTop1) / \(summary.swipeTop4) of \(summary.swipeCount)" : "No labeled swipes")
            LabeledContent("Autocorrect undos", value: "\(summary.undos)")
            LabeledContent("Decode p50 / p95", value: latency)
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

    @MainActor static func lastMinute(split: PromptDrill.Split) async throws -> ResearchPreviewItem {
        let now = Date().timeIntervalSince1970 * 1000
        let participant = try ResearchKeychain.participant()
        let device = KeyboardTouchPayload.Device(family: UIDevice.current.userInterfaceIdiom == .pad ? .tablet : .phone,
                                                 hz: UIScreen.main.maximumFramesPerSecond)
        return try await Task.detached(priority: .userInitiated) {
            let data = try readLogs()
            let options = ResearchSieve.Options(device: device, startMS: now - 60_000, endMS: now, latestSession: true)
            let all = try ResearchSieve.rows(data)
            let payload = try ResearchSieve.convert(all, options: options)
            let rows = try ResearchSieve.selected(all, options: options)
            let latency = rows.filter { $0.type == "edit" && $0.op == "insert" && $0.src == "key" }.compactMap(\.decode_us)
            return try ResearchPreviewItem(bytes: ResearchDrop.encode(payload, split: split, participantHash: participant),
                                           summary: ResearchSummary(payload, tapDecodeUs: latency))
        }.value
    }
}
#endif
