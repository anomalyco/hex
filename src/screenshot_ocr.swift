import Foundation
import Vision

/// Called synchronously on the screenshot worker. An empty string means a
/// valid selection without text; nil means Vision could not process it.
@_cdecl("hex_vision_text")
public func hexVisionText(_ bytes: UnsafePointer<UInt8>, _ count: Int) -> UnsafeMutablePointer<CChar>? {
    autoreleasepool {
        let request = VNRecognizeTextRequest()
        request.recognitionLevel = .accurate
        request.automaticallyDetectsLanguage = true
        // Preserve identifiers, URLs and code rather than spell-checking them.
        request.usesLanguageCorrection = false
        let handler = VNImageRequestHandler(data: Data(bytes: bytes, count: count), options: [:])
        do {
            try handler.perform([request])
            let lines = (request.results ?? []).compactMap { $0.topCandidates(1).first?.string }
            return strdup(lines.joined(separator: "\n"))
        } catch {
            return nil
        }
    }
}
