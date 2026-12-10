import Foundation
import Network
import Observation
import SwiftUI

/// The cleanup model's download, for Settings › Dictation › Clean up what I say: whether it is on
/// the iPhone, whether the connection may download on its own, and the opt-in a cellular-only
/// iPhone needs.
///
/// The model downloads in the background the first time English cleanup runs
/// (`CleanupV3Engine`), but that download waits for Wi-Fi unless the person allows cellular. The
/// status row says which it is waiting for instead of leaving a switch reading On with nothing
/// behind it.
@MainActor
@Observable
final class CleanupV3Download {
    static let shared = CleanupV3Download()

    /// Whether the connection is one a background download may use: Wi-Fi, not a personal hotspot
    /// or Low Data Mode. nil until the monitor's first report.
    private(set) var unmetered: Bool?

    var isInstalled: Bool { CleanupV3Engine.shared.isInstalled }

    /// The opt-in, kept in the App Group and mirrored here so the row reads it at once.
    private(set) var allowsCellular = CleanupTaggerSettings().allowCellularDownload

    @ObservationIgnored private var watching = false
    @ObservationIgnored private var monitor: NWPathMonitor?

    /// What the model weighs, in whole megabytes: its 30,444,561 bytes read 30 MB.
    static var size: String {
        "\(CleanupV3ModelStore.taggerV3MacOS.bytes / 1_000_000)\u{00A0}MB"
    }

    /// Starts watching the connection, and asks for the model when cleanup is on.
    func watch() {
        guard !watching else { return }
        watching = true
        // Simulator scenes run as if on cellular, the same flag the speech models' downloads read.
        if ProcessInfo.processInfo.arguments.contains(SpeechModelDownloadNetwork.cellularLaunchArgument) {
            unmetered = false
            return
        }
        let monitor = NWPathMonitor()
        monitor.pathUpdateHandler = { [weak self] path in
            let unmetered = KeyboardParakeetDownload.isUnmetered(
                satisfied: path.status == .satisfied,
                expensive: path.isExpensive,
                constrained: path.isConstrained,
                cellular: path.usesInterfaceType(.cellular)
            )
            Task { @MainActor in self?.report(unmetered: unmetered) }
        }
        monitor.start(queue: DispatchQueue.global(qos: .utility))
        self.monitor = monitor
        if CleanupTaggerSettings().isEnabled, !isInstalled {
            CleanupV3Engine.shared.prepare()
        }
    }

    /// Wi-Fi arrived: a download that waited for it starts now.
    private func report(unmetered: Bool) {
        self.unmetered = unmetered
        if unmetered, !isInstalled, CleanupTaggerSettings().isEnabled {
            CleanupV3Engine.shared.prepare()
        }
    }

    /// Download on cellular: the opt-in, kept for later downloads, then the model now.
    func downloadOnCellular() {
        CleanupTaggerSettings().allowCellularDownload = true
        allowsCellular = true
        CleanupV3Engine.shared.prepare()
    }
}

/// Under Clean up what I say: the model, while it isn't on the iPhone. Says it waits for Wi-Fi,
/// and offers Download on cellular, so the switch never reads On over a model that never arrives.
struct CleanupV3ModelStatus: View {
    let download: CleanupV3Download

    var body: some View {
        TimelineView(.periodic(from: .now, by: 2)) { _ in
            if !download.isInstalled, let line {
                VStack(alignment: .leading, spacing: 8) {
                    Text(line)
                        .font(.subheadline)
                        .foregroundStyle(HexTheme.textBase)
                        .fixedSize(horizontal: false, vertical: true)
                        .accessibilityIdentifier("cleanup-model-status")
                    if download.unmetered == false, !download.allowsCellular {
                        Button("Download on cellular") { download.downloadOnCellular() }
                            .font(.subheadline.weight(.medium))
                            .foregroundStyle(HexTheme.textBase)
                            .buttonStyle(MultilingualStatusButtonStyle())
                            .accessibilityIdentifier("cleanup-model-download-on-cellular")
                    }
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(.horizontal, 16)
                .padding(.bottom, 12)
            }
        }
        .task { download.watch() }
    }

    /// nil until the first connection report, so the row never says Waiting before it knows.
    private var line: String? {
        guard let unmetered = download.unmetered else { return nil }
        if unmetered || download.allowsCellular {
            return String(localized: "Getting the cleanup model ready (\(CleanupV3Download.size))")
        }
        return String(localized: "Waiting for Wi-Fi (\(CleanupV3Download.size))")
    }
}
