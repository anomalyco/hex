import Foundation
import Observation
import SwiftUI

/// Observable download state for Settings › Labs › 14-language speech model (`HEXMobile` only).
@MainActor
@Observable
final class CohereNanoDownload {
    typealias InstallRunner = @Sendable (
        _ progress: @escaping @Sendable (Int64, Int64) -> Void,
        _ preparing: @escaping @Sendable () -> Void
    ) async throws -> Void

    static let shared = CohereNanoDownload()
    static let removedByUserKey = "experiments.cohereNano.removed"
    static let mobileDataKey = "experiments.cohereNano.mobileData"
    static let keyboardLoadGuardModel = "keyboardCohereNano"

    enum State: Equatable {
        case idle
        case waitingForWiFi
        case downloading(received: Int64, total: Int64)
        case preparing
        case ready
        case failed(String)
    }

    private(set) var state = State.idle
    private(set) var revision = 0
    @ObservationIgnored var onInstalled: (@MainActor () -> Void)?
    @ObservationIgnored private var task: Task<Void, Never>?
    @ObservationIgnored private var runGeneration = 0
    @ObservationIgnored private var startedAutomatically = false
    @ObservationIgnored private var suppressedForSession = false
    @ObservationIgnored private var watching = false
    @ObservationIgnored private let defaults: UserDefaults?
    @ObservationIgnored private let network: SpeechModelDownloadNetwork
    @ObservationIgnored private let isInstalledCheck: () -> Bool
    @ObservationIgnored private let freeBytesCheck: () -> Int64?
    @ObservationIgnored private let mayAutoDownloadInProcess: () -> Bool
    @ObservationIgnored private let installRunner: InstallRunner
    @ObservationIgnored private let removeRunner: () -> Int64
    @ObservationIgnored private let removePartialRunner: () -> Void

    init(
        defaults: UserDefaults? = KeyboardBridge.sharedDefaults,
        network: SpeechModelDownloadNetwork = .shared,
        isInstalled: @escaping () -> Bool = { CohereNanoModelStore.isInstalled() },
        freeBytes: @escaping () -> Int64? = { KeyboardParakeetDownload.freeBytes() },
        mayAutoDownloadInProcess: @escaping () -> Bool = {
            !ProcessInfo.processInfo.arguments.contains("--snap-state")
                && ProcessInfo.processInfo.environment["XCTestConfigurationFilePath"] == nil
        },
        install: @escaping InstallRunner = { onProgress, onPreparing in
            try await CohereNanoInstaller.install(
                fetch: { partial in
                    try await CohereNanoInstaller.fetchArchive(to: partial, progress: onProgress)
                },
                preparing: onPreparing
            )
        },
        remove: @escaping () -> Int64 = { CohereNanoInstaller.remove() },
        removePartial: @escaping () -> Void = { CohereNanoInstaller.removePartial() }
    ) {
        self.defaults = defaults
        self.network = network
        self.isInstalledCheck = isInstalled
        self.freeBytesCheck = freeBytes
        self.mayAutoDownloadInProcess = mayAutoDownloadInProcess
        self.installRunner = install
        self.removeRunner = remove
        self.removePartialRunner = removePartial
        if isInstalled() {
            state = .ready
        }
    }

    var isInstalled: Bool {
        _ = revision
        return isInstalledCheck()
    }

    var isRemovedByUser: Bool {
        defaults?.bool(forKey: Self.removedByUserKey) ?? false
    }

    private var allowsMobileData: Bool {
        get { defaults?.bool(forKey: Self.mobileDataKey) ?? false }
        set { defaults?.set(newValue, forKey: Self.mobileDataKey) }
    }

    var installedBytes: Int64 {
        _ = revision
        return KeyboardParakeetDownload.bytesOnDisk(CohereNanoModelStore.directory)
    }

    var isFailed: Bool {
        if case .failed = state { return true }
        return false
    }

    func fail(_ message: String) {
        guard task == nil else { return }
        state = .failed(message)
    }

    func settle() {
        guard task == nil else { return }
        state = isInstalled ? .ready : .idle
    }

    /// Starts or resumes the download on launch/foreground when the Labs toggle is on.
    func startAutomaticallyIfNeeded() {
        guard mayAutoDownloadInProcess() else { return }
        if isInstalled {
            if case .failed = state { return }
            state = .ready
            return
        }
        guard CohereNanoSettings(defaults: defaults).isEnabled,
              task == nil,
              !suppressedForSession,
              !isRemovedByUser else {
            return
        }
        if case .failed = state { return }
        watch()
        if allowsMobileData || network.isUnmetered == true {
            beginDownload(automatic: !allowsMobileData)
        } else {
            state = .waitingForWiFi
        }
    }

