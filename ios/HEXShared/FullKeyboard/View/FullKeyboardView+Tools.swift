import UIKit

/// Settings › Labs › Tools in the bar: the arrow at the bar's end away from the Hex key opens a
/// rail of tools over the suggestions (`StripToolsView`). Typing, a dictation or using a tool
/// puts the suggestions back; Undo stays, to be tapped again.
@MainActor
extension FullKeyboardView {
    func syncBarTools() {
        let on = FullKeyboardSettings().barTools
        guard on != (stripView.tools != nil) else { return }
        dismissStyleMenu()
        startUndo()
        engine.stripToolsWidth = on ? StripToolsView.cellWidth : 0
        stripView.setHasTools(on)
        stripView.tools?.onToggle = { [weak self] in self?.toggleTools() }
        stripView.tools?.onTool = { [weak self] in self?.use($0) }
        setNeedsLayout()
    }

    /// Fixtures: the arrow or a tool tapped.
    func debugToggleTools() { toggleTools() }
    func debugUse(_ tool: StripTool) { use(tool) }

    private func toggleTools() {
        guard let tools = stripView.tools else { return }
        keyFeedback()
        let open = !tools.isOpen
        typingLog?.ui(open ? "tools_open" : "tools_close")
        if open {
            // The rail shows what each tool does right now, the clipboard included.
            noteFreshCopy()
            refreshTools(opening: true)
        }
        stripView.setToolsOpen(open)
        tools.moveVoiceOver()
    }

    func closeTools(animated: Bool = true) {
        guard stripView.tools?.isOpen == true else { return }
        stripView.setToolsOpen(false, animated: animated)
        refreshTools()
    }

    // MARK: - What the tools offer

    /// Asks whether something was copied lately and not pasted yet, for the dot. Only as the
    /// keyboard appears and the rail opens: it asks iOS, which a key press shouldn't wait for.
    func noteFreshCopy() {
        guard stripView.tools != nil else { return }
        hasUnpastedCopy = model.hasFullAccess && !hidesPasteInPasswordField && clipboard.hasFreshCopy()
            && UIPasteboard.general.changeCount != seenCopy
    }

    /// The arrow's dot, and while the rail is open each tool's state.
    func refreshTools(opening: Bool = false) {
        guard let tools = stripView.tools else { return }
        // Not while the bar itself offers Paste, or the rail shows the dot on its clipboard.
        tools.showsDot = hasUnpastedCopy && stripOffer?.canPaste != true && !tools.isOpen && !opening
        guard tools.isOpen || opening else { return }
        let history = showsClipboardHistoryInStrip
        let translates = model.isTranslating
        tools.update([
            .clipboard: StripToolsView.Offer(
                label: history ? String(localized: "Clipboard history") : String(localized: "Paste"),
                isEnabled: history || (model.hasFullAccess && !hidesPasteInPasswordField && clipboard.holdsText),
                isNew: hasUnpastedCopy
            ),
            .style: StripToolsView.Offer(label: String(localized: "Style"), value: model.style.label),
            .translate: StripToolsView.Offer(
                label: String(localized: "Translation"),
                value: model.translatingTo.map(TranslationPasteChoice.name) ?? (translates ? String(localized: "On") : String(localized: "Off"))
            ),
            .undo: StripToolsView.Offer(label: String(localized: "Undo"), isEnabled: canUndo),
            .hideKeyboard: StripToolsView.Offer(label: String(localized: "Hide keyboard")),
            .settings: StripToolsView.Offer(label: String(localized: "Keyboard settings")),
        ])
    }

    // MARK: - Using one

