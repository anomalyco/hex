import Foundation

/// Your text replacements (Settings › General › Keyboard) as a word ends.
@MainActor
extension FullKeyboardEngine {
    /// Puts your text replacement in place of its shortcut as `ending` (a space or a closing
    /// mark; nothing for return, whose new line follows) finishes it, as Apple's keyboard does
    /// (black box, iOS 27.2), whatever autocorrect would do. There, delete right after takes
    /// only `ending` back, never the replacement, and keeping the shortcut never turns it
    /// off: so no undo is recorded and nothing is learned. False, typing nothing, when no
    /// shortcut ends the text.
    func applyTextReplacement(ending: String) -> Bool {
        let decodeStarted = DispatchTime.now().uptimeNanoseconds
        let before = typingContext
        guard field.takesWords, target.autocorrectionType != .no,
              let replaced = autocorrect.textReplacement(before: before) else { return false }
        let decodeUs = Int((DispatchTime.now().uptimeNanoseconds - decodeStarted) / 1_000)
        adaptiveLearning?.finish(token: replaced.typed, corrected: replaced.replacement, before: before)
        let prefix = before.map { String($0.dropLast(replaced.typed.count)) }
        ownWordEnded(nil, before: prefix)
        let rendered = replaced.replacement + smartened(ending, after: replaced.replacement.last)
        rememberTypingContext(before: prefix, inserted: rendered)
        typingLog?.edit("autocorrect", [
            TypingLogField("from", .string(replaced.typed)),
            TypingLogField("to", .string(replaced.replacement)),
            TypingLogField("deleted", .string(replaced.typed)),
            TypingLogField("inserted", .string(replaced.replacement + ending)),
            TypingLogField("textReplacement", .bool(true)),
            TypingLogField("decode_us", .int(decodeUs)),
        ] + correctionFeatures(from: replaced.typed, to: replaced.replacement))
        withOwnEdit {
            for _ in 0..<replaced.typed.count {
                target.deleteBackward()
            }
            target.insertText(rendered)
        }
        tokenTaps.removeAll()
        swipedWord = nil
        finishedWord = nil
        retroactiveRepair.clearTransient()
        lastSpaceAt = nil
        layerState.didInsert(ending, field: field)
        rebuildLayoutIfNeeded()
        didEdit()
        return true
    }
}
