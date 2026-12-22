import AVFoundation

/// `mux`/`remix`: a movie with audio files laid in on its clock. The video is copied as it is; the
/// audio files are mixed into one AAC track, each starting `offsetMs` after the movie's start
/// (before it when negative), trimmed to the movie. `mux` keeps the capture defaults; `remix`
/// uses each input's explicit gain.
enum Mux {
  struct Audio {
    let url: URL
    let offsetMs: Int
  }

  struct Mix {
    let url: URL
    let offsetMs: Int
    let gain: Float
  }

  private struct Input {
    let url: URL
    let offsetMs: Int
    let gain: Float?
  }

  private enum Mode: Equatable {
    case mux
    case remix
  }

  /// Any decoded sample at or above this amplitude (about -76 dBFS) makes a track audible.
  /// Matches Hex's previous 5/32768 computer-audio floor so quiet speech and quiet
  /// system audio are never falsely dropped.
  private static let silenceThreshold: Float = Float(5) / 32768.0

  /// Keeps a helper-written movie readable by its owner only, even before the
  /// caller applies its own permissions.
  private static func restrictOwnerOnly(_ url: URL) {
    _ = try? FileManager.default.setAttributes(
      [.posixPermissions: 0o600],
      ofItemAtPath: url.path
    )
  }

  static func run(movie: URL, audio: [Audio], out: URL, skipSilent: Bool = false) async throws -> [String: Any] {
    try await write(
      movie: movie,
      audio: audio.map { Input(url: $0.url, offsetMs: $0.offsetMs, gain: nil) },
      out: out,
      mode: .mux,
      skipSilent: skipSilent
    )
  }

  static func remix(movie: URL, audio: [Mix], out: URL) async throws -> [String: Any] {
    try validate(movie: movie, audio: audio, out: out)
    let temp = temporaryOutput(for: out)
    do {
      var result = try await write(
        movie: movie,
        audio: audio.map { Input(url: $0.url, offsetMs: $0.offsetMs, gain: $0.gain) },
        out: temp,
        mode: .remix,
        skipSilent: false
      )
      guard !destinationExists(out) else { throw HelperError("The output already exists") }
      do {
        try FileManager.default.moveItem(at: temp, to: out)
      } catch {
        throw HelperError("Could not publish the remixed movie")
      }
      restrictOwnerOnly(out)
      result["path"] = out.path
      return result
    } catch {
      try? FileManager.default.removeItem(at: temp)
      if error is HelperError { throw error }
      throw HelperError("Could not create the remixed movie")
    }
  }

  private static func destinationExists(_ url: URL) -> Bool {
    if FileManager.default.fileExists(atPath: url.path) { return true }
    return (try? FileManager.default.destinationOfSymbolicLink(atPath: url.path)) != nil
  }

  private static func temporaryOutput(for out: URL) -> URL {
    let folder = out.deletingLastPathComponent()
    let name = out.lastPathComponent
    while true {
      let candidate = folder.appendingPathComponent(".\(name).remix-\(UUID().uuidString).mp4")
      if !destinationExists(candidate) { return candidate }
    }
  }

  private static func failure(_ mode: Mode, _ message: String, _ error: Error) -> Error {
    if mode == .remix { return HelperError(message) }
    return error
  }

  private static func isFile(_ url: URL) -> Bool {
    var isDirectory: ObjCBool = false
    return FileManager.default.fileExists(atPath: url.path, isDirectory: &isDirectory) && !isDirectory.boolValue
  }

  private static func fileIdentity(_ url: URL) -> String? {
    guard let attributes = try? FileManager.default.attributesOfItem(atPath: url.path),
      let number = attributes[.systemFileNumber] as? NSNumber,
      let system = attributes[.systemNumber] as? NSNumber
    else { return nil }
    return "\(system):\(number)"
  }

  private static func sameFile(_ a: URL, _ b: URL) -> Bool {
    let left = a.standardizedFileURL.resolvingSymlinksInPath().path
    let right = b.standardizedFileURL.resolvingSymlinksInPath().path
    if left == right { return true }
    guard let leftID = fileIdentity(a), let rightID = fileIdentity(b) else { return false }
    return leftID == rightID
  }

