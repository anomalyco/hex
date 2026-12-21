// scrawl-helper: the parts of Scrawl that need Swift-only Apple frameworks.
//
//   scrawl-helper devices                               cabled iPhones/iPads (USB registry) as JSON
//   scrawl-helper mirror --out FILE.mov [--device ID] [--microphone UID --microphone-name NAME | --no-microphone]
//                                                       live mirror window + native recording (JSON lines)
//   scrawl-helper transcribe FILE [--locale ID]          SpeechAnalyzer transcript with word timings
//   scrawl-helper speech-model [--install] [--locale ID] the speech model's status; install it (JSON lines)
//   scrawl-helper frames MOVIE --out-dir DIR (--every MS | --at MS,MS…) [--max-edge PX]
//   scrawl-helper audio MOVIE OUT.wav                   16 kHz mono PCM of every audio track, mixed
//   scrawl-helper preview-audio MOVIE OUT.wav           48 kHz stereo PCM of every audio track, mixed
//   scrawl-helper probe MOVIE                           duration and video size
//   scrawl-helper shrink MOVIE --out FILE.mov|.mp4 [--max-edge PX] [--bitrate BPS | --quality 0-1]
//                        [--fps N] [--from MS --to MS] [--progress]   HEVC copy, same timeline
//   scrawl-helper trim MOVIE --out FILE.mp4 --from MS --to MS
//   scrawl-helper mux MOVIE --out FILE.mp4 [--audio FILE --offset MS]… [--skip-silent]
//   scrawl-helper remix MOVIE --out FILE.mp4 [--audio FILE --offset MS --gain 0…1]…
//   scrawl-helper permissions                           what Scrawl has been granted, as JSON
//   scrawl-helper camera-list                           authorization + normal Mac video devices as JSON (no prompt)
//   scrawl-helper camera [--out FILE.mov]               long-running HUD camera worker, JSON lines on stdin/stdout
//
// Every timestamp in the output is integer milliseconds. Scrawl drives the long-running
// `mirror` command over stdin (`stop`, `cancel`) and reads its events from stdout.

import AppKit
import Foundation

func fail(_ message: String) -> Never {
  FileHandle.standardError.write(Data("scrawl-helper: \(message)\n".utf8))
  exit(1)
}

struct HelperError: LocalizedError {
  let errorDescription: String?
  init(_ message: String) { errorDescription = message }
}

func option(_ name: String, in arguments: [String]) -> String? {
  guard let index = arguments.firstIndex(of: name), index + 1 < arguments.count else { return nil }
  return arguments[index + 1]
}

/// Runs async work from a synchronous entry point, keeping the main queue free for AVFoundation.
func runAsync(_ body: @escaping () async throws -> Void) -> Never {
  Task {
    do {
      try await body()
      exit(0)
    } catch {
      fail(error.localizedDescription)
    }
  }
  dispatchMain()
}

