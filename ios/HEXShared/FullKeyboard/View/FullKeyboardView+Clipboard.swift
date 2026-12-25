import UIKit

/// Settings › Labs › Keyboard › Clipboard history inside `FullKeyboardView`, mirroring
/// `FullKeyboardView+Emoji.swift`: swaps `ClipboardPanelView` over the strip and key plane at the
/// exact same frame/height so the keyboard never jumps height.
@MainActor
extension FullKeyboardView {
    var clipboardHistoryEnabled: Bool {
        clipboardHistoryOverride ?? clipboardStore.settings.isEnabled
    }

    var isShowingClipboard: Bool {
        clipboardPanel != nil
    }

    /// True in password, login, OTP, or card-number fields: stops capture and hides panel & chip.
    var isSensitiveClipboardField: Bool {
        ClipboardPrivacy.isSensitiveField(
            isSecureTextEntry: engine.target.isSecureTextEntry,
            textContentType: engine.target.textContentType,
            keyboardType: engine.target.keyboardType,
            autocorrectionType: engine.target.autocorrectionType
        )
    }

    /// True in secure/password fields where even the Paste chip is hidden while the Lab is on.
    var hidesPasteInPasswordField: Bool {
        clipboardHistoryEnabled && ClipboardPrivacy.isPasswordField(
            isSecureTextEntry: engine.target.isSecureTextEntry,
            textContentType: engine.target.textContentType
        )
    }

    var showsClipboardHistoryInStrip: Bool {
        clipboardHistoryEnabled && !isSensitiveClipboardField
    }

    func configureClipboardReader() {
        clipboardReader.hasFullAccess = { [weak self] in
            self?.model.hasFullAccess ?? false
        }
        clipboardReader.isSensitiveField = { [weak self] in
            self?.isSensitiveClipboardField ?? true
        }
        clipboardReader.onStateChange = { [weak self] in
            self?.refreshClipboardPanelIfOpen()
        }
    }

    /// Syncs observer, privacy teardown, and non-blocking pasteboard check with the Lab switch.
    func syncClipboardHistory(checkPasteboard: Bool = true) {
        guard clipboardHistoryEnabled else {
            closeClipboardPanel()
            clipboardReader.stopObserving()
            if clipboardHistoryOverride == nil,
               clipboardStore.entries.contains(where: { $0.kind == .clip }) {
                clipboardStore.deleteAllClips()
            }
            return
        }

        if isSensitiveClipboardField {
            closeClipboardPanel()
            clipboardReader.cancelInFlight()
            return
        }

        guard model.hasFullAccess else {
            clipboardReader.stopObserving()
            refreshClipboardPanelIfOpen()
            return
        }

        configureClipboardReader()
        clipboardReader.startObserving()
        if checkPasteboard {
            clipboardReader.checkIfChanged(force: false)
        }
    }

    func openClipboardPanelFromHold() {
        guard showsClipboardHistoryInStrip else { return }
        selectionFeedback()
        openClipboardPanel()
    }

