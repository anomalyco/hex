import Foundation

/// Getting the engine Hex dictates with ready: `prepareModel`, and Settings › Dictation ›
/// Model: Multilingual (Parakeet Ultra) downloading and loading beside the engine that dictates
/// meanwhile, including what the app does with it in the background.
extension DictationController {
    // MARK: - Model Preparation

    /// Settings › Dictation › Model set to Multilingual or English. Multilingual: the engine
    /// Hex dictates with stays while Parakeet Ultra downloads and loads beside it; a load that
    /// ended Hex gets another try. English: the download stops (deleted unless complete, so a
    /// switch back needs none), and Hex prepares the engine it picks without it if Ultra was
    /// the one dictating (now, or once the dictation in flight is done).
    /// Settings › Labs › 14-language speech model toggled, retried, or removed. Keeps the user's
    /// current engine dictating while downloading or compiling; unloads cleanly when turned off or
    /// removed while active.
    func cohereNanoChanged() {
        let settings = CohereNanoSettings()
        CohereNanoDownload.shared.onInstalled = { [weak self] in
            self?.syncCohereNano()
        }
        if settings.isEnabled {
            ParakeetLoadGuard(model: CohereNanoTranscriber.loadGuardModel).forget()
            if CohereNanoModelStore.isInstalled() {
                CohereNanoDownload.shared.settle()
                if isModelReady || phase == .preparingModel {
                    syncCohereNano()
                    return
                }
            } else if engine != .cohereNano {
                // Keep the normal engine dictating uninterrupted while the model downloads.
                return
            }
        } else if engine != .cohereNano, isModelReady, phase != .preparingModel {
            // Cancel any beside-load without disturbing the active engine.
            modelPrepGeneration &+= 1
            return
        }
        switch phase {
        case .recording, .transcribing, .requestingPermission:
            pendingLanguagePreparation = true
        case .modelRequired, .preparingModel, .ready, .failed:
            if engine == .cohereNano, (!settings.isEnabled || !CohereNanoModelStore.isInstalled()) {
                transcriber = ParakeetTranscriber()
                isModelReady = false
            }
            prepareModel()
        }
    }

    func multilingualParakeetChanged() {
        let settings = MultilingualParakeetSettings()
        if settings.isEnabled {
            ParakeetLoadGuard(model: ParakeetUltraTranscriber.loadGuardModel).forget()
            multilingualDownload.settle()
            if isModelReady || phase == .preparingModel {
                syncMultilingualParakeet()
                return
            }
        } else {
            let download = multilingualDownload
            Task {
                // Nothing writes to the folder any more once `stop` returns.
                await download.stop()
                ParakeetUltraModel.removeUnlessComplete()
            }
            if engine != .parakeetUltra, isModelReady, phase != .preparingModel {
                // Ultra wasn't dictating: drop a load of it beside the engine that is.
                modelPrepGeneration &+= 1
                return
            }
        }
        switch phase {
        case .recording, .transcribing, .requestingPermission:
            pendingLanguagePreparation = true
        case .modelRequired, .preparingModel, .ready, .failed:
            prepareModel()
        }
    }

