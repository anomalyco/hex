@preconcurrency import AVFoundation
import CoreFoundation
import CoreImage
import CoreMedia
import Darwin
import Dispatch
import Foundation
import ImageIO

final class CameraWorker: NSObject {
  private struct ActiveCapture {
    let deviceId: String
    let deviceName: String
    let capture: CameraCapture
    let spanStartNs: UInt64
    let generation: UInt64
  }

  private struct PendingEnable {
    let cmdId: UInt64
    let device: String
    let token: UInt64
  }

  private let queue: DispatchQueue
  private let previewQueue = DispatchQueue(label: "anomaly.hex.camera.preview")
  private let output: CameraOutput
  private let backend: CameraBackend
  private let terminate: () -> Void
  private lazy var previewContext = CIContext()
  private let fileManager = FileManager.default

  private var active: ActiveCapture?
  private var pendingAuth: PendingEnable?
  private var authToken: UInt64 = 0
  private var captureGeneration: UInt64 = 0
  private var spans = CameraSpanLog()
  private var signals: [DispatchSourceSignal] = []

  private var outputURL: URL?
  private var recordingBegan: Bool
  private var stopping = false
  private var exited = false

  private var writer: AVAssetWriter?
  private var writerInput: AVAssetWriterInput?
  private var firstHostNs: UInt64?
  private var lastWrittenRelativeNs: UInt64?
  private var writerWidth: UInt32?
  private var writerHeight: UInt32?
  private var frameCount: UInt64 = 0
  private var droppedFrames: UInt64 = 0
  private var writerError: CameraErrorCode?
  private var outputFileCreated = false

  private var previewInFlight = false
  private var lastPreviewHostNs: UInt64?

  init(
    outputURL: URL?,
    backend: CameraBackend = CameraAVBackend(),
    output: CameraOutput = CameraOutput(),
    queue: DispatchQueue = DispatchQueue(label: "anomaly.hex.camera.worker"),
    terminate: @escaping () -> Void = { exit(0) }
  ) {
    self.outputURL = outputURL
    self.recordingBegan = outputURL != nil
    self.backend = backend
    self.output = output
    self.queue = queue
    self.terminate = terminate
    super.init()
  }

  func start() {
    Darwin.signal(SIGTERM, SIG_IGN)
    Darwin.signal(SIGINT, SIG_IGN)
    for sig in [SIGTERM, SIGINT] {
      let source = DispatchSource.makeSignalSource(signal: sig, queue: queue)
      source.setEventHandler { [weak self] in self?.shutdownForced() }
      source.resume()
      signals.append(source)
    }
    let thread = Thread { [weak self] in
      while let line = readLine(strippingNewline: true) {
        guard let self else { return }
        if line.utf8.count > 65_536 {
          self.queue.async { self.output.write(CameraWireFields.uncorrelatedError(code: .invalidCommand)) }
          continue
        }
        self.queue.async { self.handle(line: line) }
      }
      self?.queue.async { self?.shutdownSilently() }
    }
    thread.name = "hex-camera-stdin"
    thread.start()
  }

  /// Production JSON-lines command dispatch. Tests drive this same entry point
  /// with synthetic wire commands and a fake camera backend.
  func handle(line: String) {
    switch CameraWireParser.parseCommand(line) {
    case .command(let command):
      handle(command)
    case .invalid(let cmdId, let code):
      if let cmdId {
        output.write(CameraWireFields.error(cmdId: cmdId, code: code))
      } else {
        output.write(CameraWireFields.uncorrelatedError(code: code))
      }
    }
  }

  private func handle(_ command: CameraCommand) {
    guard !exited else { return }
    if stopping {
      // A cancel while stop is finalizing forces cleanup of a hung writer.
      if case .cancel = command.kind {
        handleCancel(cmdId: command.cmdId)
      } else {
        output.write(CameraWireFields.error(cmdId: command.cmdId, code: .stopped))
      }
      return
    }
    switch command.kind {
    case .begin(let out):
      handleBegin(cmdId: command.cmdId, out: out)
    case .enable(let device):
      handleEnable(cmdId: command.cmdId, device: device)
    case .disable:
      handleDisable(cmdId: command.cmdId)
    case .stop:
      handleStop(cmdId: command.cmdId)
    case .cancel:
      handleCancel(cmdId: command.cmdId)
    }
  }

