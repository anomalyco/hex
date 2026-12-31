import SwiftUI

/// Hex's content column widths: an iPhone's, and a wide window's (the Duo unfolded, an iPad).
enum HexLayout {
    /// An iPhone's column.
    static let compactColumn: CGFloat = 500
    /// A wide window's: the settings pages and onboarding.
    static let wideColumn: CGFloat = 680

    /// The column a screen's content sits in: 500 pt on an iPhone, 680 in a wide window.
    static func column(for sizeClass: UserInterfaceSizeClass?) -> CGFloat {
        sizeClass == .regular ? wideColumn : compactColumn
    }

    /// The practice step's column: in a wide window its field matches the keyboard under it, so
    /// it takes the whole safe area; an iPhone keeps its 500 pt.
    static func practiceColumn(for sizeClass: UserInterfaceSizeClass?) -> CGFloat? {
        sizeClass == .regular ? nil : compactColumn
    }
}

/// The home screen's four settings pages.
enum SettingsPage: String, Hashable, CaseIterable {
    case dictation
    case keyboard
    case privacy
    case experiments

    var title: String {
        switch self {
        case .dictation: String(localized: "Dictation")
        case .keyboard: String(localized: "Keyboard")
        case .privacy: String(localized: "Privacy")
        case .experiments: String(localized: "Labs")
        }
    }

    var icon: String {
        switch self {
        case .dictation: "waveform"
        case .keyboard: "keyboard"
        case .privacy: "lock"
        case .experiments: "testtube.2"
        }
    }
}

/// A settings page: a short scrolling column of cards under an inline title.
struct SettingsPageScaffold<Content: View>: View {
    @Environment(\.horizontalSizeClass) private var sizeClass
    let title: LocalizedStringKey
    /// The `id` of a row to start at instead of the top.
    var startsAt: String?
    @ViewBuilder var content: Content

    /// A wide window's bar draws its inline title at the window's edge: the page's title goes in
    /// the column then, lined up with the cards.
    private var wideWindow: Bool { sizeClass == .regular }

    var body: some View {
        ScrollViewReader { proxy in
            ScrollView {
                VStack(alignment: .leading, spacing: 12) {
                    if wideWindow {
                        Text(title)
                            .font(.headline)
                            .foregroundStyle(HexTheme.textBase)
                    }
                    content
                }
                .frame(maxWidth: HexLayout.column(for: sizeClass))
                .padding(.horizontal, HexTheme.pageMargin)
                .padding(.top, 8)
                .padding(.bottom, 28)
                .frame(maxWidth: .infinity)
            }
            .onAppear {
                guard let startsAt else { return }
                DispatchQueue.main.async { proxy.scrollTo(startsAt, anchor: .top) }
            }
        }
        .scrollBounceBehavior(.basedOnSize)
        .scrollDismissesKeyboard(.interactively)
        .defaultScrollAnchor(SettingsSnapshotFixture.scrollsToEnd ? .bottom : .top)
        .background(HexTheme.bgDeep.ignoresSafeArea())
        .navigationTitle(wideWindow ? Text("") : Text(title))
        .navigationBarTitleDisplayMode(.inline)
        .toolbarBackground(HexTheme.bgDeep, for: .navigationBar)
    }
}

/// Rows on `bgBase` with the theme's corner radius.
struct SettingsCard<Content: View>: View {
    @ViewBuilder var content: Content

    var body: some View {
        VStack(spacing: 0) {
            content
        }
        .background(
            HexTheme.bgBase,
            in: RoundedRectangle(cornerRadius: HexTheme.cardRadius, style: .continuous)
        )
    }
}

/// A small label above a card, such as Privacy's "Advanced".
struct SettingsSectionHeader: View {
    let title: LocalizedStringKey

    var body: some View {
        Text(title)
            .font(.subheadline.weight(.medium))
            .foregroundStyle(HexTheme.textMuted)
            .padding(.leading, 16)
            .padding(.top, 12)
    }
}

struct SettingsDivider: View {
    var leading: CGFloat = 16

    var body: some View {
        Rectangle()
            .fill(HexTheme.borderWeak)
            .frame(height: 0.5)
            .padding(.leading, leading)
    }
}

/// A row's title, and its one-line description when it has one.
struct SettingsRowLabel: View {
    let title: String
    var detail: String?

    var body: some View {
        VStack(alignment: .leading, spacing: 2) {
            Text(title)
                .font(.body)
                .foregroundStyle(HexTheme.textBase)
                .settingsRowTitle()
            if let detail {
                Text(detail)
                    .font(.footnote)
                    .foregroundStyle(HexTheme.textMuted)
                    .settingsRowDetail()
            }
        }
    }
}

