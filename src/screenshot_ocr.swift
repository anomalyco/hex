import Foundation
import Vision
import CoreGraphics
import CoreText
import ImageIO

/// Called synchronously on the screenshot worker. An empty string means a
/// valid selection without text; nil means Vision could not process it.
@_cdecl("hex_vision_text")
public func hexVisionText(_ bytes: UnsafePointer<UInt8>, _ count: Int) -> UnsafeMutablePointer<CChar>? {
    autoreleasepool {
        let data = Data(bytes: bytes, count: count)
        guard let text = recognizeText(data) else { return nil }
        return strdup(text)
    }
}

/// Warms Vision once in the background on a synthetic PNG rendered here in
/// code. It never reads the screen or clipboard and sends nothing over the
/// network. Returns nonzero when the fixture produced text.
@_cdecl("hex_vision_warm")
public func hexVisionWarm() -> Int32 {
    autoreleasepool {
        guard let png = syntheticFixture(),
              let text = recognizeText(png),
              !text.isEmpty
        else {
            return 0
        }
        return 1
    }
}

/// The single recognition path used by both real screenshots and prewarming.
private func recognizeText(_ png: Data) -> String? {
    let request = VNRecognizeTextRequest()
    request.recognitionLevel = .accurate
    request.automaticallyDetectsLanguage = true
    // Preserve identifiers, URLs and code rather than spell-checking them.
    request.usesLanguageCorrection = false
    let handler = VNImageRequestHandler(data: png, options: [:])
    do {
        try handler.perform([request])
        let lines = (request.results ?? []).compactMap { $0.topCandidates(1).first?.string }
        return lines.joined(separator: "\n")
    } catch {
        return nil
    }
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
