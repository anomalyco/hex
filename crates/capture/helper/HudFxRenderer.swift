import AVFoundation
import CoreImage
import CoreGraphics
import CoreText
import CoreVideo
import Foundation

struct HudFxCameraRect {
    let rectPx: CGRect
    let nPx: CGFloat
}

func hudFxCreatePixelBuffer(width: Int, height: Int, pool: CVPixelBufferPool? = nil) throws -> CVPixelBuffer {
    if let pool {
        var pooled: CVPixelBuffer?
        if CVPixelBufferPoolCreatePixelBuffer(kCFAllocatorDefault, pool, &pooled) == kCVReturnSuccess,
           let pooled {
            return pooled
        }
    }
    var created: CVPixelBuffer?
    let attributes: [String: Any] = [
        kCVPixelBufferPixelFormatTypeKey as String: Int(kCVPixelFormatType_32BGRA),
        kCVPixelBufferWidthKey as String: width,
        kCVPixelBufferHeightKey as String: height,
        kCVPixelBufferCGImageCompatibilityKey as String: true,
        kCVPixelBufferCGBitmapContextCompatibilityKey as String: true,
        kCVPixelBufferIOSurfacePropertiesKey as String: [:] as [String: Any],
    ]
    let status = CVPixelBufferCreate(
        kCFAllocatorDefault,
        width,
        height,
        kCVPixelFormatType_32BGRA,
        attributes as CFDictionary,
        &created
    )
    guard status == kCVReturnSuccess, let created else {
        throw HudFxError.processingFailed
    }
    return created
}

func hudFxCopyPixels(from source: CVPixelBuffer, to destination: CVPixelBuffer) throws {
    guard CVPixelBufferGetPixelFormatType(source) == kCVPixelFormatType_32BGRA,
          CVPixelBufferGetPixelFormatType(destination) == kCVPixelFormatType_32BGRA else {
        throw HudFxError.processingFailed
    }
    let width = CVPixelBufferGetWidth(source)
    let height = CVPixelBufferGetHeight(source)
    guard width == CVPixelBufferGetWidth(destination),
          height == CVPixelBufferGetHeight(destination) else {
        throw HudFxError.processingFailed
    }
    CVPixelBufferLockBaseAddress(source, .readOnly)
    CVPixelBufferLockBaseAddress(destination, [])
    defer {
        CVPixelBufferUnlockBaseAddress(destination, [])
        CVPixelBufferUnlockBaseAddress(source, .readOnly)
    }
    guard let sourceBase = CVPixelBufferGetBaseAddress(source)?.assumingMemoryBound(to: UInt8.self),
          let destinationBase = CVPixelBufferGetBaseAddress(destination)?.assumingMemoryBound(to: UInt8.self) else {
        throw HudFxError.processingFailed
    }
    let sourceStride = CVPixelBufferGetBytesPerRow(source)
    let destinationStride = CVPixelBufferGetBytesPerRow(destination)
    for y in 0..<height {
        memcpy(destinationBase + y * destinationStride, sourceBase + y * sourceStride, width * 4)
    }
}

/// Renders the versioned timeline layers over decoded clean BGRA frames. Disabled layers are
/// bypassed completely; the clean mask returns an exact byte copy of the clean frame.
final class HudFxRenderer {
    let timeline: HudFxTimeline
    let width: Int
    let height: Int
    let scale: CGFloat
    let srgb: CGColorSpace
    let ciContext: CIContext

    init(timeline: HudFxTimeline) {
        let space = CGColorSpace(name: CGColorSpace.sRGB)!
        self.timeline = timeline
        self.width = Int(timeline.spec.width)
        self.height = Int(timeline.spec.height)
        self.scale = CGFloat(timeline.spec.scale)
        self.srgb = space
        self.ciContext = CIContext(options: [
            CIContextOption.workingColorSpace: space,
            CIContextOption.outputColorSpace: space,
        ])
    }

    func cgImage(from buffer: CVPixelBuffer) throws -> CGImage {
        let image = CIImage(cvPixelBuffer: buffer)
        let rect = CGRect(
            x: 0,
            y: 0,
            width: CVPixelBufferGetWidth(buffer),
            height: CVPixelBufferGetHeight(buffer)
        )
        guard let cgImage = ciContext.createCGImage(image, from: rect) else {
            throw HudFxError.processingFailed
        }
        return cgImage
    }

