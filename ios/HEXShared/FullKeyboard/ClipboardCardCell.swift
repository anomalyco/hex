import UIKit

/// One flat, rounded card inside `ClipboardPanelView`, with an inline action pill bar revealed on
/// long-press (~0.35 s) or tapping `•••` (avoiding `UIContextMenuInteraction` window clipping inside
/// iOS keyboard extensions).
@MainActor
final class ClipboardCardCell: UITableViewCell {
    static let reuseID = "clipboard-card"
    static let holdDuration: TimeInterval = 0.35

    var onTap: (() -> Void)?
    var onToggleActions: (() -> Void)?
    var onPin: (() -> Void)?
    var onPasteClean: (() -> Void)?
    var onDelete: (() -> Void)?

    private let cardView = UIView()
    private let previewLabel = UILabel()
    private let metaStack = UIStackView()
    private let pinIcon = UIImageView()
    private let kindIcon = UIImageView()
    private let kindLabel = UILabel()
    private let domainPill = UIView()
    private let domainIcon = UIImageView()
    private let domainLabel = UILabel()
    private let remoteIcon = UIImageView()
    private let timeLabel = UILabel()
    private let moreButton = UIButton(type: .custom)

    private let actionDivider = UIView()
    private let actionRow = UIStackView()
    private let pinActionButton = UIButton(type: .custom)
    private let cleanActionButton = UIButton(type: .custom)
    private let deleteActionButton = UIButton(type: .custom)

    private var leadingConstraint: NSLayoutConstraint!
    private var trailingConstraint: NSLayoutConstraint!
    private var previewTopConstraint: NSLayoutConstraint!
    private var metaBottomToCard: NSLayoutConstraint!
    private var actionDividerTop: NSLayoutConstraint!
    private var actionRowTop: NSLayoutConstraint!
    private var actionBottomToCard: NSLayoutConstraint!
    private var actionRowHeightConstraint: NSLayoutConstraint!
    private var dividerHeightConstraint: NSLayoutConstraint!

    private var palette = FullKeyboardPalette(isDark: false)