    /// User turned the Labs switch ON: starts Wi-Fi download if not installed.
    func switchTurnedOn() {
        forgetLoadGuards()
        defaults?.removeObject(forKey: Self.removedByUserKey)
        suppressedForSession = false
        if case .failed = state { state = .idle }
        if isInstalled {
            state = .ready
            return
        }
        startAutomaticallyIfNeeded()
    }

    /// User turned the Labs switch OFF: cancels any active download and removes `.partial`,
    /// keeping a finished install until the user taps Remove.
    func switchTurnedOff() {
        suppressedForSession = true
        allowsMobileData = false
        stopTask()
        removePartialRunner()
        state = isInstalled ? .ready : .idle
        revision += 1
    }

    /// Manual start on any connection (e.g. tapping Download or Try again).
    func start() {
        suppressedForSession = false
        defaults?.removeObject(forKey: Self.removedByUserKey)
        forgetLoadGuards()
        if isInstalled {
            state = .ready
            return
        }
        beginDownload(automatic: false)
    }

    /// Allows the active download to run on cellular / metered connections until installed.
    func useMobileData() {
        allowsMobileData = true
        suppressedForSession = false
        defaults?.removeObject(forKey: Self.removedByUserKey)
        beginDownload(automatic: false)
    }

    /// Cancels an in-flight download for this session.
    func cancel() {
        suppressedForSession = true
        allowsMobileData = false
        stopTask()
        state = isInstalled ? .ready : .idle
    }

    func retry() {
        if case .failed = state { state = .idle }
        start()
    }

    /// Removes the installed model, `.partial` zip, and compile/guard records.
    @discardableResult
    func remove() -> Int64 {
        defaults?.set(true, forKey: Self.removedByUserKey)
        allowsMobileData = false
        suppressedForSession = true
        stopTask()
        let freed = removeRunner()
        CohereNanoSettings(defaults: defaults).setKeyboardState(nil)
        ParakeetCompileRecord(key: CohereNanoTranscriber.compileRecordKey).forget()
        forgetLoadGuards()
        state = .idle
        revision += 1
        return freed
    }

    private func forgetLoadGuards() {
        ParakeetLoadGuard(model: CohereNanoTranscriber.loadGuardModel).forget()
        ParakeetLoadGuard(model: Self.keyboardLoadGuardModel, defaults: defaults ?? .standard).forget()
    }

    private func beginDownload(automatic: Bool) {
        guard task == nil, !isInstalled else { return }
        if let free = freeBytesCheck(), free < CohereNanoInstaller.freeSpaceNeeded {
            let needed = KeyboardParakeetDownload.format(CohereNanoInstaller.freeSpaceNeeded)
            state = .failed(String(localized: "Free up \(needed) to download the 14-language speech model."))
            return
        }
        startedAutomatically = automatic
        runGeneration += 1
        let generation = runGeneration
        let install = installRunner
        let expected = CohereNanoModelStore.release.bytes
        state = .downloading(received: 0, total: expected)
        let onProgress: @Sendable (Int64, Int64) -> Void = { [weak self] received, total in
            Task { @MainActor [weak self] in
                self?.show(.downloading(received: received, total: total), generation: generation)
            }
        }
        let onPreparing: @Sendable () -> Void = { [weak self] in
            Task { @MainActor [weak self] in
                self?.show(.preparing, generation: generation)
            }
        }
        task = Task.detached(priority: .utility) { [weak self] in
            do {
                try await install(onProgress, onPreparing)
                guard !Task.isCancelled else { return }
                await self?.finish(.ready, generation: generation)
            } catch {
                guard !Task.isCancelled, !(error is CancellationError) else { return }
                print("14-language speech model: install stopped: \(error)")
                var isNetworkError = error is URLError
                if case CohereNanoInstaller.InstallError.badStatus = error {
                    isNetworkError = true
                }
                let message = isNetworkError
                    ? String(localized: "The 14-language speech model didn't download. Check your connection and try again.")
                    : String(localized: "The 14-language speech model couldn't be prepared. Try again.")
                await self?.finish(.failed(message), generation: generation)
            }
        }
    }

    private func watch() {
        network.watch()
        guard !watching else { return }
        watching = true
        network.observe { [weak self] unmetered in
            self?.networkChanged(unmetered)
        }
    }

    private func networkChanged(_ unmetered: Bool) {
        if unmetered {
            startAutomaticallyIfNeeded()
        } else if task != nil, startedAutomatically, !allowsMobileData {
            stopTask()
            if CohereNanoSettings(defaults: defaults).isEnabled, !isInstalled {
                state = .waitingForWiFi
            }
        } else if task == nil,
                  !isInstalled,
                  !suppressedForSession,
                  !isRemovedByUser,
                  !allowsMobileData,
                  CohereNanoSettings(defaults: defaults).isEnabled,
                  case .idle = state {
            state = .waitingForWiFi
        }
    }

    private func show(_ next: State, generation: Int) {
        guard task != nil, generation == runGeneration else { return }
        switch (state, next) {
        case (.downloading(let shown, _), .downloading(let received, _)) where received <= shown:
            return
        case (.preparing, .downloading):
            return
        default:
            state = next
        }
    }

