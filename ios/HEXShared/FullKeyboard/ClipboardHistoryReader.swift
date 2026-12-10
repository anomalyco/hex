import Foundation
import UIKit

/// Non-blocking, Universal-Clipboard-aware pasteboard observer and reader for `HEXKeyboard`.
///
/// Inspects only UTI metadata (`hasStrings`, `hasURLs`, `types`, `changeCount`) on the main actor
/// before dispatching any `.string` / `.url` read onto a dedicated serial queue. Remote Continuity
/// payloads (Mac ↔ iPhone ↔ iPad) pull lazily over Wi-Fi/Bluetooth and can block for 0.5–2 s;
/// keeping the read off the main thread guarantees typing never freezes.
@MainActor
final class ClipboardHistoryReader {
    /// Minimum read duration treated as a remote Universal Clipboard fetch once a prior fast
    /// cross-app read has already confirmed `Paste from Other Apps` is `Allow`.
    static let remoteReadThreshold: TimeInterval = 0.45

    private let store: ClipboardHistoryStore
    private let tracker: KeyboardClipboardTracker
    private let settings: ClipboardHistorySettings
    private let readQueue = DispatchQueue(label: "anomaly.hex.clipboard-read", qos: .userInitiated)

    private var observer: NSObjectProtocol?
    private var generation: UInt64 = 0
    private var inFlightChangeCount: Int?
    private(set) var isReading = false

    /// Called on the main actor when a clip is added, reading state changes, or paste access flags update.
    var onStateChange: (() -> Void)?
    /// Dynamic sensitivity & Full Access checks evaluated right before starting and right after
    /// completing an asynchronous read.
    var isSensitiveField: () -> Bool = { false }
    var hasFullAccess: () -> Bool = { false }

    init(
        store: ClipboardHistoryStore,
        tracker: KeyboardClipboardTracker,
        settings: ClipboardHistorySettings? = nil
    ) {
        self.store = store
        self.tracker = tracker
        self.settings = settings ?? store.settings
    }

    func startObserving() {
        guard observer == nil, settings.isEnabled, hasFullAccess() else { return }
        observer = NotificationCenter.default.addObserver(
            forName: UIPasteboard.changedNotification,
            object: UIPasteboard.general,
            queue: .main
        ) { [weak self] _ in
            MainActor.assumeIsolated {
                self?.checkIfChanged(force: false)
            }
        }
    }

    func stopObserving() {
        if let observer {
            NotificationCenter.default.removeObserver(observer)
            self.observer = nil
        }
        cancelInFlight()
    }

    func cancelInFlight() {
        generation &+= 1
        inFlightChangeCount = nil
        if isReading {
            isReading = false
            onStateChange?()
        }
    }

    /// Checks `UIPasteboard.general.changeCount` and UTI metadata; if eligible, reads text off the
    /// main thread. Passing `force: true` re-reads the current `changeCount` (for the manual
    /// Refresh / Read clipboard button inside the panel).
    func checkIfChanged(force: Bool = false) {
        guard settings.isEnabled, hasFullAccess(), !isSensitiveField() else { return }

        let pasteboard = UIPasteboard.general
        let changeCount = pasteboard.changeCount

        if !force, settings.lastSeenChangeCount == changeCount {
            return
        }
        if isReading, inFlightChangeCount == changeCount {
            return
        }

        // Skip copies written by Hex itself (transcript copy, selection Copy/Cut).
        if tracker.isOwnedCopy(changeCount: changeCount) {
            settings.lastSeenChangeCount = changeCount
            return
        }

        let hasStrings = pasteboard.hasStrings
        let hasURLs = pasteboard.hasURLs
        guard hasStrings || hasURLs else {
            settings.lastSeenChangeCount = changeCount
            return
        }

        // Metadata-only check: skips concealed/transient/password-manager items and raw file URLs
        // without touching `.string` or triggering iOS's "Allow Paste" banner.
        guard ClipboardPrivacy.isAllowedPasteboardTypes(pasteboard.types) else {
            settings.lastSeenChangeCount = changeCount
            return
        }

        // Record `changeCount` immediately so a refused "Allow Paste" prompt or keyboard dismiss
        // never loops repeatedly on the same pasteboard entry.
        settings.lastSeenChangeCount = changeCount

        generation &+= 1
        let activeGeneration = generation
        inFlightChangeCount = changeCount
        isReading = true
        onStateChange?()

        readQueue.async { [weak self] in
            let started = ProcessInfo.processInfo.systemUptime
            let general = UIPasteboard.general
            let value: String? = if hasStrings {
                general.string
            } else if hasURLs {
                general.url?.absoluteString
            } else {
                nil
            }
            let elapsed = ProcessInfo.processInfo.systemUptime - started

            DispatchQueue.main.async {
                self?.finishRead(
                    generation: activeGeneration,
                    changeCount: changeCount,
                    value: value,
                    elapsed: elapsed
                )
            }
        }
    }

    private func finishRead(
        generation completedGeneration: UInt64,
        changeCount: Int,
        value: String?,
        elapsed: TimeInterval
    ) {
        guard completedGeneration == generation else { return }
        inFlightChangeCount = nil
        isReading = false

        guard settings.isEnabled, hasFullAccess() else {
            onStateChange?()
            return
        }

        guard let text = value else {
            // `hasStrings || hasURLs` was true but `.string` returned nil (e.g. Don't Allow Paste
            // under iOS's default Ask setting, or a timed-out remote read).
            settings.pasteAccessNeedsAllow = true
            onStateChange?()
            return
        }

        // A read succeeded: clear the inline paste-access hint right away.
        settings.pasteAccessNeedsAllow = false

        let previouslySilent = settings.hasConfirmedSilentPaste
        if elapsed < KeyboardClipboardTracker.askedReadDuration,
           !tracker.isOwnedCopy(changeCount: changeCount) {
            settings.hasConfirmedSilentPaste = true
            tracker.recordSilentPaste()
        }

        // Only badge Universal Clipboard when a prior fast read already proved `Allow` is on;
        // otherwise a slow read is indistinguishable from waiting on the "Allow Paste" prompt.
        let fromUniversal = previouslySilent && elapsed >= Self.remoteReadThreshold

        if !isSensitiveField(), !text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
            store.addClip(text, fromUniversalClipboard: fromUniversal)
        }
        onStateChange?()
    }
}