  private func handleBegin(cmdId: UInt64, out: String) {
    if let existing = outputURL {
      if existing.path == out {
        output.write(CameraWireFields.ack(cmdId: cmdId, ok: true, ["state": "recording_ready"]))
      } else {
        output.write(CameraWireFields.error(cmdId: cmdId, code: .invalidState))
      }
      return
    }
    let url = URL(fileURLWithPath: out)
    var isDirectory: ObjCBool = false
    let exists = fileManager.fileExists(atPath: url.path, isDirectory: &isDirectory)
    if out.isEmpty || isDirectory.boolValue {
      output.write(CameraWireFields.error(cmdId: cmdId, code: .invalidOutput))
      return
    }
    if exists {
      output.write(CameraWireFields.error(cmdId: cmdId, code: .outputExists))
      return
    }
    let parent = url.deletingLastPathComponent()
    var parentIsDirectory: ObjCBool = false
    guard fileManager.fileExists(atPath: parent.path, isDirectory: &parentIsDirectory), parentIsDirectory.boolValue else {
      output.write(CameraWireFields.error(cmdId: cmdId, code: .invalidOutput))
      return
    }
    outputURL = url
    recordingBegan = true
    output.write(CameraWireFields.ack(cmdId: cmdId, ok: true, ["state": "recording_ready"]))
  }

  private func handleEnable(cmdId: UInt64, device choice: String) {
    if let capture = active {
      let extra: [String: Any] = [
        "state": "on",
        "device_id": capture.deviceId,
        "device_name": capture.deviceName,
        "span_start_ns": NSNumber(value: capture.spanStartNs),
        "already_on": true,
      ]
      output.write(CameraWireFields.ack(cmdId: cmdId, ok: true, extra))
      return
    }
    if pendingAuth != nil {
      output.write(CameraWireFields.error(cmdId: cmdId, code: .busy))
      return
    }
    if let writerError {
      output.write(CameraWireFields.error(cmdId: cmdId, code: writerError))
      return
    }
    guard backend.hasUsageDescription() else {
      output.write(CameraWireFields.error(cmdId: cmdId, code: .permissionUnknown))
      return
    }
    switch backend.authorizationStatus() {
    case .authorized:
      startEnable(cmdId: cmdId, choice: choice)
    case .denied:
      output.write(CameraWireFields.error(cmdId: cmdId, code: .permissionDenied))
    case .restricted:
      output.write(CameraWireFields.error(cmdId: cmdId, code: .permissionRestricted))
    case .notDetermined:
      authToken &+= 1
      let token = authToken
      pendingAuth = PendingEnable(cmdId: cmdId, device: choice, token: token)
      backend.requestAccess { [weak self] granted in
        guard let self else { return }
        self.queue.async { self.completeAuthorization(granted: granted, token: token) }
      }
    case .unknown:
      output.write(CameraWireFields.error(cmdId: cmdId, code: .permissionUnknown))
    }
  }

  private func completeAuthorization(granted: Bool, token: UInt64) {
    guard let pending = pendingAuth, pending.token == token else { return }
    pendingAuth = nil
    // A late Allow after stop/cancel/disable/EOF must never start a hidden
    // capture; those paths clear pendingAuth and set stopping/exited.
    guard !stopping, !exited else { return }
    guard granted else {
      output.write(CameraWireFields.error(cmdId: pending.cmdId, code: .permissionDenied))
      return
    }
    startEnable(cmdId: pending.cmdId, choice: pending.device)
  }

  private func startEnable(cmdId: UInt64, choice: String) {
    guard !stopping, !exited else { return }
    guard backend.hasUsageDescription() else {
      output.write(CameraWireFields.error(cmdId: cmdId, code: .permissionUnknown))
      return
    }
    guard backend.authorizationStatus() == .authorized else {
      output.write(CameraWireFields.error(cmdId: cmdId, code: .notAuthorized))
      return
    }
    captureGeneration &+= 1
    let generation = captureGeneration
    let started = backend.startCapture(
      choice: choice,
      queue: queue,
      onSample: { [weak self] sampleBuffer, hostNs in
        self?.handleSample(sampleBuffer, hostNs: hostNs, generation: generation)
      },
      onDisconnect: { [weak self] descriptor in
        self?.queue.async {
          self?.handleDisconnect(deviceId: descriptor.id, generation: generation)
        }
      }
    )
    let descriptor: CameraDeviceDescriptor
    let capture: CameraCapture
    let spanStartNs: UInt64
    switch started {
    case .success(let value):
      descriptor = value.descriptor
      capture = value.capture
      spanStartNs = value.spanStartNs
    case .failure(let code):
      output.write(CameraWireFields.error(cmdId: cmdId, code: code))
      return
    }
    active = ActiveCapture(
      deviceId: descriptor.id,
      deviceName: descriptor.name,
      capture: capture,
      spanStartNs: spanStartNs,
      generation: generation
    )
    _ = spans.begin(at: spanStartNs)
    previewInFlight = false
    lastPreviewHostNs = nil
    _ = output.activatePreview()
    let extra: [String: Any] = [
      "state": "on",
      "device_id": descriptor.id,
      "device_name": descriptor.name,
      "span_start_ns": NSNumber(value: spanStartNs),
      "already_on": false,
    ]
    output.write(CameraWireFields.ack(cmdId: cmdId, ok: true, extra))
  }

