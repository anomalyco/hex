import AVFAudio
import Foundation

public typealias TranslateSpeechCallback = @convention(c) (UInt64, Bool) -> Void

/// Owns the one synthesizer on the main queue, so a new utterance cancels the
/// last one instead of queuing behind it.
private final class SpeechController: NSObject, AVSpeechSynthesizerDelegate {
    static let shared = SpeechController()

    private let synthesizer = AVSpeechSynthesizer()
    private var active: (id: UInt64, utterance: AVSpeechUtterance, callback: TranslateSpeechCallback)?

    private override init() {
        super.init()
        synthesizer.delegate = self
    }

    func play(id: UInt64, text: String?, language: String?, callback: TranslateSpeechCallback?) {
        stop()
        guard let callback else { return }
        guard let text,
              !text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty,
              let language,
              let voice = voice(for: language)
        else {
            report(id, success: false, callback: callback)
            return
        }
        let utterance = AVSpeechUtterance(string: text)
        utterance.voice = voice
        active = (id, utterance, callback)
        synthesizer.speak(utterance)
    }

    func stop() {
        guard let current = active else { return }
        active = nil
        synthesizer.stopSpeaking(at: .immediate)
        report(current.id, success: false, callback: current.callback)
    }

    private func primaryLanguage(_ language: String) -> String? {
        language.lowercased().split(separator: "-").first.map { String($0) }
    }

    private func voice(for language: String) -> AVSpeechSynthesisVoice? {
        let code = language.trimmingCharacters(in: .whitespacesAndNewlines)
            .replacingOccurrences(of: "_", with: "-")
        guard !code.isEmpty, let primary = primaryLanguage(code) else { return nil }
        let voices = AVSpeechSynthesisVoice.speechVoices()
        if let voice = AVSpeechSynthesisVoice(language: code),
           primaryLanguage(voice.language) == primary,
           voices.contains(where: { $0.identifier == voice.identifier })
        {
            return voice
        }
        return voices
            .filter { primaryLanguage($0.language) == primary }
            .max { $0.quality.rawValue < $1.quality.rawValue }
    }

    private func complete(_ utterance: AVSpeechUtterance, success: Bool) {
        guard let current = active, utterance === current.utterance else { return }
        active = nil
        report(current.id, success: success, callback: current.callback)
    }

    private func report(_ id: UInt64, success: Bool, callback: TranslateSpeechCallback) {
        DispatchQueue.main.async {
            callback(id, success)
        }
    }

    func speechSynthesizer(_ synthesizer: AVSpeechSynthesizer, didFinish utterance: AVSpeechUtterance) {
        DispatchQueue.main.async { [weak self] in
            self?.complete(utterance, success: true)
        }
    }

    func speechSynthesizer(_ synthesizer: AVSpeechSynthesizer, didCancel utterance: AVSpeechUtterance) {
        DispatchQueue.main.async { [weak self] in
            self?.complete(utterance, success: false)
        }
    }
}

@_cdecl("hex_translate_speech_play")
public func hexTranslateSpeechPlay(
    _ id: UInt64,
    _ text: UnsafePointer<CChar>?,
    _ language: UnsafePointer<CChar>?,
    _ callback: TranslateSpeechCallback?
) {
    let text = text.map { String(cString: $0) }
    let language = language.map { String(cString: $0) }
    DispatchQueue.main.async {
        SpeechController.shared.play(
            id: id,
            text: text,
            language: language,
            callback: callback
        )
    }
}

@_cdecl("hex_translate_speech_stop")
public func hexTranslateSpeechStop() {
    DispatchQueue.main.async {
        SpeechController.shared.stop()
    }
}
