import UIKit

/// The words a slide on delete has taken (Settings › Labs › Delete slider), crossed out in the bar.
/// They keep the order they had in the field and end at the bar's end, over the delete key, so a
/// word joins on the left without moving the rest. When they don't all fit the newest stay and the
/// oldest run out under the bar's end.
@MainActor
final class DeletedWordsView: UIView {
    private struct Piece {
        var text: String
        var label: UILabel
        var width: CGFloat
    }

    /// First deleted first, as `DeleteWordSwipe.deletedWords`: the last word in the field.
    private var pieces: [Piece] = []
    private let line = UIView()
    private let endFade = CAGradientLayer()
    private static let font = UIFont.systemFont(ofSize: 17, weight: .regular)
    private static let lineHeight: CGFloat = 1.33
    /// How far a word comes in from, and goes back to.
    private static let drift: CGFloat = 8
    private static let settle: TimeInterval = 0.22

    override init(frame: CGRect) {
        super.init(frame: frame)
        isUserInteractionEnabled = false
        isAccessibilityElement = false
        clipsToBounds = true
        line.backgroundColor = .systemRed
        line.layer.cornerRadius = Self.lineHeight / 2
        addSubview(line)
        endFade.startPoint = CGPoint(x: 0, y: 0.5)
        endFade.endPoint = CGPoint(x: 1, y: 0.5)
        endFade.colors = [UIColor.black.cgColor, UIColor.clear.cgColor]
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError() }

    var isEmpty: Bool { pieces.isEmpty }

    func show(_ words: [String], ink: UIColor) {
        let texts = words.enumerated().map { index, word in
            let flat = word.replacingOccurrences(of: "\n", with: " ")
            // The last word's own trailing space would leave the line hanging past it.
            return index == 0 ? String(flat.reversed().drop(while: \.isWhitespace).reversed()) : flat
        }
        guard texts != pieces.map(\.text) else { return }
        let moves = window != nil && !StripMotion.reduced
        let wasEmpty = pieces.isEmpty
        while let last = pieces.last, pieces.count > texts.count || last.text != texts[pieces.count - 1] {
            pieces.removeLast()
            let label = last.label
            guard moves else { label.removeFromSuperview(); continue }
            StripMotion.animate(Self.settle, { label.alpha = 0; label.center.x += Self.drift }, completion: { _ in label.removeFromSuperview() })
        }
        var added: [UILabel] = []
        for text in texts.dropFirst(pieces.count) {
            let label = UILabel()
            label.font = Self.font
            label.textColor = ink
            label.text = text
            label.sizeToFit()
            pieces.append(Piece(text: text, label: label, width: label.bounds.width))
            insertSubview(label, belowSubview: line)
            added.append(label)
        }
        guard moves else { return arrange() }
        let old = pieces.map(\.label.frame), oldLine = line.frame
        arrange()
        let new = pieces.map(\.label.frame), newLine = line.frame
        for (piece, frames) in zip(pieces, zip(old, new)) {
            let isNew = added.contains(piece.label)
            piece.label.frame = isNew ? frames.1.offsetBy(dx: Self.drift, dy: 0) : frames.0
            if isNew { piece.label.alpha = 0 }
        }
        line.frame = wasEmpty ? CGRect(x: newLine.maxX, y: newLine.minY, width: 0, height: newLine.height) : oldLine
        let labels = pieces.map(\.label)
        StripMotion.animate(Self.settle, {
            for (label, frame) in zip(labels, new) {
                label.frame = frame
                label.alpha = 1
            }
            self.line.frame = newLine
        })
    }

    func clear() {
        for view in subviews where view !== line { view.removeFromSuperview() }
        pieces = []
        line.frame = .zero
    }

    private func arrange() {
        let total = pieces.reduce(0) { $0 + $1.width }
        let overflow = max(0, total - bounds.width)
        var x = bounds.width + overflow
        for piece in pieces {
            x -= piece.width
            let height = piece.label.bounds.height
            piece.label.frame = CGRect(x: x, y: (bounds.height - height) / 2, width: piece.width, height: height)
        }
        // Through the middle of the small letters.
        let top = (bounds.height - Self.font.lineHeight) / 2
        let y = top + Self.font.ascender - Self.font.xHeight / 2
        line.frame = CGRect(x: x, y: y - Self.lineHeight / 2, width: total, height: Self.lineHeight)
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        endFade.frame = bounds
        endFade.locations = [NSNumber(value: Double(max(0, 1 - 28 / max(1, bounds.width)))), 1]
        layer.mask = overflow > 0 ? endFade : nil
        CATransaction.commit()
    }

    override func layoutSubviews() {
        super.layoutSubviews()
        guard bounds.size != laidOutSize else { return }
        laidOutSize = bounds.size
        arrange()
    }

    private var laidOutSize = CGSize.zero
}

extension KeyboardStripView {
    /// Crosses out the words a slide has deleted, first deleted first, where the suggestions stand;
    /// none, or nil as the slide ends, puts the suggestions back. A keyboard can't mark text in the
    /// app's own field.
    func showDeletedWords(_ deleted: [String]?) {
        let deleted = deleted ?? []
        let shows = deleted.contains { $0.contains { !$0.isWhitespace } }
        if shows != showsDeletedWords {
            showsDeletedWords = shows
            if let tools { show(tools, !shows && !hidesTools) }
            if shows { layoutIfNeeded() }
            swap(from: shows ? words : deletedWords, to: shows ? deletedWords : words)
        }
        if shows { deletedWords.show(deleted, ink: palette.textBase.withAlphaComponent(0.5)) }
    }

    /// One leaves before the other arrives, so the two never read through each other.
    private func swap(from old: UIView, to new: UIView) {
        let leave = 0.07, arrive = 0.13, key = "swap"
        guard window != nil else { return settleDeletedWords() }
        let starts = (old: old.layer.presentation()?.opacity ?? 1, new: new.isHidden ? 0 : new.layer.presentation()?.opacity ?? 0)
        old.isHidden = false
        new.isHidden = false
        let out = CABasicAnimation(keyPath: "opacity")
        out.fromValue = starts.old
        out.toValue = 0
        out.duration = leave
        out.fillMode = .forwards
        out.isRemovedOnCompletion = false
        let into = CABasicAnimation(keyPath: "opacity")
        into.fromValue = starts.new
        into.toValue = 1
        into.beginTime = new.layer.convertTime(CACurrentMediaTime(), from: nil) + leave
        into.duration = arrive
        into.fillMode = .backwards
        deletedWordsSwaps += 1
        let swap = deletedWordsSwaps
        CATransaction.begin()
        CATransaction.setCompletionBlock { [weak self] in
            MainActor.assumeIsolated {
                guard let self, self.deletedWordsSwaps == swap else { return }
                self.settleDeletedWords()
                for view in [self.words, self.deletedWords] { view.layer.removeAnimation(forKey: key) }
            }
        }
        old.layer.add(out, forKey: key)
        new.layer.add(into, forKey: key)
        CATransaction.commit()
    }

    private func settleDeletedWords() {
        words.isHidden = showsDeletedWords
        deletedWords.isHidden = !showsDeletedWords
        if !showsDeletedWords { deletedWords.clear() }
    }
}
