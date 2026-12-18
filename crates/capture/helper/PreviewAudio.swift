import AVFoundation
import Darwin

/// `preview-audio`: every audio track mixed to 48 kHz stereo 16-bit PCM WAV for editor playback.
enum PreviewAudio {
  private static let sampleRate = 48_000
  private static let channels = 2
  private static let bytesPerFrame = 4
  private static let maxPcmBytes = UInt64(UInt32.max) - 36
  private static let chunkBytes = 64 * 1024

  private static func isFile(_ url: URL) -> Bool {
    var isDirectory: ObjCBool = false
    return FileManager.default.fileExists(atPath: url.path, isDirectory: &isDirectory) && !isDirectory.boolValue
  }

  private static func destinationExists(_ url: URL) -> Bool {
    if FileManager.default.fileExists(atPath: url.path) { return true }
    return (try? FileManager.default.destinationOfSymbolicLink(atPath: url.path)) != nil
  }

  static func run(movie: URL, wav: URL) async throws -> [String: Any] {
    guard isFile(movie) else { throw HelperError("The movie is not a file") }
    guard !destinationExists(wav) else { throw HelperError("The audio output already exists") }
    let asset = AVURLAsset(url: movie)
    let tracks: [AVAssetTrack]
    do {
      tracks = try await asset.loadTracks(withMediaType: .audio)
    } catch {
      throw HelperError("Could not read the movie")
    }
    guard !tracks.isEmpty else { throw HelperError("Movie has no audio") }
    let reader: AVAssetReader
    do {
      reader = try AVAssetReader(asset: asset)
    } catch {
      throw HelperError("Could not read the movie")
    }
    let output = AVAssetReaderAudioMixOutput(audioTracks: tracks, audioSettings: [
      AVFormatIDKey: kAudioFormatLinearPCM,
      AVSampleRateKey: sampleRate,
      AVNumberOfChannelsKey: channels,
      AVLinearPCMBitDepthKey: 16,
      AVLinearPCMIsFloatKey: false,
      AVLinearPCMIsBigEndianKey: false,
      AVLinearPCMIsNonInterleaved: false,
    ])
    reader.add(output)
    guard reader.startReading() else { throw HelperError("Could not read audio") }

    let fd = wav.path.withCString { Darwin.open($0, O_WRONLY | O_CREAT | O_EXCL, 0o600) }
    guard fd >= 0 else { throw HelperError("Could not write the preview audio") }
    guard Darwin.fchmod(fd, 0o600) == 0 else {
      _ = Darwin.close(fd)
      try? FileManager.default.removeItem(at: wav)
      throw HelperError("Could not write the preview audio")
    }
    let handle = FileHandle(fileDescriptor: fd, closeOnDealloc: true)
    var completed = false
    defer {
      try? handle.close()
      if !completed { try? FileManager.default.removeItem(at: wav) }
    }

    try handle.write(contentsOf: wavHeader(dataBytes: 0))
    var dataBytes: UInt64 = 0
    var first = true
    while let buffer = output.copyNextSampleBuffer() {
      if first {
        first = false
        let start = CMSampleBufferGetPresentationTimeStamp(buffer).seconds
        if start.isFinite, start > 0 {
          let frames = (start * Double(sampleRate)).rounded(.down)
          guard frames >= 0, frames <= Double(maxPcmBytes / UInt64(bytesPerFrame)) else {
            throw HelperError("The preview audio is too large")
          }
          let padding = UInt64(frames) * UInt64(bytesPerFrame)
          guard padding <= maxPcmBytes - dataBytes else {
            throw HelperError("The preview audio is too large")
          }
          try writeSilence(to: handle, bytes: padding)
          dataBytes += padding
        }
      }
      guard let block = CMSampleBufferGetDataBuffer(buffer) else { continue }
      try writeBlock(block, to: handle, dataBytes: &dataBytes)
    }
    if reader.status == .failed { throw HelperError("Audio export failed") }
    try handle.seek(toOffset: 0)
    try handle.write(contentsOf: wavHeader(dataBytes: dataBytes))
    try handle.synchronize()
    completed = true
    return [
      "path": wav.path,
      "samples": Int(dataBytes / 2),
      "durationMs": Int(dataBytes / UInt64(sampleRate * channels * 2 / 1000)),
    ]
  }

  private static func writeSilence(to handle: FileHandle, bytes: UInt64) throws {
    guard bytes > 0 else { return }
    let zeros = Data(count: chunkBytes)
    var remaining = bytes
    while remaining > 0 {
      let count = Int(min(remaining, UInt64(zeros.count)))
      let chunk = count == zeros.count ? zeros : Data(zeros.prefix(count))
      try handle.write(contentsOf: chunk)
      remaining -= UInt64(count)
    }
  }

  private static func writeBlock(_ block: CMBlockBuffer, to handle: FileHandle, dataBytes: inout UInt64) throws {
    let length = CMBlockBufferGetDataLength(block)
    guard length >= 0, length % bytesPerFrame == 0 else {
      throw HelperError("Audio export failed")
    }
    let blockBytes = UInt64(length)
    guard blockBytes <= maxPcmBytes - dataBytes else {
      throw HelperError("The preview audio is too large")
    }
    var offset = 0
    while offset < length {
      let count = min(chunkBytes, length - offset)
      var chunk = Data(count: count)
      let status = chunk.withUnsafeMutableBytes { raw in
        CMBlockBufferCopyDataBytes(block, atOffset: offset, dataLength: count, destination: raw.baseAddress!)
      }
      guard status == 0 else { throw HelperError("Audio export failed") }
      try handle.write(contentsOf: chunk)
      offset += count
    }
    dataBytes += blockBytes
  }

  static func wav48kStereo(_ pcm: Data) -> Data {
    let bytes = UInt64(pcm.count)
    var out = wavHeader(dataBytes: bytes)
    out.append(pcm)
    return out
  }

  private static func wavHeader(dataBytes: UInt64) -> Data {
    let dataSize = UInt32(dataBytes)
    let riffSize = UInt32(36 + dataBytes)
    var out = Data(capacity: 44)
    func u32(_ v: UInt32) { withUnsafeBytes(of: v.littleEndian) { out.append(contentsOf: $0) } }
    func u16(_ v: UInt16) { withUnsafeBytes(of: v.littleEndian) { out.append(contentsOf: $0) } }
    out.append(contentsOf: Array("RIFF".utf8)); u32(riffSize)
    out.append(contentsOf: Array("WAVE".utf8))
    out.append(contentsOf: Array("fmt ".utf8)); u32(16); u16(1); u16(UInt16(channels)); u32(UInt32(sampleRate)); u32(UInt32(sampleRate * channels * 2)); u16(UInt16(bytesPerFrame)); u16(16)
    out.append(contentsOf: Array("data".utf8)); u32(dataSize)
    return out
  }
}
