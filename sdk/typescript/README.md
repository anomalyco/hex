# HEX TypeScript Client

`@kitlangton/hex` provides local transcription through a native HEX helper, with
Promise and optional Effect APIs. The host application owns recording, microphone
permission, settings, and what happens to the resulting text. HEX owns model
preparation and inference.

The package is ESM-only and requires Node.js `>=20.3.0` or a compatible host
runtime.

**Distribution status:** a bundled native helper is not published yet. Embedded
consumers must currently supply an explicit native command. The examples below
use the HEX executable's `service --embedded` mode; users do not need to launch
the HEX desktop app. This package alone is not yet a turnkey native distribution.

## Promise API

Pass a model to `create()` to get a ready-to-use transcriber:

```ts
import * as Hex from "@kitlangton/hex"

const transcriber = await Hex.create({
  command: ["/path/to/hex-service", "service", "--embedded"],
  model: "parakeet_unified_en",
  language: "en",
  onProgress: console.log,
})

try {
  // WAV is an ArrayBuffer or Uint8Array supplied by your recording code.
  const result = await transcriber.transcribe(wav, {
    signal: abortController.signal,
  })
  console.log(result.transcript, result.durationMs)
} finally {
  await transcriber.close()
}
```

`create({ model })` starts the helper and waits for download (if necessary),
verification, and model loading. Progress can report `downloading`, `verifying`, and
`loading`. Model and language are captured when creation starts; language defaults
to `en`, independently of desktop settings. A failed or cancelled creation closes
the helper before rejecting. The optional creation `signal` covers startup and
preparation, not the returned transcriber's entire lifetime.

Keep the transcriber alive across recordings to reuse its loaded model. It exposes
the bound `model`, `language`, and diagnostic `pid`; audio requests need only WAV
bytes. `transcribe()` never initiates a download. Inference remains bounded by the
native service's admission limits; simultaneous requests can receive a busy error
instead of entering an unbounded client queue.

### Cancellation and ownership

`close()` is idempotent. It closes the helper's stdin lease, waits for graceful
shutdown, then terminates the exact child if it does not exit within the bounded
deadline. Close when the feature or application shuts down, not after every clip.
No model files are deleted.

Cancelling an **in-flight** `transcribe()` closes this transcriber's helper before
rejecting. This is intentional: aborting HTTP alone cannot interrupt native
inference. All other work on that transcriber also ends; create a new transcriber
before the next recording. An already-aborted request is rejected without closing
an otherwise usable transcriber. Ordinary request errors do not close it.

This distinction lets hosts that retain recording resources until cancellation
settles know that native inference has stopped. Cleanup failures remain visible;
they are not reported as successful cancellation. The host owns temporary audio
cleanup and any operation deadline, for example through `AbortSignal.timeout()`.

## Effect API

Effect is an optional peer. Use Effect `>=4.0.0-rc.112 <5.0.0` for this entrypoint;
older v4 betas are not supported. Promise-only consumers do not need Effect and
can adapt the Promise API to their own framework/runtime version.

```ts
import { Effect } from "effect"
import * as Hex from "@kitlangton/hex/effect"

const program = Effect.scoped(Effect.gen(function* () {
  const transcriber = yield* Hex.create({
    command: ["/path/to/hex-service", "service", "--embedded"],
    model: "parakeet_unified_en",
    language: "en",
    onProgress: console.log,
  })

  return yield* transcriber.transcribe(wav)
}))

const result = await Effect.runPromise(program)
```

The scope owns helper cleanup; there is no manual `close()` on the Effect
transcriber. Put that scope around the voice feature's lifetime when reusing the
model. Model preparation is interruptible after bounded helper startup, and
interrupting active transcription waits for helper cleanup even when the owning
scope remains open. Errors are schema-backed tagged failures; a scope finalizer
that cannot close the helper fails as a defect rather than silently leaking it.
The progress callback is synchronous, as in the Promise API.

## Low-Level Client

Existing `create()` calls **without a model** still return `{ pid, client, close }`
in the Promise API and a scoped `{ pid, client }` in the Effect API. This is useful
for catalog browsing and explicit model management:

```ts
const host = await Hex.create({
  command: ["/path/to/hex-service", "service", "--embedded"],
})
try {
  const models = await host.client.models.list()
  await host.client.models.prepare("parakeet_unified_en", {
    language: "en",
    onProgress: console.log,
  })
  const result = await host.client.transcribe({
    audio: { data: wav, contentType: "audio/wav" },
    model: "parakeet_unified_en",
    language: "en",
  })
} finally {
  await host.close()
}
```