/// A switch with its one-line description.
struct SettingsToggleRow: View {
    let title: String
    var detail: String?
    @Binding var isOn: Bool
    @ScaledMetric(relativeTo: .body) private var minHeight: CGFloat = 54

    var body: some View {
        Toggle(isOn: $isOn) {
            SettingsRowLabel(title: title, detail: detail)
        }
        .tint(HexTheme.success)
        .padding(.horizontal, 16)
        .padding(.vertical, 10)
        .frame(minHeight: minHeight)
    }
}

/// A row that opens something: a page (chevron) or another app (arrow).
struct SettingsLinkLabel: View {
    let title: String
    var icon: String?
    var trailingIcon = "chevron.right"
    @ScaledMetric(relativeTo: .body) private var iconWidth: CGFloat = 24
    @ScaledMetric(relativeTo: .body) private var minHeight: CGFloat = 54

    var body: some View {
        HStack(spacing: 12) {
            if let icon {
                Image(systemName: icon)
                    .font(.body)
                    .foregroundStyle(HexTheme.textMuted)
                    .frame(width: iconWidth)
            }
            Text(title)
                .font(.body)
                .foregroundStyle(HexTheme.textBase)
            Spacer(minLength: 8)
            Image(systemName: trailingIcon)
                .font(.subheadline.weight(.medium))
                .foregroundStyle(HexTheme.textMuted)
        }
        .padding(.horizontal, 16)
        .padding(.vertical, 10)
        .frame(minHeight: minHeight)
        .contentShape(Rectangle())
    }
}

/// A menu's current value with the up-down chevron.
struct SettingsMenuValue: View {
    let value: String
    @Environment(\.dynamicTypeSize) private var dynamicTypeSize

    var body: some View {
        HStack(spacing: 5) {
            Text(value)
                .font(.body)
                .foregroundStyle(HexTheme.textMuted)
                .lineLimit(dynamicTypeSize.isAccessibilitySize ? 2 : 1)
            Image(systemName: "chevron.up.chevron.down")
                .font(.caption.weight(.medium))
                .foregroundStyle(HexTheme.textMuted)
        }
        .padding(.vertical, 6)
        .contentShape(Rectangle())
    }
}

extension DynamicTypeSize {
    /// From this text size up, settings rows put their segmented choice under the label and
    /// `SettingsSegments` fills the row's width.
    static var settingsSegmentsStack: DynamicTypeSize { .xxLarge }
}

extension EnvironmentValues {
    /// Inside a `SettingsAdaptiveRow` laid out side by side: the label's title keeps to one
    /// line, and only the title counts toward whether the row fits.
    @Entry var settingsRowSideBySide = false
    /// Inside a stacked `SettingsAdaptiveRow`: `SettingsSegments` fills the row's width.
    @Entry var settingsSegmentsFill = false
}

extension View {
    /// A settings row label's title: on one line while its row is side by side, so a title
    /// that would wrap beside the control stacks the row instead.
    func settingsRowTitle() -> some View {
        modifier(SettingsRowTitle())
    }

    /// A settings row label's description: it wraps beside the control without deciding
    /// whether the row fits.
    func settingsRowDetail() -> some View {
        modifier(SettingsRowDetail())
    }
}

private struct SettingsRowTitle: ViewModifier {
    @Environment(\.settingsRowSideBySide) private var sideBySide

    func body(content: Content) -> some View {
        if sideBySide {
            content
                .lineLimit(1)
                .fixedSize(horizontal: true, vertical: false)
        } else {
            content
        }
    }
}

private struct SettingsRowDetail: ViewModifier {
    @Environment(\.settingsRowSideBySide) private var sideBySide

    func body(content: Content) -> some View {
        if sideBySide {
            NoIdealWidth { content }
        } else {
            content
        }
    }
}

/// Lays its content out in the width it's given, but asks for none when asked for its ideal
/// width, as `ViewThatFits` does.
private struct NoIdealWidth: Layout {
    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        guard let content = subviews.first else { return .zero }
        guard proposal.width != nil else {
            return CGSize(width: 0, height: content.sizeThatFits(proposal).height)
        }
        return content.sizeThatFits(proposal)
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        subviews.first?.place(at: bounds.origin, proposal: ProposedViewSize(bounds.size))
    }
}

/// A row's label beside its control while the label's title fits on one line there,
/// otherwise (and always from `stacksFrom` up) the label above the control so neither is
/// squeezed.
struct SettingsAdaptiveRow<Label: View, Control: View>: View {
    var stacksFrom: DynamicTypeSize = .settingsSegmentsStack
    @ViewBuilder var label: Label
    @ViewBuilder var control: Control
    @Environment(\.dynamicTypeSize) private var dynamicTypeSize

    var body: some View {
        if dynamicTypeSize >= stacksFrom {
            stacked
        } else {
            ViewThatFits(in: .horizontal) {
                HStack(spacing: 12) {
                    label
                    Spacer(minLength: 8)
                    control
                }
                .environment(\.settingsRowSideBySide, true)
                stacked
            }
        }
    }

