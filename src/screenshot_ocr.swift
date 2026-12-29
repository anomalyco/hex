import Foundation
import Vision
import CoreGraphics
import CoreML
import CoreText
import ImageIO

/// Called synchronously on the screenshot worker. An empty string means a
/// valid selection without text; nil means Vision could not process it.
///
/// On failure of the default compute path, retries once on GPU and then once on
/// CPU for the `.main` stage. `fallbackOut` receives `0` (default), `1` (GPU),
/// or `2` (CPU). `errorOut` receives an owned `strdup` summary of failed
/// attempts using only `domain:code` (never messages, paths, or recognized text).
@_cdecl("hex_vision_text")
public func hexVisionText(
    _ bytes: UnsafePointer<UInt8>,
    _ count: Int,
    _ fallbackOut: UnsafeMutablePointer<Int32>?,
    _ errorOut: UnsafeMutablePointer<UnsafeMutablePointer<CChar>?>?
) -> UnsafeMutablePointer<CChar>? {
    autoreleasepool { () -> UnsafeMutablePointer<CChar>? in
        fallbackOut?.pointee = 0
        errorOut?.pointee = nil

        let data = Data(bytes: bytes, count: count)
        guard let source = CGImageSourceCreateWithData(data as CFData, nil),
              CGImageSourceGetCount(source) > 0
        else {
            errorOut?.pointee = strdup("invalid-image")
            return nil
        }

        var failures: [String] = []
        do {
            return strdup(try performRecognition(data, request: makeRequest()))
        } catch {
            failures.append("default=\(formatError(error))")
        }

        let fallbacks: [(label: String, code: Int32, matches: (MLComputeDevice) -> Bool)] = [
            ("gpu", 1, { if case .gpu = $0 { return true }; return false }),
            ("cpu", 2, { if case .cpu = $0 { return true }; return false }),
        ]
        for fallback in fallbacks {
            let request = makeRequest()
            guard let devices = try? request.supportedComputeStageDevices[.main],
                  let device = devices.first(where: fallback.matches)
            else {
                continue
            }
            request.setComputeDevice(device, for: .main)
            do {
                let text = try performRecognition(data, request: request)
                fallbackOut?.pointee = fallback.code
                errorOut?.pointee = strdup(failures.joined(separator: ","))
                return strdup(text)
            } catch {
                failures.append("\(fallback.label)=\(formatError(error))")
            }
        }

        errorOut?.pointee = strdup(failures.joined(separator: ","))
        return nil
    }
}

/// Warms Vision once in the background on a synthetic PNG rendered here in
/// code. It never reads the screen or clipboard and sends nothing over the
/// network. Does not fall back to GPU/CPU so callers learn whether the default
/// path succeeded. Returns 1 when the fixture produced non-empty text, or 0
/// with an owned `strdup` reason in `errorOut`.
@_cdecl("hex_vision_warm")
public func hexVisionWarm(
    _ errorOut: UnsafeMutablePointer<UnsafeMutablePointer<CChar>?>?
) -> Int32 {
    autoreleasepool {
        errorOut?.pointee = nil
        guard let png = syntheticFixture() else {
            errorOut?.pointee = strdup("fixture-failed")
            return 0
        }
        do {
            let text = try performRecognition(png, request: makeRequest())
            guard !text.isEmpty else {
                errorOut?.pointee = strdup("empty-result")
                return 0
            }
            return 1
        } catch {
            errorOut?.pointee = strdup("default=\(formatError(error))")
            return 0
        }
    }
}

/// Builds a fresh accurate text-recognition request shared by real screenshots
/// and prewarming.
private func makeRequest() -> VNRecognizeTextRequest {
    let request = VNRecognizeTextRequest()
    request.recognitionLevel = .accurate
    request.automaticallyDetectsLanguage = true
    // Preserve identifiers, URLs and code rather than spell-checking them.
    request.usesLanguageCorrection = false
    return request
}

/// Runs a single recognition attempt against a fresh image request handler.
private func performRecognition(_ png: Data, request: VNRecognizeTextRequest) throws -> String {
    let handler = VNImageRequestHandler(data: png, options: [:])
    try handler.perform([request])
    let lines = (request.results ?? []).compactMap { $0.topCandidates(1).first?.string }
    return lines.joined(separator: "\n")
}

/// Formats an error strictly as `domain:code`, following `NSUnderlyingErrorKey`
/// up to depth 2. Never includes `localizedDescription`, userInfo strings,
/// paths, or recognized text.
private func formatError(_ error: Error) -> String {
    var current: NSError? = error as NSError
    var parts: [String] = []
    var depth = 0
    while let err = current, depth <= 2 {
        parts.append("\(err.domain):\(err.code)")
        current = err.userInfo[NSUnderlyingErrorKey] as? NSError
        depth += 1
    }
    return parts.joined(separator: "->")
}

/// Renders a small black-on-white text image to PNG in memory. The text must
/// stay readable enough that Vision runs real recognition instead of treating
/// the image as blank.
private func syntheticFixture() -> Data? {
    let width = 520
    let height = 96
    let colorSpace = CGColorSpaceCreateDeviceRGB()
    guard let context = CGContext(
        data: nil,
        width: width,
        height: height,
        bitsPerComponent: 8,
        bytesPerRow: width * 4,
        space: colorSpace,
        bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue
    ) else {
        return nil
    }

    context.setFillColor(CGColor(red: 1, green: 1, blue: 1, alpha: 1))
    context.fill(CGRect(x: 0, y: 0, width: width, height: height))
    let font = CTFontCreateWithName("Helvetica" as CFString, 30, nil)
    let attributes: [NSAttributedString.Key: Any] = [
        NSAttributedString.Key(kCTFontAttributeName as String): font,
        NSAttributedString.Key(kCTForegroundColorAttributeName as String):
            CGColor(red: 0, green: 0, blue: 0, alpha: 1),
    ]
    let line = CTLineCreateWithAttributedString(
        NSAttributedString(string: "Screenshot text recognition 123", attributes: attributes)
    )
    context.textPosition = CGPoint(x: 16, y: 34)
    CTLineDraw(line, context)

    guard let image = context.makeImage() else { return nil }
    let data = NSMutableData()
    guard let destination = CGImageDestinationCreateWithData(
        data,
        "public.png" as CFString,
        1,
        nil
    ) else {
        return nil
    }
    CGImageDestinationAddImage(destination, image, nil)
    guard CGImageDestinationFinalize(destination) else { return nil }
    return data as Data
}
