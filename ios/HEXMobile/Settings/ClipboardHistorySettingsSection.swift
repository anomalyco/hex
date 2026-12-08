import SwiftUI
import UIKit

/// Settings › Labs › Keyboard › Clipboard history card (OFF by default).
/// Single master switch; turning it ON reveals retention, Paste access note, and Clear controls
/// inline in the same card. Turning it OFF stops reading and deletes all stored clipboard clips.
struct ClipboardHistorySettingsSection: View {
    @Environment(\.openURL) private var openURL
    @Binding var revision: Int
    @State private var counts = ClipboardHistoryCounts(unpinnedClips: 0, pinnedClips: 0, dictations: 0)
    @State private var confirmingClear = false

    private var isEnabled: Bool {
        _ = revision
        return ClipboardHistorySettings().isEnabled
    }

    private var retention: ClipboardRetention {
        _ = revision
        return ClipboardHistorySettings().retention
    }

    var body: some View {
        SettingsSectionHeader(title: "Clipboard")

        SettingsCard {
            SettingsToggleRow(
                title: String(localized: "Clipboard history"),
                detail: String(localized: "Keeps recent copies and dictations on this iPhone. Hold Paste or tap the clipboard icon to open."),
                isOn: Binding(
                    get: { isEnabled },
                    set: { enabled in
                        ClipboardHistorySettings().setEnabled(enabled, store: .shared)
                        refreshCounts()
                        revision += 1
                    }
                )
            )

            if isEnabled {
                SettingsDivider()
                retentionRow
                SettingsDivider()
                pasteAccessRow
                SettingsDivider()
                clearRow
            }
        }
        .onAppear {
            refreshCounts()
        }
    }

    private var retentionRow: some View {
        VStack(alignment: .leading, spacing: 4) {
            SettingsAdaptiveRow(title: String(localized: "Keep clips for")) {
                Menu {
                    ForEach(ClipboardRetention.allCases, id: \.self) { option in
                        Button {
                            ClipboardHistorySettings().retention = option
                            ClipboardHistoryStore.shared.reload()
                            refreshCounts()
                            revision += 1
                        } label: {
                            if retention == option {
                                Label(option.label, systemImage: "checkmark")
                            } else {
                                Text(option.label)
                            }
                        }
                    }
                } label: {
                    SettingsMenuValue(value: retention.label)
                }
                .accessibilityLabel(String(localized: "Keep clips for"))
            }
            Text("Applies to unpinned clips. Pinned clips stay until you delete them.")
                .font(.footnote)
                .foregroundStyle(HexTheme.textMuted)
                .fixedSize(horizontal: false, vertical: true)
        }
        .padding(.horizontal, 16)
        .padding(.vertical, 10)
        .frame(minHeight: 50)
    }

    private var pasteAccessRow: some View {
        HStack(alignment: .center, spacing: 12) {
            VStack(alignment: .leading, spacing: 3) {
                Text("Paste access")
                    .font(.subheadline.weight(.medium))
                    .foregroundStyle(HexTheme.textBase)
                Text("For automatic capture and Universal Clipboard, choose Settings › Apps › Hex › Paste from Other Apps › Allow.")
                    .font(.footnote)
                    .foregroundStyle(HexTheme.textMuted)
                    .fixedSize(horizontal: false, vertical: true)
            }
            Spacer(minLength: 4)
            Button("Settings") {
                if let url = URL(string: UIApplication.openSettingsURLString) {
                    openURL(url)
                }
            }
            .font(.subheadline.weight(.medium))
            .foregroundStyle(HexTheme.textBase)
            .padding(.horizontal, 12)
            .frame(height: 28)
            .background(Color.white.opacity(0.09), in: Capsule())
            .buttonStyle(.plain)
            .accessibilityLabel(String(localized: "Open iOS Settings for paste access"))
        }
        .padding(.horizontal, 16)
        .padding(.vertical, 10)
        .frame(minHeight: 50)
    }

    private var clearRow: some View {
        Button {
            confirmingClear = true
        } label: {
            HStack(spacing: 12) {
                Text("Clear clipboard history")
                    .font(.body)
                    .foregroundStyle(counts.isEmpty ? HexTheme.textMuted : HexTheme.danger)
                Spacer(minLength: 8)
                Text(counts.summaryText)
                    .font(.footnote)
                    .foregroundStyle(HexTheme.textMuted)
                    .multilineTextAlignment(.trailing)
            }
            .frame(maxWidth: .infinity, minHeight: 50, alignment: .leading)
            .padding(.horizontal, 16)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .disabled(counts.isEmpty)
        .accessibilityLabel(String(localized: "Clear clipboard history"))
        .accessibilityValue(counts.summaryText)
        .confirmationDialog("Clear clipboard history?", isPresented: $confirmingClear, titleVisibility: .visible) {
            if counts.unpinnedClips > 0 {
                Button("Clear unpinned", role: .destructive) {
                    ClipboardHistoryStore.shared.clearUnpinnedClips()
                    refreshCounts()
                }
            }
            if counts.pinnedClips > 0 {
                Button("Clear all clips", role: .destructive) {
                    ClipboardHistoryStore.shared.deleteAllClips()
                    refreshCounts()
                }
            }
            if counts.totalClips == 0 && counts.dictations > 0 {
                Button("Clear dictations", role: .destructive) {
                    ClipboardHistoryStore.shared.clearUnpinnedDictations()
                    refreshCounts()
                }
            }
        } message: {
            if counts.pinnedClips > 0 {
                Text("Clear unpinned keeps your pinned clips.")
            }
        }
    }

    private func refreshCounts() {
        ClipboardHistoryStore.shared.reload()
        counts = ClipboardHistoryStore.shared.counts()
    }
}
