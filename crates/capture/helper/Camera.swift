@preconcurrency import AVFoundation
import CoreFoundation
import CoreImage
import CoreMedia
import Darwin
import Dispatch
import Foundation
import ImageIO

/// Serialized wire output plus the preview generation gate. A preview frame is
/// written only if it belongs to the current active generation; deactivating
/// waits for any in-flight preview write, so no preview can follow an off ack.
final class CameraOutput {
  private let gateLock = NSLock()
  private var gate = CameraPreviewGate()
  private let wireLock = NSLock()
  private let sink: ([String: Any]) -> Void

  init(sink: @escaping ([String: Any]) -> Void = { emit($0) }) {
    self.sink = sink
  }

  func write(_ object: [String: Any]) {
    wireLock.lock()
    defer { wireLock.unlock() }
    sink(object)
  }

  func activatePreview() -> UInt64 {
    gateLock.lock()
    defer { gateLock.unlock() }
    return gate.activate()
  }

  func deactivatePreview() {
    gateLock.lock()
    defer { gateLock.unlock() }
    _ = gate.deactivate()
  }

  func previewToken() -> UInt64? {
    gateLock.lock()
    defer { gateLock.unlock() }
    return gate.currentToken()
  }

  func emitPreview(token: UInt64, _ object: [String: Any]) {
    gateLock.lock()
    defer { gateLock.unlock() }
    guard gate.accepts(token) else { return }
    wireLock.lock()
    defer { wireLock.unlock() }
    sink(object)
  }
}

/// One active capture session owned by the helper. The AVFoundation backend
/// owns a real session; synthetic dispatch tests use a fake that never opens a
/// device or touches permissions.
protocol CameraCapture: AnyObject {
  /// Stops and releases the capture, returning the host time recorded right
  /// after the session stopped running.
  func stop(now: () -> UInt64) -> UInt64
}

/// Camera-dependent operations behind the helper's command dispatch.
protocol CameraBackend: AnyObject {
  func hasUsageDescription() -> Bool
  func authorizationStatus() -> CameraAuthorization
  func requestAccess(_ completion: @escaping (Bool) -> Void)
  func startCapture(
    choice: String,
    queue: DispatchQueue,
    onSample: @escaping (CMSampleBuffer, UInt64) -> Void,
    onDisconnect: @escaping (CameraDeviceDescriptor) -> Void
  ) -> Result<
    (descriptor: CameraDeviceDescriptor, capture: CameraCapture, spanStartNs: UInt64),
    CameraErrorCode
  >
  func nowNs() -> UInt64
}

private final class AVCameraCapture: NSObject, AVCaptureVideoDataOutputSampleBufferDelegate,
  CameraCapture
{
  private let session: AVCaptureSession
  private let input: AVCaptureDeviceInput
  private let output: AVCaptureVideoDataOutput
  private let onSample: (CMSampleBuffer, UInt64) -> Void
  private var disconnectToken: NSObjectProtocol?

  private init(
    session: AVCaptureSession,
    input: AVCaptureDeviceInput,
    output: AVCaptureVideoDataOutput,
    onSample: @escaping (CMSampleBuffer, UInt64) -> Void
  ) {
    self.session = session
    self.input = input
    self.output = output
    self.onSample = onSample
    super.init()
  }

  static func start(
    device: AVCaptureDevice,
    queue: DispatchQueue,
    onSample: @escaping (CMSampleBuffer, UInt64) -> Void,
    onDisconnect: @escaping () -> Void
  ) -> Result<(capture: AVCameraCapture, spanStartNs: UInt64), CameraErrorCode> {
    let session = AVCaptureSession()
    let input: AVCaptureDeviceInput
    do {
      input = try AVCaptureDeviceInput(device: device)
    } catch {
      return .failure(.configurationFailed)
    }
    let videoOutput = AVCaptureVideoDataOutput()
    videoOutput.alwaysDiscardsLateVideoFrames = true
    videoOutput.videoSettings = [
      kCVPixelBufferPixelFormatTypeKey as String: NSNumber(value: kCVPixelFormatType_32BGRA)
    ]
    session.beginConfiguration()
    var inputAdded = false
    var outputAdded = false
    if session.canAddInput(input) {
      session.addInput(input)
      inputAdded = true
      if session.canAddOutput(videoOutput) {
        session.addOutput(videoOutput)
        outputAdded = true
      } else {
        session.removeInput(input)
        inputAdded = false
      }
    }
    session.commitConfiguration()
    guard inputAdded, outputAdded else {
      return .failure(.configurationFailed)
    }
    let capture = AVCameraCapture(session: session, input: input, output: videoOutput, onSample: onSample)
    videoOutput.setSampleBufferDelegate(capture, queue: queue)
    let spanStartNs = Camera.hostNowNs()
    session.startRunning()
    guard session.isRunning else {
      videoOutput.setSampleBufferDelegate(nil, queue: nil)
      session.beginConfiguration()
      if inputAdded { session.removeInput(input) }
      if outputAdded { session.removeOutput(videoOutput) }
      session.commitConfiguration()
      return .failure(.startFailed)
    }
    capture.disconnectToken = NotificationCenter.default.addObserver(
      forName: AVCaptureDevice.wasDisconnectedNotification,
      object: device,
      queue: nil
    ) { _ in
      onDisconnect()
    }
    return .success((capture: capture, spanStartNs: spanStartNs))
  }

  func stop(now: () -> UInt64) -> UInt64 {
    if let token = disconnectToken {
      NotificationCenter.default.removeObserver(token)
      disconnectToken = nil
    }
    output.setSampleBufferDelegate(nil, queue: nil)
    session.stopRunning()
    let endNs = now()
    session.beginConfiguration()
    if session.inputs.contains(where: { $0 === input }) {
      session.removeInput(input)
    }
    if session.outputs.contains(where: { $0 === output }) {
      session.removeOutput(output)
    }
    session.commitConfiguration()
    return endNs
  }

  func captureOutput(
    _ output: AVCaptureOutput,
    didOutput sampleBuffer: CMSampleBuffer,
    from connection: AVCaptureConnection
  ) {
    guard let hostNs = Camera.hostNs(for: sampleBuffer, session: session) else { return }
    onSample(sampleBuffer, hostNs)
  }
}