  private static func validate(movie: URL, audio: [Mix], out: URL) throws {
    guard isFile(movie) else { throw HelperError("The movie is not a file") }
    guard !destinationExists(out) else { throw HelperError("The output already exists") }
    guard !sameFile(out, movie) else { throw HelperError("The output cannot replace the movie") }
    for input in audio {
      guard input.gain.isFinite && input.gain >= 0 && input.gain <= 1 else {
        throw HelperError("The audio gain is outside 0...1")
      }
      guard input.offsetMs != Int.min else { throw HelperError("The audio offset is out of range") }
      guard isFile(input.url) else { throw HelperError("The audio file is not available") }
      guard !sameFile(out, input.url) else { throw HelperError("The output cannot replace an audio source") }
    }
  }

  private static func write(movie: URL, audio: [Input], out: URL, mode: Mode, skipSilent: Bool) async throws -> [String: Any] {
    let source = AVURLAsset(url: movie)
    let loadedVideo: AVAssetTrack?
    do {
      loadedVideo = try await source.loadTracks(withMediaType: .video).first
    } catch {
      throw failure(mode, "Could not read the movie", error)
    }
    guard let video = loadedVideo else {
      throw HelperError("The movie has no video")
    }
    let duration: CMTime
    do {
      duration = try await source.load(.duration)
    } catch {
      throw failure(mode, "Could not read the movie", error)
    }
    if mode == .remix {
      guard duration.seconds.isFinite && duration.seconds > 0 else {
        throw HelperError("The movie has no duration")
      }
    }
    let composition = AVMutableComposition()
    guard let videoTrack = composition.addMutableTrack(withMediaType: .video, preferredTrackID: kCMPersistentTrackID_Invalid) else {
      throw HelperError("Could not lay out the movie")
    }
    do {
      try videoTrack.insertTimeRange(CMTimeRange(start: .zero, duration: duration), of: video, at: .zero)
    } catch {
      throw failure(mode, "Could not lay out the movie", error)
    }
    var audioTracks: [AVMutableCompositionTrack] = []
    var gains: [Float] = []
    var audibleInputs: [Int] = []
    for (inputIndex, input) in audio.enumerated() {
      let asset = AVURLAsset(url: input.url)
      let loadedTrack: AVAssetTrack?
      if mode == .remix {
        do {
          loadedTrack = try await asset.loadTracks(withMediaType: .audio).first
        } catch {
          throw HelperError("Could not read the audio file")
        }
      } else {
        do {
          loadedTrack = try await asset.loadTracks(withMediaType: .audio).first
        } catch {
          // A corrupt or truncated optional audio candidate is skipped so the
          // remaining valid tracks are still muxed.
          continue
        }
      }
      guard let track = loadedTrack else {
        if mode == .remix { throw HelperError("The audio file has no audio track") }
        continue
      }
      if skipSilent && mode == .mux && !hasAudibleAudio(track: track, asset: asset) {
        continue
      }
      let length: CMTime
      if mode == .remix {
        do {
          length = try await asset.load(.duration)
        } catch {
          throw HelperError("Could not read the audio duration")
        }
      } else {
        do {
          length = try await asset.load(.duration)
        } catch {
          continue
        }
      }
      if mode == .remix {
        guard length.seconds.isFinite && length.seconds > 0 else {
          throw HelperError("The audio file has no duration")
        }
      } else {
        guard length.seconds.isFinite && length.seconds > 0 else { continue }
      }
      let offset = input.offsetMs
      let from: CMTime
      let at: CMTime
      if offset < 0 {
        let magnitude = offset.magnitude
        guard length.seconds.isFinite, length.seconds > 0, Double(magnitude) < length.seconds * 1000.0 else {
          continue
        }
        guard magnitude <= UInt(Int64.max) else { continue }
        from = CMTime(value: CMTimeValue(magnitude), timescale: 1000)
        at = .zero
      } else {
        guard duration.seconds.isFinite, duration.seconds > 0, Double(offset) < duration.seconds * 1000.0 else {
          continue
        }
        from = .zero
        at = CMTime(value: CMTimeValue(offset), timescale: 1000)
      }
      let span = CMTimeMinimum(CMTimeSubtract(length, from), CMTimeSubtract(duration, at))
      guard span > .zero else { continue }
      guard let laid = composition.addMutableTrack(withMediaType: .audio, preferredTrackID: kCMPersistentTrackID_Invalid) else {
        if mode == .remix { throw HelperError("Could not lay out the audio") }
        continue
      }
      do {
        try laid.insertTimeRange(CMTimeRange(start: from, duration: span), of: track, at: at)
      } catch {
        throw failure(mode, "Could not lay out the audio", error)
      }
      audioTracks.append(laid)
      gains.append(input.gain ?? 1.0)
      audibleInputs.append(inputIndex)
    }

    if mode == .mux {
      try? FileManager.default.removeItem(at: out)
    }
    return try await encode(
      composition: composition,
      videoTrack: videoTrack,
      sourceVideo: video,
      duration: duration,
      audioTracks: audioTracks,
      gains: gains,
      audibleInputs: audibleInputs,
      out: out,
      mode: mode
    )
  }

