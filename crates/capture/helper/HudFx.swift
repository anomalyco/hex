import AVFoundation
import CoreMedia
import CoreGraphics
import CoreVideo
import Foundation

/// Production `hud-fx` command: composites a clean recording with timeline layers into a
/// video-only MP4. Invoked from `main.swift` as:
///   case "hud-fx": runAsync { emit(try await HudFx.run(arguments: arguments)) }
enum HudFx {
    struct Options {
        let clean: URL
        let camera: URL?
        let timeline: URL
        let output: URL
        let visibility: HudFxVisibility
    }

    static func run(arguments: [String]) async throws -> [String: Any] {
        let options = try parse(arguments: arguments)
        let data: Data
        do {
            data = try Data(contentsOf: options.timeline)
        } catch {
            throw HudFxError.invalidInput
        }
        let timeline: HudFxTimeline
        do {
            timeline = try HudFxTimeline.decode(data: data)
        } catch let error as HudFxError {
            throw error
        } catch {
            throw HudFxError.invalidTimeline
        }
        let pipeline: HudFxPipeline
        do {
            pipeline = try HudFxPipeline(options: options, timeline: timeline)
        } catch let error as HudFxError {
            throw error
        } catch {
            throw HudFxError.invalidInput
        }
        do {
            return try await pipeline.run()
        } catch let error as HudFxError {
            throw error
        } catch {
            throw HudFxError.processingFailed
        }
    }

    private static func parse(arguments: [String]) throws -> Options {
        var index = arguments.first == "hud-fx" ? 1 : 0
        var clean: String?
        var camera: String?
        var timeline: String?
        var output: String?
        var visibility: String?
        while index < arguments.count {
            guard index + 1 < arguments.count else { throw HudFxError.invalidArguments }
            let flag = arguments[index]
            let value = arguments[index + 1]
            index += 2
            switch flag {
            case "--clean":
                guard clean == nil else { throw HudFxError.invalidArguments }
                clean = value
            case "--camera":
                guard camera == nil else { throw HudFxError.invalidArguments }
                camera = value
            case "--timeline":
                guard timeline == nil else { throw HudFxError.invalidArguments }
                timeline = value
            case "--visibility":
                guard visibility == nil else { throw HudFxError.invalidArguments }
                visibility = value
            case "--output":
                guard output == nil else { throw HudFxError.invalidArguments }
                output = value
            default:
                throw HudFxError.invalidArguments
            }
        }
        guard let clean, let timeline, let output, let visibility,
              let bits = Int(visibility), (0...15).contains(bits),
              !clean.isEmpty, !timeline.isEmpty, !output.isEmpty else {
            throw HudFxError.invalidArguments
        }
        if let camera, camera.isEmpty { throw HudFxError.invalidArguments }
        return Options(
            clean: URL(fileURLWithPath: clean),
            camera: camera.map { URL(fileURLWithPath: $0) },
            timeline: URL(fileURLWithPath: timeline),
            output: URL(fileURLWithPath: output),
            visibility: HudFxVisibility(rawValue: UInt8(bits))
        )
    }
}

func hudFxRegularFile(_ url: URL) -> Bool {
    var isDirectory: ObjCBool = false
    return FileManager.default.fileExists(atPath: url.path, isDirectory: &isDirectory)
        && !isDirectory.boolValue
}

func hudFxDestinationExists(_ url: URL) -> Bool {
    if FileManager.default.fileExists(atPath: url.path) { return true }
    return (try? FileManager.default.destinationOfSymbolicLink(atPath: url.path)) != nil
}

func hudFxSamePath(_ a: URL, _ b: URL) -> Bool {
    if a.standardizedFileURL.path == b.standardizedFileURL.path { return true }
    return a.resolvingSymlinksInPath().path == b.resolvingSymlinksInPath().path
}

func hudFxPeakBitRate(width: Int, height: Int, quality: Double) -> Int {
    let megapixels = Double(width) * Double(height) / 1_000_000.0
    let share = min(1.0, max(0.2, pow(quality / 0.7, 2.0)))
    let bits = 8_330_000.0 * sqrt(megapixels) * share
    return Int(min(40_000_000.0, max(1_500_000.0, bits)).rounded())
}

