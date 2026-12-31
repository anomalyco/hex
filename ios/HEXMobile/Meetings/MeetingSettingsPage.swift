import SwiftUI
import UniformTypeIdentifiers

/// Meetings › Settings: speaker labels, the folder meetings are copied to, and the recordings.
struct MeetingSettingsPage: View {
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    let controller: MeetingsController
    @State private var revision = 0
    @State private var picking = false
    @State private var removing = false

    private var settings: MeetingSettings { controller.settings }
    private var isLabeling: Bool {
        controller.stages.values.contains { if case .labeling = $0 { true } else { false } }
    }

    private func binding(_ keyPath: WritableKeyPath<MeetingSettings, Bool>) -> Binding<Bool> {
        Binding(
            get: {
                _ = revision
                return settings[keyPath: keyPath]
            },
            set: { value in
                var current = settings
                current[keyPath: keyPath] = value
                revision += 1
            }
        )
    }

    var body: some View {
        SettingsPageScaffold(title: "Meetings settings") {
            speakers
            sync
            audio
        }
        .animation(HexMotion.settleAnimation(reduceMotion: reduceMotion), value: controller.diarizer.state)
        .animation(HexMotion.settleAnimation(reduceMotion: reduceMotion), value: controller.sync.isOn)
        .fileImporter(isPresented: $picking, allowedContentTypes: [.folder]) { result in
            if case .success(let url) = result { controller.chooseSyncFolder(url) }
        }
        .confirmationDialog("Remove speaker labels?", isPresented: $removing, titleVisibility: .visible) {
            Button("Remove", role: .destructive) {
                if !isLabeling { controller.diarizer.remove() }
            }
            .disabled(isLabeling)
        } message: {
            Text("Labeled meetings keep their speakers. New ones have none until you download it again.")
        }
    }

    // MARK: Speaker labels

    @ViewBuilder
    private var speakers: some View {
        SettingsSectionHeader(title: "Speakers")
        MeetingCard {
            VStack(alignment: .leading, spacing: 14) {
                HStack(spacing: 13) {
                    MeetingTile(icon: "person.wave.2.fill")
                    VStack(alignment: .leading, spacing: 3) {
                        Text("Speaker labels")
                            .font(.body)
                            .foregroundStyle(MeetingInk.primary)
                        modelLine
                            .font(.footnote)
                            .monospacedDigit()
                            .foregroundStyle(MeetingInk.secondary)
                    }
                    Spacer(minLength: 8)
                    modelButton
                }
                if case .downloading(let fraction) = controller.diarizer.state {
                    MeetingProgressBar(fraction: fraction)
                        .padding(.bottom, 3)
                        .transition(.opacity)
                }
            }
            .padding(.leading, 14)
            .padding(.trailing, MeetingMetric.inset)
            .padding(.vertical, 14)

            if controller.diarizer.isReady {
                SettingsDivider(leading: MeetingTile.textEdge)
                toggle(
                    String(localized: "Label automatically"), String(localized: "As soon as a meeting is transcribed"),
                    binding(\.labelsAutomatically)
                )
            }
        }
        if !controller.diarizer.isReady {
            MeetingFootnote(text: String(localized: "Tells voices apart, up to 12 in one meeting. It runs on this iPhone, like the transcript."))
        }
    }

    @ViewBuilder
    private var modelLine: some View {
        switch controller.diarizer.state {
        case .idle:
            Text("\(KeyboardParakeetDownload.format(MeetingDiarizerModel.downloadBytes)) · On-device")
        case .downloading(let fraction):
            Text("Downloading… \(Int(fraction * 100))%")
                .contentTransition(.numericText(value: fraction))
        case .preparing:
            Text("Getting ready…")
        case .ready:
            HStack(spacing: 7) {
                MeetingDot(color: HexTheme.success, size: 5.5)
                    .padding(.leading, 3)
                Text("On this iPhone")
            }
        case .failed(let message):
            Text(message)
                .foregroundStyle(MeetingInk.hold)
        }
    }

    @ViewBuilder
    private var modelButton: some View {
        switch controller.diarizer.state {
        case .idle:
            Button("Download") { controller.diarizer.download() }.buttonStyle(MeetingChipStyle(prominent: true))
        case .downloading:
            Button("Cancel") { controller.diarizer.cancel() }.buttonStyle(MeetingChipStyle())
        case .preparing:
            MeetingProgressRing(fraction: nil, size: 20)
        case .ready:
            Button("Remove") { removing = true }
                .buttonStyle(MeetingChipStyle())
                .disabled(isLabeling)
        case .failed:
            Button("Try again") { controller.diarizer.download() }.buttonStyle(MeetingChipStyle())
        }
    }

    // MARK: Sync