    /// `fallbacksLeft` bounds how often Automatic moves on to another language after one
    /// whose model won't install here; each move sets a language aside, so it can't loop.
    func prepareModel(fallbacksLeft: Int = 2, candidate preset: (any LocalTranscribing)? = nil) {
        preparedEngineSettings = engineSettings()
        modelPrepGeneration &+= 1
        let prepGen = modelPrepGeneration
        // The preparation this replaces may still be inside a Speech call: cancel it so its work
        // stops instead of piling up behind the new one.
        preparationTask?.cancel()
        // A load beside the engine this replaces is dropped; the end of this one decides again.
        multilingualDownload.dropLoad()
        startMultilingualDownloadIfWanted()
        transition(model: .preparing)
        copied = false
        preparingMultilingualParakeet = false
        preparingCohereNano = false
        modelPreparation = ModelPreparationProgress(
            fractionCompleted: 0,
            detail: String(localized: "Checking the speech model")
        )
        preparationFailedInBackground = false
        watchPreparation(prepGen)
        // A few more seconds from iOS when Hex goes to the background mid-download or mid-compile.
        let backgroundTime = BackgroundTime("Prepare speech model")

        preparationTask = Task {
            defer {
                backgroundTime.end()
                if self.modelPrepGeneration == prepGen { self.preparationTask = nil }
            }
            do {
                let candidate = try await self.prepareCandidate(preset, generation: prepGen)
                guard self.modelPrepGeneration == prepGen else { return }
                self.languageOffer = nil
                self.transcriber = candidate
                self.transcriptionLanguage = await candidate.languageName
                self.transcriptionLanguageID = await candidate.languageIdentifier
                self.keyboardBridge.setModelInstalled(true)
                self.isModelReady = true
                self.transition(model: .ready)
                if self.preparingCohereNano {
                    self.cohereNanoLoaded()
                }
                if self.preparingMultilingualParakeet {
                    self.multilingualParakeetLoaded()
                }
                self.publishKeyboardSnapshot()
                if self.pendingHandoff != nil {
                    self.activateWarmSessionAndRunHandoff()
                } else {
                    self.automaticallyWarmIfNeeded()
                }
                self.syncCohereNano()
                self.syncMultilingualParakeet()
            } catch {
                guard self.modelPrepGeneration == prepGen else { return }
                if self.preparingCohereNano, fallbacksLeft > 0, !(error is CancellationError) {
                    self.cohereNanoFailedToLoad(error)
                    self.prepareModel(fallbacksLeft: fallbacksLeft - 1)
                    return
                }
                if self.preparingMultilingualParakeet, fallbacksLeft > 0, !(error is CancellationError) {
                    // Parakeet Ultra didn't load: the engine Hex uses without it dictates, and
                    // Hex says why, with Try again.
                    self.multilingualParakeetFailedToLoad(error)
                    self.prepareModel(fallbacksLeft: fallbacksLeft - 1)
                    return
                }
                let unavailable = error as? SpeechModelUnavailable
                if fallbacksLeft > 0, let notice = Self.switchNotice(for: error) {
                    // Automatic set the language aside, or Parakeet had no room: prepare what
                    // Hex picks now.
                    self.languageNotice = notice
                    self.prepareModel(fallbacksLeft: fallbacksLeft - 1)
                    return
                }
                self.languageOffer = unavailable.flatMap { $0.automatic ? nil : $0.fallback }
                self.languageOfferLine = self.languageOffer == nil ? nil : unavailable?.lineBesideOffer
                self.preparationFailedInBackground = self.isInBackground && Self.isDownloadInterruption(error)
                // This only differs from Parakeet's cache in one case: a re-preparation that
                // fails after an earlier success, where the engine that prepared before is still
                // loaded and can dictate. A first failure on Apple Speech has no model to keep.
                self.keyboardBridge.setModelInstalled(self.isModelReady || ParakeetTranscriber.hasCachedModel)
                self.pendingHandoff = nil
                self.failModel(UserFacingError.message(for: error, context: .model))
                self.publishKeyboardSnapshot()
                // A downloaded 14-language model or Parakeet Ultra can still dictate.
                self.syncCohereNano()
                self.syncMultilingualParakeet()
            }
        }
    }

