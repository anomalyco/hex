import Foundation

/// One lossless atom slice and its trailing separator (`src/dictation/cleanup/v2/atoms.rs`).
nonisolated struct CleanupV3Atom: Equatable, Sendable {
    let core: String
    let trailingSep: String
}

/// Lossless scalar-level atomizer (`src/dictation/cleanup/v2/atoms.rs`).
///
/// ASCII punctuation stays attached to its word; CJK ideographs and full-width punctuation
/// become individual atoms; U+2014, U+2013, and `--` belong to the preceding atom's separator;
/// URLs (`://`), emails (`@`), and leading CLI flags (`--`) stay opaque.
nonisolated struct CleanupV3Atoms: Equatable, Sendable {
    let leading: String
    let items: [CleanupV3Atom]

    static func cjk(_ scalar: Unicode.Scalar) -> Bool {
        let u = scalar.value
        return (0x3400...0x4DBF).contains(u)
            || (0x4E00...0x9FFF).contains(u)
            || (0xF900...0xFAFF).contains(u)
            || (0x20000...0x323AF).contains(u)
            || (0x3000...0x303F).contains(u)
            || (0xFF01...0xFF60).contains(u)
            || (0xFFE0...0xFFEE).contains(u)
    }

    init(_ text: String) {
        let scalars = Array(text.unicodeScalars)
        let count = scalars.count
        let first = scalars.firstIndex(where: { !$0.properties.isWhitespace }) ?? count
        self.leading = Self.string(scalars[0..<first])

        var built: [CleanupV3Atom] = []
        var pos = first
        while pos < count {
            let start = pos
            var end = pos
            while end < count && !scalars[end].properties.isWhitespace {
                end += 1
            }
            let token = Self.string(scalars[pos..<end])
            let opaque = token.contains("://") || token.contains("@") || token.hasPrefix("--")
            if opaque {
                pos = end
            } else {
                let firstScalar = scalars[pos]
                pos += 1
                if !Self.cjk(firstScalar) {
                    while pos < end {
                        let ch = scalars[pos]
                        if Self.cjk(ch)
                            || ch == "\u{2014}"
                            || ch == "\u{2013}"
                            || Self.startsWithDoubleHyphen(scalars, at: pos) {
                            break
                        }
                        pos += 1
                    }
                }
            }
            let coreEnd = pos
            while pos < count {
                let ch = scalars[pos]
                if ch.properties.isWhitespace || ch == "\u{2014}" || ch == "\u{2013}" {
                    pos += 1
                } else if pos == coreEnd && Self.startsWithDoubleHyphen(scalars, at: pos) {
                    pos += 2
                } else {
                    break
                }
            }
            built.append(CleanupV3Atom(
                core: Self.string(scalars[start..<coreEnd]),
                trailingSep: Self.string(scalars[coreEnd..<pos])
            ))
        }
        self.items = built
    }

    /// Words passed to BPE (`core + trailing_sep.trim_end()`).
    func modelWords() -> [String] {
        items.map { atom in
            atom.core + Self.trimEndWhitespace(atom.trailingSep)
        }
    }

    private static func startsWithDoubleHyphen(_ scalars: [Unicode.Scalar], at index: Int) -> Bool {
        index + 1 < scalars.count && scalars[index] == "-" && scalars[index + 1] == "-"
    }

    static func trimEndWhitespace(_ text: String) -> String {
        let scalars = Array(text.unicodeScalars)
        var end = scalars.count
        while end > 0 && scalars[end - 1].properties.isWhitespace {
            end -= 1
        }
        return end == scalars.count ? text : string(scalars[0..<end])
    }

    private static func string(_ slice: ArraySlice<Unicode.Scalar>) -> String {
        var view = String.UnicodeScalarView()
        view.append(contentsOf: slice)
        return String(view)
    }
}