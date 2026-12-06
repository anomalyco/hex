#if HEX_RESEARCH
import SwiftUI
import UIKit

/// Shared look for the research app, built on Hex's own palette (`HexTheme`).
struct ResearchPrimaryButtonStyle: ButtonStyle {
    /// False draws the quieter secondary fill, for a state where another action leads.
    var prominent = true

    func makeBody(configuration: ButtonStyleConfiguration) -> some View {
        Face(configuration: configuration,
             fill: prominent ? HexTheme.bgContrast : Color.white.opacity(0.09),
             text: prominent ? HexTheme.textContrast : HexTheme.textBase)
    }

    private struct Face: View {
        let configuration: ButtonStyleConfiguration
        let fill: Color
        let text: Color
        @Environment(\.isEnabled) private var isEnabled

        var body: some View {
            configuration.label
                .font(.body.weight(.semibold))
                .foregroundStyle(text)
                .lineLimit(1)
                .minimumScaleFactor(0.85)
                .padding(.horizontal, 18)
                .frame(maxWidth: .infinity, minHeight: 52)
                .background(fill, in: Capsule())
                .contentShape(Capsule())
                .opacity(isEnabled ? (configuration.isPressed ? 0.8 : 1) : 0.35)
        }
    }
}

struct ResearchSecondaryButtonStyle: ButtonStyle {
    func makeBody(configuration: ButtonStyleConfiguration) -> some View {
        ResearchPrimaryButtonStyle(prominent: false).makeBody(configuration: configuration)
    }
}

/// Small text action under a primary button ("Skip for now").
struct ResearchQuietButtonStyle: ButtonStyle {
    func makeBody(configuration: ButtonStyleConfiguration) -> some View {
        configuration.label
            .font(.subheadline.weight(.medium))
            .foregroundStyle(HexTheme.textMuted)
            .frame(minHeight: 44)
            .contentShape(Rectangle())
            .opacity(configuration.isPressed ? 0.6 : 1)
    }
}

struct ResearchStatusPill: View {
    let text: String
    let done: Bool

    var body: some View {
        HStack(spacing: 4) {
            if done { Image(systemName: "checkmark").font(.caption2.weight(.bold)) }
            Text(text)
        }
        .font(.caption.weight(.semibold))
        .foregroundStyle(done ? HexTheme.success : HexTheme.textMuted)
        .lineLimit(1)
        .padding(.horizontal, 9)
        .frame(height: 24)
        .background(done ? HexTheme.success.opacity(0.14) : Color.white.opacity(0.07), in: Capsule())
    }
}

struct ResearchStat: View {
    let value: String
    let label: String

    var body: some View {
        VStack(spacing: 3) {
            Text(value)
                .font(.title3.weight(.semibold))
                .monospacedDigit()
                .foregroundStyle(HexTheme.textBase)
            Text(label)
                .font(.caption)
                .foregroundStyle(HexTheme.textMuted)
        }
        .frame(maxWidth: .infinity)
        .accessibilityElement(children: .combine)
    }
}

extension View {
    /// Hex's raised card: one step up from the page, with a hairline edge.
    func researchCard(padding: CGFloat = 18) -> some View {
        self
            .padding(padding)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(HexTheme.bgBase, in: RoundedRectangle(cornerRadius: HexTheme.cardRadius, style: .continuous))
            .overlay {
                RoundedRectangle(cornerRadius: HexTheme.cardRadius, style: .continuous)
                    .strokeBorder(HexTheme.borderWeak)
            }
    }
}

/// The two policy digests a receiver pins: reviewed uploads, and auto-sent practice drills.
struct ResearchPolicyDigests: View {
    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            digest("Reviewed uploads", ResearchDrop.policyHash)
            digest("Auto-sent practice drills", ResearchDrop.drillAutoPolicyHash)
        }
    }

    private func digest(_ title: String, _ hash: String) -> some View {
        VStack(alignment: .leading, spacing: 2) {
            Text(title).font(.caption.weight(.semibold)).foregroundStyle(HexTheme.textMuted)
            Text(verbatim: hash).font(.system(.caption, design: .monospaced)).textSelection(.enabled)
        }
        .accessibilityElement(children: .combine)
    }
}

enum ResearchFormat {
    static func milliseconds(_ us: Int?) -> String {
        guard let us else { return "–" }
        return us >= 10_000 ? "\(us / 1000) ms" : String(format: "%.1f ms", Double(us) / 1000)
    }

    static func duration(_ ms: Int) -> String {
        ms < 60_000 ? String(format: "%.1f s", Double(ms) / 1000) : HexTheme.formatClock(Double(ms) / 1000)
    }

    /// "92%" for a 0...1 share; a dash before there's anything to measure.
    static func percent(_ share: Double?) -> String {
        share.map { "\(Int(($0 * 100).rounded()))%" } ?? "–"
    }

    static func bytes(_ count: Int) -> String {
        count < 1024 ? "\(count) B" : String(format: "%.1f KB", Double(count) / 1024)
    }
}

/// Paste or type an invite link. Either way the receiver is saved only from the mandatory
/// confirmation sheet, never straight from the clipboard or a URL.
struct ResearchConnectButtons: View {
    enum Style { case prominent, list }
    var style: Style = .list
    /// After the confirmation or manual sheet closes, saved or not.
    var changed: () -> Void = {}
    @State private var confirmation = ResearchSetupConfirmation()
    @State private var manual = false
    @State private var error: String?

    var body: some View {
        switch style {
        case .prominent:
            VStack(spacing: 10) {
                Button("Paste invite link", action: paste)
                    .buttonStyle(ResearchPrimaryButtonStyle())
                    .accessibilityIdentifier("research-paste-invite")
                Button("Type it in instead") { manual = true }
                    .buttonStyle(ResearchQuietButtonStyle())
                    .accessibilityIdentifier("research-enter-invite")
                if let error { errorText(error) }
            }
            .modifier(sheets)
        case .list:
            Button("Paste invite link", action: paste)
                .accessibilityIdentifier("research-paste-invite")
                .modifier(sheets)
            Button("Type it in instead") { manual = true }
                .accessibilityIdentifier("research-enter-invite")
            if let error { errorText(error) }
        }
    }

    private var sheets: Sheets { Sheets(confirmation: confirmation, manual: $manual, changed: changed) }

    private struct Sheets: ViewModifier {
        let confirmation: ResearchSetupConfirmation
        @Binding var manual: Bool
        let changed: () -> Void

        func body(content: Content) -> some View {
            content
                .sheet(isPresented: $manual, onDismiss: changed) { ResearchConnectionView() }
                .sheet(item: Binding(get: { confirmation.pending },
                                     set: { if $0 == nil { confirmation.cancel() } })) { config in
                    ResearchSetupConfirmationView(config: config, confirmation: confirmation, close: changed)
                }
        }
    }

    private func errorText(_ text: String) -> some View {
        Text(text).font(.footnote).foregroundStyle(HexTheme.danger).fixedSize(horizontal: false, vertical: true)
    }

    private func paste() {
        error = nil
        // Never echo the clipboard: an invite link carries a credential.
        guard let text = UIPasteboard.general.string?.trimmingCharacters(in: .whitespacesAndNewlines),
              !text.isEmpty else {
            error = "Couldn’t read a link from the clipboard. Copy your invite link, then tap Paste again."
            return
        }
        guard let url = URL(string: text), url.scheme == "hexresearch" else {
            error = "That isn’t a Hex Research invite link. Copy the hexresearch:// link, then try again."
            return
        }
        confirmation.open(url)
        if confirmation.pending == nil { error = confirmation.error }
    }
}
#endif