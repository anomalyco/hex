import SwiftUI
import UIKit

/// Settings › Labs › Transcribe with OpenCode.
/// Pairs an OpenCode server, lets the person enable remote transcription and pick a speech
/// model, and allows forgetting the computer (deleting the Keychain token).
struct OpenCodeSettingsPage: View {
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Bindable var store: OpenCodeTranscriptionStore

    private struct PendingConfirmation: Identifiable {
        let id = UUID()
        let payload: OpenCodePairingPayload
    }

    @State private var showingScanner = false
    @State private var pendingConfirmation: PendingConfirmation?
    @State private var isRedeeming = false
    @State private var pairingError: String?
    @State private var confirmingForget = false

    var body: some View {
        SettingsPageScaffold(title: "Transcribe with OpenCode") {
            warningText

            if store.isPaired {
                pairedContent
            } else {
                unpairedContent
            }
        }
        .animation(HexMotion.settleAnimation(reduceMotion: reduceMotion), value: store.isPaired)
        .animation(HexMotion.settleAnimation(reduceMotion: reduceMotion), value: store.isEnabled)
        .sheet(isPresented: $showingScanner) {
            OpenCodeQRScannerSheet { scanned in
                handleScannedString(scanned)
            }
        }
        .sheet(item: $pendingConfirmation) { confirmation in
            OpenCodePairConfirmSheet(
                payload: confirmation.payload,
                isRedeeming: isRedeeming,
                errorMessage: pairingError,
                onPair: {
                    Task { await redeem(confirmation.payload, fromSheet: true) }
                },
                onCancel: {
                    guard !isRedeeming else { return }
                    pendingConfirmation = nil
                    pairingError = nil
                }
            )
        }
        .task {
            if store.isPaired, store.modelsState == .idle {
                await store.refreshModels()
            }
        }
    }

    private var warningText: some View {
        Text("Not on-device. With this on, recordings of dictations Hex’s app transcribes are sent to your OpenCode server and the speech model you pick, and billed to your OpenCode balance. Dictation inside the keyboard stays on your iPhone.")
            .font(.footnote)
            .foregroundStyle(HexTheme.textMuted)
            .fixedSize(horizontal: false, vertical: true)
            .padding(.horizontal, 16)
            .accessibilityIdentifier("opencode-not-on-device-notice")
    }

    // MARK: - Unpaired

    @ViewBuilder
    private var unpairedContent: some View {
        SettingsCard {
            Button {
                pairingError = nil
                showingScanner = true
            } label: {
                SettingsLinkLabel(
                    title: String(localized: "Scan pairing code"),
                    icon: "qrcode.viewfinder"
                )
            }
            .buttonStyle(.plain)
            .disabled(isRedeeming)
            .accessibilityIdentifier("opencode-scan-button")

            SettingsDivider(leading: 50)

            HStack(spacing: 12) {
                Image(systemName: "doc.on.clipboard")
                    .font(.body)
                    .foregroundStyle(HexTheme.textMuted)
                    .frame(width: 24)
                Text("Paste pairing link")
                    .font(.body)
                    .foregroundStyle(HexTheme.textBase)
                Spacer(minLength: 8)
                PasteButton(payloadType: String.self) { strings in
                    handlePastedLink(strings.first)
                }
                .labelStyle(.titleOnly)
                .tint(HexTheme.layer02)
                .buttonBorderShape(.capsule)
                .controlSize(.small)
                .disabled(isRedeeming)
                .accessibilityIdentifier("opencode-paste-button")
            }
            .padding(.horizontal, 16)
            .padding(.vertical, 10)
            .frame(minHeight: 54)
        }

        if isRedeeming && pendingConfirmation == nil {
            HStack(spacing: 10) {
                ProgressView()
                    .tint(HexTheme.textMuted)
                Text("Pairing with your computer…")
                    .font(.footnote)
                    .foregroundStyle(HexTheme.textMuted)
            }
            .padding(.horizontal, 16)
        }

        if let pairingError, pendingConfirmation == nil {
            Text(pairingError)
                .font(.footnote)
                .foregroundStyle(HexTheme.danger)
                .fixedSize(horizontal: false, vertical: true)
                .padding(.horizontal, 16)
                .accessibilityIdentifier("opencode-pairing-error")
        }

        Text("Pairing gives Hex access to that OpenCode server, not only speech. Hex uses it only to list speech models and transcribe dictations, and keeps the token in this iPhone’s Keychain.")
            .font(.footnote)
            .foregroundStyle(HexTheme.textMuted)
            .fixedSize(horizontal: false, vertical: true)
            .padding(.horizontal, 16)
            .accessibilityIdentifier("opencode-pairing-security-note")
    }