  private func handleDisable(cmdId: UInt64) {
    cancelPendingAuth(emitAck: true)
    if active != nil {
      let endNs = stopActive() ?? backend.nowNs()
      let extra: [String: Any] = [
        "state": "off",
        "was_on": true,
        "on": false,
        "span_end_ns": NSNumber(value: endNs),
      ]
      output.write(CameraWireFields.ack(cmdId: cmdId, ok: true, extra))
    } else {
      let extra: [String: Any] = ["state": "off", "was_on": false, "on": false]
      output.write(CameraWireFields.ack(cmdId: cmdId, ok: true, extra))
    }
  }

  private func handleDisconnect(deviceId: String, generation: UInt64) {
    guard let capture = active,
      capture.deviceId == deviceId,
      capture.generation == generation
    else { return }
    let endNs = stopActive() ?? backend.nowNs()
    output.write(
      CameraWireFields.state(
        on: false,
        reason: "disconnected",
        deviceId: capture.deviceId,
        deviceName: capture.deviceName,
        spanEndNs: endNs
      ))
  }

  /// Stops and releases the capture device completely, closing the active host
  /// span. Safe on the worker queue without a sample buffer callback in flight.
  @discardableResult
  private func stopActive() -> UInt64? {
    guard let capture = active else { return nil }
    active = nil
    output.deactivatePreview()
    previewInFlight = false
    lastPreviewHostNs = nil
    let endNs = capture.capture.stop(now: { [backend] in backend.nowNs() })
    spans.end(at: endNs)
    return endNs
  }

  private func cancelPendingAuth(emitAck: Bool) {
    guard let pending = pendingAuth else { return }
    pendingAuth = nil
    if emitAck {
      output.write(CameraWireFields.error(cmdId: pending.cmdId, code: .cancelled))
    }
  }

  private func handleStop(cmdId: UInt64) {
    guard !exited, !stopping else { return }
    stopping = true
    cancelPendingAuth(emitAck: true)
    if active != nil {
      _ = stopActive()
    }
    if let writer, writer.status == .writing {
      writerInput?.markAsFinished()
      writer.finishWriting { [weak self] in
        self?.queue.async { self?.completeStop(cmdId: cmdId) }
      }
    } else {
      completeStop(cmdId: cmdId)
    }
  }

  private func completeStop(cmdId: UInt64) {
    guard !exited else { return }
    if let writer {
      if writer.status == .completed, let url = outputURL, let first = firstHostNs,
        frameCount > 0,
        let attributes = try? fileManager.attributesOfItem(atPath: url.path),
        let size = (attributes[.size] as? NSNumber)?.intValue, size > 0
      {
        _ = try? fileManager.setAttributes([.posixPermissions: 0o600], ofItemAtPath: url.path)
        let clipped = spans.clipped(to: first)
        let track = CameraWireFields.track(
          path: url.path,
          firstHostNs: first,
          spans: clipped,
          frameCount: frameCount,
          width: writerWidth,
          height: writerHeight,
          droppedFrames: droppedFrames
        )
        let extra: [String: Any] = ["state": "finished", "track": track]
        output.write(CameraWireFields.ack(cmdId: cmdId, ok: true, extra))
        finishExit()
        return
      }
      writer.cancelWriting()
      removeOutputFileIfCreated()
      output.write(CameraWireFields.error(cmdId: cmdId, code: .writeFailed))
      finishExit()
      return
    }
    if let writerError {
      output.write(CameraWireFields.error(cmdId: cmdId, code: writerError))
      finishExit()
      return
    }
    let track = CameraWireFields.track(
      path: nil,
      firstHostNs: nil,
      spans: [],
      frameCount: 0,
      width: nil,
      height: nil,
      droppedFrames: droppedFrames
    )
    let extra: [String: Any] = ["state": "finished", "track": track]
    output.write(CameraWireFields.ack(cmdId: cmdId, ok: true, extra))
    finishExit()
  }

