#if HEX_RESEARCH
import SwiftUI
import UIKit

/// Everything that isn't typing: uploads, the keyboard, prompts and local logs.
struct ResearchSettingsView: View {
    let keyboard: ResearchFlow.Keyboard
    let fullAccessOn: Bool
    @Binding var split: PromptDrill.Split
    /// Re-read the saved receiver after a connection sheet closes.
    let receiverChanged: () -> Void
    @Environment(\.dismiss) private var dismiss
    @Environment(\.openURL) private var openURL
    @AppStorage(ResearchFlow.Key.skippedKeyboard) private var skippedKeyboard = false
    @State private var receiver = ResearchKeychain.receiverStatus()
    @State private var logsOn = TypingLogSettings().isEnabled
    @State private var logs = false
    @State private var preview: ResearchPreviewItem?
    @State private var reading = false
    @State private var error: String?

    var body: some View {
        NavigationStack {
            Form {
                uploads
                keyboardSection
                Section {
                    Picker("Prompts", selection: $split) {
                        Text("Train").tag(PromptDrill.Split.train)
                        Text("Holdout").tag(PromptDrill.Split.holdout)
                    }
                    .pickerStyle(.segmented)
                    .accessibilityIdentifier("research-split")
                } header: { Text("Prompt set") } footer: {
                    Text(split == .train
                         ? "Train words can be used to improve the keyboard."
                         : "Holdout words are kept apart and used only to measure it.")
                }
                Section {
                    Toggle("Record typing logs", isOn: $logsOn)
                        .onChange(of: logsOn) { _, on in TypingLogSettings().isEnabled = on }
                    Button("View logs") { logs = true }
                    Button {
                        sendLastMinute()
                    } label: {
                        HStack {
                            Text("Review last 60 seconds")
                            Spacer()
                            if reading { ProgressView() }
                        }
                    }
                    .disabled(reading)
                    if let error { Text(error).font(.callout).foregroundStyle(HexTheme.danger) }
                } header: { Text("On this iPhone") } footer: {
                    Text("Logs stay on this iPhone for 14 days. Training turns them on; turn them off here.")
                }
                Section {
                    Text("Every upload is reviewed first and sent only when you tap Approve & Send. It holds each touch’s key, position and timing, which can reveal what you typed, but no text, dictation, document IDs or suggestions.")
                        .font(.footnote).foregroundStyle(HexTheme.textMuted)
                } header: { Text("Privacy") }
            }
            .scrollContentBackground(.hidden)
            .background(HexTheme.bgDeep)
            .navigationTitle("Settings")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar { ToolbarItem(placement: .confirmationAction) { Button("Done") { dismiss() } } }
            .sheet(isPresented: $logs) { TypingLogsView(researchSplit: split) }
            .sheet(item: $preview) { ResearchPreview(item: $0) }
            .onAppear { logsOn = TypingLogSettings().isEnabled }
        }
        .preferredColorScheme(.dark)
    }

    private var uploads: some View {
        Section {
            HStack {
                Text("Status")
                Spacer()
                ResearchStatusPill(text: receiver.map { "Connected · \($0.name)" } ?? "Not connected",
                                   done: receiver != nil)
            }
            .accessibilityElement(children: .combine)
            if let receiver {
                LabeledContent("Receiver") {
                    Text(verbatim: receiver.host).font(.system(.callout, design: .monospaced))
                }
            }
            ResearchConnectButtons(changed: refreshReceiver)
        } header: { Text("Uploads") } footer: {
            Text(receiver == nil
                 ? "Scan your invite QR with the iPhone Camera app, or paste the invite link. Without it, rounds stay on this iPhone."
                 : "Paste a new invite link to switch receivers.")
        }
    }

    private var keyboardSection: some View {
        Section {
            HStack {
                Text("Hex Research Keyboard")
                Spacer()
                ResearchStatusPill(text: keyboard.status, done: keyboard == .ready)
            }
            .accessibilityElement(children: .combine)
            if keyboard != .ready {
                // Back to the checklist, which confirms the keyboard and says what's missing.
                Button("Set up keyboard") {
                    skippedKeyboard = false
                    dismiss()
                }
                .accessibilityIdentifier("research-setup-keyboard")
                Button("Open iOS Settings") {
                    if let url = URL(string: UIApplication.openSettingsURLString) { openURL(url) }
                }
            }
            NavigationLink("Keyboard behavior") { KeyboardSettingsPage(fullAccessOn: fullAccessOn) }
        } header: { Text("Keyboard") } footer: {
            Text(keyboard == .ready
                 ? "Keyboard behavior sets layout, swipe and languages. Turning the keyboard on or off happens in iOS Settings."
                 : "In iOS Settings, tap Keyboards, then turn on Hex Research Keyboard and Allow Full Access. Keyboard behavior only changes how it types.")
        }
    }

    private func refreshReceiver() {
        receiver = ResearchKeychain.receiverStatus()
        receiverChanged()
    }

    private func sendLastMinute() {
        reading = true
        error = nil
        Task {
            do { preview = try await ResearchSession.lastMinute(split: split) }
            catch let failure as ResearchSieve.Failure { error = failure.localizedDescription }
            catch { self.error = "Couldn’t read the last minute. Close the keyboard and try again." }
            reading = false
        }
    }
}
#endif