func hudFxWriterSettings(spec: HudFxSpec) -> [String: Any] {
    let codec: AVVideoCodecType = spec.codec == .hevc ? .hevc : .h264
    let profile: Any = spec.codec == .hevc ? "HEVC_Main_AutoLevel" : AVVideoProfileLevelH264HighAutoLevel
    let peak = hudFxPeakBitRate(width: Int(spec.width), height: Int(spec.height), quality: spec.quality)
    let compression: [String: Any] = [
        AVVideoQualityKey: spec.quality,
        AVVideoExpectedSourceFrameRateKey: Int(spec.fps),
        AVVideoMaxKeyFrameIntervalDurationKey: 2.0,
        AVVideoAllowFrameReorderingKey: false,
        AVVideoProfileLevelKey: profile,
        "RealTime": false,
        "DataRateLimits": [peak / 8, 1.0] as [Any],
    ]
    let color: [String: Any] = [
        AVVideoColorPrimariesKey: AVVideoColorPrimaries_ITU_R_709_2,
        AVVideoTransferFunctionKey: AVVideoTransferFunction_ITU_R_709_2,
        AVVideoYCbCrMatrixKey: AVVideoYCbCrMatrix_ITU_R_709_2,
    ]
    let encoder: [String: Any] = ["EnableHardwareAcceleratedVideoEncoder": true]
    return [
        AVVideoCodecKey: codec,
        AVVideoWidthKey: Int(spec.width),
        AVVideoHeightKey: Int(spec.height),
        AVVideoColorPropertiesKey: color,
        AVVideoCompressionPropertiesKey: compression,
        AVVideoEncoderSpecificationKey: encoder,
    ]
}

func hudFxHostNs(cleanStartNs: UInt64, pts: CMTime) -> UInt64 {
    let ns = CMTimeConvertScale(pts, timescale: 1_000_000_000, method: .roundHalfAwayFromZero)
    guard ns.isValid, ns.value > 0 else { return cleanStartNs }
    let (sum, overflow) = cleanStartNs.addingReportingOverflow(UInt64(ns.value))
    return overflow ? UInt64.max : sum
}

func hudFxAppendFrame(
    adaptor: AVAssetWriterInputPixelBufferAdaptor,
    input: AVAssetWriterInput,
    buffer: CVPixelBuffer,
    at pts: CMTime
) throws {
    let deadline = Date().addingTimeInterval(30)
    while !input.isReadyForMoreMediaData {
        if Date() > deadline { throw HudFxError.encodeFailed }
        Thread.sleep(forTimeInterval: 0.002)
    }
    guard adaptor.append(buffer, withPresentationTime: pts) else {
        throw HudFxError.encodeFailed
    }
}

final class HudFxCameraStream {
    private let reader: AVAssetReader
    private let output: AVAssetReaderTrackOutput
    private let renderer: HudFxRenderer
    private let track: HudFxCameraTrack
    private var lookahead: (pts: CMTime, sample: CMSampleBuffer)?
    private var currentImage: CGImage?
    private var activeSpan: HudFxCameraSpan?
    private var finished = false

    init(url: URL, track: HudFxCameraTrack, renderer: HudFxRenderer) async throws {
        let asset = AVURLAsset(url: url)
        let tracks: [AVAssetTrack]
        do {
            tracks = try await asset.loadTracks(withMediaType: .video)
        } catch {
            throw HudFxError.unreadableMedia
        }
        guard let videoTrack = tracks.first else { throw HudFxError.unreadableMedia }
        let reader: AVAssetReader
        do {
            reader = try AVAssetReader(asset: asset)
        } catch {
            throw HudFxError.unreadableMedia
        }
        let output = AVAssetReaderTrackOutput(
            track: videoTrack,
            outputSettings: [kCVPixelBufferPixelFormatTypeKey as String: Int(kCVPixelFormatType_32BGRA)]
        )
        output.alwaysCopiesSampleData = false
        guard reader.canAdd(output) else { throw HudFxError.unreadableMedia }
        reader.add(output)
        guard reader.startReading() else { throw HudFxError.unreadableMedia }
        self.reader = reader
        self.output = output
        self.renderer = renderer
        self.track = track
    }