final class CameraAVBackend: CameraBackend {
  func hasUsageDescription() -> Bool {
    Camera.hasUsageDescription()
  }

  func authorizationStatus() -> CameraAuthorization {
    Camera.authorizationWire(AVCaptureDevice.authorizationStatus(for: .video))
  }

  func requestAccess(_ completion: @escaping (Bool) -> Void) {
    AVCaptureDevice.requestAccess(for: .video) { granted in completion(granted) }
  }

  func nowNs() -> UInt64 {
    Camera.hostNowNs()
  }

  func startCapture(
    choice: String,
    queue: DispatchQueue,
    onSample: @escaping (CMSampleBuffer, UInt64) -> Void,
    onDisconnect: @escaping (CameraDeviceDescriptor) -> Void
  ) -> Result<
    (descriptor: CameraDeviceDescriptor, capture: CameraCapture, spanStartNs: UInt64),
    CameraErrorCode
  > {
    let resolved = Camera.authorizedDevices()
    guard let descriptor = resolved.list.resolve(choice: choice),
      let device = resolved.byId[descriptor.id]
    else {
      return .failure(resolved.list.devices.isEmpty ? .noCamera : .deviceUnavailable)
    }
    let started = AVCameraCapture.start(
      device: device,
      queue: queue,
      onSample: onSample,
      onDisconnect: { onDisconnect(descriptor) }
    )
    switch started {
    case .success(let value):
      let boxed: CameraCapture = value.capture
      return .success((descriptor: descriptor, capture: boxed, spanStartNs: value.spanStartNs))
    case .failure(let code):
      return .failure(code)
    }
  }
}

enum Camera {
  /// Normal Mac video devices: built-in, external USB, and Continuity Camera
  /// when macOS offers it. Neither `.muxed` nor the CMIO phone screen-mirroring
  /// device is a normal camera here.
  static let normalDeviceTypes: [AVCaptureDevice.DeviceType] = [
    .builtInWideAngleCamera,
    .external,
    .continuityCamera,
  ]
  static let previewMaxEdge: CGFloat = 384
  static let previewMinIntervalNs: UInt64 = 100_000_000
  static let previewMaxBytes = 1_048_576
  static let previewQuality: CGFloat = 0.65

  static let timebase: mach_timebase_info_data_t = {
    var info = mach_timebase_info_data_t()
    let result = mach_timebase_info(&info)
    if result != KERN_SUCCESS || info.numer == 0 || info.denom == 0 {
      var fallback = mach_timebase_info_data_t()
      fallback.numer = 1
      fallback.denom = 1
      return fallback
    }
    return info
  }()

  /// `scrawl-helper camera-list`: explicit, one-shot device listing. Never
  /// requests authorization and only enumerates AVFoundation devices after
  /// camera access is already authorized.
  static func listAndExit() -> Never {
    emit(deviceListing())
    exit(0)
  }

  static func run(output: URL?) -> Never {
    let worker = CameraWorker(outputURL: output)
    worker.start()
    withExtendedLifetime(worker) {
      dispatchMain()
    }
  }

  /// Whether the process carries a non-empty camera usage description. A
  /// missing or blank string must prevent any permission prompt or capture
  /// call, which would abort the process.
  static func hasUsageDescription() -> Bool {
    CameraUsage.bundleHasUsageDescription()
  }