The low-level client retains request-only cancellation; callers own helper
shutdown if native work must stop. Effect's low-level `client.models.prepare()`
remains a progress `Stream`. `Hex.layer(options)` still supplies the low-level
`Hex.Service` and owns its helper for the layer scope.

On the running desktop app, `client.transcribe({ ..., process: "global" })`
also asks for the text after your Global mode's output processing (Labs ›
Process API transcripts) and returns it as `processed`. An embedded
`hex-service` installs no processor and answers `processing-unavailable`;
without `process`, results are raw transcripts as before. `capabilities()`
reports `outputProcessing` when the host supports it; older hosts omit it.

With Labs › Timestamps in API transcripts on, the same call takes
`timestamps: "segment" | "word"` and returns the speech model's own times:

```typescript
const result = await client.transcribe({
  audio: { data: wav, contentType: "audio/wav" },
  model: "parakeet_unified_en",
  timestamps: "word",
})
for (const word of result.words ?? []) {
  console.log(word.text, word.startMs, word.endMs) // ms from the clip's start
}
```

`segment` adds `segments`; `word` adds `segments` and `words`. Each is a
`TimedText`: `text`, `startMs`, `endMs`. `"none"` and an absent option send no
parameter, so the response is the untimed one. A model that cannot produce the
level asked for answers `unsupported-timestamps`; the times are never estimated
or cut down from a coarser level, and the Lab being off answers
`timestamps-disabled`. An embedded helper reads the lab from saved settings
once, on its first request, so restart it after turning the lab on; `connect()`
reads the running app's value live.

Use `models.list()` to discover available models rather than treating the exported
`MODEL_IDS` as an availability list. `apple_speech` remains in the public type but
is currently unavailable in the native catalog. The optional `language` argument
to `models.list()` affects readiness metadata, not language filtering; inspect
each model's `languages` and `supportsLanguageDetection` fields. `source` says
where the file comes from: `download`, `hex`, `imported`, or
`found: owner/name@abcdef1` for a model another app downloaded to the Hugging Face
cache, which Hex uses where it is.

## Connect to HEX Desktop

Alternatively, reuse the microphone and engine owned by the running HEX desktop
app through the Promise entrypoint:

```ts
import { connect } from "@kitlangton/hex"

const hex = await connect()
const recording = await hex.dictation.start({ source: "my-app" })

void (async () => {
  for await (const { rmsDb, peakDb } of recording.levels) {
    console.log({ rmsDb, peakDb })
  }
})()

const { transcript, durationMs } = await recording.finish()
```

`connect()` finds the running Hex on macOS, Linux, and Windows. Desktop capture
(`hex.dictation`) works on all three while Hex is listening, with the
microphone the user chose in Hex. A recording never ends the user's shortcut
dictation: starting one while the shortcut records is refused with
`dictation-busy`, and the
shortcut does nothing while yours records. Outside macOS there is no
packaged helper yet; pass `command: ["hex", "service", "--embedded"]` to
`create()` to run an installed Hex as the direct child.

`recording.backend` is the inference backend the capture pinned when it
started: `"local"` for HEX's own model, `"console"` for OpenCode Console,
`"custom"` for a Custom API, `"opencode"` for a local OpenCode server, or
`"opencode_remote"` for a remote OpenCode server, as selected in the running
app's Remote Dictation card. The start request carries no backend: the capture
follows the card exactly as a shortcut does, and a host older than this field
decodes as `"local"`. A remote capture (`"console"`, `"custom"`,
`"opencode"`, or `"opencode_remote"`) is whole-clip and audio-only: HEX
sends the recording, never hotwords or a screenshot, and a later card change
does not affect it. Its text comes from the selected remote backend rather than local
inference, `partials` yields nothing, and `finish()` has no Hex-imposed
deadline: it can wait as long as the app's serial remote queue and the provider
need. A JavaScript runtime's own fetch timeout still applies (for example,
Node's default headers timeout is five minutes); if it aborts, call
`finish()` again to get the eventual result. A remote failure rejects
`finish()` and never falls back to local inference.

Call `recording.cancel()` to discard; Escape doesn't cancel a recording, so the
key stays with your app. If the microphone fails mid-recording, `finish()` on
macOS still transcribes the audio captured before the failure, or rejects with
remote code `microphone-lost` when there was none; on Linux and Windows it
always rejects with `microphone-lost`. Subscribing to `recording.audio` enables a
bounded best-effort mono Float32 PCM tap at `recording.sampleRate`. Desktop capture
never pastes; a local capture returns the local model's raw text, while a
remote capture returns the selected remote backend's transcription.
`capabilities().serviceCapture` distinguishes
desktop capture from the transcription-only helper. The recording handle renews
a ten-second lease with a heartbeat every three seconds; capture expires when
renewal stops. Dropping the handle does not stop the heartbeat: always finish or
cancel explicitly. Its unguessable `ownerToken` scopes capture operations and
observations automatically.

