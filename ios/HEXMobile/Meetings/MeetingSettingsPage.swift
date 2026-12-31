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
            Button("Remove", role: .destructive) { controller.diarizer.remove() }
        } message: {
            Text("Labeled meetings keep their speakers. New ones have none until you download it again.")
        }
    }

    // MARK: Speaker labels

    @ViewBuilder
    private var speakers: some View {
        SettingsSectionHeader(title: "Speakers")
        SettingsCard {
            VStack(alignment: .leading, spacing: 10) {
                HStack(spacing: 12) {
                    SettingsRowLabel(title: String(localized: "Speaker labels"), detail: modelLine)
                    Spacer(minLength: 8)
                    modelButton
                }
                if case .downloading(let fraction) = controller.diarizer.state {
                    MeetingProgressBar(fraction: fraction)
                }
            }
            .padding(.horizontal, 16)
            .padding(.vertical, 12)

            if controller.diarizer.isReady {
                SettingsDivider()
                SettingsToggleRow(
                    title: String(localized: "Label automatically"),
                    detail: String(localized: "As soon as a meeting is transcribed"),
                    isOn: binding(\.labelsAutomatically)
                )
            }
        }
    }

    private var modelLine: String {
        switch controller.diarizer.state {
        case .idle:
            String(localized: "Tells voices apart on this iPhone. \(KeyboardParakeetDownload.format(MeetingDiarizerModel.downloadBytes)).")
        case .downloading(let fraction):
            String(localized: "Downloading… \(Int(fraction * 100))%")
        case .preparing:
            String(localized: "Getting ready…")
        case .ready:
            String(localized: "On this iPhone")
        case .failed(let message):
            message
        }
    }

    @ViewBuilder
    private var modelButton: some View {
        switch controller.diarizer.state {
        case .idle:
            Button("Download") { controller.diarizer.download() }.buttonStyle(MeetingChipStyle())
        case .downloading:
            Button("Cancel") { controller.diarizer.cancel() }.buttonStyle(MeetingChipStyle())
        case .preparing:
            ProgressView()
        case .ready:
            Button("Remove") { removing = true }.buttonStyle(MeetingChipStyle())
        case .failed:
            Button("Try again") { controller.diarizer.download() }.buttonStyle(MeetingChipStyle())
        }
    }

    // MARK: Sync

    @ViewBuilder
    private var sync: some View {
        SettingsSectionHeader(title: "Sync to your computer")
        SettingsCard {
            if let name = controller.sync.name {
                HStack(spacing: 12) {
                    Image(systemName: "folder")
                        .foregroundStyle(HexTheme.textMuted)
                        .frame(width: 24)
                    SettingsRowLabel(title: name, detail: syncLine)
                    Spacer(minLength: 8)
                    if controller.sync.state == .syncing {
                        ProgressView()
                    } else {
                        Button("Sync now") { controller.syncAll() }.buttonStyle(MeetingChipStyle())
                    }
                }
                .padding(.horizontal, 16)
                .padding(.vertical, 12)
                SettingsDivider()
                SettingsToggleRow(
                    title: String(localized: "Include audio"),
                    detail: String(localized: "About 115 MB an hour"),
                    isOn: Binding(
                        get: { binding(\.syncsAudio).wrappedValue },
                        set: {
                            binding(\.syncsAudio).wrappedValue = $0
                            controller.syncAll()
                        }
                    )
                )
                SettingsDivider()
                Button { picking = true } label: { SettingsLinkLabel(title: String(localized: "Change folder…")) }
                    .buttonStyle(.plain)
                SettingsDivider()
                Button { controller.chooseSyncFolder(nil) } label: {
                    Text("Stop syncing")
                        .font(.body)
                        .foregroundStyle(HexTheme.danger)
                        .frame(maxWidth: .infinity, minHeight: 54, alignment: .leading)
                        .padding(.horizontal, 16)
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
            } else {
                Button { picking = true } label: {
                    SettingsLinkLabel(title: String(localized: "Choose folder…"), icon: "folder.badge.plus")
                }
                .buttonStyle(.plain)
            }
        }
        if case .failed(let message) = controller.sync.state, !controller.sync.isOn {
            footnote(message)
        }
        footnote(String(localized: "Copies each transcript and its notes to any folder in Files, such as iCloud Drive or a Tailscale drive. There is no Hex server in between."))
    }

    private var syncLine: String {
        switch controller.sync.state {
        case .syncing:
            return String(localized: "Syncing…")
        case .failed(let message):
            return message
        case .idle:
            guard let last = controller.sync.lastSynced else { return String(localized: "Nothing synced yet") }
            if Date().timeIntervalSince(last) < 60 { return String(localized: "Synced just now") }
            return String(localized: "Synced \(MeetingFormat.day(last)), \(MeetingFormat.time(last))")
        }
    }

    // MARK: Recordings

    @ViewBuilder
    private var audio: some View {
        SettingsSectionHeader(title: "Recordings")
        SettingsCard {
            SettingsToggleRow(
                title: String(localized: "Keep audio"),
                detail: String(localized: "Lets you label speakers or transcribe again. Off, it's deleted once the transcript is done."),
                isOn: binding(\.keepsAudio)
            )
        }
        let kept = controller.meetings.reduce(0) { $0 + $1.audioBytes }
        if kept > 0 {
            footnote(String(localized: "Recordings on this iPhone: \(KeyboardParakeetDownload.format(kept))"))
        }
    }

    private func footnote(_ text: String) -> some View {
        Text(text)
            .font(.footnote)
            .foregroundStyle(HexTheme.textMuted)
            .fixedSize(horizontal: false, vertical: true)
            .padding(.horizontal, 16)
    }
}
