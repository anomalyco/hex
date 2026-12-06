import UIKit

/// Field-switch detection and the one edit notification: kept beside the engine like the
/// trackpad's own code so `FullKeyboardEngine.swift` stays readable.
@MainActor
extension FullKeyboardEngine {
    /// Whether the target proxy moved to a different field or changed its initial layer / emoji
    /// capability since `configureForField()` last ran (including `.text` ↔ `.numbersAndPunctuation`,
    /// `.default` ↔ `.asciiCapable`, and distinct `documentIdentifier`s).
    var didSwitchField: Bool {
        let route = KeyboardFieldRouting.route(for: target.keyboardType)
        if route != activeRoute { return true }
        let takesEmoji = route.field.takesWords && target.keyboardType != .asciiCapable
        if takesEmoji != activeTakesEmoji { return true }
        if let previous = activeDocumentIdentifier, let current = target.documentIdentifier, previous != current {
            return true
        }
        return false
    }

    func adoptLazyDocumentIdentifierIfNeeded() {
        if activeDocumentIdentifier == nil, let current = target.documentIdentifier {
            activeDocumentIdentifier = current
        }
    }

    func didEdit() {
        suggestionSpaceBefore = nil
        swipeRetries.edited()
        // A key's own edit means a pending Dictate no longer has the field it picked.
        trackpadSelectionState.pendingDictation = nil
        refreshAutoCapitalization()
        refreshSuggestions()
        noteOwnEditCompleted()
        onEdit?()
        startStagedNeuralRepair()
    }
}