    func cancel() {
        if !finished {
            finished = true
            reader.cancelReading()
        }
    }

    private func readNext() throws -> (pts: CMTime, sample: CMSampleBuffer)? {
        if finished { return nil }
        while let sample = output.copyNextSampleBuffer() {
            guard CMSampleBufferGetImageBuffer(sample) != nil else { continue }
            return (CMSampleBufferGetPresentationTimeStamp(sample), sample)
        }
        finished = true
        if reader.status == .failed { throw HudFxError.unreadableMedia }
        return nil
    }

    /// Returns the camera frame visible at `hostNs`, or nil outside active spans and before the
    /// first sample of an active span. Spans are half-open `[start_ns, end_ns)`; a later span
    /// discards lookahead samples before its start so no frame is stale across a gap.
    func image(atHostNs hostNs: UInt64) throws -> CGImage? {
        guard let span = track.spans.first(where: { hostNs >= $0.startNs && hostNs < $0.endNs }) else {
            activeSpan = nil
            currentImage = nil
            return nil
        }
        if activeSpan?.startNs != span.startNs || activeSpan?.endNs != span.endNs {
            activeSpan = span
            currentImage = nil
            guard span.startNs >= track.startNs else { return nil }
            let localStartNs = span.startNs - track.startNs
            let localStart = CMTime(
                value: Int64(min(localStartNs, UInt64(Int64.max))),
                timescale: 1_000_000_000
            )
            if lookahead == nil { lookahead = try readNext() }
            while let next = lookahead, CMTimeCompare(next.pts, localStart) < 0 {
                lookahead = try readNext()
            }
        }
        guard hostNs >= track.startNs else { return nil }
        let localNs = hostNs - track.startNs
        let target = CMTime(
            value: Int64(min(localNs, UInt64(Int64.max))),
            timescale: 1_000_000_000
        )
        var latest: CMSampleBuffer?
        while true {
            if lookahead == nil { lookahead = try readNext() }
            guard let next = lookahead else { break }
            if CMTimeCompare(next.pts, target) <= 0 {
                latest = next.sample
                lookahead = try readNext()
            } else {
                break
            }
        }
        if let latest, let buffer = CMSampleBufferGetImageBuffer(latest) {
            currentImage = try renderer.cgImage(from: buffer)
        }
        return currentImage
    }
}

final class HudFxPipeline {
    let options: HudFx.Options
    let timeline: HudFxTimeline
    let renderer: HudFxRenderer

    init(options: HudFx.Options, timeline: HudFxTimeline) throws {
        try Self.validate(options: options, timeline: timeline)
        self.options = options
        self.timeline = timeline
        self.renderer = HudFxRenderer(timeline: timeline)
    }

    /// Creates an owner-only per-job scratch directory beside the output so
    /// AVAssetWriter's temporary files never land next to the delivered movie.
    /// Only this exact UUID directory is ever removed (never a glob).
    private static func makeScratchDirectory(beside output: URL) throws -> URL {
        let parent = output.deletingLastPathComponent()
        for _ in 0..<64 {
            let candidate = parent.appendingPathComponent(
                ".hud-fx-tmp-\(UUID().uuidString)",
                isDirectory: true
            )
            do {
                try FileManager.default.createDirectory(
                    at: candidate,
                    withIntermediateDirectories: false,
                    attributes: [.posixPermissions: 0o700]
                )
            } catch {
                if FileManager.default.fileExists(atPath: candidate.path) { continue }
                throw HudFxError.writeFailed
            }
            do {
                try FileManager.default.setAttributes(
                    [.posixPermissions: 0o700],
                    ofItemAtPath: candidate.path
                )
            } catch {
                try? FileManager.default.removeItem(at: candidate)
                throw HudFxError.writeFailed
            }
            return candidate
        }
        throw HudFxError.writeFailed
    }

