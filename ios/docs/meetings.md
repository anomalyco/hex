# Meetings (Settings › Labs › Meetings)

Off by default (`MeetingSettings`, App Group key `experiments.meetings`). On, Home gets a
**Meetings** row; while a meeting records or is transcribed, that meeting sits above it, one
tap away. The code is in `HEXMobile/Meetings/`.

```ts
Record → MeetingRecorder            16 kHz mono PCM16 to microphone.wav as it is spoken
Stop   → MeetingTranscriber         dictation's own speech model, a pause-to-pause piece at a time
       → MeetingDiarizer            only with the downloaded speaker labels; who talks when
       → MeetingAlignment           words + voices → lines, Speaker 1… in the order they first speak
       → MeetingFolder              manifest.json · transcript.ndjson · transcript.md
       → MeetingSyncFolder          the same three files to the folder you picked
```

## Recording

One microphone: starting a meeting ends the warm keyboard session, and until the meeting ends
(paused included) dictation says a meeting is recording instead of starting
(`MeetingMicrophoneHold`). It uses Settings › Dictation › Microphone. A call or Siri pauses the
recording and it goes on by itself afterwards, unless you had paused it; a new route restarts the
microphone. The clock counts recorded samples, so pauses are left out of it.

The WAV header is brought up to date every two seconds and at each pause. After a crash the next
launch fits the header to the bytes on disk and shows the meeting as **Interrupted — tap to
transcribe**. The Live Activity (`HexMeetingActivityAttributes`) is separate from dictation's: a
clock, Pause and Stop. Going on after a pause needs Hex in front, because iOS doesn't let an app
start the microphone from the background.

## Transcript

`MeetingChunker` cuts at the quietest moment between 14 and 28 seconds and leaves silent
stretches out. A piece that fails is noted in the manifest's `warnings` and doesn't cost the
rest. Parakeet, Ultra and Apple Speech give each word its time; for the others the words are
spread over their piece by length. If dictation's model can't get ready, Apple's on-device
recognition takes over (iOS 26).

Transcribing goes on in the background for as long as iOS allows, then waits for Hex to return.
**Keep audio** (on by default) keeps the recording, which labelling or transcribing again needs.
Off, it is deleted once the transcript and any speaker labels are done, never before.

## Speaker labels

A 21.6 MB download on request, never in the app: pyannote's Community-1 pipeline in Core ML
(`MeetingDiarizerModel`, to `Application Support/models/`), with no fixed number of speakers.
It runs on the CPU and Neural Engine, not the GPU, which iOS takes from an app in the background.
Without it a transcript is one unlabelled speaker, and **Label speakers** stays on offer while
the audio is there. Tapping a name renames that person on every line.

## Files and sync

`Application Support/meetings/<created_at_ms>-<hex>/`, in the shape desktop Hex reads
(`src/meeting.rs`): everyone but **You** is written on the `system` track, because desktop
calls the whole microphone track You, and a meeting without labels is `imported`. `notes.md`,
`words.json` and `sync.json` stay on the iPhone; the notes also appear in `transcript.md`.

**Sync to your computer** copies to any folder Files can open, through a security-scoped bookmark
and `NSFileCoordinator`, after a transcript, a rename or an edit, and when Hex comes back to the
front. Each file is replaced in one step, the manifest last. The recording goes along only with
**Include audio**; otherwise the copied manifest says the audio was removed. Deleting a meeting on
the iPhone leaves its copy. Hex has no server in this.

## Simulator scenes

`--snap-state meetings-<name>`: `home`, `home-recording`, `home-working`, `list`, `empty`,
`recording`, `recording-notes`, `paused`, `transcribing`, `labeling`, `detail`, `unlabeled`,
`interrupted`, `rename`, `settings`, `settings-download`, `settings-folder`, and `island` (records,
so the Live Activity is up once Hex leaves the screen). `-wide` at the end turns the iPhone on its
side. `meetings-demo` plays a meeting from Record to its synced transcript. The people, the
microphone, the transcript and the voices in them are scripted (`MeetingsFixture`); recording,
alignment, renaming and saving are the app's own code.

`MeetingTests/testRealMeeting` runs the real downloads, speech model and speaker labels over a
recording:
`TEST_RUNNER_HEX_MEETING_WAV=<16 kHz mono WAV> TEST_RUNNER_HEX_MEETING_VOICES=2 xcodebuild test …`.
It is skipped without them, and plays nothing.