    @ViewBuilder
    private var sync: some View {
        SettingsSectionHeader(title: "Sync to your computer")
        MeetingCard {
            if let name = controller.sync.name {
                HStack(spacing: 13) {
                    MeetingTile(icon: "folder.fill")
                    VStack(alignment: .leading, spacing: 3) {
                        Text(name)
                            .font(.body)
                            .foregroundStyle(MeetingInk.primary)
                            .lineLimit(1)
                        syncLine
                            .font(.footnote)
                            .foregroundStyle(MeetingInk.secondary)
                    }
                    Spacer(minLength: 8)
                    if controller.sync.state == .syncing {
                        MeetingProgressRing(fraction: nil, size: 20)
                    } else {
                        Button("Sync now") { controller.syncAll() }.buttonStyle(MeetingChipStyle())
                    }
                }
                .padding(.leading, 14)
                .padding(.trailing, MeetingMetric.inset)
                .padding(.vertical, 14)
                SettingsDivider(leading: MeetingTile.textEdge)
                toggle(
                    String(localized: "Include audio"), String(localized: "About 115 MB an hour"),
                    Binding(
                        get: { binding(\.syncsAudio).wrappedValue },
                        set: {
                            binding(\.syncsAudio).wrappedValue = $0
                            controller.syncAll()
                        }
                    )
                )
                .disabled(!binding(\.keepsAudio).wrappedValue)
                SettingsDivider(leading: MeetingTile.textEdge)
                Button { picking = true } label: { action(String(localized: "Change folder…"), MeetingInk.primary) }
                    .buttonStyle(MeetingPressStyle(scale: 1))
                SettingsDivider(leading: MeetingTile.textEdge)
                Button { controller.chooseSyncFolder(nil) } label: { action(String(localized: "Stop syncing"), MeetingInk.live) }
                    .buttonStyle(MeetingPressStyle(scale: 1))
            } else {
                Button { picking = true } label: {
                    HStack(spacing: 13) {
                        MeetingTile(icon: "folder.fill.badge.plus")
                        Text("Choose folder…")
                            .font(.body)
                            .foregroundStyle(MeetingInk.primary)
                        Spacer(minLength: 8)
                        Image(systemName: "chevron.right")
                            .font(.subheadline.weight(.medium))
                            .foregroundStyle(MeetingInk.tertiary)
                    }
                    .padding(.leading, 14)
                    .padding(.trailing, MeetingMetric.inset)
                    .padding(.vertical, 12)
                    .contentShape(Rectangle())
                }
                .buttonStyle(MeetingPressStyle(scale: 1))
            }
        }
        if case .failed(let message) = controller.sync.state, !controller.sync.isOn {
            MeetingFootnote(text: message)
        }
        MeetingFootnote(text: String(localized: "Copies each transcript and its notes to any folder in Files, such as iCloud Drive or a Tailscale drive. There is no Hex server in between."))
    }

    @ViewBuilder
    private var syncLine: some View {
        switch controller.sync.state {
        case .syncing:
            Text("Syncing…")
        case .failed(let message):
            Text(message)
                .foregroundStyle(MeetingInk.hold)
        case .idle:
            if let last = controller.sync.lastSynced {
                HStack(spacing: 5) {
                    Image(systemName: "checkmark")
                        .font(.system(size: 9.5, weight: .bold))
                        .foregroundStyle(HexTheme.success)
                    Text(syncedAt(last))
                }
            } else {
                Text("Nothing synced yet")
            }
        }
    }

    private func syncedAt(_ last: Date) -> String {
        if Date().timeIntervalSince(last) < 60 { return String(localized: "Synced just now") }
        return String(localized: "Synced \(MeetingFormat.day(last)), \(MeetingFormat.time(last))")
    }

    // MARK: Recordings

    @ViewBuilder
    private var audio: some View {
        SettingsSectionHeader(title: "Recordings")
        MeetingCard {
            HStack(spacing: 13) {
                MeetingTile(icon: "waveform")
                SettingsRowLabel(title: String(localized: "Keep audio"), detail: kept)
                Spacer(minLength: 8)
                Toggle("Keep audio", isOn: binding(\.keepsAudio))
                    .labelsHidden()
                    .tint(HexTheme.success)
            }
            .padding(.leading, 14)
            .padding(.trailing, MeetingMetric.inset)
            .padding(.vertical, 13)
        }
        MeetingFootnote(text: String(localized: "Lets you listen back, label speakers or transcribe again. Off, a recording is deleted once its transcript is done."))
    }

    private var kept: String? {
        let bytes = controller.meetings.reduce(0) { $0 + $1.audioBytes }
        return bytes > 0 ? String(localized: "\(KeyboardParakeetDownload.format(bytes)) on this iPhone") : nil
    }

    // MARK: Rows

    /// Under a row with a tile, its words on the same edge.
    private func toggle(_ title: String, _ detail: String, _ isOn: Binding<Bool>) -> some View {
        Toggle(isOn: isOn) { SettingsRowLabel(title: title, detail: detail) }
            .tint(HexTheme.success)
            .padding(.leading, MeetingTile.textEdge)
            .padding(.trailing, MeetingMetric.inset)
            .padding(.vertical, 11)
    }

    private func action(_ title: String, _ ink: Color) -> some View {
        Text(title)
            .font(.body)
            .foregroundStyle(ink)
            .frame(maxWidth: .infinity, minHeight: 50, alignment: .leading)
            .padding(.leading, MeetingTile.textEdge)
            .contentShape(Rectangle())
    }
}

/// A row's icon on a small lit tile.
private struct MeetingTile: View {
    let icon: String

    /// Where the words after a tile begin.
    static let textEdge: CGFloat = 14 + 36 + 13

    var body: some View {
        Image(systemName: icon)
            .font(.system(size: 15, weight: .medium))
            .symbolRenderingMode(.hierarchical)
            .foregroundStyle(HexTheme.warmPearl)
            .frame(width: 36, height: 36)
            .background {
                RoundedRectangle(cornerRadius: 10, style: .continuous)
                    .fill(LinearGradient(
                        colors: [Color.white.opacity(0.12), Color.white.opacity(0.065)], startPoint: .top, endPoint: .bottom
                    ))
                    .overlay {
                        RoundedRectangle(cornerRadius: 10, style: .continuous)
                            .strokeBorder(.meetingEdge(strength: 1.3), lineWidth: MeetingMetric.hairline)
                    }
            }
            .accessibilityHidden(true)
    }
}