    override init(style: UITableViewCell.CellStyle, reuseIdentifier: String?) {
        super.init(style: style, reuseIdentifier: reuseIdentifier)
        selectionStyle = .none
        backgroundColor = .clear
        contentView.backgroundColor = .clear

        cardView.layer.cornerRadius = 11
        cardView.layer.cornerCurve = .continuous
        cardView.clipsToBounds = true
        cardView.translatesAutoresizingMaskIntoConstraints = false
        contentView.addSubview(cardView)

        let tap = UITapGestureRecognizer(target: self, action: #selector(handleCardTap(_:)))
        tap.cancelsTouchesInView = false
        tap.delegate = self
        cardView.addGestureRecognizer(tap)

        let hold = UILongPressGestureRecognizer(target: self, action: #selector(handleCardHold(_:)))
        hold.minimumPressDuration = Self.holdDuration
        cardView.addGestureRecognizer(hold)
        tap.require(toFail: hold)

        previewLabel.font = .systemFont(ofSize: 13.5, weight: .regular)
        previewLabel.numberOfLines = 3
        previewLabel.lineBreakMode = .byTruncatingTail
        previewLabel.translatesAutoresizingMaskIntoConstraints = false
        previewLabel.setContentCompressionResistancePriority(.required, for: .vertical)
        cardView.addSubview(previewLabel)

        moreButton.setImage(
            UIImage(systemName: "ellipsis", withConfiguration: UIImage.SymbolConfiguration(pointSize: 13, weight: .medium)),
            for: .normal
        )
        moreButton.accessibilityLabel = String(localized: "Clip actions")
        moreButton.layer.cornerRadius = 7
        moreButton.layer.cornerCurve = .continuous
        moreButton.translatesAutoresizingMaskIntoConstraints = false
        moreButton.addTarget(self, action: #selector(handleMoreTap), for: .touchUpInside)
        cardView.addSubview(moreButton)

        configureMetaViews()
        configureActionRow()
        installConstraints()
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError() }

    private func configureMetaViews() {
        metaStack.axis = .horizontal
        metaStack.alignment = .center
        metaStack.spacing = 5
        metaStack.translatesAutoresizingMaskIntoConstraints = false
        cardView.addSubview(metaStack)

        let smallSym = UIImage.SymbolConfiguration(pointSize: 9.5, weight: .semibold)
        pinIcon.image = UIImage(systemName: "pin.fill", withConfiguration: smallSym)
        pinIcon.contentMode = .scaleAspectFit
        pinIcon.setContentHuggingPriority(.required, for: .horizontal)

        kindIcon.image = UIImage(systemName: "waveform", withConfiguration: smallSym)
        kindIcon.contentMode = .scaleAspectFit
        kindIcon.setContentHuggingPriority(.required, for: .horizontal)

        kindLabel.font = .systemFont(ofSize: 11, weight: .medium)
        kindLabel.text = String(localized: "Dictation")
        kindLabel.setContentHuggingPriority(.required, for: .horizontal)

        domainPill.layer.cornerRadius = 5
        domainPill.layer.cornerCurve = .continuous
        domainPill.translatesAutoresizingMaskIntoConstraints = false
        let linkSym = UIImage.SymbolConfiguration(pointSize: 9, weight: .medium)
        domainIcon.image = UIImage(systemName: "link", withConfiguration: linkSym)
        domainIcon.contentMode = .scaleAspectFit
        domainIcon.translatesAutoresizingMaskIntoConstraints = false
        domainLabel.font = .systemFont(ofSize: 10.5, weight: .medium)
        domainLabel.lineBreakMode = .byTruncatingTail
        domainLabel.translatesAutoresizingMaskIntoConstraints = false
        domainPill.addSubview(domainIcon)
        domainPill.addSubview(domainLabel)
        NSLayoutConstraint.activate([
            domainIcon.leadingAnchor.constraint(equalTo: domainPill.leadingAnchor, constant: 4.5),
            domainIcon.centerYAnchor.constraint(equalTo: domainPill.centerYAnchor),
            domainIcon.widthAnchor.constraint(equalToConstant: 10),
            domainLabel.leadingAnchor.constraint(equalTo: domainIcon.trailingAnchor, constant: 3),
            domainLabel.trailingAnchor.constraint(equalTo: domainPill.trailingAnchor, constant: -5),
            domainLabel.topAnchor.constraint(equalTo: domainPill.topAnchor, constant: 1.5),
            domainLabel.bottomAnchor.constraint(equalTo: domainPill.bottomAnchor, constant: -1.5),
            domainPill.heightAnchor.constraint(greaterThanOrEqualToConstant: 16),
        ])
        domainPill.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)

        remoteIcon.image = UIImage(systemName: "laptopcomputer.and.iphone", withConfiguration: smallSym)
        remoteIcon.contentMode = .scaleAspectFit
        remoteIcon.setContentHuggingPriority(.required, for: .horizontal)

        timeLabel.font = .monospacedDigitSystemFont(ofSize: 11, weight: .regular)
        timeLabel.setContentHuggingPriority(.required, for: .horizontal)
        timeLabel.setContentCompressionResistancePriority(.required, for: .horizontal)

        let spacer = UIView()
        spacer.setContentHuggingPriority(.defaultLow, for: .horizontal)

        for view in [pinIcon, kindIcon, kindLabel, domainPill, remoteIcon, timeLabel, spacer] {
            metaStack.addArrangedSubview(view)
        }
    }

    private func configureActionRow() {
        actionDivider.isHidden = true
        actionDivider.translatesAutoresizingMaskIntoConstraints = false
        cardView.addSubview(actionDivider)

        actionRow.axis = .horizontal
        actionRow.alignment = .fill
        actionRow.distribution = .fillEqually
        actionRow.spacing = 6
        actionRow.isHidden = true
        actionRow.translatesAutoresizingMaskIntoConstraints = false
        cardView.addSubview(actionRow)

        pinActionButton.addTarget(self, action: #selector(handlePin), for: .touchUpInside)
        cleanActionButton.addTarget(self, action: #selector(handleClean), for: .touchUpInside)
        deleteActionButton.addTarget(self, action: #selector(handleDelete), for: .touchUpInside)

        for button in [pinActionButton, cleanActionButton, deleteActionButton] {
            button.layer.cornerRadius = 7.5
            button.layer.cornerCurve = .continuous
            actionRow.addArrangedSubview(button)
        }
    }

    private func installConstraints() {
        leadingConstraint = cardView.leadingAnchor.constraint(equalTo: contentView.leadingAnchor, constant: 8)
        trailingConstraint = cardView.trailingAnchor.constraint(equalTo: contentView.trailingAnchor, constant: -8)
        previewTopConstraint = previewLabel.topAnchor.constraint(equalTo: cardView.topAnchor, constant: 7)
        metaBottomToCard = metaStack.bottomAnchor.constraint(equalTo: cardView.bottomAnchor, constant: -6.5)
        metaBottomToCard.priority = UILayoutPriority(999)
        actionDividerTop = actionDivider.topAnchor.constraint(equalTo: metaStack.bottomAnchor, constant: 6)
        dividerHeightConstraint = actionDivider.heightAnchor.constraint(equalToConstant: 0.5)
        actionRowTop = actionRow.topAnchor.constraint(equalTo: actionDivider.bottomAnchor, constant: 4.5)
        actionRowHeightConstraint = actionRow.heightAnchor.constraint(equalToConstant: 29)
        actionBottomToCard = actionRow.bottomAnchor.constraint(equalTo: cardView.bottomAnchor, constant: -5.5)
        actionBottomToCard.priority = UILayoutPriority(999)

        let cardBottom = cardView.bottomAnchor.constraint(equalTo: contentView.bottomAnchor, constant: -2.5)
        cardBottom.priority = UILayoutPriority(999)

        NSLayoutConstraint.activate([
            cardView.topAnchor.constraint(equalTo: contentView.topAnchor, constant: 2.5),
            cardBottom,
            leadingConstraint,
            trailingConstraint,

            moreButton.topAnchor.constraint(equalTo: cardView.topAnchor, constant: 4),
            moreButton.trailingAnchor.constraint(equalTo: cardView.trailingAnchor, constant: -5),
            moreButton.widthAnchor.constraint(equalToConstant: 28),
            moreButton.heightAnchor.constraint(equalToConstant: 28),

            previewTopConstraint,
            previewLabel.leadingAnchor.constraint(equalTo: cardView.leadingAnchor, constant: 11),
            previewLabel.trailingAnchor.constraint(equalTo: moreButton.leadingAnchor, constant: -2),

            metaStack.topAnchor.constraint(equalTo: previewLabel.bottomAnchor, constant: 3),
            metaStack.leadingAnchor.constraint(equalTo: previewLabel.leadingAnchor),
            metaStack.trailingAnchor.constraint(equalTo: cardView.trailingAnchor, constant: -12),
            metaStack.heightAnchor.constraint(greaterThanOrEqualToConstant: 16),
            metaBottomToCard,

            actionDivider.leadingAnchor.constraint(equalTo: cardView.leadingAnchor, constant: 10),
            actionDivider.trailingAnchor.constraint(equalTo: cardView.trailingAnchor, constant: -10),
            dividerHeightConstraint,

            actionRow.leadingAnchor.constraint(equalTo: cardView.leadingAnchor, constant: 8),
            actionRow.trailingAnchor.constraint(equalTo: cardView.trailingAnchor, constant: -8),
            actionRowHeightConstraint,
        ])
    }

    func configure(
        entry: ClipboardEntry,
        filter: ClipboardHistoryFilter,
        expanded: Bool,
        palette: FullKeyboardPalette,
        sideInset: CGFloat,
        compactHeight: Bool,
        narrowWidth: Bool,
        now: Date
    ) {
        self.palette = palette

        leadingConstraint.constant = sideInset
        trailingConstraint.constant = -sideInset
        previewTopConstraint.constant = compactHeight ? 5.5 : 7

        previewLabel.text = entry.previewText.isEmpty ? entry.text : entry.previewText
        previewLabel.numberOfLines = expanded ? 4 : (compactHeight ? 2 : 3)
        previewLabel.textColor = palette.keyText

        pinIcon.isHidden = !entry.pinned
        pinIcon.tintColor = palette.warmCore

        let isDictation = entry.kind == .dictation
        kindIcon.isHidden = !isDictation
        kindIcon.tintColor = palette.keyTextMuted
        kindLabel.isHidden = !isDictation || filter == .dictations
        kindLabel.textColor = palette.keyTextMuted

        if let host = entry.hostDomain {
            domainPill.isHidden = false
            domainPill.backgroundColor = palette.functionFill
            domainIcon.tintColor = palette.keyTextMuted
            domainLabel.text = host
            domainLabel.textColor = palette.keyTextMuted
        } else {
            domainPill.isHidden = true
        }

        remoteIcon.isHidden = !entry.fromUniversalClipboard
        remoteIcon.tintColor = palette.keyTextMuted

        timeLabel.text = ClipboardCleaner.relativeTime(for: entry.createdAt, now: now)
        timeLabel.textColor = palette.keyTextMuted

        moreButton.tintColor = expanded ? palette.keyText : palette.keyTextMuted
        moreButton.backgroundColor = expanded ? palette.functionFill : .clear

        cardView.backgroundColor = palette.keyFill
        actionDivider.backgroundColor = palette.separator
        dividerHeightConstraint.constant = 1 / max(1, traitCollection.displayScale)

        actionDivider.isHidden = !expanded
        actionRow.isHidden = !expanded
        metaBottomToCard.isActive = !expanded
        actionDividerTop.isActive = expanded
        actionRowTop.isActive = expanded
        actionBottomToCard.isActive = expanded

        let pinTitle = entry.pinned ? String(localized: "Unpin") : String(localized: "Pin")
        let pinSymbol = entry.pinned ? "pin.slash" : "pin"
        styleAction(
            pinActionButton,
            title: narrowWidth ? nil : pinTitle,
            symbol: pinSymbol,
            foreground: palette.keyText,
            background: palette.functionFill,
            accessibilityLabel: pinTitle
        )
        let cleanTitle = String(localized: "Paste clean")
        styleAction(
            cleanActionButton,
            title: narrowWidth ? nil : cleanTitle,
            symbol: "text.badge.minus",
            foreground: palette.keyText,
            background: palette.functionFill,
            accessibilityLabel: cleanTitle
        )
        cleanActionButton.accessibilityHint = entry.isURL
            ? String(localized: "Inserts link without tracking parameters")
            : String(localized: "Inserts trimmed plain text")
        let deleteTitle = String(localized: "Delete")
        styleAction(
            deleteActionButton,
            title: narrowWidth ? nil : deleteTitle,
            symbol: "trash",
            foreground: .systemRed,
            background: palette.functionFill,
            accessibilityLabel: deleteTitle
        )

        accessibilityElements = expanded
            ? [previewLabel, moreButton, pinActionButton, cleanActionButton, deleteActionButton]
            : [cardView, moreButton]
        cardView.isAccessibilityElement = !expanded
        cardView.accessibilityTraits = .button
        var labelParts = [previewLabel.text ?? entry.text]
        if entry.pinned { labelParts.append(String(localized: "Pinned")) }
        if isDictation { labelParts.append(String(localized: "Dictation")) }
        if entry.fromUniversalClipboard { labelParts.append(String(localized: "Universal Clipboard")) }
        cardView.accessibilityLabel = labelParts.joined(separator: ", ")
        cardView.accessibilityHint = String(localized: "Tap to paste. Hold for actions.")
        cardView.accessibilityCustomActions = [
            UIAccessibilityCustomAction(name: pinTitle) { [weak self] _ in
                self?.onPin?()
                return true
            },
            UIAccessibilityCustomAction(name: cleanTitle) { [weak self] _ in
                self?.onPasteClean?()
                return true
            },
            UIAccessibilityCustomAction(name: deleteTitle) { [weak self] _ in
                self?.onDelete?()
                return true
            },
        ]
    }

    private func styleAction(
        _ button: UIButton,
        title: String?,
        symbol: String,
        foreground: UIColor,
        background: UIColor,
        accessibilityLabel: String
    ) {
        var config = UIButton.Configuration.plain()
        config.image = UIImage(
            systemName: symbol,
            withConfiguration: UIImage.SymbolConfiguration(pointSize: 11, weight: .medium)
        )
        config.imagePadding = title == nil ? 0 : 4
        config.title = title
        config.baseForegroundColor = foreground
        config.contentInsets = NSDirectionalEdgeInsets(top: 0, leading: 6, bottom: 0, trailing: 6)
        config.titleLineBreakMode = .byTruncatingTail
        config.titleTextAttributesTransformer = UIConfigurationTextAttributesTransformer { attrs in
            var out = attrs
            out.font = UIFont.systemFont(ofSize: 12, weight: .medium)
            return out
        }
        button.configuration = config
        button.backgroundColor = background
        button.accessibilityLabel = accessibilityLabel
    }

    override func setHighlighted(_ highlighted: Bool, animated: Bool) {
        super.setHighlighted(highlighted, animated: animated)
        cardView.backgroundColor = highlighted ? palette.systemPressedFill : palette.keyFill
    }

    override func gestureRecognizer(_ gestureRecognizer: UIGestureRecognizer, shouldReceive touch: UITouch) -> Bool {
        if let view = touch.view, view.isDescendant(of: moreButton) || view.isDescendant(of: actionRow) {
            return false
        }
        return true
    }

    @objc private func handleCardTap(_ recognizer: UITapGestureRecognizer) {
        guard recognizer.state == .ended else { return }
        onTap?()
    }

    @objc private func handleCardHold(_ recognizer: UILongPressGestureRecognizer) {
        guard recognizer.state == .began else { return }
        onToggleActions?()
    }

    @objc private func handleMoreTap() {
        onToggleActions?()
    }

    @objc private func handlePin() {
        onPin?()
    }

    @objc private func handleClean() {
        onPasteClean?()
    }

    @objc private func handleDelete() {
        onDelete?()
    }
}