  static func deviceListing() -> [String: Any] {
    deviceListing(
      usageDescription: Bundle.main.object(forInfoDictionaryKey: CameraUsage.descriptionKey),
      authorizationStatus: {
        authorizationWire(AVCaptureDevice.authorizationStatus(for: .video))
      },
      authorizedList: { authorizedDevices().list }
    )
  }

  static func deviceListing(
    usageDescription: Any?,
    authorizationStatus: () -> CameraAuthorization,
    authorizedList: () -> CameraDeviceList
  ) -> [String: Any] {
    guard CameraUsage.hasUsageDescription(usageDescription) else {
      return CameraDeviceList.build(from: [], defaultId: nil).listing(authorization: .unknown)
    }
    let authorization = authorizationStatus()
    guard authorization == .authorized else {
      return CameraDeviceList.build(from: [], defaultId: nil).listing(authorization: authorization)
    }
    return authorizedList().listing(authorization: .authorized)
  }

  static func authorizationWire(_ status: AVAuthorizationStatus) -> CameraAuthorization {
    switch status {
    case .authorized: .authorized
    case .denied: .denied
    case .restricted: .restricted
    case .notDetermined: .notDetermined
    @unknown default: .unknown
    }
  }

  static func isNormalVideoDevice(_ device: AVCaptureDevice) -> Bool {
    guard device.hasMediaType(.video), !device.hasMediaType(.muxed) else { return false }
    guard device.modelID != "iOS Device" else { return false }
    return normalDeviceTypes.contains(device.deviceType)
  }

  static func authorizedDevices() -> (list: CameraDeviceList, byId: [String: AVCaptureDevice]) {
    let discovery = AVCaptureDevice.DiscoverySession(
      deviceTypes: normalDeviceTypes,
      mediaType: .video,
      position: .unspecified
    )
    var raw = discovery.devices.filter { isNormalVideoDevice($0) }
    let systemDefault = AVCaptureDevice.default(for: .video).flatMap {
      isNormalVideoDevice($0) ? $0 : nil
    }
    if let systemDefault, !raw.contains(where: { $0.uniqueID == systemDefault.uniqueID }) {
      raw.insert(systemDefault, at: 0)
    }
    var byId: [String: AVCaptureDevice] = [:]
    var descriptors: [CameraDeviceDescriptor] = []
    for device in raw where byId[device.uniqueID] == nil {
      byId[device.uniqueID] = device
      descriptors.append(CameraDeviceDescriptor(id: device.uniqueID, name: device.localizedName, isDefault: false))
    }
    let list = CameraDeviceList.build(from: descriptors, defaultId: systemDefault?.uniqueID)
    return (list, byId)
  }

  static func resolveDevice(choice: String) -> (device: AVCaptureDevice, descriptor: CameraDeviceDescriptor)? {
    let resolved = authorizedDevices()
    guard let descriptor = resolved.list.resolve(choice: choice),
      let device = resolved.byId[descriptor.id]
    else {
      return nil
    }
    return (device, descriptor)
  }

  static func hostNowNs() -> UInt64 {
    CameraHostNanos.nanos(ticks: mach_absolute_time(), numer: timebase.numer, denom: timebase.denom)
  }

  /// Host-clock nanoseconds for a sample buffer on the session's synchronization
  /// clock. Uses the same Mach tick -> nanosecond scaling as capture-core's
  /// `HostTime::as_nanos`.
  static func hostNs(for sampleBuffer: CMSampleBuffer, session: AVCaptureSession) -> UInt64? {
    let pts = CMSampleBufferGetPresentationTimeStamp(sampleBuffer)
    guard pts.isValid, let syncClock = session.synchronizationClock else { return nil }
    let host = CMSyncConvertTime(pts, from: syncClock, to: CMClockGetHostTimeClock())
    guard host.isNumeric else { return nil }
    let ticks = CMClockConvertHostTimeToSystemUnits(host)
    return CameraHostNanos.nanos(ticks: ticks, numer: timebase.numer, denom: timebase.denom)
  }

  /// Retimes a sample buffer to host nanoseconds relative to the camera movie's
  /// first written frame (`PTS 0`), preserving exact gaps while camera is off.
  static func retimed(_ sampleBuffer: CMSampleBuffer, relativeNs: UInt64) -> CMSampleBuffer? {
    var timing = CMSampleTimingInfo(
      duration: CMTime(value: 1, timescale: 30),
      presentationTimeStamp: CMTime(value: Int64(relativeNs), timescale: 1_000_000_000),
      decodeTimeStamp: .invalid
    )
    var copy: CMSampleBuffer?
    let status = CMSampleBufferCreateCopyWithNewTiming(
      allocator: nil,
      sampleBuffer: sampleBuffer,
      sampleTimingEntryCount: 1,
      sampleTimingArray: &timing,
      sampleBufferOut: &copy
    )
    return status == noErr ? copy : nil
  }
}
