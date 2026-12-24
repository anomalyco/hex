---
"@kitlangton/hex": minor
---

`hex.dictation.start()` reports the backend its capture pinned as
`recording.backend`: `"local"`, `"console"` (OpenCode Console), `"custom"`
(Custom API), `"opencode"` (local OpenCode server), or `"opencode_remote"`
(remote OpenCode server). A running app with Remote Dictation selected
transcribes SDK dictation on that backend too:
whole-clip, audio-only, no partials, and a finish that waits out the app's
serial remote queue without a Hex-imposed deadline. A host older than the field
decodes as `"local"`, and no start option changes.
