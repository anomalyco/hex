import UIKit

/// Settings › Labs › Smart context autocorrect in the keyboard's process: when the neural
/// typing model loads (`KeyboardNeuralLM`), which reads only what Hex put in the App Group.
@MainActor
extension KeyboardViewController {
    /// With each settings sync while the keyboard shows (about once a second, never while
    /// recording): loads the model if its switch is on, on an iPhone that runs it, with Full
    /// Access (the App Group holds the model), once the launch's optional work has run (the
    /// keys are up and memory allowed it), and never while the speech model loads, so two
    /// first loads' rises don't add up. A model that is loaded, or one this process set
    /// aside, makes this a no-op; turned off, `FullKeyboardView.syncSmartContext` lets it go.
    func syncTypingLM(shown: Bool, memoryWarned: Bool) {
        guard shown, mayRunOptionalWork, hasFullAccess, TypingLMHardwareGate.isEligible(),
              FullKeyboardSettings().smartContextAutocorrect,
              !KeyboardParakeet.shared.isLoading,
              !KeyboardCohereNano.shared.isLoading else { return }
        let model = KeyboardNeuralLM.shared
        model.setLog { KeyboardProbeLog.shared.write($0) }
        model.warmUp(memoryWarned: memoryWarned)
    }
}