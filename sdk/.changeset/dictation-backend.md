---
"@kitlangton/hex": minor
---

`hex.dictation.start()` reports the backend its capture pinned as
`recording.backend` (`"local"` or `"console"`). A running app whose Speech
model card selects OpenCode Console now transcribes SDK dictation on that
model too: whole-clip, audio-only, cleaned text, no partials, and a finish
that waits out the app's serial Console queue. A host older than the field
decodes as `"local"`, and no start option changes.
