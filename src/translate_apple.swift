import Foundation
import NaturalLanguage
@preconcurrency import Translation

public typealias TranslateAppleCallback = @convention(c) (
    UInt64, UnsafePointer<CChar>?, Int32, UnsafePointer<CChar>?
) -> Void

// Status codes are shared with translate/apple.rs.
private enum Status: Int32 {
    case success, missing, unsupported, unknownLanguage, sameLanguage, failed
}

@available(macOS 26.0, *)
@MainActor
private final class Translator {
    static let shared = Translator()
    private var task: Task<Void, Never>?
    private var timeout: Task<Void, Never>?
    private var session: TranslationSession?

    func cancel() {
        timeout?.cancel()
        task?.cancel()
        session?.cancel()
        timeout = nil
        task = nil
        session = nil
    }

    func start(_ id: UInt64, _ text: String, _ source: String?, _ target: String,
               _ callback: @escaping TranslateAppleCallback) {
        cancel()
        // Bound the availability lookup as well as the translation. Neither
        // cancellation nor a timeout may complete a subsequent request.
        timeout = Task {
            try? await Task.sleep(for: .seconds(10))
            guard !Task.isCancelled else { return }
            cancel()
            callback(id, source, Status.failed.rawValue, nil)
        }
        task = Task {
            let detected = await Self.sourceLanguage(source, text)
            guard !Task.isCancelled else { return }
            let from = Locale.Language(identifier: detected ?? "")
            let to = Locale.Language(identifier: target)
            @MainActor func finish(_ status: Status, _ output: String? = nil) {
                guard !Task.isCancelled else { return }
                timeout?.cancel()
                timeout = nil
                task = nil
                session = nil
                callback(id, detected, status.rawValue, output)
            }
            guard detected != nil, from.languageCode != nil else { return finish(.unknownLanguage) }
            guard from.languageCode != to.languageCode else { return finish(.sameLanguage) }
            switch await LanguageAvailability().status(from: from, to: to) {
            case .installed: break
            case .supported: return finish(.missing)
            case .unsupported: return finish(.unsupported)
            @unknown default: return finish(.failed)
            }
            guard !Task.isCancelled else { return }
            let translator = TranslationSession(installedSource: from, target: to)
            session = translator
            do {
                let response = try await translator.translate(text)
                let output = response.targetText.trimmingCharacters(in: .whitespacesAndNewlines)
                finish(output.isEmpty ? .failed : .success, output)
            } catch {
                finish(TranslationError.notInstalled ~= error ? .missing : .failed)
            }
        }
    }

    nonisolated private static func sourceLanguage(_ source: String?, _ text: String) async -> String? {
        source ?? NLLanguageRecognizer.dominantLanguage(for: text)?.rawValue
    }
}

@_cdecl("hex_translate_apple_available")
public func hexTranslateAppleAvailable() -> Int32 {
    if #available(macOS 26.0, *) { return 1 }
    return 0
}

@_cdecl("hex_translate_apple_start")
public func hexTranslateAppleStart(
    _ id: UInt64, _ text: UnsafePointer<CChar>, _ source: UnsafePointer<CChar>?,
    _ target: UnsafePointer<CChar>, _ callback: @escaping TranslateAppleCallback
) {
    let text = String(cString: text)
    let source = source.map { String(cString: $0) }
    let target = String(cString: target)
    DispatchQueue.main.async {
        if #available(macOS 26.0, *) {
            Translator.shared.start(id, text, source, target, callback)
        } else {
            callback(id, source, Status.failed.rawValue, nil)
        }
    }
}

@_cdecl("hex_translate_apple_cancel")
public func hexTranslateAppleCancel() {
    DispatchQueue.main.async {
        if #available(macOS 26.0, *) { Translator.shared.cancel() }
    }
}
