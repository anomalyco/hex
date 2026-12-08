import SwiftUI
import UIKit

/// Which keyboard Hex shows: the full keyboard (letters, with a Hex key to dictate) or the
/// dictation bar. Stored as `FullKeyboardSettings.isEnabled`.
private enum KeyboardChoice: CaseIterable {
    case full
    case dictationBar

    var label: String {
        switch self {
        case .full: String(localized: "Full")
        case .dictationBar: String(localized: "Dictation bar")
        }
    }
}

/// Settings › Keyboard › Auto-start, while the dictation bar is chosen.
private extension DictationBarAutoStart {
    var label: String {
        switch self {
        case .never: String(localized: "Never")
        case .whenSwitching: String(localized: "On switch")
        case .always: String(localized: "Always")
        }
    }

    var detail: String {
        switch self {
        case .never: String(localized: "Tap Dictate to start")
        case .whenSwitching: String(localized: "When you switch to Hex")
        case .always: String(localized: "Each time the dictation bar opens")
        }
    }
}

private extension KeyHapticStrength {
    var label: String {
        switch self {
        case .light: String(localized: "Light")
        case .medium: String(localized: "Medium")
        case .strong: String(localized: "Strong")
        }
    }
}

private enum HexKeySide: CaseIterable {
    case left
    case right

    var label: String {
        switch self {
        case .left: String(localized: "Left")
        case .right: String(localized: "Right")
        }
    }
}

/// Settings › Keyboard: grouped by task into Layout, Typing, Look and feel, and Emoji so the page
/// scans cleanly instead of one long card.
struct KeyboardSettingsPage: View {
    /// `KeyboardSetupMonitor.fullAccessOn`.
    let fullAccessOn: Bool
    var needsAllowPasteSetting = false
    var onDismissAllowPasteSetting: () -> Void = {}
    @Environment(\.openURL) private var openURL
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var revision = 0
    @State private var adaptiveTouchStatus = AdaptiveTouchStatus.sessionOnly
    @State private var confirmingTouchReset = false
    @State private var emojiHistoryEmpty = EmojiUsageStore().isEmpty
    @State private var confirmingClearEmoji = false
    @State private var practiceText = ""

    private var settings: FullKeyboardSettings { FullKeyboardSettings() }

    /// Hex is an iPhone app, so on an iPad its idiom says phone; the device's model doesn't.
    /// There the keyboard has Apple's iPad rows: no number row, and key flicks instead.
    private static let runsOnIPad = UIDevice.current.model.hasPrefix("iPad")

    private var fullKeyboard: Bool {
        _ = revision
        return settings.isEnabled
    }

    private var autocorrect: Bool {
        _ = revision
        return settings.autocorrect
    }

    private var swipeTyping: Bool {
        _ = revision
        return settings.swipeTyping
    }

    /// Adaptive touch as the keyboard runs it: on until turned off, though without Full
    /// Access only once turned on here (`AdaptiveTouchSettings.isEnabled(fullAccess:)`).
    private var adaptiveTouchOn: Bool {
        _ = revision
        return AdaptiveTouchSettings().isEnabled(fullAccess: KeyboardBridge().fullAccessSeenAt != nil)
    }

    /// Use sentence context as the keyboard runs it: its switch, on an iPhone that runs it.
    private var smartContextOn: Bool {
        _ = revision
        return settings.smartContextAutocorrect && TypingLMHardwareGate.isEligible()
    }

    private var haptics: Bool {
        _ = revision
        return settings.haptics
    }

    /// The emoji key or the strip's emoji suggestions: either keeps the emoji history.
    private var emoji: Bool {
        _ = revision
        return settings.emojiKey || (fullKeyboard && settings.emojiSuggestions)
    }

    private func toggleBinding(_ get: @escaping () -> Bool, _ set: @escaping (Bool) -> Void) -> Binding<Bool> {
        Binding(
            get: {
                _ = revision
                return get()
            },
            set: { value in
                set(value)
                revision += 1
            }
        )
    }

    private func binding<T>(_ keyPath: WritableKeyPath<FullKeyboardSettings, T>) -> Binding<T> {
        Binding(
            get: {
                _ = revision
                return FullKeyboardSettings()[keyPath: keyPath]
            },
            set: { value in
                var current = FullKeyboardSettings()
                current[keyPath: keyPath] = value
                revision += 1
            }
        )
    }

    /// Choosing a Strength plays one key tick at it, as the keyboard's keys will feel.
    private func previewKeyTick(_ strength: KeyHapticStrength) {
        UIImpactFeedbackGenerator(style: FullKeyboardView.keyTickStyle(strength))
            .impactOccurred(intensity: FullKeyboardView.keyTickIntensity(strength))
    }