    private var stacked: some View {
        VStack(alignment: .leading, spacing: 8) {
            label
            control
                .environment(\.settingsSegmentsFill, true)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }
}

extension SettingsAdaptiveRow where Label == SettingsRowLabel {
    init(title: String, detail: String? = nil, @ViewBuilder control: () -> Control) {
        self.init(label: { SettingsRowLabel(title: title, detail: detail) }, control: control)
    }
}

/// A small segmented control in the settings rows' style. Under a stacked row's label, and
/// from `.settingsSegmentsStack` up, it fills the width with equal segments, or, where a label
/// wouldn't fit on one line beside the others, puts the segments one under another.
struct SettingsSegments<Item: Hashable>: View {
    let items: [Item]
    let selected: Item
    let label: KeyPath<Item, String>
    let onSelect: (Item) -> Void
    @ScaledMetric(relativeTo: .subheadline) private var segmentHeight: CGFloat = 30
    @Environment(\.dynamicTypeSize) private var dynamicTypeSize
    @Environment(\.settingsSegmentsFill) private var fillsRow

    var body: some View {
        Group {
            if fillsRow || dynamicTypeSize >= .settingsSegmentsStack {
                ViewThatFits(in: .horizontal) {
                    HStack(spacing: 2) { segments(fill: true, wraps: false) }
                    VStack(spacing: 2) { segments(fill: true, wraps: true) }
                }
            } else {
                HStack(spacing: 2) { segments(fill: false, wraps: false) }
                    .fixedSize(horizontal: true, vertical: false)
            }
        }
        .padding(2)
        .background(
            Color.white.opacity(0.055),
            in: RoundedRectangle(cornerRadius: 9, style: .continuous)
        )
    }

    private func segments(fill: Bool, wraps: Bool) -> some View {
        ForEach(items, id: \.self) { item in
            let isSelected = item == selected
            Button {
                onSelect(item)
            } label: {
                Text(item[keyPath: label])
                    .font(.subheadline.weight(.medium))
                    .lineLimit(wraps ? 2 : 1)
                    .multilineTextAlignment(.center)
                    .fixedSize(horizontal: !wraps, vertical: wraps)
                    .foregroundStyle(isSelected ? HexTheme.textBase : HexTheme.textMuted)
                    .padding(.horizontal, 10)
                    .frame(maxWidth: fill ? .infinity : nil, minHeight: segmentHeight)
                    .background(
                        isSelected ? Color.white.opacity(0.14) : Color.clear,
                        in: RoundedRectangle(cornerRadius: 7, style: .continuous)
                    )
                    .contentShape(RoundedRectangle(cornerRadius: 7, style: .continuous))
            }
            .buttonStyle(.plain)
        }
    }
}

/// Simulator scenes for the home screen and its pages (`--snap-state <name>`):
///
/// - `settings-home`: home, everything ready. `setup`: home, keyboard added but Full Access
///   not confirmed yet. `setup-sheet`: the same, with the setup sheet open;
///   `setup-sheet-microphone`: the sheet before iOS has asked for the microphone.
///   A scene with `-noaccess` (`setup-sheet-noaccess`, `settings-keyboard-noaccess`) has the
///   keyboard report Full Access off.
/// - `settings-<page>` opens a page (`dictation`, `keyboard`, `privacy`, `experiments`) with
///   every switch at its default; `-on` turns the switches on, `-end` starts scrolled to the end.
///   `settings-keyboard-languages[-on]` opens Keyboard › Languages.
///   `settings-privacy-confirm` opens Record typing logs' consent dialog.
///
/// `KeyboardSetupMonitor.refresh` and `DictationController` supply the matching state.
enum SettingsSnapshotFixture {
    static let scene: String? = {
        #if DEBUG
        let args = ProcessInfo.processInfo.arguments
        guard let idx = args.firstIndex(of: "--snap-state"), idx + 1 < args.count else { return nil }
        let value = args[idx + 1]
        return value.hasPrefix("settings-") || value.hasPrefix("setup-sheet") ? value : nil
        #else
        return nil
        #endif
    }()

    static var initialPath: [SettingsPage] {
        guard let scene else { return [] }
        let name = scene.dropFirst("settings-".count).split(separator: "-").first.map(String.init)
        return name.flatMap(SettingsPage.init(rawValue:)).map { [$0] } ?? []
    }

    static var showsSetupSheet: Bool {
        scene?.hasPrefix("setup-sheet") == true
    }

    /// `settings-privacy-confirm`: Record typing logs' consent dialog, open.
    static var confirmsTypingLogs: Bool {
        scene?.hasSuffix("-confirm") == true
    }