  /// Whether `track` has a decoded sample at or above [`silenceThreshold`], stopping at the
  /// first one. A file that can't be read is kept so the mix decides.
  private static func hasAudibleAudio(track: AVAssetTrack, asset: AVURLAsset) -> Bool {
    guard let reader = try? AVAssetReader(asset: asset) else { return true }
    let output = AVAssetReaderTrackOutput(track: track, outputSettings: [
      AVFormatIDKey: kAudioFormatLinearPCM,
      AVSampleRateKey: 48_000,
      AVNumberOfChannelsKey: 2,
      AVLinearPCMBitDepthKey: 32,
      AVLinearPCMIsFloatKey: true,
      AVLinearPCMIsBigEndianKey: false,
      AVLinearPCMIsNonInterleaved: false,
    ])
    output.alwaysCopiesSampleData = false
    reader.add(output)
    guard reader.startReading() else { return true }
    defer { reader.cancelReading() }
    while let sample = output.copyNextSampleBuffer() {
      guard let block = CMSampleBufferGetDataBuffer(sample) else { continue }
      let length = CMBlockBufferGetDataLength(block)
      guard length >= MemoryLayout<Float>.size else { continue }
      var chunk = Data(count: length)
      let status = chunk.withUnsafeMutableBytes { raw in
        CMBlockBufferCopyDataBytes(block, atOffset: 0, dataLength: length, destination: raw.baseAddress!)
      }
      guard status == kCMBlockBufferNoErr else { return true }
      let audible = chunk.withUnsafeBytes { raw -> Bool in
        let samples = raw.bindMemory(to: Float.self)
        for value in samples where abs(value) >= silenceThreshold {
          return true
        }
        return false
      }
      if audible { return true }
    }
    return reader.status == .failed
  }

