---
"@kitlangton/hex": minor
---

`client.streams.create({ sampleFormat })` transcribes your own 16 kHz mono audio live on the running app's dictation model (`/streams`): `pushSamples`, `heartbeat`, `events()` (`ready`, `partial`, `segment`, `final`, `error`, `cancelled`), `finish({ process? })`, and `cancel`, on both the Promise and Effect clients. `dictation.start({ partials: true })` adds `recording.partials`, the text so far. `capabilities()` decodes the optional `streams` and `dictationPartials` flags; older hosts omit them. `events()` throws an `invalid-response` `HexError` when the response closes before `final`, `error`, or `cancelled` (Hex quit, or a newer `events()` call replaced the subscription), so a cut-off transcript is never reported as complete.