  private func handleCancel(cmdId: UInt64) {
    guard !exited else { return }
    stopping = true
    cancelPendingAuth(emitAck: true)
    if active != nil {
      _ = stopActive()
    }
    if let writer {
      writer.cancelWriting()
    }
    writer = nil
    writerInput = nil
    removeOutputFileIfCreated()
    exited = true
    output.write(CameraWireFields.ack(cmdId: cmdId, ok: true, ["state": "discarded"]))
    terminate()
  }

  private func finishExit() {
    exited = true
    terminate()
  }

  /// EOF: release capture and remove any partial camera movie so a pending
  /// permission prompt or hung writer never keeps the helper alive.
  private func shutdownSilently() {
    guard !exited else { return }
    forceShutdown()
  }

  /// Termination must clean up even when a stop is waiting on AVAssetWriter.
  private func shutdownForced() {
    guard !exited else { return }
    forceShutdown()
  }

  private func forceShutdown() {
    stopping = true
    cancelPendingAuth(emitAck: false)
    if active != nil {
      _ = stopActive()
    }
    if let writer {
      writer.cancelWriting()
    }
    writer = nil
    writerInput = nil
    removeOutputFileIfCreated()
    exited = true
    terminate()
  }

  private func removeOutputFileIfCreated() {
    guard outputFileCreated, let url = outputURL else { return }
    outputFileCreated = false
    try? fileManager.removeItem(at: url)
  }

  private func failWriter(_ code: CameraErrorCode) {
    guard writerError == nil else { return }
    writerError = code
    if let writer {
      writer.cancelWriting()
    }
    writer = nil
    writerInput = nil
    removeOutputFileIfCreated()
    guard let capture = active else { return }
    let deviceId = capture.deviceId
    let deviceName = capture.deviceName
    queue.async { [weak self] in
      guard let self, self.active?.deviceId == deviceId else { return }
      let endNs = self.stopActive() ?? self.backend.nowNs()
      self.output.write(
        CameraWireFields.state(
          on: false,
          reason: "error",
          deviceId: deviceId,
          deviceName: deviceName,
          spanEndNs: endNs,
          code: code
        ))
    }
  }

  private func prepareWriter(width: Int, height: Int) -> CameraErrorCode? {
    guard let url = outputURL else { return .invalidOutput }
    guard !fileManager.fileExists(atPath: url.path) else { return .outputExists }
    let writer: AVAssetWriter
    do {
      writer = try AVAssetWriter(outputURL: url, fileType: .mov)
    } catch {
      if fileManager.fileExists(atPath: url.path) {
        try? fileManager.removeItem(at: url)
      }
      return .writeFailed
    }
    outputFileCreated = true
    let settings: [String: Any] = [
      AVVideoCodecKey: AVVideoCodecType.h264,
      AVVideoWidthKey: width,
      AVVideoHeightKey: height,
      AVVideoCompressionPropertiesKey: [
        AVVideoAverageBitRateKey: 4_000_000,
        AVVideoMaxKeyFrameIntervalKey: 60,
        AVVideoExpectedSourceFrameRateKey: 30,
      ],
    ]
    let input = AVAssetWriterInput(mediaType: .video, outputSettings: settings)
    input.expectsMediaDataInRealTime = true
    writer.movieTimeScale = 1_000_000_000
    input.mediaTimeScale = 1_000_000_000
    guard writer.canAdd(input) else {
      writer.cancelWriting()
      removeOutputFileIfCreated()
      return .writeFailed
    }
    writer.add(input)
    writer.shouldOptimizeForNetworkUse = false
    guard writer.startWriting() else {
      writer.cancelWriting()
      removeOutputFileIfCreated()
      return .writeFailed
    }
    writer.startSession(atSourceTime: .zero)
    self.writer = writer
    self.writerInput = input
    _ = try? fileManager.setAttributes([.posixPermissions: 0o600], ofItemAtPath: url.path)
    return nil
  }

