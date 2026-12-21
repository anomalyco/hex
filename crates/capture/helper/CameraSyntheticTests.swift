#if CAMERA_SYNTHETIC_TESTS

import CoreMedia
import Dispatch
import Foundation

final class SyntheticWireSink {
  private let lock = NSLock()
  private var storage: [[String: Any]] = []
  private var exits = 0

  func append(_ object: [String: Any]) {
    lock.lock()
    defer { lock.unlock() }
    storage.append(object)
  }

  func markTerminated() {
    lock.lock()
    defer { lock.unlock() }
    exits += 1
  }

  func take() -> [[String: Any]] {
    lock.lock()
    defer { lock.unlock() }
    let result = storage
    storage = []
    return result
  }

  var pendingCount: Int {
    lock.lock()
    defer { lock.unlock() }
    return storage.count
  }

  var terminationCount: Int {
    lock.lock()
    defer { lock.unlock() }
    return exits
  }
}

final class SyntheticCameraCapture: CameraCapture {
  private weak var backend: SyntheticCameraBackend?

  init(backend: SyntheticCameraBackend) {
    self.backend = backend
  }

  func stop(now: () -> UInt64) -> UInt64 {
    backend?.stopCalls += 1
    return now()
  }
}

final class SyntheticCameraBackend: CameraBackend {
  var usageDescription = false
  var status: CameraAuthorization = .notDetermined
  var descriptor = CameraDeviceDescriptor(id: "camera-1", name: "Studio Camera", isDefault: true)
  var failure: CameraErrorCode?
  var clock: [UInt64] = []
  var usageCalls = 0
  var authorizationCalls = 0
  var requestAccessCalls = 0
  var startCalls = 0
  var stopCalls = 0

  private var pendingAccess: ((Bool) -> Void)?
  private var disconnectHandler: (() -> Void)?

  func hasUsageDescription() -> Bool {
    usageCalls += 1
    return usageDescription
  }

  func authorizationStatus() -> CameraAuthorization {
    authorizationCalls += 1
    return status
  }

  func requestAccess(_ completion: @escaping (Bool) -> Void) {
    requestAccessCalls += 1
    pendingAccess = completion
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
    startCalls += 1
    if let failure { return .failure(failure) }
    guard status == .authorized else { return .failure(.notAuthorized) }
    disconnectHandler = { onDisconnect(self.descriptor) }
    let capture: CameraCapture = SyntheticCameraCapture(backend: self)
    return .success((descriptor: descriptor, capture: capture, spanStartNs: nowNs()))
  }

  func nowNs() -> UInt64 {
    clock.isEmpty ? 0 : clock.removeFirst()
  }

  func completeAccess(_ granted: Bool) {
    let completion = pendingAccess
    pendingAccess = nil
    completion?(granted)
  }

  func disconnect() {
    disconnectHandler?()
  }
}

final class SyntheticCameraHarness {
  let queue: DispatchQueue
  let sink: SyntheticWireSink
  let backend: SyntheticCameraBackend
  let worker: CameraWorker

  init(outputURL: URL? = nil, usageDescription: Bool, status: CameraAuthorization) {
    let queue = DispatchQueue(label: "hex.camera.synthetic.tests")
    let sink = SyntheticWireSink()
    let backend = SyntheticCameraBackend()
    backend.usageDescription = usageDescription
    backend.status = status
    let output = CameraOutput(sink: { object in sink.append(object) })
    self.queue = queue
    self.sink = sink
    self.backend = backend
    self.worker = CameraWorker(
      outputURL: outputURL,
      backend: backend,
      output: output,
      queue: queue,
      terminate: { sink.markTerminated() }
    )
  }

  func send(_ line: String) {
    worker.handle(line: line)
  }

  func drain() {
    queue.sync {}
  }

  func events() -> [[String: Any]] {
    drain()
    return sink.take()
  }
}