    /// Ends a preparation that has said nothing new for too long, in plain words with Try
    /// again (Set up), instead of a bar that never moves: `firstReport` (30 s) before it has
    /// said anything (Apple's speech service or asset store not answering leaves "Checking
    /// the speech model" up for good, TestFlight build 126), `stall` (120 s) after, longer
    /// than the downloads' own stall limits. Time while iOS had Hex suspended doesn't count.
    /// The work it ends can't always be cancelled (an XPC call that never returns); its
    /// result is dropped, and Try again starts a new one.
    func watchPreparation(_ prepGen: UInt64) {
        preparationChangedAt = .now
        preparationReported = false
        Task { [weak self] in
            let clock = ContinuousClock()
            var polled = clock.now
            while true {
                try? await Task.sleep(for: .milliseconds(500))
                guard let self, self.modelPrepGeneration == prepGen, self.phase == .preparingModel else { return }
                let now = clock.now
                if now - polled > .seconds(5) {
                    self.preparationChangedAt = now
                }
                polled = now
                let limit = self.preparationReported ? self.preparationLimits.stall : self.preparationLimits.firstReport
                guard now - self.preparationChangedAt >= limit else { continue }
                print("speech model preparation said nothing new for \(limit): ended")
                self.modelPrepGeneration &+= 1
                self.preparationTask?.cancel()
                self.preparationTask = nil
                self.preparationFailedInBackground = self.isInBackground
                self.pendingHandoff = nil
                self.keyboardBridge.setModelInstalled(self.isModelReady || ParakeetTranscriber.hasCachedModel)
                self.failModel(String(localized: "The speech model isn't ready. Try again."))
                self.publishKeyboardSnapshot()
                return
            }
        }
    }

    /// Resolves the engine and gets it ready, naming it before its model loads so the window
    /// and the keyboard already say which one is coming. Throws `CancellationError` when a newer
    /// preparation replaced this one before it picked.
    private func prepareCandidate(
        _ preset: (any LocalTranscribing)?,
        generation: UInt64
    ) async throws -> any LocalTranscribing {
        let candidate: any LocalTranscribing
        if let preset {
            candidate = preset
        } else {
            candidate = await transcriberFactory()
        }
        guard modelPrepGeneration == generation else { throw CancellationError() }
        try Task.checkCancellation()
        engine = candidate.engine
        preparingMultilingualParakeet = candidate is ParakeetUltraTranscriber
        preparingCohereNano = candidate is CohereNanoTranscriber
        try await candidate.prepare { [weak self] progress in
            Task { @MainActor [weak self] in
                guard let self, self.modelPrepGeneration == generation else { return }
                if progress.fractionCompleted != self.modelPreparation.fractionCompleted
                    || progress.detail != self.modelPreparation.detail {
                    self.preparationChangedAt = .now
                    self.preparationReported = true
                }
                self.modelPreparation = progress
            }
        }
        return candidate
    }

    /// Parakeet V2 dictates and leaves no room to load Parakeet Ultra beside it (English
    /// before iOS 26): Ultra takes its place and loads as it would at launch, rather than
    /// never getting its first load. False when V2 isn't the engine.
    func replaceParakeetWithCohereNano(language: String, tokenID: Int32) -> Bool {
        guard (transcriber is ParakeetTranscriber || transcriber is ParakeetUltraTranscriber),
              phase != .preparingModel else { return false }
        transcriber = ParakeetTranscriber()
        isModelReady = false
        prepareModel(candidate: CohereNanoTranscriber(language: language, tokenID: tokenID))
        return true
    }

    func loadCohereNanoBeside(language: String, tokenID: Int32) {
        guard phase != .preparingModel else { return }
        modelPrepGeneration &+= 1
        let prepGen = modelPrepGeneration
        let backgroundTime = BackgroundTime("Prepare the 14-language speech model")
        Task {
            defer { backgroundTime.end() }
            let candidate = CohereNanoTranscriber(language: language, tokenID: tokenID)
            do {
                try await candidate.prepare { _ in }
                guard self.modelPrepGeneration == prepGen else { return }
                self.transcriber = candidate
                self.engine = candidate.engine
                self.transcriptionLanguage = await candidate.languageName
                self.transcriptionLanguageID = await candidate.languageIdentifier
                self.languageOffer = nil
                self.isModelReady = true
                self.keyboardBridge.setModelInstalled(true)
                self.transition(model: .ready)
                self.cohereNanoLoaded()
                self.publishKeyboardSnapshot()
            } catch {
                guard self.modelPrepGeneration == prepGen else { return }
                self.cohereNanoFailedToLoad(error)
            }
        }
    }