  private static func encode(
    composition: AVMutableComposition,
    videoTrack: AVMutableCompositionTrack,
    sourceVideo: AVAssetTrack,
    duration: CMTime,
    audioTracks: [AVMutableCompositionTrack],
    gains: [Float],
    audibleInputs: [Int],
    out: URL,
    mode: Mode
  ) async throws -> [String: Any] {
    let reader: AVAssetReader
    do {
      reader = try AVAssetReader(asset: composition)
    } catch {
      throw failure(mode, "Could not read the movie", error)
    }
    let writer: AVAssetWriter
    do {
      writer = try AVAssetWriter(outputURL: out, fileType: .mp4)
    } catch {
      throw failure(mode, "Could not write the movie", error)
    }
    let videoTimeScale: CMTimeScale
    do {
      videoTimeScale = try await sourceVideo.load(.naturalTimeScale)
    } catch {
      throw failure(mode, "Could not read the movie", error)
    }
    writer.movieTimeScale = videoTimeScale > 0 ? videoTimeScale : duration.timescale
    writer.shouldOptimizeForNetworkUse = true

    let videoOut = AVAssetReaderTrackOutput(track: videoTrack, outputSettings: nil)
    videoOut.alwaysCopiesSampleData = false
    reader.add(videoOut)
    let hint = try await sourceVideo.load(.formatDescriptions).first
    let videoIn = AVAssetWriterInput(mediaType: .video, outputSettings: nil, sourceFormatHint: hint)
    videoIn.transform = try await sourceVideo.load(.preferredTransform)
    videoIn.expectsMediaDataInRealTime = false
    if videoTimeScale > 0 { videoIn.mediaTimeScale = videoTimeScale }
    writer.add(videoIn)

    var pairs: [(AVAssetReaderOutput, AVAssetWriterInput)] = [(videoOut, videoIn)]
    if !audioTracks.isEmpty {
      let audioOut = AVAssetReaderAudioMixOutput(audioTracks: audioTracks, audioSettings: [
        AVFormatIDKey: kAudioFormatLinearPCM,
        AVSampleRateKey: 48_000,
        AVNumberOfChannelsKey: 2,
        AVLinearPCMBitDepthKey: 32,
        AVLinearPCMIsFloatKey: true,
        AVLinearPCMIsBigEndianKey: false,
        AVLinearPCMIsNonInterleaved: false,
      ])
      if mode == .mux {
        if audioTracks.count > 1 {
          // Leave headroom when summing mic + system audio so peaks don't clip.
          let mix = AVMutableAudioMix()
          let gain: Float = 0.72
          mix.inputParameters = audioTracks.map { track in
            let params = AVMutableAudioMixInputParameters(track: track)
            params.setVolume(gain, at: .zero)
            return params
          }
          audioOut.audioMix = mix
        }
      } else {
        let mix = AVMutableAudioMix()
        var parameters: [AVMutableAudioMixInputParameters] = []
        for (track, gain) in zip(audioTracks, gains) {
          let params = AVMutableAudioMixInputParameters(track: track)
          params.setVolume(gain, at: .zero)
          parameters.append(params)
        }
        mix.inputParameters = parameters
        audioOut.audioMix = mix
      }
      reader.add(audioOut)
      var layout = AudioChannelLayout()
      layout.mChannelLayoutTag = kAudioChannelLayoutTag_Stereo
      let audioIn = AVAssetWriterInput(mediaType: .audio, outputSettings: [
        AVFormatIDKey: kAudioFormatMPEG4AAC,
        AVSampleRateKey: 48_000,
        AVNumberOfChannelsKey: 2,
        AVEncoderBitRateKey: 192_000,
        AVChannelLayoutKey: Data(bytes: &layout, count: MemoryLayout<AudioChannelLayout>.size),
      ])
      audioIn.expectsMediaDataInRealTime = false
      writer.add(audioIn)
      pairs.append((audioOut, audioIn))
    }

    guard reader.startReading() else {
      if mode == .remix { throw HelperError("Could not read the movie") }
      throw HelperError(reader.error?.localizedDescription ?? "Could not read the movie")
    }
    let previousUmask = umask(0o077)
    let startedWriting = writer.startWriting()
    umask(previousUmask)
    guard startedWriting else {
      if mode == .remix { throw HelperError("Could not write the movie") }
      throw HelperError(writer.error?.localizedDescription ?? "Could not write the movie")
    }
    writer.startSession(atSourceTime: .zero)
    let copying = DispatchGroup()
    for (index, (output, input)) in pairs.enumerated() {
      copying.enter()
      input.requestMediaDataWhenReady(on: DispatchQueue(label: "mux.\(index)")) {
        while input.isReadyForMoreMediaData {
          guard reader.status == .reading, let buffer = output.copyNextSampleBuffer(), input.append(buffer) else {
            input.markAsFinished()
            copying.leave()
            return
          }
        }
      }
    }
    await withCheckedContinuation { (done: CheckedContinuation<Void, Never>) in
      copying.notify(queue: .global()) { done.resume() }
    }
    if reader.status == .failed {
      writer.cancelWriting()
      if mode == .remix { throw HelperError("Could not read the movie") }
      throw HelperError(reader.error?.localizedDescription ?? "Could not read the movie")
    }
    writer.endSession(atSourceTime: duration)
    await writer.finishWriting()
    if writer.status != .completed {
      if mode == .remix { throw HelperError("Could not write the movie") }
      throw HelperError(writer.error?.localizedDescription ?? "Could not write the movie")
    }
    restrictOwnerOnly(out)
    let written = try await AVURLAsset(url: out).load(.duration)
    guard written.seconds.isFinite && written.seconds > 0 else {
      if mode == .mux { try? FileManager.default.removeItem(at: out) }
      throw HelperError("The muxed movie has no duration")
    }
    if mode == .remix {
      let drift = abs(written.seconds - duration.seconds)
      guard drift < 0.1 else {
        throw HelperError(String(format: "The remixed movie is %.2f s off the movie", drift))
      }
      return [
        "path": out.path,
        "audioTracks": audioTracks.count,
        "durationMs": Int((written.seconds * 1000).rounded()),
      ]
    }
    let (natural, transform) = try await sourceVideo.load(.naturalSize, .preferredTransform)
    let shown = natural.applying(transform)
    return [
      "path": out.path,
      "audioTracks": audioTracks.count,
      "durationMs": Int((written.seconds * 1000).rounded()),
      "width": Int(abs(shown.width).rounded()),
      "height": Int(abs(shown.height).rounded()),
      "audibleInputs": audibleInputs,
    ]
  }
}