    static func cameraGeometry(
        width: Int,
        height: Int,
        scale: CGFloat,
        frame: HudFxCameraFrame,
        topPt: CGFloat
    ) -> HudFxCameraRect? {
        guard width > 0, height > 0, scale > 0 else { return nil }
        let widthPt = CGFloat(width) / scale
        let heightPt = CGFloat(height) / scale
        let n = floor(min(84.0, 0.18 * widthPt, 0.22 * heightPt, heightPt - topPt - 12.0))
        guard n.isFinite, n >= 24.0 else { return nil }
        let frameWidthPt: CGFloat = frame == .portrait ? (0.72 * n).rounded() : n
        let rectPt = CGRect(x: 12.0, y: heightPt - 12.0 - n, width: frameWidthPt, height: n)
        let rectPx = CGRect(
            x: rectPt.minX * scale,
            y: rectPt.minY * scale,
            width: rectPt.width * scale,
            height: rectPt.height * scale
        )
        guard rectPx.width > 0, rectPx.height > 0 else { return nil }
        return HudFxCameraRect(rectPx: rectPx, nPx: n * scale)
    }

    func cameraGeometry() -> HudFxCameraRect? {
        Self.cameraGeometry(
            width: width,
            height: height,
            scale: scale,
            frame: timeline.spec.cameraFrame,
            topPt: CGFloat(timeline.spec.cameraTopPt)
        )
    }

    private func cgColor(_ color: HudFxRgb, alpha: CGFloat = 1.0) -> CGColor {
        CGColor(
            colorSpace: srgb,
            components: [
                CGFloat(color.r) / 255.0,
                CGFloat(color.g) / 255.0,
                CGFloat(color.b) / 255.0,
                alpha,
            ]
        )!
    }

