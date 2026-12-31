import Foundation

/// Moments kept in the notes as `[8:52] …`: plain text that survives a copy, and a place in the
/// recording to go back to.
nonisolated enum MeetingMarks {
    static func stamp(_ seconds: Int) -> String {
        "[\(HexTheme.formatLongClock(TimeInterval(seconds)))] "
    }

    /// `notes` with a line for `seconds` at the end, ready to be written on.
    static func adding(_ seconds: Int, to notes: String) -> String {
        var notes = notes
        while let last = notes.last, last.isWhitespace { notes.removeLast() }
        return (notes.isEmpty ? "" : notes + "\n") + stamp(seconds)
    }

    /// When each marked moment was, in the order they are written.
    static func times(in notes: String) -> [TimeInterval] {
        notes.matches(of: pattern).map { seconds($0.output) }
    }

    struct Line: Identifiable, Equatable, Sendable {
        let id: Int
        /// The time it starts with, if one was marked.
        let seconds: TimeInterval?
        /// Its words, without that time.
        let text: String
    }

    static func lines(in notes: String) -> [Line] {
        notes.split(separator: "\n", omittingEmptySubsequences: false).enumerated().map { index, line in
            guard let match = line.prefixMatch(of: leading) else { return Line(id: index, seconds: nil, text: String(line)) }
            return Line(id: index, seconds: seconds(match.output), text: String(line[match.range.upperBound...]))
        }
    }

    /// The first line with something written on it, without its time.
    static func preview(of notes: String) -> String? {
        notes.split(separator: "\n").lazy.map { withoutStamps(String($0)) }.first { !$0.isEmpty }
    }

    private static func withoutStamps(_ line: String) -> String {
        line.replacing(pattern, with: "").trimmingCharacters(in: .whitespaces.union(CharacterSet(charactersIn: "•")))
    }

    private static var pattern: Regex<(Substring, Substring?, Substring, Substring)> {
        #/\[(?:(\d{1,2}):)?(\d{1,2}):(\d{2})\]/#
    }

    /// The same at the head of a line, after the bullet it may be on.
    private static var leading: Regex<(Substring, Substring?, Substring, Substring)> {
        #/[ •\-]*\[(?:(\d{1,2}):)?(\d{1,2}):(\d{2})\][ ]*/#
    }

    private static func seconds(_ match: (Substring, Substring?, Substring, Substring)) -> TimeInterval {
        let hours = match.1.flatMap { Int($0) } ?? 0
        return TimeInterval(hours * 3600 + (Int(match.2) ?? 0) * 60 + (Int(match.3) ?? 0))
    }
}
