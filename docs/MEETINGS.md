# Meetings on Mac

Open **Meetings…** in the Blood Hex menu bar. Allow **Microphone** for your side and **System audio** for the other side. **Record Now** starts a single recording. **Enable Meetings** also lets Blood Hex detect calls. It asks before recording by default. You can change that choice per app.

While recording, choose **Stop Meeting Recording** in the menu bar or Stop in Meetings. You can dictate during a call. Dictation takes priority on the recognizer while both meeting tracks continue recording.

## Find a recording

Search in Meetings, open a result, then copy the Markdown or reveal the files in Finder. **You** comes from the microphone. **Them** covers the system mix, including other apps playing audio. The recorder doesn't identify individual remote speakers.

The library lives next to the history database. Development builds use `~/.blood-hex-dev/meetings/`. Each folder holds two mono 16 kHz WAV files, `manifest.json`, and a rolling transcript. When transcription finishes, Blood Hex writes `transcript.md` and `transcript.ndjson` and exports a Markdown copy to `Hex Meetings/` by default.

The default retention is **7 days**. On library refresh, expired completed recordings and their Markdown exports move to the Trash. Set retention to **Forever** to keep them. Interrupted recordings stay in the library. You can transcribe their saved WAVs into a new entry.

## Local commands

Run these from a built checkout. `meeting start` and `meeting stop` talk to the running app. Pass the ID returned by Start to avoid stopping a different recording.

```sh
./scripts/ctl.sh meeting status
./scripts/ctl.sh meeting start Design review
./scripts/ctl.sh meeting stop "$id"

.build/blood-hex --meetings list --json
.build/blood-hex --meetings show latest --from 01:00 --to 02:30
.build/blood-hex --meetings show latest --vtt
.build/blood-hex --meetings search "release date"
.build/blood-hex --meetings transcribe-tracks --system system.wav --mic microphone.wav
.build/blood-hex --meetings import recording.wav --title "Design review"
```

Use `--db PATH` for another library. `--no-model` is for synthetic tests only. It substitutes fixture labels for recognized speech.

## Recording regressions

- The first port read from the dictation buffer. With the shortcut up the microphone track was empty, and pressing the shortcut could replay pre-roll. Both tracks now receive their own samples. The first packet is saved immediately, then roughly once per second, at gaps and at Stop.
- The recognizer cancels jobs through a generation number. A separate, high range for meetings could cancel future dictations. All clients now share the counter. After preemption the recorder keeps the interrupted chunk until its own result arrives.
- Two synthetic speakers started at 0 and 4 seconds. Both decoder windows began at zero, which put the shorter reply first. The same speech gate now dates the first and last voiced frames in live and imported audio.
- A second process could mistake a live call for a crash. The recorder holds a file lock until publication. Listing is read-only. If the writer exits before publication, readers report an interruption and keep the playable prefix.

Run `BLOOD_TOOLCHAIN=local .toolchain/blood-0.0.26 test --timeout 100 src/meeting/meeting_tests.blood` for the synthetic cases. For a real call, check that both sides are audible in their respective files, that the first reply follows the question, and that a mid-call dictation pastes once.
