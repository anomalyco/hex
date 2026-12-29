import UIKit

/// The keyboard's key layout settings (Settings › Keyboard and Settings › Labs),
/// applied on every sync: where the Hex key sits, the number row, and whether the Duo unfolded
/// draws one keyboard. Switches that only change typing behaviour stay in
/// `FullKeyboardView.syncSettings`.
@MainActor
extension FullKeyboardView {
    /// Settings › Keyboard › Hex key: Right (the strip's trailing end) or Left (its leading
    /// end), kept in `HexKeyPlacement.current` too for typing logs.
    func syncHexPlacement() {
        let placement = hexPlacementOverride ?? FullKeyboardSettings().hexKeyPlacement
        HexKeyPlacement.current = placement
        guard engine.hexPlacement != placement else { return }
        plane.cancelAllTouches()
        dismissStyleMenu()
        engine.hexPlacement = placement
        setNeedsLayout()
    }

    /// Settings › Keyboard › Number row: the keyboard grows by the row, so the host is asked
    /// for the new height. Settings › Keyboard › Key flicks (iPad) is read here too.
    func syncNumberRow() {
        let flicks = FullKeyboardSettings().keyFlicks
        if KeyboardFlicks.isEnabled != flicks {
            KeyboardFlicks.isEnabled = flicks
            plane.setNeedsDisplay()
        }
        let shows = FullKeyboardSettings().numberRow
        guard engine.showsNumberRow != shows else { return }
        plane.cancelAllTouches()
        dismissStyleMenu()
        engine.showsNumberRow = shows
        setNeedsLayout()
        onPreferredHeightChange?()
    }

    /// Settings › Labs › Join the keyboard when unfolded: the Duo unfolded upright draws
    /// one keyboard rather than the split one. The rows keep their heights, so the host is asked
    /// for nothing.
    func syncJoinsUnfoldedKeyboard() {
        let joins = FullKeyboardSettings().joinsKeyboardWhenUnfolded
        guard engine.joinsUnfoldedKeyboard != joins else { return }
        plane.cancelAllTouches()
        dismissStyleMenu()
        engine.joinsUnfoldedKeyboard = joins
        setNeedsLayout()
    }

    /// Settings › Labs › Dvorak punctuation keys: English's Dvorak letters gain comma,
    /// period and semicolon keys. No row changes height, so the host is asked for nothing.
    func syncDvorakPunctuation() {
        let on = FullKeyboardSettings().dvorakPunctuation
        guard engine.dvorakPunctuation != on else { return }
        plane.cancelAllTouches()
        dismissStyleMenu()
        engine.dvorakPunctuation = on
        setNeedsLayout()
    }

    /// Settings › Labs › Numbers on row 1: an iPhone's top-row letters carry 1 to 0
    /// (`KeyboardFlicks.onPhone`), which the layout's keys hold, so it is built again. No row
    /// changes height, so the host is asked for nothing.
    func syncRowOneNumbers() {
        let on = FullKeyboardSettings().rowOneNumbers
        guard KeyboardFlicks.onPhone != on else { return }
        plane.cancelAllTouches()
        dismissStyleMenu()
        KeyboardFlicks.onPhone = on
        engine.rebuildLayout(cause: "row_one_numbers")
        plane.setNeedsDisplay()
        setNeedsLayout()
    }

    /// Settings › Labs › Comma and period keys: a comma and a period join the space bar
    /// on an iPhone's letters page in a text field. No row changes height, so the host is asked
    /// for nothing.
    func syncCommaPeriodKeys() {
        let on = FullKeyboardSettings().commaPeriodKeys
        guard engine.commaPeriodKeys != on else { return }
        plane.cancelAllTouches()
        dismissStyleMenu()
        engine.commaPeriodKeys = on
        setNeedsLayout()
    }

    /// Settings › Labs › No comma key: the comma goes and the period stays, on the keys beside
    /// space and on the 123 and #+= pages.
    func syncNoCommaKey() {
        let on = FullKeyboardSettings().noCommaKey
        guard engine.noCommaKey != on else { return }
        plane.cancelAllTouches()
        dismissStyleMenu()
        engine.noCommaKey = on
        setNeedsLayout()
    }

    /// Settings › Labs › Smart context autocorrect: while its switch is on, on an iPhone that
    /// runs it, the keys read the neural typing model (which answers only once the keyboard
    /// has loaded it: `KeyboardNeuralLM`). Off, they type as they always did and the model
    /// is let go.
    func syncSmartContext(_ settings: FullKeyboardSettings) {
        let model: KeyboardNeuralLM? = settings.smartContextAutocorrect && TypingLMHardwareGate.isEligible() ? .shared : nil
        guard engine.autocorrect.typingLM !== model else { return }
        engine.autocorrect.typingLM = model
        if model == nil { KeyboardNeuralLM.shared.unload() }
        engine.refreshSuggestions()
    }

    func syncEmojiShortcodes() {
        emojiShortcodesEnabled = FullKeyboardSettings().emojiShortcodes
        engine.emojiShortcode = emojiShortcodesEnabled
            ? { [weak self] before in self?.emojiShortcodeReplacement(before: before) }
            : nil
    }