    private func use(_ tool: StripTool) {
        keyFeedback()
        typingLog?.ui("tool", [TypingLogField("tool", .string(tool.rawValue))])
        switch tool {
        case .clipboard:
            if showsClipboardHistoryInStrip {
                openClipboardPanel()
                // On top of the history now, so nothing left to point at.
                seenCopy = UIPasteboard.general.changeCount
                closeTools(animated: false)
            } else {
                closeTools()
                pasteCopy(feedback: false)
            }
            noteFreshCopy()
            refreshTools()
        case .style:
            showToolMenu(.style, scope: .style)
        case .translate:
            // No target picked yet: Settings › Dictation has the languages.
            if model.hasFullAccess, !model.showsTranslationSwitch {
                closeTools()
                model.onOpenURL?(KeyboardLaunchRequest.translationSettings.url)
            } else {
                showToolMenu(.translate, scope: .translation)
            }
        case .undo:
            undo()
        case .hideKeyboard:
            closeTools()
            hostController?.dismissKeyboard()
        case .settings:
            closeTools()
            model.onOpenURL?(KeyboardLaunchRequest.keyboardSettings.url)
        }
    }

    /// The Hex key menu's own page, under the tool; the tool stays lit until it closes.
    private func showToolMenu(_ tool: StripTool, scope: HexStyleMenuView.Scope) {
        // Styles and translation are for dictation, which needs Full Access.
        guard model.hasFullAccess else { return showFullAccessHint() }
        showStyleMenu(under: tool, scope: scope)
        stripView.tools?.litTool = tool
    }

    /// Where a tool's menu points, in this view's coordinates.
    func toolFrame(_ tool: StripTool) -> CGRect? {
        stripView.tools.map { $0.convert($0.frame(of: tool), to: self) }
    }

    // MARK: - Undo

    var canUndo: Bool {
        if hasDictationToUndo { return true }
        guard engine.target.selectedText?.isEmpty ?? true else { return false }
        return undoStack.next(before: engine.typingContext) != nil
    }

    /// The app's own text before the cursor, once it has the keys' last edit.
    private var hostTextBefore: String? {
        engine.hostIsBehind ? nil : engine.target.documentContextBeforeInput
    }

    /// A field, or the keyboard, came or went. Nothing is kept of a password.
    func startUndo() {
        guard engine.target.isSecureTextEntry != true else { return undoStack = KeyboardUndoStack() }
        undoStack.start(engine.typingContext, raw: hostTextBefore)
    }

    /// Keeps up with the keys' edits (`engine.onEdit`).
    func noteEditForUndo() {
        guard stripView.tools != nil, !takingBack, engine.target.isSecureTextEntry != true else { return }
        undoStack.edited(engine.typingContext, raw: hostTextBefore)
    }

    /// The app reported the text (`textDidChange`).
    func noteHostTextForUndo() {
        guard stripView.tools != nil, !takingBack, engine.target.isSecureTextEntry != true else { return }
        undoStack.hostReported(engine.typingContext, raw: hostTextBefore)
        if stripView.tools?.isOpen == true { refreshTools() }
    }

    /// A paste or a dictation went in after `before`.
    func noteInsertForUndo(_ text: String, after before: String?) {
        guard stripView.tools != nil, engine.target.isSecureTextEntry != true else { return }
        undoStack.inserted(text, after: before)
    }

    private func undo() {
        if hasDictationToUndo {
            takingBack = true
            undoDictation()
            takingBack = false
            undoStack.tookBack(leaving: engine.typingContext ?? "")
            return refreshTools()
        }
        let before = engine.typingContext
        guard let step = undoStack.next(before: before) else { return }
        typingLog?.edit("undo", [
            TypingLogField("deleted", .string(step.inserted)),
            TypingLogField("inserted", .string(step.removed)),
        ])
        takingBack = true
        engine.takeBack(step.inserted.count, putting: step.removed)
        takingBack = false
        undoStack.tookBack(leaving: String((before ?? "").dropLast(step.inserted.count)) + step.removed)
        typingLog?.context("undo")
        refreshTools()
        if canUndo == false { UIAccessibility.post(notification: .layoutChanged, argument: nil) }
    }
}