`finish()` is idempotent. A `503 service-capture-busy`, a local capture's
`504 dictation-timeout`, or a transport or caller-runtime failure can be
retried, and calling `finish()` again returns its eventual result. A
`finish()` `409` (such as `dictation-not-active` or `cancelled`) is terminal
for that capture. A `503 shutting-down` or `service-capture-unavailable` is
terminal until the service or capture returns. Hex adds no automatic retry or
resubmission after a failure. The app remembers each start's backend, so an
older remote finish retried after a newer start still waits without a
deadline (for the 16 most recent remote-pinned starts; older starts' records
are evicted and fall back to the 120-second local wait); the result itself is
unchanged.
`cancel()` cannot withdraw a finish already submitted: it rejects with remote
code `dictation-finishing`, and the request still completes. If your client
disconnects or times out, Hex can leave that finish waiter until the capture
answers or the app shuts down; call `finish()` again and do not assume Hex
timed the network request.

Start with `partials: true` to also read the text so far from
`recording.partials` (`{ stable, tentative }`; `stable` won't be revised,
`tentative` may still change, and each one replaces the previous). The host
supports it when `capabilities().dictationPartials` is `true`; otherwise, and
without `partials: true`, the iterable ends without a value (macOS never
provides client partials, so it ends at once). Where the host does stream
partials, a capture pinned to a remote backend still publishes none: the start is
accepted and the recording proceeds, but the iterable ends when the dictation
finishes.

### Live streams

`client.streams` transcribes your own audio live on the running app's loaded
dictation model (`capabilities().streams`; an embedded helper reports `false`
and answers `engine-unavailable`). Push 16 kHz mono samples as you record them:

```ts
const stream = await hex.streams.create({ sampleFormat: "f32le" })

void (async () => {
  for await (const event of stream.events()) {
    if (event.type === "partial") console.log(event.stable, event.tentative)
    if (event.type === "segment") console.log(event.text, event.startMs, event.endMs)
  }
})()

await stream.pushSamples(float32Chunk) // Float32Array for f32le, Int16Array for s16le
const { text, segments, durationMs } = await stream.finish()
```

`pushSamples` also takes raw little-endian bytes of whole samples and splits
large chunks into requests of at most 256 KiB. It copies the samples before it
returns, so an audio callback may reuse its buffer right away. Calls that are
not awaited still send their audio in the order they were made, and
`heartbeat()` and `finish()` go after every push called before them; a failed
push rejects only its own promise. `cancel()` is sent at once, even while a
push or `finish()` is pending. Audio renews the stream's lease
(`leaseMs`, ten seconds); while paused, call `stream.heartbeat()` every few
seconds or the stream ends with `lease-expired`. The handle sends no
heartbeats on its own, so finish or cancel explicitly. `events()` starts with
`ready`, replays every segment so far, and ends after `final`, `error`, or
`cancelled`. If the response closes before one of those (Hex quit, or a newer
`events()` call replaced this subscription), iteration throws an
`invalid-response` `HexError` instead of ending as if complete. Each call
replaces the previous subscription, and an unread
partial is dropped when a newer one arrives. `finish({ process: "global" })`
adds `processed` as `transcribe()` does. The Effect client exposes the same
handle with `events()` as a `Stream`. See
[`docs/streams.md`](https://github.com/anomalyco/hex/blob/dev/docs/streams.md)
for limits, scheduling, and error codes.

## Host Boundary

- Use the SDK in Node or Electron main code, not an untrusted renderer. Expose
  only narrow, validated recording/model operations across the renderer bridge.
- The direct-child helper does not capture microphone audio. Permissions,
  `NSMicrophoneUsageDescription`, the recording indicator, and recording consent
  belong to the host application. Desktop `connect()` instead uses HEX's capture.
- Encode PCM WAV in the host. Do not send compressed recordings such as M4A or
  WebM and label them as WAV. The service accepts 8-192 kHz audio with 1-8 channels,
  subject to a 64 MiB upload limit and separate source-frame and normalized-audio
  budgets. See the [service spec](https://github.com/anomalyco/hex/blob/dev/docs/specs/local-transcription-service.md#wire-protocol-api-2)
  for the exact limits; there is no promise of unlimited clip length.
- Persist the host's model selection in the host, not in HEX desktop preferences.
- Spawn the signed helper directly. Do not use LaunchServices, `open`, or
  `NSWorkspace`. Validate native packaging/signing in the final consuming app.
- Never expose the startup bearer token to renderer or web content. Credentials
  are exchanged over the child pipe and used for authenticated loopback requests.
