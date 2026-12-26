#if HEX_RESEARCH
import SwiftUI

struct ResearchSetupConfirmationView: View {
    let config: ResearchSetupLink.Config
    let confirmation: ResearchSetupConfirmation
    let close: () -> Void

    var body: some View {
        NavigationStack {
            Form {
                Section("Receiver") {
                    if let label = config.label { Text(label).font(.headline) }
                    // Verbatim URL, not the untrusted label, identifies the destination.
                    Text(verbatim: config.endpoint.absoluteString)
                        .font(.system(.callout, design: .monospaced))
                        .textSelection(.enabled)
                    LabeledContent("Write-only token", value: config.maskedToken)
                }
                Section("Receiver policy") {
                    ResearchPolicyDigests()
                    Text("The receiver must pin both digests. Saving only configures the receiver. Practice drills then auto-send touch coordinates as you type (no messages or personal text), unless you turn that off in Settings; every other upload needs your preview and approval.")
                        .font(.caption).foregroundStyle(.secondary)
                }
                if let error = confirmation.error {
                    Section { Text(error).foregroundStyle(.red) }
                }
                Section {
                    Button("Save to Keychain") {
                        if confirmation.confirm(config.id) { close() }
                    }
                    .accessibilityIdentifier("research-setup-save")
                    Button("Cancel", role: .cancel) {
                        confirmation.cancel()
                        close()
                    }
                    .accessibilityIdentifier("research-setup-cancel")
                } footer: {
                    Text("Replaces this app’s saved receiver and token on this device.")
                }
            }
            .navigationTitle("Save this receiver?")
            .navigationBarTitleDisplayMode(.inline)
        }
        .interactiveDismissDisabled()
        .preferredColorScheme(.dark)
    }
}
#endif
