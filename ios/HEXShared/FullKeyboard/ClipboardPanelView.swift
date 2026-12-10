import UIKit

/// In-keyboard Clipboard & dictation history panel (Settings › Labs › Keyboard › Clipboard history).
/// Swaps cleanly over the strip and key plane at the exact same height as `EmojiPanelView` so the
/// keyboard never jumps height when opening or closing.
@MainActor
final class ClipboardPanelView: UIView, UITableViewDataSource, UITableViewDelegate {
    var palette = FullKeyboardPalette(isDark: false) {
        didSet {
            guard palette != oldValue else { return }
            applyPalette()
        }
    }
    var metrics = KeyboardMetrics.portrait {
        didSet {
            guard metrics != oldValue else { return }
            setNeedsLayout()
        }
    }
    var horizontalInset: CGFloat = 0 {
        didSet {
            guard horizontalInset != oldValue else { return }
            setNeedsLayout()
        }
    }

    /// Reference clock used for grouping and relative timestamps (overridable for fixtures).
    var nowProvider: () -> Date = Date.init

    var onClose: (() -> Void)?
    var onInsert: ((ClipboardEntry) -> Void)?
    var onInsertClean: ((ClipboardEntry) -> Void)?
    var onTogglePin: ((UUID) -> Void)?
    var onDelete: ((UUID) -> Void)?
    var onClearUnpinned: ((ClipboardHistoryFilter) -> Void)?
    var onRefresh: (() -> Void)?
    var onOpenPasteSettings: (() -> Void)?
    var onOpenSetup: (() -> Void)?
    var onSelectionFeedback: (() -> Void)?

    private(set) var activeFilter: ClipboardHistoryFilter = .all
    private(set) var sections: [ClipboardSection] = []
    private(set) var expandedID: UUID?
    private var confirmingClear = false
    private var clearConfirmWork: DispatchWorkItem?
    private var canClearUnpinned = false
    private var hasFullAccess = true
    private var pasteAccessNeedsAllow = false
    private var isReadingClipboard = false
    private weak var store: ClipboardHistoryStore?

    private let backButton = UIButton(type: .custom)
    private let filterScroll = UIScrollView()
    private let filterContainer = UIView()
    private var filterButtons: [ClipboardHistoryFilter: UIButton] = [:]
    private let refreshButton = UIButton(type: .custom)
    private let refreshSpinner = UIActivityIndicatorView(style: .medium)
    private let clearButton = UIButton(type: .custom)
    private let topSeparator = UIView()

    private let tipView = UIView()
    private let tipLabel = UILabel()
    private let tipPrimaryButton = UIButton(type: .custom)
    private let tipRetryButton = UIButton(type: .custom)

    private let tableView = UITableView(frame: .zero, style: .grouped)
    private let emptyContainer = UIView()
    private let emptyTitleLabel = UILabel()
    private let emptySubtitleLabel = UILabel()

    override init(frame: CGRect) {
        super.init(frame: frame)
        // Clear to the eye, but every point captures touches in a keyboard extension.
        backgroundColor = .keyboardTouchFill
        isOpaque = false

        configureTopBar()
        configureTipBanner()
        configureTableView()
        configureEmptyState()
        applyPalette()
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError() }