    /// The detail of a row that needs Full Access: none while it's on, and while it isn't, that
    /// the row needs it (as Swipe typing says it needs the full keyboard).
    private var fullAccessNeed: String? {
        fullAccessOn ? nil : String(localized: "Needs Full Access")
    }

    /// Use tap positions' detail: the layouts with a bundled typing model enabled.
    private var tapPositionLanguages: String {
        _ = revision
        if FullKeyboardSettings().germanSpatialAutocorrect {
            return String(localized: "English, Spanish, French, Italian, Portuguese, Polish, Norwegian and German")
        }
        return String(localized: "English, Spanish, French, Italian, Portuguese, Polish and Norwegian")
    }

    /// Swipe typing's detail: the layouts that swipe.
    private var swipeLanguages: String {
        _ = revision
        let current = FullKeyboardSettings()
        guard current.swipeMoreLanguages else { return String(localized: "English and Spanish only") }
        guard current.spatialAutocorrect, current.germanSpatialAutocorrect else {
            return String(localized: "English, Spanish, French, Italian, Portuguese, Polish and Norwegian")
        }
        return String(localized: "English, Spanish, French, Italian, Portuguese, Polish, Norwegian and German")
    }

    var body: some View {
        SettingsPageScaffold(title: "Keyboard") {
            if needsAllowPasteSetting {
                AllowPasteBanner(
                    openSettings: {
                        if let url = URL(string: UIApplication.openSettingsURLString) {
                            openURL(url)
                        }
                    },
                    dismiss: onDismissAllowPasteSetting
                )
            }

            // Layout: mode, languages, Hex key placement, number row.
            SettingsCard {
                SettingsAdaptiveRow(
                    title: String(localized: "Keyboard"),
                    detail: fullKeyboard ? nil : fullAccessNeed
                ) {
                    SettingsSegments(
                        items: KeyboardChoice.allCases,
                        selected: fullKeyboard ? .full : .dictationBar,
                        label: \.label,
                        onSelect: { choice in
                            FullKeyboardSettings().isEnabled = choice == .full
                            revision += 1
                        }
                    )
                }
                .padding(.horizontal, 16)
                .padding(.vertical, 10)
                .frame(minHeight: 50)

                if !fullKeyboard {
                    SettingsDivider()

                    let autoStart = { _ = revision; return settings.dictationBarAutoStart }()
                    SettingsAdaptiveRow(title: String(localized: "Auto-start"), detail: autoStart.detail) {
                        SettingsSegments(
                            items: DictationBarAutoStart.allCases,
                            selected: autoStart,
                            label: \.label,
                            onSelect: { choice in
                                FullKeyboardSettings().dictationBarAutoStart = choice
                                revision += 1
                            }
                        )
                    }
                    .padding(.horizontal, 16)
                    .padding(.vertical, 10)
                    .frame(minHeight: 50)
                }

                if fullKeyboard {
                    KeyboardLanguagesRow()

                    SettingsDivider()

                    let hexOnLeft = { _ = revision; return settings.hexKeyOnLeft }()
                    SettingsAdaptiveRow(title: String(localized: "Hex key")) {
                        SettingsSegments(
                            items: HexKeySide.allCases,
                            selected: hexOnLeft ? .left : .right,
                            label: \.label,
                            onSelect: { side in
                                FullKeyboardSettings().hexKeyOnLeft = side == .left
                                revision += 1
                            }
                        )
                    }
                    .padding(.horizontal, 16)
                    .frame(minHeight: 50)

                    SettingsDivider()

                    if Self.runsOnIPad {
                        SettingsToggleRow(
                            title: String(localized: "Key flicks"),
                            detail: String(localized: "Pull a key down to type the character above its letter"),
                            isOn: binding(\.keyFlicks)
                        )
                    } else {
                        SettingsToggleRow(
                            title: String(localized: "Number row"),
                            detail: String(localized: "Shows 1 to 0 above the letters"),
                            isOn: binding(\.numberRow)
                        )
                    }
                }
            }

            // Typing: autocorrect, swipe, vocabulary.
            if fullKeyboard {
                SettingsSectionHeader(title: "Typing")

                SettingsCard {
                    SettingsToggleRow(
                        title: String(localized: "Auto-capitalization"),
                        isOn: binding(\.autoCapitalization)
                    )

                    SettingsDivider()

                    SettingsToggleRow(
                        title: String(localized: "Autocorrect"),
                        detail: String(localized: "Fixes typos when you press space"),
                        isOn: binding(\.autocorrect)
                    )

                    if autocorrect {
                        SettingsDivider()

                        SettingsToggleRow(
                            title: String(localized: "Use tap positions"),
                            detail: tapPositionLanguages,
                            isOn: binding(\.spatialAutocorrect)
                        )
                    }

                    SettingsDivider()

                    SettingsToggleRow(
                        title: String(localized: "Use sentence context"),
                        detail: String(localized: "Reads the sentence to catch wrong words"),
                        isOn: toggleBinding(
                            { FullKeyboardSettings().smartContextAutocorrect && TypingLMHardwareGate.isEligible() },
                            { enabled in
                                FullKeyboardSettings().smartContextAutocorrect = enabled
                                if enabled {
                                    TypingLMDownload.shared.switchTurnedOn()
                                } else {
                                    TypingLMDownload.shared.switchTurnedOff()
                                }
                            }
                        )
                    )
                    .disabled(!TypingLMHardwareGate.isEligible())

                    // Its model's state while it is on, and wherever the model is still on the
                    // iPhone, so Remove is always in reach; on an iPhone that can't run it, why.
                    if smartContextOn || !TypingLMHardwareGate.isEligible() || TypingLMDownload.shared.isInstalled {
                        SmartContextStatus(download: TypingLMDownload.shared)
                    }

                    SettingsDivider()

                    SettingsToggleRow(
                        title: String(localized: "Adaptive touch"),
                        detail: String(localized: "Learns where you tap each key"),
                        isOn: toggleBinding(
                            { AdaptiveTouchSettings().isEnabled(fullAccess: KeyboardBridge().fullAccessSeenAt != nil) },
                            { enabled in
                                AdaptiveTouchSettings().isEnabled = enabled
                                refreshAdaptiveTouchStatus()
                            }
                        )
                    )

                    if adaptiveTouchOn {
                        Text(adaptiveTouchStatusText)
                            .font(.footnote)
                            .foregroundStyle(HexTheme.textMuted)
                            .frame(maxWidth: .infinity, alignment: .leading)
                            .padding(.horizontal, 16)
                            .padding(.bottom, 10)
                            .accessibilityIdentifier("adaptive-touch-status")

                        SettingsDivider()

                        SettingsToggleRow(
                            title: String(localized: "Move key tap areas"),
                            detail: String(localized: "Slightly, toward where your thumbs land"),
                            isOn: binding(\.adaptiveTouchHitTest)
                        )

                        SettingsDivider()

                        Button {
                            confirmingTouchReset = true
                        } label: {
                            Text("Reset touch learning")
                                .font(.body)
                                .foregroundStyle(HexTheme.danger)
                                .frame(maxWidth: .infinity, minHeight: 50, alignment: .leading)
                                .padding(.horizontal, 16)
                                .contentShape(Rectangle())
                        }
                        .buttonStyle(.plain)
                        .confirmationDialog("Reset touch learning?", isPresented: $confirmingTouchReset, titleVisibility: .visible) {
                            Button("Reset touch learning", role: .destructive) {
                                AdaptiveTouchSettings().requestReset()
                                refreshAdaptiveTouchStatus()
                            }
                        }
                    }

                    SettingsDivider()

                    SettingsToggleRow(
                        title: String(localized: "Swipe typing"),
                        detail: swipeLanguages,
                        isOn: binding(\.swipeTyping)
                    )

                    if swipeTyping {
                        SettingsDivider()

                        SettingsToggleRow(
                            title: String(localized: "Swipe typing in more languages"),
                            detail: String(localized: "French, Italian, Portuguese, Polish and Norwegian, and German with Use tap positions in German"),
                            isOn: binding(\.swipeMoreLanguages)
                        )
                    }

                    SettingsDivider()

                    SettingsToggleRow(
                        title: String(localized: "Suggest swear words"),
                        isOn: binding(\.suggestSwearWords)
                    )

                    SettingsDivider()

                    KeyboardVocabularyRow()
                }
            }

            // Look and feel: key pop-ups and haptics. Emoji has its own card below.
            SettingsSectionHeader(title: "Look and feel")

            SettingsCard {
                if fullKeyboard {
                    SettingsToggleRow(
                        title: String(localized: "Key pop-ups"),
                        isOn: binding(\.keyPopups)
                    )

                    SettingsDivider()

                    SettingsToggleRow(
                        title: String(localized: "Animate suggestions"),
                        isOn: binding(\.animateSuggestions)
                    )

                    SettingsDivider()
                }

                SettingsToggleRow(
                    title: String(localized: "Haptics"),
                    detail: fullAccessNeed,
                    isOn: binding(\.haptics)
                )

                if haptics {
                    SettingsDivider()

                    let strength = { _ = revision; return settings.hapticStrength }()
                    SettingsAdaptiveRow(title: String(localized: "Strength")) {
                        SettingsSegments(
                            items: KeyHapticStrength.allCases,
                            selected: strength,
                            label: \.label,
                            onSelect: { choice in
                                FullKeyboardSettings().hapticStrength = choice
                                revision += 1
                                previewKeyTick(choice)
                            }
                        )
                    }
                    .padding(.horizontal, 16)
                    .frame(minHeight: 50)

                    if fullKeyboard {
                        SettingsDivider()

                        SettingsToggleRow(
                            title: String(localized: "Trackpad haptics"),
                            detail: String(localized: "On the space bar trackpad, ticks at words, lines, and edges"),
                            isOn: binding(\.trackpadHaptics)
                        )
                    }

                    SettingsDivider()

                    SettingsToggleRow(
                        title: String(localized: "Steadier key haptics"),
                        detail: String(localized: "Plays key taps directly so fast typing doesn't drop them"),
                        isOn: binding(\.coreHapticsKeyTicks)
                    )
                }
            }

            SettingsSectionHeader(title: "Emoji")

            SettingsCard {
                SettingsToggleRow(
                    title: String(localized: "Emoji key"),
                    detail: fullKeyboard
                        ? String(localized: "Opens all emoji from the keyboard")
                        : String(localized: "An emoji key on the dictation bar"),
                    isOn: binding(\.emojiKey)
                )

                // The dictation bar has no strip to suggest in.
                if fullKeyboard {
                    SettingsDivider()

                    SettingsToggleRow(
                        title: String(localized: "Emoji suggestions"),
                        detail: String(localized: "Suggests 😭 as you type cry"),
                        isOn: binding(\.emojiSuggestions)
                    )
                }

                if emoji {
                    SettingsDivider()
                    Button {
                        confirmingClearEmoji = true
                    } label: {
                        Text("Clear emoji history")
                            .font(.body)
                            .foregroundStyle(emojiHistoryEmpty ? HexTheme.textFaint : HexTheme.danger)
                            .frame(maxWidth: .infinity, minHeight: 50, alignment: .leading)
                            .padding(.horizontal, 16)
                            .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .disabled(emojiHistoryEmpty)
                    .confirmationDialog("Clear emoji history?", isPresented: $confirmingClearEmoji, titleVisibility: .visible) {
                        Button("Clear", role: .destructive) {
                            EmojiUsageStore().clear()
                            emojiHistoryEmpty = true
                        }
                    }
                }
            }

            TextField("Test keyboard…", text: $practiceText, axis: .vertical)
                .font(.body)
                .foregroundStyle(HexTheme.textBase)
                .lineLimit(1...4)
                .padding(.horizontal, 16)
                .padding(.vertical, 13)
                .background(
                    HexTheme.bgBase,
                    in: RoundedRectangle(cornerRadius: HexTheme.cardRadius, style: .continuous)
                )
        }
        .animation(HexMotion.settleAnimation(reduceMotion: reduceMotion), value: fullKeyboard)
        .animation(HexMotion.settleAnimation(reduceMotion: reduceMotion), value: autocorrect)
        .animation(HexMotion.settleAnimation(reduceMotion: reduceMotion), value: swipeTyping)
        .animation(HexMotion.settleAnimation(reduceMotion: reduceMotion), value: adaptiveTouchOn)
        .animation(HexMotion.settleAnimation(reduceMotion: reduceMotion), value: smartContextOn)
        .animation(HexMotion.settleAnimation(reduceMotion: reduceMotion), value: haptics)
        .animation(HexMotion.settleAnimation(reduceMotion: reduceMotion), value: emoji)
        .onAppear {
            emojiHistoryEmpty = EmojiUsageStore().isEmpty
            refreshAdaptiveTouchStatus()
            revision += 1
        }
    }

    private var adaptiveTouchStatusText: String {
        switch adaptiveTouchStatus {
        case .sessionOnly:
            String(localized: "Without Full Access, resets when the keyboard closes")
        case .learning(let taps):
            String(localized: "Learning: \(taps) of \(AdaptiveTouchModel.activeTaps) taps")
        case .active:
            String(localized: "Active, using your own key centers")
        }
    }

    private func refreshAdaptiveTouchStatus() {
        adaptiveTouchStatus = SettingsSnapshotFixture.adaptiveTouchStatus
            ?? AdaptiveTouchStatus.current(fullAccessConfirmed: KeyboardBridge().fullAccessSeenAt != nil)
    }
}