    func replaceParakeetWithMultilingual(language: String) -> Bool {
        guard transcriber is ParakeetTranscriber, phase != .preparingModel else { return false }
        transcriber = ParakeetTranscriber()
        isModelReady = false
        prepareModel(candidate: ParakeetUltraTranscriber(language: language))
        return true
    }

    /// Loads Parakeet Ultra while the engine Hex has keeps dictating, and switches to it once
    /// it's loaded; a dictation in flight isn't interrupted. A failure keeps that engine and
    /// says why. Only while no other preparation runs.
    func loadMultilingualParakeetBeside(language: String) {
        guard phase != .preparingModel else { return }
        modelPrepGeneration &+= 1
        let prepGen = modelPrepGeneration
        multilingualDownload.loading()
        let backgroundTime = BackgroundTime("Prepare the multilingual model")
        Task {
            defer { backgroundTime.end() }
            let candidate = ParakeetUltraTranscriber(language: language)
            do {
                try await candidate.prepare { _ in }
                guard self.modelPrepGeneration == prepGen else { return }
                self.transcriber = candidate
                self.engine = candidate.engine
                self.transcriptionLanguage = await candidate.languageName
                self.transcriptionLanguageID = await candidate.languageIdentifier
                self.languageOffer = nil
                self.isModelReady = true
                self.keyboardBridge.setModelInstalled(true)
                self.transition(model: .ready)
                self.multilingualParakeetLoaded()
                self.publishKeyboardSnapshot()
            } catch {
                guard self.modelPrepGeneration == prepGen else { return }
                self.multilingualParakeetFailedToLoad(error)
            }
        }
    }

    func appMovedToBackground() {
        isInBackground = true
        hasActiveScene = false
        multilingualDownload.appMovedToBackground()
    }

    /// Picks up a download that iOS cut off while Hex was in the background; FluidAudio
    /// resumes each file from the bytes it has.
    func appBecameActive() {
        if isInBackground { suppressedAutomaticWarmUntilForeground = false }
        isInBackground = false
        hasActiveScene = true
        refreshWarmDuration()
        resumeInterruptedWarmSessionIfPossible()
        automaticallyWarmIfNeeded()
        multilingualDownload.appBecameActive()
        keepOnlyThePickedSpeechModel()
        followEngineSettings()
        guard preparationFailedInBackground else { return }
        preparationFailedInBackground = false
        if case .failed = phase, !isModelReady {
            prepareModel()
        }
    }

    /// Back in front: a dictation language or engine switch written to the App Group while
    /// Hex wasn't following it (the keyboard's language switch outside a warm session, or a
    /// launch before the iPhone's first unlock, which reads every App Group switch as off) gets
    /// the engine it picks now. Before, only a change in Hex's own Settings did: Automatic kept
    /// an English reading of German until the language was switched away and back.
    func followEngineSettings() {
        followDictationLanguageSetting()
        guard let prepared = preparedEngineSettings, prepared != engineSettings() else { return }
        switch phase {
        case .recording, .transcribing, .requestingPermission:
            pendingLanguagePreparation = true
        case .preparingModel, .modelRequired:
            break
        case .ready, .failed:
            prepareModel()
        }
    }

    private func resumeInterruptedWarmSessionIfPossible() {
        guard warmSession.isSuspendedOnInterruption,
              warmSession.remaining(at: now()) > 0,
              phase == .ready,
              !audio.isKeepaliveRunning else {
            return
        }
        do {
            try audio.startKeepalive()
            setWarmSession(warmSession.clearingInterruption())
            publishKeyboardSnapshot()
        } catch {
            audio.deactivateSession()
        }
    }

    nonisolated static func isDownloadInterruption(_ error: Error) -> Bool {
        if error is StallWatch.Stalled || error is URLError || error is SpeechModelUnresponsive {
            return true
        }
        return (error as? ParakeetTranscriber.TranscriberError) == .downloadFailed
    }
}