    private func configureTopBar() {
        backButton.setImage(
            UIImage(systemName: "chevron.backward", withConfiguration: UIImage.SymbolConfiguration(pointSize: 15, weight: .semibold)),
            for: .normal
        )
        backButton.accessibilityLabel = String(localized: "Back to keyboard")
        backButton.layer.cornerRadius = 9
        backButton.layer.cornerCurve = .continuous
        backButton.addTarget(self, action: #selector(handleBack), for: .touchUpInside)
        addSubview(backButton)

        filterScroll.showsHorizontalScrollIndicator = false
        filterScroll.showsVerticalScrollIndicator = false
        filterScroll.alwaysBounceHorizontal = false
        filterScroll.backgroundColor = .clear
        filterScroll.hideEdgeEffects()
        addSubview(filterScroll)

        filterContainer.backgroundColor = .clear
        filterScroll.addSubview(filterContainer)

        for filter in ClipboardHistoryFilter.allCases {
            let button = UIButton(type: .custom)
            button.layer.cornerCurve = .continuous
            button.accessibilityLabel = filter.label
            button.addAction(UIAction { [weak self] _ in
                self?.selectFilter(filter)
            }, for: .touchUpInside)
            filterButtons[filter] = button
            filterContainer.addSubview(button)
        }

        refreshButton.setImage(
            UIImage(systemName: "arrow.clockwise", withConfiguration: UIImage.SymbolConfiguration(pointSize: 13.5, weight: .medium)),
            for: .normal
        )
        refreshButton.accessibilityLabel = String(localized: "Read clipboard")
        refreshButton.layer.cornerRadius = 9
        refreshButton.layer.cornerCurve = .continuous
        refreshButton.addTarget(self, action: #selector(handleRefresh), for: .touchUpInside)
        addSubview(refreshButton)

        refreshSpinner.transform = CGAffineTransform(scaleX: 0.68, y: 0.68)
        refreshSpinner.hidesWhenStopped = true
        refreshSpinner.isUserInteractionEnabled = false
        addSubview(refreshSpinner)

        clearButton.layer.cornerCurve = .continuous
        clearButton.addTarget(self, action: #selector(handleClear), for: .touchUpInside)
        addSubview(clearButton)

        topSeparator.isUserInteractionEnabled = false
        addSubview(topSeparator)
    }

    private func configureTipBanner() {
        tipView.layer.cornerRadius = 10
        tipView.layer.cornerCurve = .continuous
        tipView.isHidden = true
        addSubview(tipView)

        tipLabel.font = .systemFont(ofSize: 11.5, weight: .regular)
        tipLabel.numberOfLines = 2
        tipLabel.lineBreakMode = .byTruncatingTail
        tipView.addSubview(tipLabel)

        tipPrimaryButton.layer.cornerRadius = 7
        tipPrimaryButton.layer.cornerCurve = .continuous
        tipPrimaryButton.addTarget(self, action: #selector(handleTipPrimary), for: .touchUpInside)
        tipView.addSubview(tipPrimaryButton)

        tipRetryButton.layer.cornerRadius = 7
        tipRetryButton.layer.cornerCurve = .continuous
        tipRetryButton.addTarget(self, action: #selector(handleRefresh), for: .touchUpInside)
        tipView.addSubview(tipRetryButton)
    }

    private func configureTableView() {
        tableView.backgroundColor = .clear
        tableView.separatorStyle = .none
        tableView.showsVerticalScrollIndicator = true
        tableView.delaysContentTouches = false
        tableView.sectionHeaderTopPadding = 0
        tableView.sectionFooterHeight = 0
        tableView.estimatedRowHeight = 68
        tableView.rowHeight = UITableView.automaticDimension
        tableView.tableHeaderView = UIView(frame: CGRect(x: 0, y: 0, width: 0, height: CGFloat.leastNonzeroMagnitude))
        tableView.tableFooterView = UIView(frame: CGRect(x: 0, y: 0, width: 0, height: 6))
        tableView.hideEdgeEffects()
        tableView.dataSource = self
        tableView.delegate = self
        tableView.register(ClipboardCardCell.self, forCellReuseIdentifier: ClipboardCardCell.reuseID)
        addSubview(tableView)
    }

    private func configureEmptyState() {
        emptyContainer.isUserInteractionEnabled = false
        emptyContainer.isHidden = true
        addSubview(emptyContainer)

        emptyTitleLabel.font = .systemFont(ofSize: 14.5, weight: .medium)
        emptyTitleLabel.textAlignment = .center
        emptyTitleLabel.numberOfLines = 2
        emptyContainer.addSubview(emptyTitleLabel)

        emptySubtitleLabel.font = .systemFont(ofSize: 12.5, weight: .regular)
        emptySubtitleLabel.textAlignment = .center
        emptySubtitleLabel.numberOfLines = 2
        emptyContainer.addSubview(emptySubtitleLabel)
    }

    // MARK: - Public API

    func update(
        store: ClipboardHistoryStore,
        hasFullAccess: Bool,
        pasteAccessNeedsAllow: Bool,
        isReading: Bool = false
    ) {
        self.store = store
        self.hasFullAccess = hasFullAccess
        self.pasteAccessNeedsAllow = pasteAccessNeedsAllow
        isReadingClipboard = isReading

        let now = nowProvider()
        sections = store.sections(for: activeFilter, now: now)
        canClearUnpinned = store.hasClearableUnpinned(for: activeFilter)
        if let expandedID, !sections.contains(where: { $0.entries.contains(where: { $0.id == expandedID }) }) {
            self.expandedID = nil
        }
        if !canClearUnpinned && confirmingClear {
            resetClearConfirmation()
        }

        updateRefreshIndicator()
        updateClearButtonAppearance()
        updateFilterButtonsAppearance()
        updateTipContent()
        updateEmptyState()
        tableView.reloadData()
        setNeedsLayout()
    }

    func selectFilter(_ filter: ClipboardHistoryFilter, notifyFeedback: Bool = true) {
        guard activeFilter != filter else { return }
        if notifyFeedback { onSelectionFeedback?() }
        activeFilter = filter
        expandedID = nil
        resetClearConfirmation()
        if let store {
            update(
                store: store,
                hasFullAccess: hasFullAccess,
                pasteAccessNeedsAllow: pasteAccessNeedsAllow,
                isReading: isReadingClipboard
            )
            tableView.setContentOffset(.zero, animated: false)
        }
    }

    /// Expands a specific card's inline action bar and scrolls it fully into view.
    func setExpanded(id: UUID?, animated: Bool = false) {
        expandedID = id
        tableView.reloadData()
        setNeedsLayout()
        if let id {
            scrollEntryIntoView(id: id, animated: animated)
        }
    }

    private func indexPath(for id: UUID) -> IndexPath? {
        for (sectionIndex, section) in sections.enumerated() {
            if let row = section.entries.firstIndex(where: { $0.id == id }) {
                return IndexPath(row: row, section: sectionIndex)
            }
        }
        return nil
    }

    private func scrollEntryIntoView(id: UUID, animated: Bool) {
        guard let target = indexPath(for: id), tableView.bounds.height > 0 else { return }
        tableView.layoutIfNeeded()
        tableView.scrollToRow(at: target, at: .none, animated: animated)
    }

    func tearDown() {
        clearConfirmWork?.cancel()
        clearConfirmWork = nil
    }

    // MARK: - Styling

    private func applyPalette() {
        backButton.tintColor = palette.textBase
        refreshButton.tintColor = palette.textMuted
        refreshSpinner.color = palette.textMuted
        topSeparator.backgroundColor = palette.separator
        tipView.backgroundColor = palette.functionFill
        tipLabel.textColor = palette.textMuted
        emptyTitleLabel.textColor = palette.textMuted
        emptySubtitleLabel.textColor = palette.textMuted.withAlphaComponent(0.8)
        updateFilterButtonsAppearance()
        updateClearButtonAppearance()
        updateTipContent()
        tableView.reloadData()
    }

    private func updateFilterButtonsAppearance() {
        for filter in ClipboardHistoryFilter.allCases {
            guard let button = filterButtons[filter] else { continue }
            let selected = filter == activeFilter
            var config = UIButton.Configuration.plain()
            config.title = filter.label
            config.baseForegroundColor = selected ? palette.textBase : palette.textMuted
            config.contentInsets = NSDirectionalEdgeInsets(top: 0, leading: 10, bottom: 0, trailing: 10)
            config.titleTextAttributesTransformer = UIConfigurationTextAttributesTransformer { attrs in
                var out = attrs
                out.font = UIFont.systemFont(ofSize: 12.5, weight: selected ? .semibold : .medium)
                return out
            }
            button.configuration = config
            button.backgroundColor = selected ? (palette.isDark ? palette.selectFill : palette.keyFill) : .clear
            button.accessibilityTraits = selected ? [.button, .selected] : [.button]
        }
    }

    private func updateClearButtonAppearance() {
        clearButton.isEnabled = canClearUnpinned
        clearButton.alpha = canClearUnpinned ? 1.0 : 0.30
        var config = UIButton.Configuration.plain()
        if confirmingClear {
            config.title = String(localized: "Clear?")
            config.image = nil
            config.baseForegroundColor = .systemRed
            config.contentInsets = NSDirectionalEdgeInsets(top: 0, leading: 9, bottom: 0, trailing: 9)
            config.titleTextAttributesTransformer = UIConfigurationTextAttributesTransformer { attrs in
                var out = attrs
                out.font = UIFont.systemFont(ofSize: 12, weight: .semibold)
                return out
            }
            clearButton.backgroundColor = UIColor.systemRed.withAlphaComponent(palette.isDark ? 0.22 : 0.12)
            clearButton.accessibilityLabel = String(localized: "Confirm clear unpinned clips")
        } else {
            config.title = nil
            config.image = UIImage(
                systemName: "trash",
                withConfiguration: UIImage.SymbolConfiguration(pointSize: 13.5, weight: .medium)
            )
            config.baseForegroundColor = palette.textMuted
            config.contentInsets = .zero
            clearButton.backgroundColor = .clear
            clearButton.accessibilityLabel = String(localized: "Clear unpinned clips")
        }
        clearButton.configuration = config
    }

    private func updateRefreshIndicator() {
        refreshButton.isHidden = isReadingClipboard || !hasFullAccess
        if isReadingClipboard && hasFullAccess {
            refreshSpinner.startAnimating()
        } else {
            refreshSpinner.stopAnimating()
        }
    }

    private var showsTip: Bool {
        !hasFullAccess || pasteAccessNeedsAllow
    }

    private func updateTipContent() {
        tipView.isHidden = !showsTip
        guard showsTip else { return }

        if !hasFullAccess {
            tipLabel.text = String(localized: "Allow Full Access in Settings › Hex to save copies automatically.")
            styleTipButton(tipPrimaryButton, title: String(localized: "Settings"))
            tipRetryButton.isHidden = true
        } else {
            tipLabel.text = String(localized: "Allow paste in Settings › Hex to save copies automatically, including Universal Clipboard.")
            styleTipButton(tipPrimaryButton, title: String(localized: "Settings"))
            styleTipButton(tipRetryButton, title: String(localized: "Read"))
            tipRetryButton.accessibilityLabel = String(localized: "Read clipboard")
            tipRetryButton.isHidden = false
        }
    }

    private func styleTipButton(_ button: UIButton, title: String) {
        var config = UIButton.Configuration.plain()
        config.title = title
        config.baseForegroundColor = palette.textBase
        config.contentInsets = NSDirectionalEdgeInsets(top: 0, leading: 8, bottom: 0, trailing: 8)
        config.titleTextAttributesTransformer = UIConfigurationTextAttributesTransformer { attrs in
            var out = attrs
            out.font = UIFont.systemFont(ofSize: 11.5, weight: .medium)
            return out
        }
        button.configuration = config
        button.backgroundColor = palette.chipFill
    }

    private func updateEmptyState() {
        let isEmpty = sections.isEmpty
        emptyContainer.isHidden = !isEmpty
        tableView.isHidden = isEmpty
        emptyTitleLabel.text = activeFilter.emptyTitle
        let subtitle = activeFilter.emptySubtitle
        emptySubtitleLabel.text = subtitle
        emptySubtitleLabel.isHidden = subtitle == nil
    }

    // MARK: - Layout

    private var columnFrame: CGRect {
        let availableWidth = max(0, bounds.width - 2 * horizontalInset)
        let maxColumn: CGFloat = 640
        if availableWidth > maxColumn {
            let x = horizontalInset + (availableWidth - maxColumn) / 2
            return CGRect(x: x, y: 0, width: maxColumn, height: bounds.height)
        }
        return CGRect(x: horizontalInset, y: 0, width: availableWidth, height: bounds.height)
    }

    private var cardSideInset: CGFloat {
        max(6, metrics.side + 3)
    }

    override func layoutSubviews() {
        super.layoutSubviews()
        let col = columnFrame
        let side = max(4, metrics.side)
        let barHeight = max(38, metrics.stripHeight)
        let barTop = metrics.stripTop
        let barRect = CGRect(x: col.minX, y: barTop, width: col.width, height: barHeight)
        let band = metrics.stripLineBand
        let lineMidY = barTop + band.top + band.height / 2
        let pillH: CGFloat = min(28, max(24, barHeight - 10))

        backButton.frame = CGRect(x: barRect.minX + side - 2, y: lineMidY - barHeight / 2, width: 38, height: barHeight)

        let clearWidth: CGFloat = confirmingClear
            ? max(58, ceil(clearButton.sizeThatFits(CGSize(width: 120, height: pillH)).width))
            : 32
        let clearHeight: CGFloat = confirmingClear ? pillH : barHeight
        clearButton.frame = CGRect(
            x: barRect.maxX - side - clearWidth,
            y: lineMidY - clearHeight / 2,
            width: clearWidth,
            height: clearHeight
        )
        clearButton.layer.cornerRadius = confirmingClear ? pillH / 2 : 9

        let refreshWidth: CGFloat = hasFullAccess ? 30 : 0
        let refreshGap: CGFloat = hasFullAccess ? 2 : 0
        refreshButton.frame = CGRect(
            x: clearButton.frame.minX - refreshGap - refreshWidth,
            y: lineMidY - barHeight / 2,
            width: refreshWidth,
            height: barHeight
        )
        refreshSpinner.center = CGPoint(x: refreshButton.frame.midX, y: lineMidY)

        let filterLeading = backButton.frame.maxX + 2
        let filterTrailing = (hasFullAccess ? refreshButton.frame.minX : clearButton.frame.minX) - 4
        let filterWidth = max(0, filterTrailing - filterLeading)
        filterScroll.frame = CGRect(x: filterLeading, y: lineMidY - pillH / 2, width: filterWidth, height: pillH)

        var xCursor: CGFloat = 0
        for filter in ClipboardHistoryFilter.allCases {
            guard let button = filterButtons[filter] else { continue }
            let fitted = ceil(button.sizeThatFits(CGSize(width: 160, height: pillH)).width)
            let w = max(38, fitted)
            button.frame = CGRect(x: xCursor, y: 0, width: w, height: pillH)
            button.layer.cornerRadius = pillH / 2
            xCursor += w + 4
        }
        let contentW = max(0, xCursor - 4)
        filterContainer.frame = CGRect(x: 0, y: 0, width: contentW, height: pillH)
        filterScroll.contentSize = CGSize(width: contentW, height: pillH)

        let hairline = 1 / max(1, traitCollection.displayScale)
        topSeparator.frame = CGRect(x: col.minX + side, y: barRect.maxY - hairline, width: col.width - 2 * side, height: hairline)

        var listTop = barRect.maxY
        if showsTip {
            let inset = cardSideInset
            let tipW = max(0, col.width - 2 * inset)
            let btnH: CGFloat = 24
            let primaryW = ceil(tipPrimaryButton.sizeThatFits(CGSize(width: 100, height: btnH)).width)
            let retryW = tipRetryButton.isHidden ? 0 : ceil(tipRetryButton.sizeThatFits(CGSize(width: 100, height: btnH)).width)
            let buttonsTotalW = primaryW + (retryW > 0 ? retryW + 5 : 0)
            let labelW = max(60, tipW - 20 - buttonsTotalW - 8)
            let labelH = ceil(tipLabel.sizeThatFits(CGSize(width: labelW, height: 40)).height)
            let tipH = max(36, labelH + 12)
            tipView.frame = CGRect(x: col.minX + inset, y: listTop + 6, width: tipW, height: tipH)
            tipLabel.frame = CGRect(x: 10, y: (tipH - labelH) / 2, width: labelW, height: labelH)
            tipPrimaryButton.frame = CGRect(x: tipW - 8 - primaryW, y: (tipH - btnH) / 2, width: primaryW, height: btnH)
            tipPrimaryButton.layer.cornerRadius = btnH / 2
            if !tipRetryButton.isHidden {
                tipRetryButton.frame = CGRect(x: tipPrimaryButton.frame.minX - 5 - retryW, y: (tipH - btnH) / 2, width: retryW, height: btnH)
                tipRetryButton.layer.cornerRadius = btnH / 2
            }
            listTop = tipView.frame.maxY + 2
        }

        let bottomSafe = max(6, metrics.keysBottom)
        let listFrame = CGRect(x: col.minX, y: listTop, width: col.width, height: max(0, bounds.height - listTop))
        tableView.frame = listFrame
        if tableView.contentInset.bottom != bottomSafe {
            tableView.contentInset.bottom = bottomSafe
            tableView.verticalScrollIndicatorInsets.bottom = bottomSafe
        }

        emptyContainer.frame = listFrame
        let maxTextW = max(80, listFrame.width - 40)
        let titleH = ceil(emptyTitleLabel.sizeThatFits(CGSize(width: maxTextW, height: 50)).height)
        let subH = emptySubtitleLabel.isHidden ? 0 : ceil(emptySubtitleLabel.sizeThatFits(CGSize(width: maxTextW, height: 50)).height)
        let totalEmptyH = titleH + (subH > 0 ? 4 + subH : 0)
        let emptyTop = max(12, (listFrame.height - totalEmptyH) / 2)
        emptyTitleLabel.frame = CGRect(x: 20, y: emptyTop, width: maxTextW, height: titleH)
        emptySubtitleLabel.frame = CGRect(x: 20, y: emptyTitleLabel.frame.maxY + 4, width: maxTextW, height: subH)
    }

    // MARK: - Actions

    @objc private func handleBack() {
        onClose?()
    }

    @objc private func handleRefresh() {
        resetClearConfirmation()
        onSelectionFeedback?()
        onRefresh?()
    }

    @objc private func handleClear() {
        guard canClearUnpinned else { return }
        if confirmingClear {
            resetClearConfirmation()
            onClearUnpinned?(activeFilter)
            return
        }
        onSelectionFeedback?()
        confirmingClear = true
        updateClearButtonAppearance()
        setNeedsLayout()
        clearConfirmWork?.cancel()
        let work = DispatchWorkItem { [weak self] in
            self?.resetClearConfirmation()
        }
        clearConfirmWork = work
        DispatchQueue.main.asyncAfter(deadline: .now() + 4, execute: work)
    }

    private func resetClearConfirmation() {
        clearConfirmWork?.cancel()
        clearConfirmWork = nil
        guard confirmingClear else { return }
        confirmingClear = false
        updateClearButtonAppearance()
        setNeedsLayout()
    }

    @objc private func handleTipPrimary() {
        if !hasFullAccess {
            onOpenSetup?()
        } else {
            onOpenPasteSettings?()
        }
    }

    private func toggleExpanded(id: UUID) {
        resetClearConfirmation()
        onSelectionFeedback?()
        let next = (expandedID == id) ? nil : id
        expandedID = next
        tableView.reloadData()
        if let next {
            scrollEntryIntoView(id: next, animated: true)
        }
    }

    // MARK: - UITableViewDataSource / Delegate

    func numberOfSections(in tableView: UITableView) -> Int {
        sections.count
    }

    func tableView(_ tableView: UITableView, numberOfRowsInSection section: Int) -> Int {
        sections[section].entries.count
    }

    func tableView(_ tableView: UITableView, cellForRowAt indexPath: IndexPath) -> UITableViewCell {
        guard let cell = tableView.dequeueReusableCell(withIdentifier: ClipboardCardCell.reuseID, for: indexPath) as? ClipboardCardCell else {
            return UITableViewCell()
        }
        let entry = sections[indexPath.section].entries[indexPath.row]
        let isCompact = bounds.height > 0 && bounds.height < 220
        let isNarrow = columnFrame.width > 0 && columnFrame.width < 280
        cell.configure(
            entry: entry,
            filter: activeFilter,
            expanded: expandedID == entry.id,
            palette: palette,
            sideInset: cardSideInset,
            compactHeight: isCompact,
            narrowWidth: isNarrow,
            now: nowProvider()
        )
        cell.onTap = { [weak self] in
            self?.resetClearConfirmation()
            self?.onInsert?(entry)
        }
        cell.onToggleActions = { [weak self] in
            self?.toggleExpanded(id: entry.id)
        }
        cell.onPin = { [weak self] in
            self?.expandedID = nil
            self?.onTogglePin?(entry.id)
        }
        cell.onPasteClean = { [weak self] in
            self?.expandedID = nil
            self?.onInsertClean?(entry)
        }
        cell.onDelete = { [weak self] in
            self?.expandedID = nil
            self?.onDelete?(entry.id)
        }
        return cell
    }

    func tableView(_ tableView: UITableView, heightForHeaderInSection section: Int) -> CGFloat {
        section == 0 ? 20 : 21
    }

    func tableView(_ tableView: UITableView, viewForHeaderInSection section: Int) -> UIView? {
        let header = UIView()
        header.backgroundColor = .clear
        let label = UILabel()
        label.font = .systemFont(ofSize: 11.5, weight: .semibold)
        label.textColor = palette.textMuted
        label.text = sections[section].bucket.title
        label.translatesAutoresizingMaskIntoConstraints = false
        header.addSubview(label)
        NSLayoutConstraint.activate([
            label.leadingAnchor.constraint(equalTo: header.leadingAnchor, constant: cardSideInset + 4),
            label.trailingAnchor.constraint(equalTo: header.trailingAnchor, constant: -(cardSideInset + 4)),
            label.bottomAnchor.constraint(equalTo: header.bottomAnchor, constant: -3),
        ])
        return header
    }

    func tableView(_ tableView: UITableView, heightForFooterInSection section: Int) -> CGFloat {
        CGFloat.leastNonzeroMagnitude
    }

    func tableView(_ tableView: UITableView, viewForFooterInSection section: Int) -> UIView? {
        nil
    }

    func scrollViewWillBeginDragging(_ scrollView: UIScrollView) {
        resetClearConfirmation()
    }
}