/// Pure synthetic tests for the camera helper model, wire parser and worker
/// command dispatch. Compiled only by the bounded typecheck test harness with
/// `-D CAMERA_SYNTHETIC_TESTS`; production `scrawl-helper` builds contain no
/// test code and no devices, permissions or live inputs are touched here.
enum CameraSyntheticTests {
  static func run() -> Int {
    let cases: [(String, () -> Bool)] = [
      ("span log starts off", {
        let log = CameraSpanLog()
        return !log.isActive && log.spans.isEmpty && !log.isActive(at: 0)
      }),
      ("span log half-open intervals and gaps", {
        var log = CameraSpanLog()
        guard log.begin(at: 100), log.end(at: 200) == CameraActiveSpan(startNs: 100, endNs: 200) else { return false }
        guard !log.isActive, !log.isActive(at: 99), log.isActive(at: 100), log.isActive(at: 199), !log.isActive(at: 200) else { return false }
        guard log.begin(at: 300), log.end(at: 450) == CameraActiveSpan(startNs: 300, endNs: 450) else { return false }
        return log.spans == [
          CameraActiveSpan(startNs: 100, endNs: 200),
          CameraActiveSpan(startNs: 300, endNs: 450),
        ]
      }),
      ("span log ignores duplicate begin and empty end", {
        var log = CameraSpanLog()
        guard log.begin(at: 10), !log.begin(at: 20), log.end(at: 10) == nil else { return false }
        return !log.isActive && log.spans.isEmpty
      }),
      ("span log first frame can move open start earlier without overlap", {
        var log = CameraSpanLog()
        guard log.begin(at: 100), log.end(at: 200) == CameraActiveSpan(startNs: 100, endNs: 200) else { return false }
        guard log.begin(at: 300) else { return false }
        log.noteFirstFrame(at: 250)
        guard let span = log.end(at: 400) else { return false }
        return span == CameraActiveSpan(startNs: 250, endNs: 400)
      }),
      ("span log clips active spans to camera movie time zero", {
        var log = CameraSpanLog()
        guard log.begin(at: 100), log.end(at: 180) == CameraActiveSpan(startNs: 100, endNs: 180) else { return false }
        guard log.begin(at: 190), log.end(at: 260) == CameraActiveSpan(startNs: 190, endNs: 260) else { return false }
        let clipped = log.clipped(to: 180)
        guard clipped == [CameraActiveSpan(startNs: 190, endNs: 260)] else { return false }
        var crossing = CameraSpanLog()
        guard crossing.begin(at: 100), crossing.end(at: 260) == CameraActiveSpan(startNs: 100, endNs: 260) else {
          return false
        }
        return crossing.clipped(to: 180) == [CameraActiveSpan(startNs: 180, endNs: 260)]
      }),
      ("span log clip drops spans ending at or before zero", {
        var log = CameraSpanLog()
        guard log.begin(at: 100), log.end(at: 180) == CameraActiveSpan(startNs: 100, endNs: 180) else { return false }
        return log.clipped(to: 180).isEmpty && log.clipped(to: 181).isEmpty
      }),
      ("host nanos scales mach ticks", {
        CameraHostNanos.nanos(ticks: 24_000_000, numer: 125, denom: 3) == 1_000_000_000
          && CameraHostNanos.nanos(ticks: 0, numer: 125, denom: 3) == 0
          && CameraHostNanos.nanos(ticks: 3, numer: 1, denom: 1) == 3
          && CameraHostNanos.nanos(ticks: 1, numer: 0, denom: 3) == 0
      }),
      ("host nanos refuses overflow and handles bad denom", {
        CameraHostNanos.nanos(ticks: .max, numer: 125, denom: 3) == .max
          && CameraHostNanos.nanos(ticks: 5, numer: 1, denom: 0) == 5
      }),
      ("device catalog dedupes, keeps order and marks default", {
        let devices = [
          CameraDeviceDescriptor(id: "builtin", name: "FaceTime HD Camera", isDefault: false),
          CameraDeviceDescriptor(id: "usb", name: "USB Camera", isDefault: false),
          CameraDeviceDescriptor(id: "builtin", name: "Duplicate", isDefault: true),
        ]
        let list = CameraDeviceList.build(from: devices, defaultId: "usb")
        guard list.devices.map(\.id) == ["builtin", "usb"], list.defaultId == "usb" else { return false }
        return list.devices.map(\.isDefault) == [false, true]
      }),
      ("device catalog falls back to first device as default", {
        let list = CameraDeviceList.build(
          from: [
            CameraDeviceDescriptor(id: "a", name: "A", isDefault: false),
            CameraDeviceDescriptor(id: "b", name: "B", isDefault: true),
          ],
          defaultId: "missing")
        return list.defaultId == "b" && list.devices.first(where: { $0.isDefault })?.id == "b"
      }),
      ("device resolver prefers stable id over duplicate name", {
        let list = CameraDeviceList.build(
          from: [
            CameraDeviceDescriptor(id: "id-1", name: "Same", isDefault: false),
            CameraDeviceDescriptor(id: "id-2", name: "Same", isDefault: true),
          ],
          defaultId: "id-2")
        return list.resolve(choice: "id-1")?.id == "id-1"
          && list.resolve(choice: "default")?.id == "id-2"
          && list.resolve(choice: "Same")?.id == "id-1"
          && list.resolve(choice: "none") == nil
          && list.resolve(choice: "") == nil
          && list.resolve(choice: "missing") == nil
      }),
      ("device listing uses null default when unauthorized", {
        let list = CameraDeviceList.build(from: [], defaultId: nil)
        let json = list.listing(authorization: .notDetermined)
        guard JSONSerialization.isValidJSONObject(json),
          let data = try? JSONSerialization.data(withJSONObject: json, options: [.sortedKeys]),
          let object = try? JSONSerialization.jsonObject(with: data) as? [String: Any]
        else { return false }
        return object["authorization"] as? String == "not-determined"
          && object["default_id"] is NSNull
          && (object["devices"] as? [Any])?.isEmpty == true
      }),
      ("preview gate accepts only the active generation", {
        var gate = CameraPreviewGate()
        let first = gate.activate()
        guard gate.accepts(first), gate.currentToken() == first else { return false }
        _ = gate.deactivate()
        guard !gate.accepts(first), gate.currentToken() == nil else { return false }
        let second = gate.activate()
        return gate.accepts(second) && !gate.accepts(first) && second != first
      }),
      ("wire parser reads each command", {
        guard case .command(let begin) = CameraWireParser.parseCommand(#"{"cmd":"begin","cmd_id":7,"out":"/tmp/camera.mov"}"#),
          begin.cmdId == 7, begin.kind == .begin(out: "/tmp/camera.mov")
        else { return false }
        guard case .command(let enable) = CameraWireParser.parseCommand(#"{"cmd":"enable","cmd_id":8,"device":"default"}"#),
          enable.cmdId == 8, enable.kind == .enable(device: "default")
        else { return false }
        guard case .command(let disable) = CameraWireParser.parseCommand(#"{"cmd":"disable","cmd_id":9}"#),
          disable.kind == .disable
        else { return false }
        guard case .command(let stop) = CameraWireParser.parseCommand(#"{"cmd":"stop","cmd_id":10}"#),
          stop.kind == .stop
        else { return false }
        guard case .command(let cancel) = CameraWireParser.parseCommand(#"{"cmd":"cancel","cmd_id":11}"#),
          cancel.kind == .cancel
        else { return false }
        return true
      }),
      ("wire parser rejects malformed and invalid command ids", {
        let bad = [
          "",
          "not json",
          #"{"cmd":"stop"}"#,
          #"{"cmd":"stop","cmd_id":true}"#,
          #"{"cmd":"stop","cmd_id":-1}"#,
          #"{"cmd":"stop","cmd_id":1.5}"#,
          #"{"cmd":"stop","cmd_id":"1"}"#,
          #"{"cmd":"unknown","cmd_id":1}"#,
          #"{"cmd":"begin","cmd_id":1,"out":""}"#,
          #"{"cmd":"enable","cmd_id":1,"device":""}"#,
        ]
        for line in bad {
          guard case .invalid = CameraWireParser.parseCommand(line) else { return false }
        }
        guard case .invalid(let id, let code) = CameraWireParser.parseCommand(#"{"cmd":"begin","cmd_id":4,"out":""}"#) else {
          return false
        }
        return id == 4 && code == .invalidOutput
      }),
      ("camera usage metadata requires a non-empty string", {
        !CameraUsage.hasUsageDescription(nil)
          && !CameraUsage.hasUsageDescription(NSNull())
          && !CameraUsage.hasUsageDescription("")
          && !CameraUsage.hasUsageDescription(" \n\t")
          && !CameraUsage.hasUsageDescription(42)
          && CameraUsage.hasUsageDescription("Record the camera overlay.")
      }),
      ("production camera listing fails closed without usage metadata", {
        CameraSyntheticTests.listingGuards()
      }),
      ("production worker starts without touching permissions", {
        CameraSyntheticTests.workerStartIsPassive()
      }),
      ("production enable fails closed without usage metadata", {
        CameraSyntheticTests.enableWithoutUsageMetadata()
      }),
      ("production disabled permissions report without prompting", {
        CameraSyntheticTests.deniedPermissionsReportWithoutPrompt()
      }),
      ("production explicit enable prompts and reports grant or denial", {
        CameraSyntheticTests.explicitEnablePrompt()
      }),
      ("production pending authorization cancels on disable, stop and cancel", {
        CameraSyntheticTests.pendingAuthorizationCancels()
      }),
      ("production enable, disable, re-enable and disconnect keep host times", {
        CameraSyntheticTests.enableDisableReenableAndDisconnect()
      }),
      ("production begin while off stops empty and cancel discards", {
        CameraSyntheticTests.beginWhileOffAndCancel()
      }),
      ("production start failure reports code and stays off", {
        CameraSyntheticTests.startFailureStaysOff()
      }),
      ("wire ack and track objects are valid JSON with nulls", {
        let emptyTrack = CameraWireFields.track(
          path: nil, firstHostNs: nil, spans: [], frameCount: 0, width: nil, height: nil, droppedFrames: 2)
        let fullTrack = CameraWireFields.track(
          path: "/tmp/camera.mov",
          firstHostNs: 123,
          spans: [CameraActiveSpan(startNs: 123, endNs: 456)],
          frameCount: 3,
          width: 640,
          height: 480,
          droppedFrames: 0)
        let ack = CameraWireFields.ack(cmdId: 1, ok: true, [
          "state": "finished",
          "track": emptyTrack,
        ])
        let error = CameraWireFields.error(cmdId: 2, code: .permissionDenied)
        let state = CameraWireFields.state(
          on: false,
          reason: "disconnected",
          deviceId: "id",
          deviceName: "Camera",
          spanEndNs: 999,
          code: nil)
        guard JSONSerialization.isValidJSONObject(emptyTrack),
          JSONSerialization.isValidJSONObject(fullTrack),
          JSONSerialization.isValidJSONObject(ack),
          JSONSerialization.isValidJSONObject(error),
          JSONSerialization.isValidJSONObject(state)
        else { return false }
        guard let emptyData = try? JSONSerialization.data(withJSONObject: emptyTrack, options: [.sortedKeys]),
          let emptyObject = try? JSONSerialization.jsonObject(with: emptyData) as? [String: Any],
          let fullData = try? JSONSerialization.data(withJSONObject: fullTrack, options: [.sortedKeys]),
          let fullObject = try? JSONSerialization.jsonObject(with: fullData) as? [String: Any],
          let errorData = try? JSONSerialization.data(withJSONObject: error, options: [.sortedKeys]),
          let errorObject = try? JSONSerialization.jsonObject(with: errorData) as? [String: Any]
        else { return false }
        let spans = fullObject["active_spans"] as? [[String: Any]]
        let firstSpan = spans?.first
        let firstStart = (firstSpan?["start_ns"] as? NSNumber)?.uint64Value
        let firstEnd = (firstSpan?["end_ns"] as? NSNumber)?.uint64Value
        return emptyObject["path"] is NSNull
          && emptyObject["first_host_ns"] is NSNull
          && (emptyObject["active_spans"] as? [Any])?.isEmpty == true
          && fullObject["path"] as? String == "/tmp/camera.mov"
          && (fullObject["first_host_ns"] as? NSNumber)?.uint64Value == 123
          && firstStart == 123
          && firstEnd == 456
          && errorObject["ok"] as? Bool == false
          && errorObject["code"] as? String == "permission_denied"
      }),
    ]
    var failures = 0
    for (name, test) in cases {
      if !test() {
        failures += 1
        FileHandle.standardError.write(Data("FAIL: \(name)\n".utf8))
      }
    }
    FileHandle.standardOutput.write(Data("camera synthetic tests: \(cases.count - failures)/\(cases.count) passed\n".utf8))
    return failures == 0 ? 0 : 1
  }

  private static func uint(_ value: Any?) -> UInt64? {
    if let number = value as? NSNumber { return number.uint64Value }
    if let value = value as? UInt64 { return value }
    return nil
  }

  private static func bool(_ event: [String: Any], _ key: String) -> Bool? {
    if let value = event[key] as? Bool { return value }
    if let number = event[key] as? NSNumber { return number.boolValue }
    return nil
  }

  private static func isNull(_ value: Any?) -> Bool {
    guard let value else { return false }
    return value is NSNull
  }

  private static func tempMoviePath() -> String {
    FileManager.default.temporaryDirectory
      .appendingPathComponent("hex-camera-synthetic-\(UUID().uuidString).mov").path
  }

  private static func listingGuards() -> Bool {
    var touched = false
    let empty = CameraDeviceList.build(from: [], defaultId: nil)
    let missing = Camera.deviceListing(
      usageDescription: nil,
      authorizationStatus: {
        touched = true
        return .authorized
      },
      authorizedList: {
        touched = true
        return empty
      })
    guard !touched, missing["authorization"] as? String == "unknown",
      isNull(missing["default_id"]), (missing["devices"] as? [Any])?.isEmpty == true
    else { return false }
    let blank = Camera.deviceListing(
      usageDescription: "   ",
      authorizationStatus: {
        touched = true
        return .authorized
      },
      authorizedList: {
        touched = true
        return empty
      })
    guard !touched, blank["authorization"] as? String == "unknown" else { return false }
    let pending = Camera.deviceListing(
      usageDescription: "Show the camera overlay.",
      authorizationStatus: { .notDetermined },
      authorizedList: {
        touched = true
        return empty
      })
    guard !touched, pending["authorization"] as? String == "not-determined",
      isNull(pending["default_id"]), (pending["devices"] as? [Any])?.isEmpty == true
    else { return false }
    let authorized = CameraDeviceList.build(
      from: [CameraDeviceDescriptor(id: "camera-1", name: "Studio Camera", isDefault: true)],
      defaultId: "camera-1")
    let listed = Camera.deviceListing(
      usageDescription: "Show the camera overlay.",
      authorizationStatus: { .authorized },
      authorizedList: { authorized })
    let devices = listed["devices"] as? [[String: Any]]
    return listed["authorization"] as? String == "authorized"
      && listed["default_id"] as? String == "camera-1"
      && devices?.count == 1
      && devices?.first?["id"] as? String == "camera-1"
      && devices?.first?["name"] as? String == "Studio Camera"
      && (devices?.first?["default"] as? Bool) == true
  }

  private static func workerStartIsPassive() -> Bool {
    let harness = SyntheticCameraHarness(usageDescription: false, status: .notDetermined)
    return harness.backend.usageCalls == 0
      && harness.backend.authorizationCalls == 0
      && harness.backend.requestAccessCalls == 0
      && harness.backend.startCalls == 0
      && harness.backend.stopCalls == 0
      && harness.events().isEmpty
      && harness.sink.terminationCount == 0
  }

  private static func enableWithoutUsageMetadata() -> Bool {
    let harness = SyntheticCameraHarness(usageDescription: false, status: .notDetermined)
    harness.send(#"{"cmd":"enable","cmd_id":1,"device":"default"}"#)
    harness.send(#"{"cmd":"disable","cmd_id":2}"#)
    let events = harness.events()
    return events.count == 2
      && uint(events[0]["cmd_id"]) == 1
      && bool(events[0], "ok") == false
      && events[0]["code"] as? String == "permission_unknown"
      && uint(events[1]["cmd_id"]) == 2
      && bool(events[1], "ok") == true
      && bool(events[1], "was_on") == false
      && harness.backend.usageCalls == 1
      && harness.backend.authorizationCalls == 0
      && harness.backend.requestAccessCalls == 0
      && harness.backend.startCalls == 0
      && harness.backend.stopCalls == 0
  }

  private static func deniedPermissionsReportWithoutPrompt() -> Bool {
    for (status, code) in [
      (CameraAuthorization.denied, "permission_denied"),
      (.restricted, "permission_restricted"),
      (.unknown, "permission_unknown"),
    ] {
      let harness = SyntheticCameraHarness(usageDescription: true, status: status)
      harness.send(#"{"cmd":"enable","cmd_id":3,"device":"default"}"#)
      let events = harness.events()
      guard events.count == 1,
        uint(events[0]["cmd_id"]) == 3,
        bool(events[0], "ok") == false,
        events[0]["code"] as? String == code,
        harness.backend.requestAccessCalls == 0,
        harness.backend.startCalls == 0,
        harness.backend.authorizationCalls == 1
      else { return false }
    }
    return true
  }

  private static func explicitEnablePrompt() -> Bool {
    let path = tempMoviePath()
    let harness = SyntheticCameraHarness(usageDescription: true, status: .notDetermined)
    harness.send(#"{"cmd":"begin","cmd_id":1,"out":"\#(path)"}"#)
    let begin = harness.events()
    guard begin.count == 1,
      uint(begin[0]["cmd_id"]) == 1,
      bool(begin[0], "ok") == true,
      begin[0]["state"] as? String == "recording_ready",
      harness.backend.usageCalls == 0,
      harness.backend.authorizationCalls == 0,
      harness.backend.requestAccessCalls == 0,
      harness.backend.startCalls == 0,
      !FileManager.default.fileExists(atPath: path)
    else { return false }
    harness.backend.clock = [111]
    harness.send(#"{"cmd":"enable","cmd_id":2,"device":"default"}"#)
    guard harness.sink.pendingCount == 0,
      harness.backend.requestAccessCalls == 1,
      harness.backend.authorizationCalls == 1
    else { return false }
    harness.backend.status = .authorized
    harness.backend.completeAccess(true)
    let granted = harness.events()
    guard granted.count == 1,
      uint(granted[0]["cmd_id"]) == 2,
      bool(granted[0], "ok") == true,
      granted[0]["state"] as? String == "on",
      granted[0]["device_id"] as? String == "camera-1",
      granted[0]["device_name"] as? String == "Studio Camera",
      uint(granted[0]["span_start_ns"]) == 111,
      bool(granted[0], "already_on") == false,
      harness.backend.startCalls == 1,
      harness.backend.authorizationCalls == 2
    else { return false }
    harness.send(#"{"cmd":"cancel","cmd_id":3}"#)
    let cancelled = harness.events()
    guard cancelled.count == 1,
      uint(cancelled[0]["cmd_id"]) == 3,
      bool(cancelled[0], "ok") == true,
      cancelled[0]["state"] as? String == "discarded",
      harness.backend.stopCalls == 1,
      harness.sink.terminationCount == 1,
      !FileManager.default.fileExists(atPath: path)
    else { return false }

    let denied = SyntheticCameraHarness(usageDescription: true, status: .notDetermined)
    denied.send(#"{"cmd":"enable","cmd_id":4,"device":"default"}"#)
    denied.backend.completeAccess(false)
    let deniedEvents = denied.events()
    return deniedEvents.count == 1
      && uint(deniedEvents[0]["cmd_id"]) == 4
      && bool(deniedEvents[0], "ok") == false
      && deniedEvents[0]["code"] as? String == "permission_denied"
      && denied.backend.startCalls == 0
  }

  private static func pendingAuthorizationCancels() -> Bool {
    let disableHarness = SyntheticCameraHarness(usageDescription: true, status: .notDetermined)
    disableHarness.send(#"{"cmd":"enable","cmd_id":1,"device":"default"}"#)
    guard disableHarness.sink.pendingCount == 0,
      disableHarness.backend.requestAccessCalls == 1
    else { return false }
    disableHarness.send(#"{"cmd":"disable","cmd_id":2}"#)
    let disabled = disableHarness.events()
    guard disabled.count == 2,
      uint(disabled[0]["cmd_id"]) == 1,
      bool(disabled[0], "ok") == false,
      disabled[0]["code"] as? String == "cancelled",
      uint(disabled[1]["cmd_id"]) == 2,
      bool(disabled[1], "ok") == true,
      bool(disabled[1], "was_on") == false,
      disableHarness.backend.startCalls == 0,
      disableHarness.sink.terminationCount == 0
    else { return false }
    disableHarness.backend.completeAccess(true)
    disableHarness.drain()
    guard disableHarness.sink.pendingCount == 0,
      disableHarness.backend.startCalls == 0
    else { return false }

    let stopHarness = SyntheticCameraHarness(usageDescription: true, status: .notDetermined)
    stopHarness.send(#"{"cmd":"enable","cmd_id":3,"device":"default"}"#)
    stopHarness.send(#"{"cmd":"stop","cmd_id":4}"#)
    let stopped = stopHarness.events()
    guard stopped.count == 2,
      uint(stopped[0]["cmd_id"]) == 3,
      stopped[0]["code"] as? String == "cancelled",
      uint(stopped[1]["cmd_id"]) == 4,
      bool(stopped[1], "ok") == true,
      stopped[1]["state"] as? String == "finished",
      let track = stopped[1]["track"] as? [String: Any],
      isNull(track["path"]),
      isNull(track["first_host_ns"]),
      (track["active_spans"] as? [Any])?.isEmpty == true,
      uint(track["frame_count"]) == 0,
      stopHarness.sink.terminationCount == 1,
      stopHarness.backend.startCalls == 0
    else { return false }
    stopHarness.backend.completeAccess(true)
    stopHarness.drain()
    guard stopHarness.sink.pendingCount == 0 else { return false }

    let cancelHarness = SyntheticCameraHarness(usageDescription: true, status: .notDetermined)
    cancelHarness.send(#"{"cmd":"enable","cmd_id":5,"device":"default"}"#)
    cancelHarness.send(#"{"cmd":"cancel","cmd_id":6}"#)
    let cancelled = cancelHarness.events()
    guard cancelled.count == 2,
      uint(cancelled[0]["cmd_id"]) == 5,
      cancelled[0]["code"] as? String == "cancelled",
      uint(cancelled[1]["cmd_id"]) == 6,
      bool(cancelled[1], "ok") == true,
      cancelled[1]["state"] as? String == "discarded",
      cancelHarness.sink.terminationCount == 1,
      cancelHarness.backend.startCalls == 0
    else { return false }
    cancelHarness.backend.completeAccess(true)
    cancelHarness.drain()
    return cancelHarness.sink.pendingCount == 0
  }

  private static func enableDisableReenableAndDisconnect() -> Bool {
    let harness = SyntheticCameraHarness(usageDescription: true, status: .authorized)
    harness.backend.clock = [100, 200, 300, 400, 500, 600, 700]
    harness.send(#"{"cmd":"enable","cmd_id":1,"device":"default"}"#)
    let first = harness.events()
    guard first.count == 1,
      uint(first[0]["cmd_id"]) == 1,
      bool(first[0], "ok") == true,
      first[0]["state"] as? String == "on",
      first[0]["device_id"] as? String == "camera-1",
      first[0]["device_name"] as? String == "Studio Camera",
      uint(first[0]["span_start_ns"]) == 100,
      bool(first[0], "already_on") == false,
      harness.backend.startCalls == 1,
      harness.backend.authorizationCalls == 2
    else { return false }
    harness.send(#"{"cmd":"enable","cmd_id":2,"device":"default"}"#)
    let second = harness.events()
    guard second.count == 1,
      uint(second[0]["cmd_id"]) == 2,
      bool(second[0], "ok") == true,
      bool(second[0], "already_on") == true,
      uint(second[0]["span_start_ns"]) == 100,
      harness.backend.startCalls == 1,
      harness.backend.authorizationCalls == 2
    else { return false }
    harness.send(#"{"cmd":"disable","cmd_id":3}"#)
    let disabled = harness.events()
    guard disabled.count == 1,
      uint(disabled[0]["cmd_id"]) == 3,
      bool(disabled[0], "ok") == true,
      bool(disabled[0], "was_on") == true,
      uint(disabled[0]["span_end_ns"]) == 200,
      harness.backend.stopCalls == 1
    else { return false }
    harness.send(#"{"cmd":"disable","cmd_id":4}"#)
    let alreadyOff = harness.events()
    guard alreadyOff.count == 1,
      uint(alreadyOff[0]["cmd_id"]) == 4,
      bool(alreadyOff[0], "ok") == true,
      bool(alreadyOff[0], "was_on") == false,
      alreadyOff[0]["span_end_ns"] == nil,
      harness.backend.stopCalls == 1
    else { return false }
    harness.send(#"{"cmd":"enable","cmd_id":5,"device":"default"}"#)
    let reenabled = harness.events()
    guard reenabled.count == 1,
      uint(reenabled[0]["cmd_id"]) == 5,
      bool(reenabled[0], "ok") == true,
      bool(reenabled[0], "already_on") == false,
      uint(reenabled[0]["span_start_ns"]) == 300,
      harness.backend.startCalls == 2
    else { return false }
    harness.backend.disconnect()
    let disconnected = harness.events()
    guard disconnected.count == 1,
      disconnected[0]["event"] as? String == "state",
      bool(disconnected[0], "on") == false,
      disconnected[0]["reason"] as? String == "disconnected",
      disconnected[0]["device_id"] as? String == "camera-1",
      disconnected[0]["device_name"] as? String == "Studio Camera",
      uint(disconnected[0]["span_end_ns"]) == 400,
      harness.backend.stopCalls == 2
    else { return false }
    harness.send(#"{"cmd":"disable","cmd_id":6}"#)
    let offAfterDisconnect = harness.events()
    guard offAfterDisconnect.count == 1,
      bool(offAfterDisconnect[0], "was_on") == false
    else { return false }
    harness.send(#"{"cmd":"enable","cmd_id":7,"device":"default"}"#)
    let reenabledAgain = harness.events()
    guard reenabledAgain.count == 1,
      uint(reenabledAgain[0]["span_start_ns"]) == 500,
      harness.backend.startCalls == 3
    else { return false }
    harness.send(#"{"cmd":"stop","cmd_id":8}"#)
    let stopped = harness.events()
    guard stopped.count == 1,
      uint(stopped[0]["cmd_id"]) == 8,
      bool(stopped[0], "ok") == true,
      stopped[0]["state"] as? String == "finished",
      let track = stopped[0]["track"] as? [String: Any],
      isNull(track["path"]),
      uint(track["frame_count"]) == 0,
      harness.backend.stopCalls == 3,
      harness.sink.terminationCount == 1
    else { return false }
    return true
  }

  private static func beginWhileOffAndCancel() -> Bool {
    let path = tempMoviePath()
    let harness = SyntheticCameraHarness(usageDescription: false, status: .notDetermined)
    harness.send(#"{"cmd":"begin","cmd_id":1,"out":"\#(path)"}"#)
    harness.send(#"{"cmd":"disable","cmd_id":2}"#)
    harness.send(#"{"cmd":"stop","cmd_id":3}"#)
    let events = harness.events()
    guard events.count == 3,
      uint(events[0]["cmd_id"]) == 1,
      bool(events[0], "ok") == true,
      events[0]["state"] as? String == "recording_ready",
      uint(events[1]["cmd_id"]) == 2,
      bool(events[1], "was_on") == false,
      uint(events[2]["cmd_id"]) == 3,
      bool(events[2], "ok") == true,
      events[2]["state"] as? String == "finished",
      let track = events[2]["track"] as? [String: Any],
      isNull(track["path"]),
      isNull(track["first_host_ns"]),
      (track["active_spans"] as? [Any])?.isEmpty == true,
      uint(track["frame_count"]) == 0,
      harness.sink.terminationCount == 1,
      harness.backend.usageCalls == 0,
      harness.backend.authorizationCalls == 0,
      harness.backend.requestAccessCalls == 0,
      harness.backend.startCalls == 0,
      !FileManager.default.fileExists(atPath: path)
    else { return false }

    let cancelPath = tempMoviePath()
    let cancelHarness = SyntheticCameraHarness(usageDescription: false, status: .authorized)
    cancelHarness.send(#"{"cmd":"begin","cmd_id":4,"out":"\#(cancelPath)"}"#)
    cancelHarness.send(#"{"cmd":"cancel","cmd_id":5}"#)
    let cancelled = cancelHarness.events()
    return cancelled.count == 2
      && uint(cancelled[0]["cmd_id"]) == 4
      && bool(cancelled[0], "ok") == true
      && uint(cancelled[1]["cmd_id"]) == 5
      && bool(cancelled[1], "ok") == true
      && cancelled[1]["state"] as? String == "discarded"
      && cancelHarness.sink.terminationCount == 1
      && cancelHarness.backend.usageCalls == 0
      && cancelHarness.backend.authorizationCalls == 0
      && cancelHarness.backend.startCalls == 0
      && !FileManager.default.fileExists(atPath: cancelPath)
  }

  private static func startFailureStaysOff() -> Bool {
    let harness = SyntheticCameraHarness(usageDescription: true, status: .authorized)
    harness.backend.failure = .deviceUnavailable
    harness.backend.clock = [50]
    harness.send(#"{"cmd":"enable","cmd_id":1,"device":"default"}"#)
    harness.send(#"{"cmd":"disable","cmd_id":2}"#)
    let events = harness.events()
    return events.count == 2
      && uint(events[0]["cmd_id"]) == 1
      && bool(events[0], "ok") == false
      && events[0]["code"] as? String == "device_unavailable"
      && uint(events[1]["cmd_id"]) == 2
      && bool(events[1], "was_on") == false
      && harness.backend.startCalls == 1
      && harness.backend.stopCalls == 0
  }
}

#endif
