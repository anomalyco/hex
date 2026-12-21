import Foundation

/// Camera privacy metadata check shared by `camera-list`, explicit enable and
/// the synthetic dispatch tests. A helper missing a non-empty
/// `NSCameraUsageDescription` must fail closed before calling any camera
/// permission or capture API, which would otherwise abort the process.
enum CameraUsage {
  static let descriptionKey = "NSCameraUsageDescription"

  static func hasUsageDescription(_ value: Any?) -> Bool {
    guard let text = value as? String else { return false }
    return !text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
  }

  static func bundleHasUsageDescription(_ bundle: Bundle = .main) -> Bool {
    hasUsageDescription(bundle.object(forInfoDictionaryKey: descriptionKey))
  }
}

/// Stable wire strings for `AVCaptureDevice.authorizationStatus(for: .video)`.
enum CameraAuthorization: String, Equatable {
  case authorized
  case denied
  case restricted
  case notDetermined = "not-determined"
  case unknown
}

/// Static error codes written by the camera helper. Never put paths, device names
/// or other user data in a code; the host maps codes to localized copy.
enum CameraErrorCode: String, Equatable, Error {
  case permissionDenied = "permission_denied"
  case permissionRestricted = "permission_restricted"
  case permissionUnknown = "permission_unknown"
  case notAuthorized = "not_authorized"
  case noCamera = "no_camera"
  case deviceUnavailable = "device_unavailable"
  case configurationFailed = "configuration_failed"
  case startFailed = "start_failed"
  case outputExists = "output_exists"
  case invalidOutput = "invalid_output"
  case invalidState = "invalid_state"
  case invalidCommand = "invalid_command"
  case cancelled
  case writeFailed = "write_failed"
  case stopped
  case busy
}

/// One half-open active camera interval `[startNs, endNs)` on the Mach host clock.
struct CameraActiveSpan: Equatable {
  let startNs: UInt64
  let endNs: UInt64

  var dictionary: [String: Any] {
    ["start_ns": NSNumber(value: startNs), "end_ns": NSNumber(value: endNs)]
  }
}

/// Monotonic host spans, closed on disable/disconnect/stop. Spans are half-open
/// and never overlap; a zero-length interval is not recorded.
struct CameraSpanLog: Equatable {
  private(set) var spans: [CameraActiveSpan] = []
  private(set) var openStartNs: UInt64?

  var isActive: Bool { openStartNs != nil }

  mutating func begin(at hostNs: UInt64) -> Bool {
    guard openStartNs == nil else { return false }
    openStartNs = hostNs
    return true
  }

  /// If the first frame's host timestamp precedes the enable timestamp (clock
  /// rounding), keep the open span covering that exact first frame.
  mutating func noteFirstFrame(at hostNs: UInt64) {
    guard let start = openStartNs, hostNs < start else { return }
    let previousEnd = spans.last?.endNs ?? 0
    openStartNs = max(hostNs, previousEnd)
  }

  @discardableResult
  mutating func end(at hostNs: UInt64) -> CameraActiveSpan? {
    guard let start = openStartNs else { return nil }
    openStartNs = nil
    guard hostNs > start else { return nil }
    let span = CameraActiveSpan(startNs: start, endNs: hostNs)
    spans.append(span)
    return span
  }

  /// The exact active spans intersected with `[startNs, .max)`, sorted and
  /// non-overlapping. This is the camera-track span metadata form: every span
  /// starts at or after camera movie time zero.
  func clipped(to startNs: UInt64) -> [CameraActiveSpan] {
    var result: [CameraActiveSpan] = []
    for span in spans {
      let start = max(span.startNs, startNs)
      guard span.endNs > start else { continue }
      result.append(CameraActiveSpan(startNs: start, endNs: span.endNs))
    }
    return result
  }

  func isActive(at hostNs: UInt64) -> Bool {
    if let start = openStartNs, hostNs >= start { return true }
    return spans.contains { hostNs >= $0.startNs && hostNs < $0.endNs }
  }
}

/// Converts Mach ticks to Mach host nanoseconds with the same integer scaling
/// as capture-core's `HostTime::as_nanos` (`ticks * numer / denom`).
enum CameraHostNanos {
  static func nanos(ticks: UInt64, numer: UInt32, denom: UInt32) -> UInt64 {
    let divisor = UInt64(max(denom, 1))
    let multiplier = UInt64(numer)
    guard multiplier != 0 else { return 0 }
    let (high, low) = ticks.multipliedFullWidth(by: multiplier)
    guard high < divisor else { return .max }
    return divisor.dividingFullWidth((high: high, low: low)).quotient
  }
}

/// One normal Mac video device; `id` is AVFoundation's stable `uniqueID`.
struct CameraDeviceDescriptor: Equatable {
  let id: String
  let name: String
  let isDefault: Bool

  var dictionary: [String: Any] {
    ["id": id, "name": name, "default": isDefault]
  }
}

/// Device listing/resolution shared by `camera-list` and explicit `enable`.
/// Stable id wins over a name; `"default"`/"none" keep the settings vocabulary.
struct CameraDeviceList: Equatable {
  let devices: [CameraDeviceDescriptor]
  let defaultId: String?

  static func build(from input: [CameraDeviceDescriptor], defaultId: String?) -> CameraDeviceList {
    var seen = Set<String>()
    var unique: [CameraDeviceDescriptor] = []
    for device in input where !device.id.isEmpty && !seen.contains(device.id) {
      seen.insert(device.id)
      unique.append(device)
    }
    let chosen: String?
    if let defaultId, unique.contains(where: { $0.id == defaultId }) {
      chosen = defaultId
    } else if let marked = unique.first(where: { $0.isDefault }) {
      chosen = marked.id
    } else {
      chosen = unique.first?.id
    }
    let devices = unique.map {
      CameraDeviceDescriptor(id: $0.id, name: $0.name, isDefault: $0.id == chosen)
    }
    return CameraDeviceList(devices: devices, defaultId: chosen)
  }

  func resolve(choice: String) -> CameraDeviceDescriptor? {
    if choice.isEmpty || choice == "none" { return nil }
    if choice == "default" {
      if let defaultId, let device = devices.first(where: { $0.id == defaultId }) {
        return device
      }
      if let marked = devices.first(where: { $0.isDefault }) { return marked }
      return devices.first
    }
    if let byId = devices.first(where: { $0.id == choice }) { return byId }
    return devices.first(where: { $0.name == choice })
  }

  func listing(authorization: CameraAuthorization) -> [String: Any] {
    [
      "authorization": authorization.rawValue,
      "default_id": defaultId.map { $0 as Any } ?? NSNull(),
      "devices": devices.map(\.dictionary),
    ]
  }
}

/// Generation-gated preview slot state. Only the newest active generation may
/// emit a preview frame, so a slow JPEG encode can never publish after off.
struct CameraPreviewGate: Equatable {
  private(set) var generation: UInt64 = 0
  private(set) var active = false

  mutating func activate() -> UInt64 {
    generation &+= 1
    active = true
    return generation
  }

  mutating func deactivate() -> UInt64 {
    generation &+= 1
    active = false
    return generation
  }

  func currentToken() -> UInt64? {
    active ? generation : nil
  }

  func accepts(_ token: UInt64) -> Bool {
    active && token == generation
  }
}