    private func finish(_ next: State, generation: Int) {
        guard generation == runGeneration else { return }
        task = nil
        startedAutomatically = false
        state = next
        revision += 1
        if next == .ready {
            allowsMobileData = false
            CohereNanoSettings(defaults: defaults).setKeyboardState(nil)
            forgetLoadGuards()
            onInstalled?()
        }
    }

    private func stopTask() {
        runGeneration += 1
        guard let running = task else { return }
        task = nil
        startedAutomatically = false
        running.cancel()
    }
}

/// Inline status and action row under Settings › Labs › 14-language speech model.
struct CohereNanoStatus: View {
    let download: CohereNanoDownload
    var onChanged: () -> Void = {}

    var body: some View {
        let installed = download.isInstalled
        let bytes = installed ? download.installedBytes : 0
        let settings = CohereNanoSettings()
        VStack(alignment: .leading, spacing: 8) {
            Text(Self.line(
                state: download.state,
                installed: installed,
                enabled: settings.isEnabled,
                keyboardEligible: CohereNanoModelStore.isKeyboardEligible(),
                keyboardState: settings.keyboardState?.state
            ))
            .font(.footnote)
            .foregroundStyle(HexTheme.textMuted)
            .fixedSize(horizontal: false, vertical: true)
            .accessibilityIdentifier("multilingual-14-status")

            if case .downloading(let received, let total) = download.state {
                let share = total > 0 ? min(1, max(0, Double(received) / Double(total))) : 0
                ProgressView(value: share)
                    .tint(HexTheme.textBase)
                    .accessibilityLabel(String(localized: "Download progress"))
                    .accessibilityValue("\(Int((share * 100).rounded()))%")
            }

            HStack(spacing: 12) {
                action(installed: installed, bytes: bytes)
            }
            .font(.subheadline.weight(.medium))
            .foregroundStyle(HexTheme.textBase)
            .buttonStyle(MultilingualStatusButtonStyle())
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(.horizontal, 16)
        .padding(.bottom, 10)
    }

    @ViewBuilder
    private func action(installed: Bool, bytes: Int64) -> some View {
        switch download.state {
        case .waitingForWiFi:
            Button("Use mobile data") {
                download.useMobileData()
            }
            .accessibilityLabel(String(localized: "Use mobile data to download the 14-language speech model"))
            .accessibilityIdentifier("multilingual-14-mobile-data")
        case .downloading:
            Button("Cancel") {
                download.cancel()
            }
            .accessibilityLabel(String(localized: "Cancel 14-language speech model download"))
            .accessibilityIdentifier("multilingual-14-cancel")
        case .preparing:
            EmptyView()
        case .failed:
            Button("Try again") {
                download.retry()
                onChanged()
            }
            .accessibilityLabel(String(localized: "Try getting the 14-language speech model ready again"))
            .accessibilityIdentifier("multilingual-14-try-again")
            if installed {
                removeButton(bytes: bytes)
            }
        case .ready where installed, .idle where installed:
            removeButton(bytes: bytes)
        case .ready, .idle:
            Button("Download") {
                download.start()
            }
            .accessibilityLabel(String(localized: "Download 14-language speech model"))
            .accessibilityIdentifier("multilingual-14-download")
        }
    }

    private func removeButton(bytes: Int64) -> some View {
        Button {
            download.remove()
            onChanged()
        } label: {
            if bytes > 0 {
                Text("Remove (\(KeyboardParakeetDownload.wholeMegabytes(bytes)))")
            } else {
                Text("Remove")
            }
        }
        .accessibilityLabel(String(localized: "Remove 14-language speech model"))
        .accessibilityIdentifier("multilingual-14-remove")
    }

    static func line(
        state: CohereNanoDownload.State,
        installed: Bool,
        enabled: Bool,
        keyboardEligible: Bool,
        keyboardState: CohereNanoSettings.KeyboardState?,
        downloadBytes: Int64 = CohereNanoModelStore.release.bytes
    ) -> String {
        switch state {
        case .waitingForWiFi:
            return String(localized: "Waiting for Wi-Fi")
        case .downloading:
            return String(localized: "Downloading…")
        case .preparing:
            return String(localized: "Getting ready…")
        case .failed(let message):
            return message
        case .ready where installed, .idle where installed:
            if enabled && keyboardEligible {
                switch keyboardState {
                case .ready:
                    return String(localized: "Ready in app and keyboard")
                case .preparing:
                    return String(localized: "Getting ready in keyboard…")
                case .unavailable, .none:
                    return String(localized: "Ready in app")
                }
            }
            return String(localized: "Ready in app")
        case .ready, .idle:
            return String(localized: "Not downloaded · \(KeyboardParakeetDownload.wholeMegabytes(downloadBytes))")
        }
    }
}