    static var scrollsToEnd: Bool {
        scene?.hasSuffix("-end") == true
    }

    /// `settings-experiments-on`: Adaptive touch partway through learning, as a keyboard with
    /// Full Access reports it.
    static var adaptiveTouchStatus: AdaptiveTouchStatus? {
        guard let scene, scene.hasPrefix("settings-experiments") else { return nil }
        return scene.contains("-on") ? .learning(taps: 240) : nil
    }

    /// `settings-keyboard-languages[-on]`: Keyboard › Languages, open (Automatic, or with
    /// `-on` English on QWERTZ, Français and Русский with Switch dictation too).
    static var opensKeyboardLanguages: Bool {
        scene?.hasPrefix("settings-keyboard-languages") == true
    }

    /// Writes the page's switches to the App Group so every run renders the same.
    @MainActor
    static func applyDefaults() {
        #if DEBUG
        guard let scene, scene.hasPrefix("settings-") else { return }
        let on = scene.contains("-on")
        let keyboard = FullKeyboardSettings()
        keyboard.isEnabled = on || opensKeyboardLanguages
        keyboard.autoCapitalization = true
        // `--hex-key left` renders the page with the Hex key on the left.
        let args = ProcessInfo.processInfo.arguments
        keyboard.hexKeyOnLeft = args.firstIndex(of: FullKeyboardSettings.hexKeyLaunchArgument)
            .flatMap { $0 + 1 < args.count ? args[$0 + 1] : nil } == "left"
        keyboard.numberRow = on
        keyboard.autocorrect = true
        keyboard.spatialAutocorrect = true
        keyboard.germanSpatialAutocorrect = on
        keyboard.koreanKeyboard = on
        keyboard.dvorakPunctuation = on
        keyboard.commaPeriodKeys = on
        keyboard.noCommaKey = on
        keyboard.liveWords = on
        keyboard.barTools = on
        keyboard.deleteSlider = on
        keyboard.holdSpaceDictates = on
        keyboard.quickAccents = on
        keyboard.periodPunctuation = on
        keyboard.emojiShortcodes = on
        keyboard.emojiLettersUnderEmojiKey = on
        keyboard.keyboardThemesEnabled = false
        keyboard.keyboardTheme = .automatic
        keyboard.suggestSwearWords = on
        keyboard.keyPopups = true
        keyboard.animateSuggestions = true
        keyboard.haptics = true
        keyboard.emojiKey = true
        keyboard.emojiSuggestions = true
        keyboard.swipeTyping = true
        keyboard.swipeMoreLanguages = on
        let emojiUsage = EmojiUsageStore()
        emojiUsage.clear()
        if on {
            emojiUsage.record("🎉")
        }
        LanguageSettings().keyboardLanguages = on ? [.english, .french, .russian] : []
        LanguageSettings().setLetterLayout(on ? .qwertz : .qwerty, for: .english)
        LanguageSettings().setLetterLayout(.azerty, for: .french)
        LanguageSettings().currentKeyboardLanguage = nil
        LanguageSettings().dictationFollowsKeyboard = on
        CleanupTaggerSettings().isEnabled = on
        AppleIntelligenceCleanupSettings().isEnabled = false
        CustomVocabularySettings().isEnabled = on
        CustomVocabularySettings().terms = on ? ["OpenCode", "SwiftUI", "TestFlight"] : []
        DictationTranslationSettings().isEnabled = on
        LiveDictationSettings().showsPreview = true
        LiveDictationSettings().typesIntoField = on
        DictationTranslationSettings().targetLanguage = "ja"
        TypingJournalSettings().isEnabled = on
        TypingJournalSettings().learnsPerLanguage = on
        TypingLogSettings().isEnabled = on
        HinglishSettings().isEnabled = on
        GreeklishSettings().isEnabled = on
        TwoLanguageDictationSettings().isEnabled = on
        ShowWhatGoesInSettings().isEnabled = on
        ParakeetLiveWordsSettings().isEnabled = on
        VoiceIsolationSettings().isEnabled = on
        MeetingSettings().isEnabled = on
        AdaptiveTouchSettings().isEnabled = on
        keyboard.adaptiveTouchHitTest = on
        keyboard.smartContextAutocorrect = on
        keyboard.trackpadHaptics = on
        keyboard.coreHapticsKeyTicks = on
        // Settings scenes skip preparing a model, so this only draws the switch.
        MultilingualParakeetSettings().isEnabled = on || scene.contains("-multilingual-")
        if scene == "settings-review-prompt" {
            KeyboardBridge.sharedDefaults?.set(
                ReviewPrompt.minimumDictations,
                forKey: "successful_dictation_count"
            )
            UserDefaults.standard.removeObject(forKey: ReviewPrompt.promptedVersionKey)
        }
        #endif
    }
}
