import CoreFoundation
import Foundation

/// Writes one JSON line to standard output; shared by every helper command.
func emit(_ object: Any) {
  guard let data = try? JSONSerialization.data(withJSONObject: object, options: [.sortedKeys, .withoutEscapingSlashes]) else { return }
  FileHandle.standardOutput.write(data + Data("\n".utf8))
}

enum CameraCommandKind: Equatable {
  case begin(out: String)
  case enable(device: String)
  case disable
  case stop
  case cancel
}

struct CameraCommand: Equatable {
  let cmdId: UInt64
  let kind: CameraCommandKind
}

enum CameraParsedCommand: Equatable {
  case command(CameraCommand)
  case invalid(cmdId: UInt64?, code: CameraErrorCode)
}

/// JSON-lines input parser for the long-running `camera` helper command.
/// Every command needs a non-negative integer `cmd_id`; booleans and floats
/// are not command ids.
enum CameraWireParser {
  static func parseCommand(_ line: String) -> CameraParsedCommand {
    guard let data = line.data(using: .utf8),
      let object = try? JSONSerialization.jsonObject(with: data),
      let fields = object as? [String: Any]
    else {
      return .invalid(cmdId: nil, code: .invalidCommand)
    }
    guard let cmdId = parseUInt64(fields["cmd_id"]) else {
      return .invalid(cmdId: nil, code: .invalidCommand)
    }
    guard let cmd = fields["cmd"] as? String else {
      return .invalid(cmdId: cmdId, code: .invalidCommand)
    }
    switch cmd {
    case "begin":
      guard let out = fields["out"] as? String, !out.isEmpty else {
        return .invalid(cmdId: cmdId, code: .invalidOutput)
      }
      return .command(CameraCommand(cmdId: cmdId, kind: .begin(out: out)))
    case "enable":
      guard let device = fields["device"] as? String, !device.isEmpty else {
        return .invalid(cmdId: cmdId, code: .invalidCommand)
      }
      return .command(CameraCommand(cmdId: cmdId, kind: .enable(device: device)))
    case "disable":
      return .command(CameraCommand(cmdId: cmdId, kind: .disable))
    case "stop":
      return .command(CameraCommand(cmdId: cmdId, kind: .stop))
    case "cancel":
      return .command(CameraCommand(cmdId: cmdId, kind: .cancel))
    default:
      return .invalid(cmdId: cmdId, code: .invalidCommand)
    }
  }

  static func parseUInt64(_ value: Any?) -> UInt64? {
    guard let number = value as? NSNumber, CFGetTypeID(number) != CFBooleanGetTypeID() else {
      return nil
    }
    let double = number.doubleValue
    guard double.isFinite, double >= 0, double.rounded(.towardZero) == double else {
      return nil
    }
    let signed = number.int64Value
    guard signed >= 0, Double(signed) == double else { return nil }
    return UInt64(signed)
  }
}

/// Output JSON object builders. Values stay JSON-safe (NSNumber/NSNull) so
/// `emit` and the synthetic tests see the exact same shapes.
enum CameraWireFields {
  static func ack(cmdId: UInt64, ok: Bool, _ extra: [String: Any] = [:]) -> [String: Any] {
    var event: [String: Any] = [
      "event": "ack",
      "cmd_id": NSNumber(value: cmdId),
      "ok": ok,
    ]
    for (key, value) in extra { event[key] = value }
    return event
  }

  static func error(cmdId: UInt64, code: CameraErrorCode) -> [String: Any] {
    ack(cmdId: cmdId, ok: false, ["code": code.rawValue])
  }

  static func uncorrelatedError(code: CameraErrorCode) -> [String: Any] {
    ["event": "error", "code": code.rawValue]
  }

  static func state(
    on: Bool,
    reason: String,
    deviceId: String?,
    deviceName: String?,
    spanEndNs: UInt64?,
    code: CameraErrorCode? = nil
  ) -> [String: Any] {
    var event: [String: Any] = [
      "event": "state",
      "on": on,
      "reason": reason,
    ]
    if let deviceId { event["device_id"] = deviceId }
    if let deviceName { event["device_name"] = deviceName }
    if let spanEndNs { event["span_end_ns"] = NSNumber(value: spanEndNs) }
    if let code { event["code"] = code.rawValue }
    return event
  }

  static func track(
    path: String?,
    firstHostNs: UInt64?,
    spans: [CameraActiveSpan],
    frameCount: UInt64,
    width: UInt32?,
    height: UInt32?,
    droppedFrames: UInt64
  ) -> [String: Any] {
    let pathValue: Any = path.map { $0 as Any } ?? NSNull()
    let firstValue: Any = firstHostNs.map { NSNumber(value: $0) } ?? NSNull()
    let widthValue: Any = width.map { NSNumber(value: $0) } ?? NSNull()
    let heightValue: Any = height.map { NSNumber(value: $0) } ?? NSNull()
    return [
      "path": pathValue,
      "first_host_ns": firstValue,
      "active_spans": spans.map(\.dictionary),
      "frame_count": NSNumber(value: frameCount),
      "width": widthValue,
      "height": heightValue,
      "dropped_frames": NSNumber(value: droppedFrames),
    ]
  }
}
