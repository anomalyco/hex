#if HEX_RESEARCH
import SwiftUI
import UIKit

/// First-run checklist. It shows only what's missing, checks itself off from live state
/// (`KeyboardSetupMonitor`, the saved receiver), and disappears once both steps are done.
struct ResearchSetupGate: View {
    let keyboard: ResearchFlow.Keyboard
    let receiver: ResearchFlow.Receiver?
    let step: ResearchFlow.Step
    var notice: String?
    let skipKeyboard: () -> Void
    let skipUpload: () -> Void
    let receiverChanged: () -> Void
    @Environment(\.openURL) private var openURL
    @Environment(\.scenePhase) private var scenePhase
    @State private var tryText = ""
    @FocusState private var tryFocused: Bool

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 24) {
                VStack(alignment: .leading, spacing: 8) {
                    Text("Two steps, then just type.")
                        .font(.title2.weight(.semibold))
                        .foregroundStyle(HexTheme.textBase)
                    Text("Hex Research measures how you type on its own keyboard. Nothing you type yourself is sent without your review.")
                        .font(.subheadline)
                        .foregroundStyle(HexTheme.textMuted)
                        .fixedSize(horizontal: false, vertical: true)
                }
                if let notice {
                    Text(notice).font(.footnote).foregroundStyle(HexTheme.danger)
                }
                VStack(spacing: 12) {
                    card(number: 1, title: "Turn on the keyboard", status: keyboard.status,
                         done: keyboard == .ready, active: step == .keyboard) { keyboardStep }
                    card(number: 2, title: "Connect uploads",
                         status: receiver.map { "Connected · \($0.name)" } ?? "Optional",
                         done: receiver != nil, active: step == .upload) { uploadStep }
                }
            }
            .padding(.horizontal, HexTheme.pageMargin + 4)
            .padding(.top, 12)
            .padding(.bottom, 32)
        }
        .scrollDismissesKeyboard(.interactively)
        .onChange(of: keyboard) { _, state in if state == .ready { tryFocused = false } }
        .onChange(of: scenePhase) { _, phase in
            // Back from Settings: bring the keyboard up so Hex Research can confirm itself.
            guard phase == .active, step == .keyboard, keyboard == .unconfirmed else { return }
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.5) {
                if step == .keyboard, keyboard == .unconfirmed { tryFocused = true }
            }
        }
    }

    private var instruction: String {
        switch keyboard {
        case .notAdded, .ready:
            "Tap Open iOS Settings, then Keyboards. Turn on Hex Research Keyboard and Allow Full Access."
        case .unconfirmed:
            "Turn on Hex Research Keyboard and Allow Full Access in iOS Settings › Keyboards. Then switch to it below to confirm."
        case .fullAccessOff:
            "Full Access is off. In iOS Settings › Keyboards, turn on Allow Full Access, then switch to the keyboard below."
        }
    }

    @ViewBuilder
    private var keyboardStep: some View {
        Text(instruction)
            .font(.subheadline)
            .foregroundStyle(HexTheme.textMuted)
            .fixedSize(horizontal: false, vertical: true)
        if keyboard.needsTryBox { tryBox }
        Button {
            if let url = URL(string: UIApplication.openSettingsURLString) { openURL(url) }
        } label: {
            HStack(spacing: 6) {
                Text("Open iOS Settings")
                Image(systemName: "arrow.up.right").font(.footnote.weight(.semibold))
            }
        }
        .buttonStyle(ResearchPrimaryButtonStyle(prominent: keyboard != .unconfirmed))
        .accessibilityIdentifier("research-open-settings")
        Button("Skip for now", action: skipKeyboard)
            .buttonStyle(ResearchQuietButtonStyle())
            .frame(maxWidth: .infinity)
            .accessibilityIdentifier("research-skip-keyboard")
    }

    private var tryBox: some View {
        TextField(
            "",
            text: $tryText,
            prompt: (tryFocused
                ? Text("Hold \(Image(systemName: "globe")) and pick Hex Research")
                : Text("Tap here, then switch with \(Image(systemName: "globe"))"))
                .foregroundStyle(HexTheme.textMuted)
        )
        .font(.body)
        .foregroundStyle(HexTheme.textBase)
        .focused($tryFocused)
        .padding(.horizontal, 14)
        .frame(minHeight: 48)
        .background(HexTheme.layer01, in: RoundedRectangle(cornerRadius: 12, style: .continuous))
        .overlay {
            RoundedRectangle(cornerRadius: 12, style: .continuous)
                .strokeBorder(tryFocused ? HexTheme.borderStrong : HexTheme.borderWeak)
        }
        .accessibilityIdentifier("research-try-keyboard")
    }

    @ViewBuilder
    private var uploadStep: some View {
        Text("Practice drills auto-send touch coordinates here as you type (no messages or personal text). Scan your invite QR with the iPhone Camera app, or paste the invite link.")
            .font(.subheadline)
            .foregroundStyle(HexTheme.textMuted)
            .fixedSize(horizontal: false, vertical: true)
        ResearchConnectButtons(style: .prominent, changed: receiverChanged)
        Button("Skip, practice without uploading", action: skipUpload)
            .buttonStyle(ResearchQuietButtonStyle())
            .frame(maxWidth: .infinity)
            .accessibilityIdentifier("research-skip-upload")
    }

    private func card<Content: View>(number: Int, title: String, status: String, done: Bool, active: Bool,
                                     @ViewBuilder content: () -> Content) -> some View {
        VStack(alignment: .leading, spacing: 14) {
            HStack(spacing: 12) {
                ZStack {
                    Circle().fill(done ? HexTheme.success : (active ? HexTheme.bgContrast : Color.white.opacity(0.08)))
                    if done {
                        Image(systemName: "checkmark").font(.caption.weight(.bold)).foregroundStyle(HexTheme.textContrast)
                    } else {
                        Text("\(number)").font(.subheadline.weight(.semibold))
                            .foregroundStyle(active ? HexTheme.textContrast : HexTheme.textMuted)
                    }
                }
                .frame(width: 26, height: 26)
                Text(title)
                    .font(.headline)
                    .foregroundStyle(active || done ? HexTheme.textBase : HexTheme.textMuted)
                Spacer(minLength: 8)
                ResearchStatusPill(text: status, done: done)
            }
            .accessibilityElement(children: .combine)
            if active {
                VStack(alignment: .leading, spacing: 12) { content() }
                    .transition(.opacity)
            }
        }
        .researchCard()
        .animation(HexMotion.settle, value: active)
    }
}

#endif