    // MARK: - Paired

    @ViewBuilder
    private var pairedContent: some View {
        SettingsCard {
            HStack(spacing: 12) {
                SettingsRowLabel(title: String(localized: "Computer"))
                Spacer(minLength: 8)
                Text(verbatim: store.displayServerName)
                    .font(.body)
                    .foregroundStyle(HexTheme.textMuted)
                    .lineLimit(1)
            }
            .padding(.horizontal, 16)
            .frame(minHeight: 50)
            .accessibilityElement(children: .combine)
            .accessibilityIdentifier("opencode-computer-row")

            SettingsDivider()

            SettingsToggleRow(
                title: String(localized: "Transcribe with OpenCode"),
                detail: store.isEnabled && store.selectedModel == nil
                    ? String(localized: "Pick a model below to start using OpenCode. Until then, Hex transcribes on this iPhone.")
                    : nil,
                isOn: Binding(
                    get: { store.isEnabled },
                    set: { store.setEnabled($0) }
                )
            )
            .accessibilityIdentifier("opencode-enable-toggle")
        }

        if let failure = store.lastFailure {
            HStack(alignment: .top, spacing: 10) {
                Image(systemName: "exclamationmark.circle.fill")
                    .font(.body)
                    .foregroundStyle(HexTheme.warmMic)
                Text(failure.userMessage)
                    .font(.footnote)
                    .foregroundStyle(HexTheme.textBase)
                    .fixedSize(horizontal: false, vertical: true)
                Spacer(minLength: 0)
            }
            .padding(14)
            .background(
                Color.white.opacity(0.055),
                in: RoundedRectangle(cornerRadius: 14, style: .continuous)
            )
            .accessibilityIdentifier("opencode-last-failure")
        }

        SettingsSectionHeader(title: "Speech model")

        SettingsCard {
            modelsCardContent
        }

        SettingsCard {
            Button {
                confirmingForget = true
            } label: {
                Text("Forget this computer")
                    .font(.body)
                    .foregroundStyle(HexTheme.danger)
                    .frame(maxWidth: .infinity, minHeight: 50, alignment: .leading)
                    .padding(.horizontal, 16)
                    .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityIdentifier("opencode-forget-button")
            .confirmationDialog(
                "Forget this computer?",
                isPresented: $confirmingForget,
                titleVisibility: .visible
            ) {
                Button("Forget this computer", role: .destructive) {
                    store.forgetServer()
                }
            } message: {
                Text("Deletes the pairing token from this iPhone and turns off OpenCode transcription.")
            }
        }
        .padding(.top, 8)
    }

    @ViewBuilder
    private var modelsCardContent: some View {
        switch store.modelsState {
        case .idle, .loading:
            HStack(spacing: 10) {
                ProgressView()
                    .tint(HexTheme.textMuted)
                Text("Loading speech models…")
                    .font(.body)
                    .foregroundStyle(HexTheme.textMuted)
                Spacer(minLength: 0)
            }
            .padding(.horizontal, 16)
            .frame(minHeight: 54)

        case .unreachable:
            modelStatusRow(
                message: String(localized: "Couldn’t reach your computer."),
                actionTitle: String(localized: "Try again")
            )

        case .unauthorized:
            modelStatusRow(
                message: String(localized: "OpenCode rejected this pairing. Forget this computer and pair again."),
                actionTitle: String(localized: "Try again")
            )

        case .loaded(let models):
            if models.isEmpty {
                if let saved = store.selectedModel {
                    unavailableModelRow(saved)
                    SettingsDivider()
                }
                modelStatusRow(
                    message: String(localized: "No speech models are enabled on this OpenCode server."),
                    actionTitle: String(localized: "Refresh")
                )
            } else {
                if store.isSelectedModelUnavailable, let saved = store.selectedModel {
                    unavailableModelRow(saved)
                    SettingsDivider()
                }
                ForEach(Array(models.enumerated()), id: \.element.compositeID) { index, model in
                    if index > 0 { SettingsDivider() }
                    let isSelected = store.selectedModel?.compositeID == model.compositeID
                    Button {
                        store.selectModel(model)
                    } label: {
                        HStack(spacing: 12) {
                            Text(verbatim: model.name)
                                .font(.body)
                                .foregroundStyle(HexTheme.textBase)
                                .frame(maxWidth: .infinity, alignment: .leading)
                            if isSelected {
                                Image(systemName: "checkmark")
                                    .font(.body.weight(.semibold))
                                    .foregroundStyle(HexTheme.textBase)
                            }
                        }
                        .padding(.horizontal, 16)
                        .padding(.vertical, 10)
                        .frame(minHeight: 50)
                        .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .accessibilityIdentifier("opencode-model-\(model.id)")
                    .accessibilityAddTraits(isSelected ? .isSelected : [])
                }
            }
        }
    }

    private func unavailableModelRow(_ model: OpenCodeTranscriptionModel) -> some View {
        HStack(spacing: 12) {
            SettingsRowLabel(
                title: model.name,
                detail: String(localized: "Unavailable on this server")
            )
            Spacer(minLength: 8)
        }
        .padding(.horizontal, 16)
        .padding(.vertical, 10)
        .frame(minHeight: 54)
        .accessibilityIdentifier("opencode-model-unavailable")
    }

    private func modelStatusRow(message: String, actionTitle: String) -> some View {
        HStack(spacing: 12) {
            Text(message)
                .font(.footnote)
                .foregroundStyle(HexTheme.textMuted)
                .fixedSize(horizontal: false, vertical: true)
            Spacer(minLength: 8)
            Button(actionTitle) {
                Task { await store.refreshModels() }
            }
            .font(.subheadline.weight(.medium))
            .foregroundStyle(HexTheme.textBase)
            .padding(.horizontal, 12)
            .frame(height: 30)
            .background(Color.white.opacity(0.09), in: Capsule())
            .buttonStyle(.plain)
        }
        .padding(.horizontal, 16)
        .padding(.vertical, 12)
        .frame(minHeight: 54)
    }

    // MARK: - Pairing Actions

    private func handleScannedString(_ raw: String) {
        pairingError = nil
        do {
            let payload = try OpenCodePairingLink.decode(raw)
            Task { await redeem(payload, fromSheet: false) }
        } catch let error as OpenCodePairingLinkError {
            pairingError = Self.decodeErrorMessage(error)
        } catch {
            pairingError = String(localized: "That isn’t an OpenCode pairing code.")
        }
    }

    private func handlePastedLink(_ raw: String?) {
        pairingError = nil
        guard let raw = raw?.trimmingCharacters(in: .whitespacesAndNewlines),
              !raw.isEmpty else {
            pairingError = String(localized: "Your clipboard doesn’t have a pairing link.")
            return
        }
        do {
            let payload = try OpenCodePairingLink.decode(raw)
            pendingConfirmation = PendingConfirmation(payload: payload)
        } catch let error as OpenCodePairingLinkError {
            pairingError = Self.decodeErrorMessage(error)
        } catch {
            pairingError = String(localized: "That isn’t an OpenCode pairing link.")
        }
    }

    private func redeem(_ payload: OpenCodePairingPayload, fromSheet: Bool) async {
        guard !isRedeeming else { return }
        isRedeeming = true
        pairingError = nil
        defer { isRedeeming = false }

        do {
            try await store.pair(payload: payload)
            if fromSheet {
                pendingConfirmation = nil
            }
        } catch let error as OpenCodeRedeemError {
            pairingError = error.userMessage
        } catch {
            pairingError = String(localized: "Hex couldn’t save the pairing token on this iPhone.")
        }
    }

    private static func decodeErrorMessage(_ error: OpenCodePairingLinkError) -> String {
        switch error {
        case .invalidFormat, .missingCode:
            String(localized: "That isn’t an OpenCode pairing link.")
        case .noReachableAddresses:
            String(localized: "That pairing link doesn’t include a reachable server address.")
        }
    }
}

/// Confirmation sheet shown before redeeming a pairing link that arrived from outside the QR
/// scanner (such as Paste pairing link). Displays the server's name and what pairing grants.
private struct OpenCodePairConfirmSheet: View {
    let payload: OpenCodePairingPayload
    let isRedeeming: Bool
    let errorMessage: String?
    let onPair: () -> Void
    let onCancel: () -> Void

    var body: some View {
        NavigationStack {
            ScrollView {
                VStack(alignment: .leading, spacing: 14) {
                    SettingsCard {
                        HStack(spacing: 12) {
                            SettingsRowLabel(title: String(localized: "Computer"))
                            Spacer(minLength: 8)
                            Text(verbatim: payload.displayName)
                                .font(.body)
                                .foregroundStyle(HexTheme.textMuted)
                                .lineLimit(1)
                        }
                        .padding(.horizontal, 16)
                        .frame(minHeight: 50)
                    }

                    Text("Pairing gives Hex access to this OpenCode server, not only speech. Hex uses it only to list speech models and transcribe dictations, and keeps the token in this iPhone’s Keychain.")
                        .font(.footnote)
                        .foregroundStyle(HexTheme.textMuted)
                        .fixedSize(horizontal: false, vertical: true)
                        .padding(.horizontal, 16)

                    Text("Not on-device. When you turn on Transcribe with OpenCode, recordings of dictations Hex’s app transcribes are sent to this server and billed to your OpenCode balance.")
                        .font(.footnote)
                        .foregroundStyle(HexTheme.textMuted)
                        .fixedSize(horizontal: false, vertical: true)
                        .padding(.horizontal, 16)

                    if let errorMessage {
                        Text(errorMessage)
                            .font(.footnote)
                            .foregroundStyle(HexTheme.danger)
                            .fixedSize(horizontal: false, vertical: true)
                            .padding(.horizontal, 16)
                            .accessibilityIdentifier("opencode-confirm-error")
                    }

                    Button(action: onPair) {
                        HStack(spacing: 8) {
                            if isRedeeming {
                                ProgressView()
                                    .tint(HexTheme.textContrast)
                            }
                            Text(isRedeeming ? String(localized: "Pairing…") : String(localized: "Pair"))
                                .font(.body.weight(.semibold))
                        }
                        .foregroundStyle(HexTheme.textContrast)
                        .frame(maxWidth: .infinity, minHeight: 48)
                        .background(
                            HexTheme.bgContrast,
                            in: RoundedRectangle(cornerRadius: 14, style: .continuous)
                        )
                    }
                    .buttonStyle(.plain)
                    .disabled(isRedeeming)
                    .padding(.top, 4)
                    .accessibilityIdentifier("opencode-confirm-pair-button")
                }
                .padding(.horizontal, HexTheme.pageMargin)
                .padding(.top, 12)
                .padding(.bottom, 28)
            }
            .background(HexTheme.bgDeep.ignoresSafeArea())
            .navigationTitle("Pair OpenCode")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Cancel", action: onCancel)
                        .disabled(isRedeeming)
                }
            }
        }
        .preferredColorScheme(.dark)
        .interactiveDismissDisabled(isRedeeming)
        .presentationDetents([.medium, .large])
    }
}