    private static func validate(options: HudFx.Options, timeline: HudFxTimeline) throws {
        guard hudFxRegularFile(options.clean),
              hudFxRegularFile(options.timeline),
              !hudFxDestinationExists(options.output) else {
            throw HudFxError.invalidInput
        }
        if let camera = options.camera {
            guard hudFxRegularFile(camera) else { throw HudFxError.invalidInput }
        }
        guard (options.camera != nil) == (timeline.camera != nil) else {
            throw HudFxError.invalidInput
        }
        guard !hudFxSamePath(options.output, options.clean),
              !hudFxSamePath(options.output, options.timeline) else {
            throw HudFxError.invalidInput
        }
        if let camera = options.camera {
            guard !hudFxSamePath(options.output, camera) else { throw HudFxError.invalidInput }
        }
        let parent = options.output.deletingLastPathComponent()
        var isDirectory: ObjCBool = false
        guard FileManager.default.fileExists(atPath: parent.path, isDirectory: &isDirectory),
              isDirectory.boolValue else {
            throw HudFxError.invalidInput
        }
    }

    func run() async throws -> [String: Any] {
        let cleanAsset = AVURLAsset(url: options.clean)
        let videoTracks: [AVAssetTrack]
        let naturalSize: CGSize
        let trackRange: CMTimeRange
        do {
            videoTracks = try await cleanAsset.loadTracks(withMediaType: .video)
            guard let first = videoTracks.first else { throw HudFxError.unreadableMedia }
            naturalSize = try await first.load(.naturalSize)
            trackRange = try await first.load(.timeRange)
        } catch let error as HudFxError {
            throw error
        } catch {
            throw HudFxError.unreadableMedia
        }
        guard let cleanTrack = videoTracks.first else { throw HudFxError.unreadableMedia }
        guard Int(naturalSize.width.rounded()) == Int(timeline.spec.width),
              Int(naturalSize.height.rounded()) == Int(timeline.spec.height) else {
            throw HudFxError.invalidInput
        }
        guard trackRange.duration.isValid,
              trackRange.duration.seconds.isFinite,
              trackRange.duration.seconds > 0 else {
            throw HudFxError.unreadableMedia
        }

        let reader: AVAssetReader
        do {
            reader = try AVAssetReader(asset: cleanAsset)
        } catch {
            throw HudFxError.unreadableMedia
        }
        let cleanOutput = AVAssetReaderTrackOutput(
            track: cleanTrack,
            outputSettings: [kCVPixelBufferPixelFormatTypeKey as String: Int(kCVPixelFormatType_32BGRA)]
        )
        cleanOutput.alwaysCopiesSampleData = false
        guard reader.canAdd(cleanOutput) else { throw HudFxError.unreadableMedia }
        reader.add(cleanOutput)
        guard reader.startReading() else { throw HudFxError.unreadableMedia }

        var writer: AVAssetWriter?
        var cameraStream: HudFxCameraStream?
        var scratchDirectory: URL?
        var ownsOutput = false
        var completed = false
        defer {
            reader.cancelReading()
            cameraStream?.cancel()
            if ownsOutput && !completed {
                writer?.cancelWriting()
                try? FileManager.default.removeItem(at: options.output)
            }
            writer = nil
            if let scratchDirectory {
                try? FileManager.default.removeItem(at: scratchDirectory)
            }
        }

        guard let firstSample = cleanOutput.copyNextSampleBuffer(),
              let firstPTS = Optional(CMSampleBufferGetPresentationTimeStamp(firstSample)),
              firstPTS.isValid,
              firstPTS.seconds.isFinite else {
            throw HudFxError.unreadableMedia
        }
        try Task.checkCancellation()

        let settings = hudFxWriterSettings(spec: timeline.spec)
        let scratch = try Self.makeScratchDirectory(beside: options.output)
        scratchDirectory = scratch
        var frameCount = 0
        do {
            let writerInstance: AVAssetWriter
            do {
                writerInstance = try AVAssetWriter(outputURL: options.output, fileType: .mp4)
            } catch {
                throw HudFxError.writeFailed
            }
            writer = writerInstance
            ownsOutput = true
            writerInstance.movieTimeScale = 48000
            writerInstance.shouldOptimizeForNetworkUse = true
            writerInstance.directoryForTemporaryFiles = scratch

            let input = AVAssetWriterInput(mediaType: .video, outputSettings: settings)
            input.expectsMediaDataInRealTime = false
            input.mediaTimeScale = 60000
            let adaptorAttributes: [String: Any] = [
                kCVPixelBufferPixelFormatTypeKey as String: Int(kCVPixelFormatType_32BGRA),
                kCVPixelBufferWidthKey as String: renderer.width,
                kCVPixelBufferHeightKey as String: renderer.height,
            ]
            let adaptor = AVAssetWriterInputPixelBufferAdaptor(
                assetWriterInput: input,
                sourcePixelBufferAttributes: adaptorAttributes
            )
            guard writerInstance.canApply(outputSettings: settings, forMediaType: .video),
                  writerInstance.canAdd(input) else {
                throw HudFxError.writerUnavailable
            }
            writerInstance.add(input)
            guard writerInstance.startWriting() else { throw HudFxError.writeFailed }
            writerInstance.startSession(atSourceTime: firstPTS)
            let endTime = CMTimeAdd(firstPTS, trackRange.duration)

            if options.visibility.contains(.camera),
               let cameraURL = options.camera,
               let cameraTrack = timeline.camera,
               !cameraTrack.spans.isEmpty {
                cameraStream = try await HudFxCameraStream(
                    url: cameraURL,
                    track: cameraTrack,
                    renderer: renderer
                )
            }

            var currentSample: CMSampleBuffer? = firstSample
            while let sampleBuffer = currentSample {
                try Task.checkCancellation()
                try autoreleasepool {
                    let pts = CMSampleBufferGetPresentationTimeStamp(sampleBuffer)
                    guard let cleanBuffer = CMSampleBufferGetImageBuffer(sampleBuffer) else {
                        throw HudFxError.unreadableMedia
                    }
                    let hostNs = hudFxHostNs(cleanStartNs: timeline.cleanStartNs, pts: pts)
                    let cameraImage = try cameraStream?.image(atHostNs: hostNs)
                    let outputBuffer = try hudFxCreatePixelBuffer(
                        width: renderer.width,
                        height: renderer.height,
                        pool: adaptor.pixelBufferPool
                    )
                    try renderer.render(
                        clean: cleanBuffer,
                        camera: cameraImage,
                        at: pts.seconds,
                        visibility: options.visibility,
                        output: outputBuffer
                    )
                    try hudFxAppendFrame(
                        adaptor: adaptor,
                        input: input,
                        buffer: outputBuffer,
                        at: pts
                    )
                    frameCount += 1
                }
                currentSample = cleanOutput.copyNextSampleBuffer()
            }
            try Task.checkCancellation()
            guard reader.status == .completed else { throw HudFxError.unreadableMedia }
            writerInstance.endSession(atSourceTime: endTime)
            await writerInstance.finishWriting()
            guard writerInstance.status == .completed else { throw HudFxError.writeFailed }
        }

        // Release the writer, then remove our exact per-job scratch directory
        // before publishing success. Any temp files AVAssetWriter created belong
        // only inside `scratch`; failures throw into defer for full cleanup.
        writer = nil
        do {
            try FileManager.default.removeItem(at: scratch)
        } catch {
            throw HudFxError.writeFailed
        }
        guard !FileManager.default.fileExists(atPath: scratch.path) else {
            throw HudFxError.writeFailed
        }
        scratchDirectory = nil
        completed = true
        let durationMs = Int((trackRange.duration.seconds * 1000.0).rounded())
        return [
            "frames": frameCount,
            "durationMs": durationMs,
            "width": Int(timeline.spec.width),
            "height": Int(timeline.spec.height),
        ]
    }
}