    func render(
        clean: CVPixelBuffer,
        camera: CGImage?,
        at seconds: Double,
        visibility: HudFxVisibility,
        output: CVPixelBuffer
    ) throws {
        guard CVPixelBufferGetWidth(clean) == width,
              CVPixelBufferGetHeight(clean) == height,
              CVPixelBufferGetWidth(output) == width,
              CVPixelBufferGetHeight(output) == height else {
            throw HudFxError.processingFailed
        }
        try hudFxCopyPixels(from: clean, to: output)
        guard !visibility.isEmpty else { return }

        let viewHeight = CGFloat(height)
        let startNs = timeline.cleanStartNs
        let theme = timeline.theme

        func topRect(_ x: CGFloat, _ y: CGFloat, _ width: CGFloat, _ height: CGFloat) -> CGRect {
            CGRect(x: x, y: viewHeight - y - height, width: width, height: height)
        }

        CVPixelBufferLockBaseAddress(output, [])
        defer { CVPixelBufferUnlockBaseAddress(output, []) }
        guard let base = CVPixelBufferGetBaseAddress(output)?.assumingMemoryBound(to: UInt8.self) else {
            throw HudFxError.processingFailed
        }
        let stride = CVPixelBufferGetBytesPerRow(output)
        let bitmapInfo = CGBitmapInfo.byteOrder32Little.rawValue
            | CGImageAlphaInfo.premultipliedFirst.rawValue
        guard let context = CGContext(
            data: base,
            width: width,
            height: height,
            bitsPerComponent: 8,
            bytesPerRow: stride,
            space: srgb,
            bitmapInfo: bitmapInfo
        ) else {
            throw HudFxError.processingFailed
        }
        context.interpolationQuality = .high
        context.setAllowsAntialiasing(true)
        context.setShouldAntialias(true)
        context.setLineCap(.round)
        context.setLineJoin(.round)

        if visibility.contains(.clicks) {
            for click in timeline.effects.clicks {
                let start = hudFxHostDeltaSeconds(hostNs: click.hostNs, cleanStartNs: startNs)
                let age = seconds - start
                guard age >= 0.0, age < 0.52 else { continue }
                let progress = age / 0.52
                let centerX = CGFloat(click.x) * scale
                let centerY = CGFloat(click.y) * scale
                let ringRadius = (8.0 + 14.0 * progress) * scale
                context.setStrokeColor(cgColor(theme.danger, alpha: CGFloat(1.0 - progress)))
                context.setLineWidth(3.0 * scale)
                context.strokeEllipse(
                    in: topRect(
                        centerX - ringRadius,
                        centerY - ringRadius,
                        ringRadius * 2.0,
                        ringRadius * 2.0
                    )
                )
                let dotRadius = 5.0 * scale
                context.setFillColor(cgColor(theme.danger))
                context.fillEllipse(
                    in: topRect(
                        centerX - dotRadius,
                        centerY - dotRadius,
                        dotRadius * 2.0,
                        dotRadius * 2.0
                    )
                )
            }
        }

        if visibility.contains(.shortcuts) {
            for key in timeline.effects.keys {
                let start = hudFxHostDeltaSeconds(hostNs: key.hostNs, cleanStartNs: startNs)
                let age = seconds - start
                guard age >= 0.0, age < 0.90 else { continue }
                let font = CTFontCreateWithName("HelveticaNeue-Bold" as CFString, 15.0 * scale, nil)
                let attributes: [NSAttributedString.Key: Any] = [
                    NSAttributedString.Key(kCTFontAttributeName as String): font,
                    NSAttributedString.Key(kCTForegroundColorAttributeName as String): cgColor(theme.base),
                ]
                let line = CTLineCreateWithAttributedString(
                    NSAttributedString(string: key.shortcut.label, attributes: attributes)
                )
                var ascent: CGFloat = 0
                var descent: CGFloat = 0
                let textWidth = CGFloat(CTLineGetTypographicBounds(line, &ascent, &descent, nil))
                let pillWidth = max(ceil(textWidth) + 16.0 * scale, 34.0 * scale)
                let pillHeight = 26.0 * scale
                let pillCG = topRect(8.0 * scale, 12.0 * scale, pillWidth, pillHeight)
                let corner = 7.0 * scale
                let path = CGPath(
                    roundedRect: pillCG,
                    cornerWidth: corner,
                    cornerHeight: corner,
                    transform: nil
                )
                context.addPath(path)
                context.setFillColor(cgColor(theme.ink, alpha: 0.94))
                context.fillPath()
                let textX = pillCG.minX + (pillCG.width - textWidth) / 2.0
                let baseline = pillCG.midY - (ascent - descent) / 2.0
                context.textMatrix = .identity
                context.textPosition = CGPoint(x: textX, y: baseline)
                CTLineDraw(line, context)
            }
        }

        if visibility.contains(.drawing) {
            for stroke in timeline.effects.strokes {
                let start = hudFxHostDeltaSeconds(hostNs: stroke.hostNs, cleanStartNs: startNs)
                if seconds < start { continue }
                if stroke.ttlMs > 0 {
                    let ttl = Double(stroke.ttlMs) / 1000.0
                    if seconds >= start + ttl { continue }
                }
                guard !stroke.points.isEmpty else { continue }
                context.setStrokeColor(cgColor(theme.danger))
                context.setFillColor(cgColor(theme.danger))
                context.setLineWidth(3.0 * scale)
                if stroke.points.count == 1 {
                    let point = stroke.points[0]
                    let x = CGFloat(point[0]) * scale
                    let y = CGFloat(point[1]) * scale
                    let radius = 1.5 * scale
                    context.fillEllipse(in: topRect(x - radius, y - radius, radius * 2.0, radius * 2.0))
                    continue
                }
                context.beginPath()
                for (index, point) in stroke.points.enumerated() where point.count == 2 {
                    let location = CGPoint(
                        x: CGFloat(point[0]) * scale,
                        y: viewHeight - CGFloat(point[1]) * scale
                    )
                    if index == 0 {
                        context.move(to: location)
                    } else {
                        context.addLine(to: location)
                    }
                }
                context.strokePath()
            }
        }

        if visibility.contains(.camera),
           let camera,
           let geometry = cameraGeometry() {
            let rect = geometry.rectPx
            let rectCG = topRect(rect.minX, rect.minY, rect.width, rect.height)
            let radius = timeline.spec.cameraFrame == .circle
                ? 0.0
                : min(rect.width, rect.height) * 0.18
            let path: CGPath = timeline.spec.cameraFrame == .circle
                ? CGPath(ellipseIn: rectCG, transform: nil)
                : CGPath(
                    roundedRect: rectCG,
                    cornerWidth: radius,
                    cornerHeight: radius,
                    transform: nil
                )
            context.saveGState()
            context.setShadow(
                offset: CGSize(width: 0, height: -4.0 * scale),
                blur: 10.0 * scale,
                color: cgColor(HudFxRgb(r: 0, g: 0, b: 0), alpha: 0.35)
            )
            context.addPath(path)
            context.setFillColor(cgColor(theme.layer))
            context.fillPath()
            context.restoreGState()

            context.saveGState()
            context.addPath(path)
            context.clip()
            let cameraWidth = CGFloat(camera.width)
            let cameraHeight = CGFloat(camera.height)
            let fillScale = max(rect.width / cameraWidth, rect.height / cameraHeight)
            let drawWidth = cameraWidth * fillScale
            let drawHeight = cameraHeight * fillScale
            let drawX = rect.minX + (rect.width - drawWidth) / 2.0
            let drawY = rect.minY + (rect.height - drawHeight) / 2.0
            context.draw(
                camera,
                in: topRect(drawX, drawY, drawWidth, drawHeight)
            )
            context.restoreGState()

            context.addPath(path)
            context.setStrokeColor(cgColor(theme.base))
            context.setLineWidth(2.0 * scale)
            context.strokePath()
        }
    }
}