    func openClipboardPanel() {
        guard clipboardPanel == nil, !showsRecording, clipboardHistoryEnabled, !isSensitiveClipboardField else {
            return
        }
        if emojiPanel != nil { closeEmojiPanel() }
        engine.commitHangulComposition()
        typingLog?.ui("clipboard_history_open")
        dismissStyleMenu()
        plane.cancelAllTouches()

        clipboardStore.reload()

        let panel = ClipboardPanelView()
        panel.palette = palette
        panel.onClose = { [weak self] in
            self?.keyFeedback()
            self?.typingLog?.ui("clipboard_history_close")
            self?.closeClipboardPanel()
        }
        panel.onSelectionFeedback = { [weak self] in
            self?.selectionFeedback()
        }
        panel.onInsert = { [weak self] entry in
            self?.insertFromClipboardHistory(entry.text, clean: false)
        }
        panel.onInsertClean = { [weak self] entry in
            self?.insertFromClipboardHistory(ClipboardCleaner.cleanForPaste(entry.text), clean: true)
        }
        panel.onTogglePin = { [weak self] id in
            guard let self else { return }
            self.selectionFeedback()
            self.clipboardStore.togglePin(id: id)
            self.refreshClipboardPanelIfOpen()
        }
        panel.onDelete = { [weak self] id in
            guard let self else { return }
            self.selectionFeedback()
            self.clipboardStore.delete(id: id)
            self.refreshClipboardPanelIfOpen()
        }
        panel.onClearUnpinned = { [weak self] filter in
            guard let self else { return }
            self.selectionFeedback()
            if filter == .dictations {
                self.clipboardStore.clearUnpinnedDictations()
            } else {
                self.clipboardStore.clearUnpinnedClips()
            }
            self.refreshClipboardPanelIfOpen()
        }
        panel.onRefresh = { [weak self] in
            guard let self else { return }
            self.configureClipboardReader()
            self.clipboardReader.checkIfChanged(force: true)
        }
        panel.onOpenPasteSettings = { [weak self] in
            guard let self else { return }
            self.keyFeedback()
            self.closeClipboardPanel()
            self.model.onOpenURL?(KeyboardLaunchRequest.pasteSettings.url)
        }
        panel.onOpenSetup = { [weak self] in
            guard let self else { return }
            self.keyFeedback()
            self.closeClipboardPanel()
            self.model.onOpenURL?(KeyboardLaunchRequest.setup.url)
        }

        insertSubview(panel, belowSubview: callout)
        clipboardPanel = panel
        for view in [plane, stripView, hexKey, globeButton] as [UIView] { view.isHidden = true }
        callout.show(nil, label: "")
        accentCallout.isHidden = true

        refreshClipboardPanelIfOpen()
        setNeedsLayout()
        layoutIfNeeded()

        if model.hasFullAccess {
            configureClipboardReader()
            clipboardReader.startObserving()
            clipboardReader.checkIfChanged(force: false)
        }
    }

    func closeClipboardPanel() {
        guard let panel = clipboardPanel else { return }
        panel.tearDown()
        panel.removeFromSuperview()
        clipboardPanel = nil
        for view in [plane, stripView, hexKey] as [UIView] {
            view.isHidden = false
            view.alpha = 1
        }
        engine.textDidChange()
        refreshReturnKey()
        refreshStrip()
        setNeedsLayout()
    }

    func refreshClipboardPanelIfOpen() {
        guard let panel = clipboardPanel else { return }
        clipboardStore.prune()
        panel.update(
            store: clipboardStore,
            hasFullAccess: model.hasFullAccess,
            pasteAccessNeedsAllow: clipboardStore.settings.pasteAccessNeedsAllow,
            isReading: clipboardReader.isReading
        )
    }

    func layoutClipboard() {
        guard let panel = clipboardPanel else { return }
        let layout = engine.layout
        panel.frame = bounds
        panel.metrics = layout.metrics
        panel.horizontalInset = layout.horizontalInset
    }

    /// Inserts a clip or cleaned text at the cursor and returns directly to the keys.
    func insertFromClipboardHistory(_ text: String, clean: Bool) {
        guard !text.isEmpty else { return }
        keyFeedback()
        typingLog?.ui(clean ? "clipboard_history_paste_clean" : "clipboard_history_paste")
        closeClipboardPanel()
        engine.commitHangulComposition()
        noteInsertForUndo(text, after: engine.typingContext)
        engine.forgetTextAroundKeys()
        engine.target.insertText(text)
        engine.textDidChange()
        refreshReturnKey()
        refreshStrip()
        onTextEdit?()
    }

    /// Captures text the user manually pasted via the strip's `Paste` chip without triggering a
    /// second pasteboard read.
    func recordManualPasteIfEnabled(_ text: String, changeCount: Int) {
        guard clipboardHistoryEnabled, !isSensitiveClipboardField else { return }
        clipboardStore.settings.lastSeenChangeCount = changeCount
        clipboardStore.settings.pasteAccessNeedsAllow = false
        guard !clipboard.isOwnedCopy(changeCount: changeCount) else { return }
        clipboardStore.addClip(text)
        refreshClipboardPanelIfOpen()
    }

    /// Records a finished dictation locally under `.dictation` while the Lab is enabled.
    func recordClipboardDictation(_ text: String) {
        guard clipboardHistoryEnabled, !isSensitiveClipboardField else { return }
        clipboardStore.addDictation(text)
        refreshClipboardPanelIfOpen()
    }
}