  private func recordFrame(_ sampleBuffer: CMSampleBuffer, hostNs: UInt64) {
    guard recordingBegan, outputURL != nil else { return }
    if let writer, writer.status == .failed || writer.status == .cancelled {
      failWriter(.writeFailed)
      return
    }
    if writer == nil {
      guard let imageBuffer = CMSampleBufferGetImageBuffer(sampleBuffer) else { return }
      let width = CVPixelBufferGetWidth(imageBuffer)
      let height = CVPixelBufferGetHeight(imageBuffer)
      guard width > 0, height > 0, width <= 8192, height <= 8192 else { return }
      if let code = prepareWriter(width: width, height: height) {
        failWriter(code)
        return
      }
      writerWidth = UInt32(width)
      writerHeight = UInt32(height)
      firstHostNs = hostNs
      spans.noteFirstFrame(at: hostNs)
      guard let input = writerInput, input.isReadyForMoreMediaData else {
        // The writer was created before its first sample was ready: drop this
        // frame and recreate cleanly on the next one, so movie PTS 0 always
        // belongs to the first written frame.
        writer?.cancelWriting()
        writer = nil
        writerInput = nil
        writerWidth = nil
        writerHeight = nil
        firstHostNs = nil
        lastWrittenRelativeNs = nil
        removeOutputFileIfCreated()
        droppedFrames += 1
        return
      }
    }
    guard let first = firstHostNs, hostNs >= first else { return }
    let relative = hostNs - first
    if let last = lastWrittenRelativeNs, relative <= last {
      droppedFrames += 1
      return
    }
    guard let writer, let input = writerInput, writer.status == .writing, input.isReadyForMoreMediaData else {
      droppedFrames += 1
      return
    }
    guard let retimed = Camera.retimed(sampleBuffer, relativeNs: relative) else {
      failWriter(.writeFailed)
      return
    }
    if input.append(retimed) {
      lastWrittenRelativeNs = relative
      frameCount += 1
    } else {
      failWriter(.writeFailed)
    }
  }

  private func handleSample(_ sampleBuffer: CMSampleBuffer, hostNs: UInt64, generation: UInt64) {
    guard let capture = active, capture.generation == generation, writerError == nil else {
      return
    }
    recordFrame(sampleBuffer, hostNs: hostNs)
    schedulePreview(sampleBuffer, hostNs: hostNs)
  }

  private func schedulePreview(_ sampleBuffer: CMSampleBuffer, hostNs: UInt64) {
    guard !previewInFlight else { return }
    if let last = lastPreviewHostNs, hostNs >= last, hostNs - last < Camera.previewMinIntervalNs {
      return
    }
    guard let token = output.previewToken() else { return }
    previewInFlight = true
    lastPreviewHostNs = hostNs
    previewQueue.async { [weak self] in
      guard let self else { return }
      self.encodePreview(sampleBuffer: sampleBuffer, hostNs: hostNs, token: token)
      self.queue.async { self.previewInFlight = false }
    }
  }

  private func encodePreview(sampleBuffer: CMSampleBuffer, hostNs: UInt64, token: UInt64) {
    autoreleasepool {
      guard let pixelBuffer = CMSampleBufferGetImageBuffer(sampleBuffer) else { return }
      let image = CIImage(cvPixelBuffer: pixelBuffer)
      let extent = image.extent
      let longest = max(extent.width, extent.height)
      guard longest > 0 else { return }
      let scale = longest > Camera.previewMaxEdge ? Camera.previewMaxEdge / longest : 1
      let scaled = scale < 1 ? image.transformed(by: CGAffineTransform(scaleX: scale, y: scale)) : image
      let rect = scaled.extent.integral
      guard rect.width > 0, rect.height > 0, let cgImage = previewContext.createCGImage(scaled, from: rect) else {
        return
      }
      let data = CFDataCreateMutable(kCFAllocatorDefault, 0)
      guard let data, let destination = CGImageDestinationCreateWithData(data, "public.jpeg" as CFString, 1, nil)
      else { return }
      let properties: [CFString: Any] = [kCGImageDestinationLossyCompressionQuality: Camera.previewQuality]
      CGImageDestinationAddImage(destination, cgImage, properties as CFDictionary)
      guard CGImageDestinationFinalize(destination) else { return }
      let jpeg = data as Data
      guard !jpeg.isEmpty, jpeg.count <= Camera.previewMaxBytes else { return }
      let event: [String: Any] = [
        "event": "frame",
        "host_ns": NSNumber(value: hostNs),
        "width": NSNumber(value: cgImage.width),
        "height": NSNumber(value: cgImage.height),
        "jpeg_b64": jpeg.base64EncodedString(),
      ]
      output.emitPreview(token: token, event)
    }
  }
}