let arguments = Array(CommandLine.arguments.dropFirst())
switch arguments.first {
case "devices":
  emit(Phone.cabled())
case "mirror":
  let preview = arguments.contains("--preview")
  let hidden = arguments.contains("--hidden")
  let out = option("--out", in: arguments).map { URL(filePath: $0) }
  if !preview && out == nil { fail("mirror needs --out FILE.mov or --preview") }
  Mirror.run(
    output: out, previewOnly: preview, hiddenPreview: hidden, deviceID: option("--device", in: arguments),
    microphone: option("--microphone", in: arguments).map { ($0, option("--microphone-name", in: arguments) ?? $0) },
    narration: !arguments.contains("--no-microphone")
  )
case "transcribe":
  guard arguments.count >= 2 else { fail("transcribe needs a file") }
  runAsync { emit(try await Transcriber.transcribe(URL(filePath: arguments[1]), preferred: option("--locale", in: arguments))) }
case "speech-model":
  let install = arguments.contains("--install")
  runAsync { await SpeechModel.run(install: install, preferred: option("--locale", in: arguments)) }
case "frames":
  guard arguments.count >= 2, let dir = option("--out-dir", in: arguments) else {
    fail("frames needs MOVIE --out-dir DIR (--every MS | --at MS,MS…)")
  }
  let maxEdge = option("--max-edge", in: arguments).flatMap(Int.init) ?? 0
  let every = option("--every", in: arguments).flatMap(Int.init)
  let at = option("--at", in: arguments)?.split(separator: ",").compactMap { Int($0) }
  runAsync {
    emit(try await Media.frames(movie: URL(filePath: arguments[1]), outDir: URL(filePath: dir), everyMs: every, atMs: at, maxEdge: maxEdge))
  }
case "audio":
  guard arguments.count >= 3 else { fail("audio needs MOVIE OUT.wav") }
  runAsync { emit(try await Media.exportAudio(movie: URL(filePath: arguments[1]), wav: URL(filePath: arguments[2]))) }
case "preview-audio":
  guard arguments.count >= 3 else { fail("preview-audio needs MOVIE OUT.wav") }
  runAsync { emit(try await PreviewAudio.run(movie: URL(filePath: arguments[1]), wav: URL(filePath: arguments[2]))) }
case "shrink":
  guard arguments.count >= 2, let out = option("--out", in: arguments) else { fail("shrink needs MOVIE --out FILE.mov") }
  let maxEdge = option("--max-edge", in: arguments).flatMap(Int.init) ?? 1600
  let bitRate = option("--bitrate", in: arguments).flatMap(Int.init) ?? 2_500_000
  var options = Media.ShrinkOptions()
  options.quality = option("--quality", in: arguments).flatMap(Double.init)
  options.fps = option("--fps", in: arguments).flatMap(Int.init)
  if let from = option("--from", in: arguments).flatMap(Int.init), let to = option("--to", in: arguments).flatMap(Int.init) {
    options.span = (from, to)
  }
  options.progress = arguments.contains("--progress")
  runAsync {
    emit(try await Media.shrink(movie: URL(filePath: arguments[1]), out: URL(filePath: out), maxEdge: maxEdge, bitRate: bitRate, options: options))
  }
case "trim":
  guard arguments.count >= 2, let out = option("--out", in: arguments),
    let from = option("--from", in: arguments).flatMap(Int.init),
    let to = option("--to", in: arguments).flatMap(Int.init)
  else { fail("trim needs MOVIE --out FILE.mp4 --from MS --to MS") }
  runAsync {
    emit(try await Media.trim(movie: URL(filePath: arguments[1]), out: URL(filePath: out), fromMs: from, toMs: to))
  }
case "mux":
  guard arguments.count >= 2, let out = option("--out", in: arguments) else {
    fail("mux needs MOVIE --out FILE.mp4 [--audio FILE --offset MS]… [--skip-silent]")
  }
  let skipSilent = arguments.contains("--skip-silent")
  var audio: [Mux.Audio] = []
  for (index, argument) in arguments.enumerated() where argument == "--audio" && index + 1 < arguments.count {
    let offset = index + 3 < arguments.count && arguments[index + 2] == "--offset" ? Int(arguments[index + 3]) ?? 0 : 0
    audio.append(Mux.Audio(url: URL(filePath: arguments[index + 1]), offsetMs: offset))
  }
  runAsync { emit(try await Mux.run(movie: URL(filePath: arguments[1]), audio: audio, out: URL(filePath: out), skipSilent: skipSilent)) }
case "remix":
  guard arguments.count >= 2, let out = option("--out", in: arguments) else {
    fail("remix needs MOVIE --out FILE.mp4 [--audio FILE --offset MS --gain 0…1]…")
  }
  var audio: [Mux.Mix] = []
  var index = 2
  while index < arguments.count {
    guard arguments[index] == "--audio" else {
      index += 1
      continue
    }
    guard index + 1 < arguments.count else { fail("remix --audio needs FILE") }
    let file = arguments[index + 1]
    var offset = 0
    var gain: Float?
    index += 2
    while index < arguments.count && arguments[index] != "--audio" {
      if arguments[index] == "--offset" {
        guard index + 1 < arguments.count, let value = Int(arguments[index + 1]) else {
          fail("remix --offset needs an integer")
        }
        offset = value
        index += 2
      } else if arguments[index] == "--gain" {
        guard index + 1 < arguments.count, let value = Float(arguments[index + 1]) else {
          fail("remix --gain needs a number")
        }
        gain = value
        index += 2
      } else {
        index += 1
      }
    }
    guard let value = gain else { fail("remix --audio needs --gain") }
    audio.append(Mux.Mix(url: URL(filePath: file), offsetMs: offset, gain: value))
  }
  runAsync { emit(try await Mux.remix(movie: URL(filePath: arguments[1]), audio: audio, out: URL(filePath: out))) }
case "hud-fx":
  runAsync { emit(try await HudFx.run(arguments: arguments)) }
case "probe":
  guard arguments.count >= 2 else { fail("probe needs MOVIE") }
  runAsync { emit(try await Media.probe(URL(filePath: arguments[1]))) }
case "permissions":
  emit(Permissions.statuses())
case "camera-list":
  Camera.listAndExit()
case "camera":
  Camera.run(output: option("--out", in: arguments).map { URL(filePath: $0) })
default:
  fail("usage: scrawl-helper devices|mirror|transcribe|speech-model|frames|audio|preview-audio|probe|shrink|trim|mux|remix|permissions|camera-list|camera …")
}