    func syncSettings() {
        let kbSettings = FullKeyboardSettings()
        var stripNeedsRefresh = false
        var appearanceNeedsRefresh = false
        engine.performBatchUpdates {
            syncLanguage()
            let learnsPerLanguage = TypingJournalSettings().learnsPerLanguage
            if engine.autocorrect.learnsPerLanguage != learnsPerLanguage {
                engine.autocorrect.learnsPerLanguage = learnsPerLanguage
                engine.refreshSuggestions()
            }
            let journal = TypingJournal.sharedIfEnabled()
            if engine.journal !== journal {
                engine.journal = journal
            }
            let adaptive = AdaptiveTouch.sharedIfEnabled(persistent: hostController?.hasFullAccess == true)
            if engine.adaptiveTouch !== adaptive {
                engine.adaptiveTouch = adaptive
            }
            engine.adaptiveHitTest = kbSettings.adaptiveTouchHitTest
            syncSmartContext(kbSettings)
            // VoiceOver reads each letter back as it goes in; a word that rewrites itself would garble it.
            engine.setLiveWords(kbSettings.liveWords && !UIAccessibility.isVoiceOverRunning)
            engine.korean.isEnabled = kbSettings.koreanKeyboard
            engine.showsKeyPopups = kbSettings.keyPopups
            StripMotion.animatesSuggestions = kbSettings.animateSuggestions
            engine.autoCapitalizes = kbSettings.autoCapitalization
            engine.deletesSwipedWordsLetterByLetter = kbSettings.deletesSwipedWordsLetterByLetter
            engine.quickAccentsEnabled = kbSettings.quickAccents
            engine.periodPunctuation = kbSettings.periodPunctuation
            engine.holdSpaceDictates = kbSettings.holdSpaceDictates
            syncEmojiShortcodes()
            let selectionEnabled = kbSettings.twoThumbSelection
            engine.trackpadSelectionState.enabled = selectionEnabled
            engine.trackpadSelectionState.hapticsEnabled = kbSettings.trackpadHaptics
            if !selectionEnabled, engine.isSelectionActive {
                plane.cancelAllTouches()
            }
            let hidesSuggestions = kbSettings.hideWordSuggestions
            if hidesSuggestions != hidesWordSuggestions {
                hidesWordSuggestions = hidesSuggestions
                stripNeedsRefresh = true
            }
            let theme = kbSettings.effectiveKeyboardTheme
            if theme != keyboardTheme {
                keyboardTheme = theme
                appearanceNeedsRefresh = true
            }
            hapticStrength = kbSettings.hapticStrength
            let coreTicks = kbSettings.coreHapticsKeyTicks
            if coreTicks != usesCoreHapticsKeyTicks {
                usesCoreHapticsKeyTicks = coreTicks
                if !coreTicks {
                    coreHapticsTicks?.tearDown()
                    coreHapticsTicks = nil
                } else if allowsHaptics() {
                    activeCoreHapticsTicks().prepare()
                }
            }
            syncHexPlacement()
            syncNumberRow()
            syncJoinsUnfoldedKeyboard()
            syncDvorakPunctuation()
            syncCommaPeriodKeys()
            syncNoCommaKey()
            syncRowOneNumbers()
            syncBarTools()
            plane.deleteSliderEnabled = kbSettings.deleteSlider
            refreshEmojiKey()
            let wantsAutocorrect = kbSettings.autocorrect
            if engine.autocorrect.isEnabled != wantsAutocorrect {
                engine.autocorrect.isEnabled = wantsAutocorrect
                engine.refreshSuggestions()
            }
            let vocabulary = CustomVocabularySettings().terms
            if engine.autocorrect.vocabulary != vocabulary {
                engine.autocorrect.setVocabulary(vocabulary)
                engine.refreshSuggestions()
            }
            let wantsSwearing = kbSettings.suggestSwearWords
            if engine.autocorrect.allowsSwearing != wantsSwearing {
                engine.autocorrect.allowsSwearing = wantsSwearing
                engine.refreshSuggestions()
            }
        }
        syncSpatialAutocorrect()
        syncSwipeTyping()
        syncClipboardHistory()
        if appearanceNeedsRefresh { applyAppearance() }
        if stripNeedsRefresh { refreshStrip() }
    }

    func syncSwipeTyping() {
        let settings = FullKeyboardSettings()
        let on = (swipeOverride ?? settings.swipeTyping) && settings.swipesIn(engine.language)
            && !UIAccessibility.isVoiceOverRunning
        let model = on ? settings.typingModel(for: engine.language) : nil
        if plane.swipe?.model !== model {
            plane.swipe = model.map { SwipeTyping(engine: engine, model: $0) }
        } else {
            plane.swipe?.syncWords()
        }
    }

    func syncSpatialAutocorrect() {
        engine.performBatchUpdates { syncSpatialAutocorrectModels() }
    }

    private func syncSpatialAutocorrectModels() {
        let settings = FullKeyboardSettings()
        let words = settings.typingModel(for: engine.language)
        if engine.letterOdds !== words {
            engine.letterOdds = words
            engine.refreshSuggestions()
        }
        let model = settings.spatialAutocorrect ? words : nil
        if engine.autocorrect.decoder?.model !== model {
            engine.autocorrect.decoder = model.map { TypingDecoder(model: $0) }
            engine.refreshSuggestions()
        }
        if let partner = engine.autocorrect.partner {
            let theirs = settings.spatialAutocorrect ? settings.typingModel(for: partner.language) : nil
            if partner.decoder?.model !== theirs {
                partner.decoder = theirs.map { TypingDecoder(model: $0) }
                engine.refreshSuggestions()
            }
        }
        let key = TapOffsetsKey(
            hasModel: model != nil,
            journalID: engine.journal.map(ObjectIdentifier.init),
            keysRevision: engine.journal?.keysRevision ?? 0,
            layoutRevision: engine.layoutRevision
        )
        guard key != lastTapOffsetsKey else { return }
        lastTapOffsetsKey = key
        let keys = model == nil ? [:] : (engine.journal?.currentKeys ?? [:])
        engine.tapOffsets = TypingDecoder.offsets(from: keys, layout: engine.layout)
    }
}
