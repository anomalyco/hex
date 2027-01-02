# `hex` control CLI

The control commands drive the one running Hex: start or stop a dictation or a
meeting, change any setting, switch models, open the window, quit, or read its
status. They are meant for agents and scripts as much as people, so every
command takes `--json`, is idempotent, and exits with a stable code.

One command tree (`control::cli`) is compiled on macOS, Linux, and Windows,
and one versioned protocol carries it on every OS through the running Hex's
local API: the owner-only discovery file (`local-api.json`) and the
bearer-authenticated `POST /control` (`local_api`).

On Linux and Windows one shared host (`control::host`) carries out the
commands through each OS's thin adapter (`linux/app`, `windows/rune`); macOS's
host is `macos_rune::control`. A command the running Hex can't do on its OS
answers `unsupported` at runtime (exit 1) instead of being missing from the
CLI; `hex status --json` lists the OS's `capabilities`. Today that is
`screenshot` outside macOS, `typed-text` outside Linux, and the local `model`
tools on macOS.

On Windows a terminal runs `hex` as `hex.com`, a console program that runs
the app's `hex.exe` and waits for it, so commands print, return their exit
code, and can be captured like any other (`docs/windows.md`).

The read-only `hex history` and `hex meetings list|show|chapters|search` commands, and
`hex mcp`, read files rather than the running Hex; see `docs/transcript-cli.md`.
`hex meetings tags add|remove` (Labs › Meeting tags) also work on the files
directly, without the running Hex.

## Commands

```ts
hex
├── status                         what Hex is doing (see Status below)
├── start                          open Hex if it isn't running (macOS Hex.app, else `hex app --hidden`); wait until it answers
├── quit [--force]                 refused while a meeting or dictation is active, or unconfirmed
├── restart [--force]              quit and reopen (opens Hex when it isn't running)
├── dictation start|stop|toggle
│   ├── start --print              (macOS) answer with the transcript when the recording ends
│   ├── stop --print               print the transcript instead of pasting it (below)
│   ├── start|toggle --raw         paste the transcript as heard, skipping the Output steps
│   └── start|toggle --mic <name>  Labs (macOS): record this dictation from that microphone (below)
├── paste-last                     paste the last dictation (Option-Shift-V); refused while recording
├── typed-text                     Labs › Transform typed text (Linux): replace the focused field's text
├── transcribe <file> [--model <id>] [--language L]  print an audio or video file's transcript
├── meetings
│   ├── record [--title T]         as the menu bar's Record Meeting; needs meetings.enabled
│   │                              (busy while the last meeting stops or transcribes)
│   ├── stop                       Stop & Transcribe; unchanged once it is stopping
│   ├── mute|unmute [--id ID]      Labs (macOS): leave the recording's microphone out or bring it back (below)
│   ├── copy-last                  copy the last meeting transcript to the clipboard
│   ├── delete <id>                move a finished meeting's Markdown and recording to the Trash
│   ├── import <file> [--title T] [--started-at TIME]  Labs (macOS): import an audio file as a meeting (below)
│   ├── tags list|add|remove        Labs › Meeting tags: edits the meeting on disk (docs/transcript-cli.md)
│   └── list | show | search       read-only (docs/transcript-cli.md)
├── settings
│   ├── list                       every setting: key, value, kind, choices, writable, about
│   ├── get <key|prefix>           one setting, or every key under a prefix (`meetings`)
│   ├── set <key> <value>
│   └── apply <file|->              a JSON object of key: value, all or none
├── model
│   ├── list                       every model, its languages and size, installed or not
│   ├── use <id> [--language L]    installed models only; never downloads or repairs (L may be en,es: Auto among those, Labs)
│   ├── switch <id> [--language L] switch to an installed model, or download it first
│   ├── install [id] [--language L] download, then switch to it (default: the selected model)
│   ├── cancel                     stop a download or load in progress
│   ├── import <path> [--name N]   check and copy in a GGUF; prints its custom-… id
│   ├── rename <id> <name>         an import's picker name
│   ├── repair <id>                rehash Hex's copy; ready again if it still matches
│   ├── remove <id>                a downloaded model or an import (not the selected model)
│   └── status|devices|check|transcribe <wav>  Linux and Windows, run in this process
├── commands
│   ├── init                       create ~/.config/hex (local, no running Hex needed)
│   └── check                      validate ~/.config/hex/hex.config.ts transformations
├── window
│   ├── show [settings|models|modes|history|meetings]
│   └── hide                       close the window; Hex stays in the menu bar
├── onboarding reset (alias restart)  replay the first run now; every OS (below)
├── history clear --yes            delete every retained dictation
├── vocabulary                     the shared vocabulary
│   ├── list [--json]              every term and its "sounds like" spellings
│   ├── add <term> [--sounds-like a,b]  add a term, or new spellings to an existing one
│   └── remove <term>              any case
├── annotate (alias capture)       Annotate
│   ├── start|stop|cancel|replay|status  record a capture, end or discard it, save the last 15 s, or report
│   ├── list [--limit N]           the newest captures in the captures folder
│   ├── show <capture>             one capture's words, files, and where it went
│   ├── send <capture> [--to <session>] [--always]  send it to an OpenCode session
│   ├── route <capture> [--ask-jev]  what routing sees and decides; sends nothing
│   └── inspect|zoom|frames|skill  Labs: read a capture for a coding agent (off by default)
├── screenshot [--pick]           Labs (macOS): capture the display under the pointer using After capture actions; print the saved path or confirm capture if no file was exported. --pick opens the picker, where the timer can be armed for one shot
├── labs [on|off <feature>]       list Labs features or turn one on/off; edits settings.json
│   └── link <feature>             macOS: print hex://labs/<feature>, the link that opens Hex's Labs page on that lab's group
├── check-for-updates              check for an update now
├── launch-at-login [on|off]       report or change Launch at Login (macOS: installed Hex.app only; Windows Run key; Linux XDG autostart)
├── completions <shell>            print a completion script for hex
└── logs [--process] [-n N] [-f]   tail live.ndjson (or process.log); no running Hex needed
```

`dictation start` locks the recording, as a double tap would: `dictation stop`
or the next shortcut press finishes it, and `dictation cancel` discards it.
A CLI start has no press to judge, so its recording counts as
intentional at once: the start tone plays once the microphone is open, and the
recording behavior (mute or pause media, idle-sleep prevention) and the live
stream start as they do after a held shortcut. A `stop` replies `done` only
when the clip went to transcription; a clip with no audio yet (the microphone
was still opening) or a silent one is dropped with `discarded`, and nothing
shows as transcribing.

`dictation stop --print` stops the recording at once, exactly as `stop`
does, so a following `start` isn't blocked; only this command then waits,
however long the backend takes, for the transcript and writes it to stdout
instead of pasting it. Hex sets no fixed deadline for that wait, so a remote
request may take as long as the provider needs, and a caller's own client or
runtime may give up first. The text gets the same processing as a paste
(global replacements, the mode's corrections, OpenCode rewriting, and
transformations). History keeps it as `printed`, and Paste Last skips it. No
speech (nothing recorded yet, a silent clip, or an empty transcript) exits 4
with code `no-speech` and prints nothing; with nothing recording it refuses
with `not-recording`. A failure prints nothing, exits 1, and never falls back
to pasting. `--print` with `toggle` or `cancel` is a usage error
(exit 2). The command is the same on Linux and Windows, where `hex dictation`
and `hex paste-last` reach the listener's own queue as its shortcut would;
Linux's `hex typed-text` does too.

`dictation start --print` (macOS) records a dictation that belongs to the
command instead of the person's focused app: the command blocks and answers only when the recording ends,
however it ends, with the transcript (`transcript`, exit 0) instead of pasting
or copying it. It starts exactly as `start` does and locks the recording; the
shortcut press that finishes it, `dictation stop`, `dictation toggle`, and a
microphone loss that keeps the audio all hand the text to that command, never
to whatever app has focus. A discarded or silent clip answers `no-speech`
(exit 4), a cancel (`dictation cancel` or the Cancel binding) answers
`failed` (exit 1), and any other end, such as a microphone loss with no kept
audio or suspended shortcuts, answers `failed` too, so the command never
hangs. A printing `start` while the listener already records is refused with
`busy`: it never takes over an active recording or a programmatic capture.
A plain `dictation stop` of a print-only recording answers as any plain stop
does (`done`, or `discarded` for no audio or silence) and the transcript still
goes to the start; `stop --print` of it answers `done` too, and both commands
wait for the one transcript. On Linux and Windows it answers `unsupported`.
The text gets the same
processing as a paste and History keeps it as `printed`, as `stop --print`
does; Paste Last skips it. A printing start waits at most 31 minutes, its
recording cap; if it gives up, the recording stays print-only and is never
pasted. `--raw` is
allowed: the transcript comes back as heard. `--print` with `toggle` or
`cancel` is a usage error (exit 2).

`dictation start --raw` and `toggle --raw` start a dictation that pastes the
transcript as heard, skipping the Output pane's steps, as the Dictate without
processing shortcut (`raw_dictation_hotkey`) does. History keeps it as `raw`,
and Paste Last pastes it. `--raw` with `stop` is a usage error
(exit 2); `stop --print` of a raw dictation prints the transcript as heard.

On macOS 26 or later, dev builds only: `hex labs on translate` enables
**Translate**. Assign its hold shortcut in Hex and choose a target language.
Download both languages under System Settings → General → Language &
Region → Translation Languages.
Hold the shortcut to speak and release to see the original and translation.
Hex uses the dictation model's language, or identifies it from the transcript
when set to Auto. Escape dismisses the result and stops speech. Only Copy
changes the clipboard. Translations stay out of History and Paste Last, and
`dictation stop --print` cannot read them.

`dictation start --mic <name>` and `toggle --mic <name>` (macOS, Labs › Pick
the microphone from the CLI, off by default: `hex labs on dictation-mic`)
record the dictation they start from that connected microphone, without
changing the
saved `microphone` setting: the next dictation records from the saved one
again. The name matches an input as Settings lists it, exactly, then in any
case, then as the only input whose name contains it (`--mic shure` picks
"Shure MV7"). A name that matches nothing answers `not-found` and one that
matches several `invalid-value`; both list the inputs, and nothing records.
The microphone is used as named, like `hex app --device`: never passed over
for being Bluetooth, and a route change doesn't move it while it records. When
another microphone was open, it closes and the named one opens for the
recording, as a press does with the microphone released while idle: the
recording starts and the start tone plays once its first audio arrives. If
the microphone goes away while it records, the recording is lost as with
`--device`. `--mic` combines with `--print` and `--raw`; with `stop` or
`cancel` it is a usage error (exit 2), and a `toggle` that stops ignores it.
A start answers `Recording from <microphone>; …`; an older running Hex
ignores `--mic` and answers without the name. With the lab off it answers
`disabled` and nothing records; on Linux and Windows it answers `unsupported`.

A USB foot pedal can drive dictation two ways. Set the pedal (in its own
software, Karabiner-Elements, or similar) to send a key nothing else uses,
such as F18, and make it the shortcut (`hex settings set dictation_hotkey
f18`): with `shortcut_mode` `hold` the recording lasts while the pedal is
down. To also pick the microphone, turn on the lab and have the pedal run `hex dictation start
--mic <name>` when pressed and `hex dictation stop` when released, or
`hex dictation toggle --mic <name>` on each press.

`dictation cancel` discards the recording in any shortcut mode: nothing is
transcribed, pasted, or saved to History, and dictations already transcribing
finish. With nothing recording it answers `unchanged`. In Toggle mode the
cancel shortcut (`cancel_hotkey`, Escape by default) does the same; on Wayland,
bind `hex dictation cancel` to a key in the desktop instead (#786, #1022).
`meetings cancel` doesn't exist because Hex has no way to discard a
meeting recording.

`onboarding reset` (or `onboarding restart`) opens the window on the
first-run onboarding at once, as on a new install, for trying it again, on
macOS, Linux, and Windows. It removes only the onboarding markers (`onboarding-complete`, `onboarding-step`,
`onboarding-relaunch`) from the data folder. Settings, history, models, and
permissions are untouched, so the run finds them ready: the download passes at
once and the permission step is skipped. Labs' Run setup again row does the
same.

`paste-last` needs a listening Hex (`not-ready` during setup) and is refused
with `busy` while anything records or a shortcut gesture is in progress. The
menu bar's Paste Last Dictation does nothing in that case.

On a Mac, the same command immediately pastes the newest eligible dictation or
Annotate capture. It does not open a picker or send the capture anywhere. Its
reply acknowledges queue admission, not receipt by the focused app.

`typed-text` (Linux) runs the same job as Labs › Transform typed text's
shortcut, for desktops without the shortcuts portal. It needs a listening Hex
and the lab on (`disabled` when it is off), and refuses while Terminal paste
shortcut is on (`disabled`), because its Ctrl+V would become Ctrl+Shift+V. It
sends Ctrl+A and Ctrl+C, so it is not meant for terminals. While a capture
records or finishes, it answers done but the listener drops the job.

`transcribe <file>` prints a recording's transcript to stdout with the
selected dictation model, or the one `--model` names; `--language` picks a
language the model supports. It reads WAV, AIFF, CAF, FLAC, MP3, Ogg (Vorbis
and Opus), WebM/Matroska audio, and MP4/M4A/MOV audio (AAC-LC, HE-AAC, ALAC),
from audio files or a video's soundtrack, decoded in this process with no
external tool. The file is opened and its first audio decoded before anything
else runs, so a file Hex can't read is refused with `unsupported`. A
recording of any length is decoded and sent in pieces of at most 30 seconds,
so Hex holds about one piece rather than the whole file; the pieces' text is
joined with one space.

Each piece goes to the local API's `POST /transcriptions` with that model
named. File transcription and this route always stay local, even while Remote
Dictation is active. With Hex running, that is the app's own API: a piece that short runs
on Hex's dictation engine when it already holds that model, so no second copy
loads and dictation can run between pieces. With Hex stopped, the command
starts its own `hex service --embedded` (the TypeScript SDK's direct child),
uses it for every piece, and ends it on every exit; it never publishes it or
starts a second service beside a running Hex. A model that isn't downloaded
is offered once, `Download <model> (<size>)? [Y/n]`, only when stdin and
stderr are terminals and `--json` is off; yes downloads, verifies, and loads
it, then the piece is tried again. Otherwise the command answers
`model-unavailable` and names `hex model install`.

The service skips silence (a piece the speech detector hears nothing in, once
it is installed, unless a second of it rises clearly over a steady background
noise such as a fan; a stock phrase like "Thank you." decoded from such a piece
is dropped), and only a file with no speech at all answers `no-speech`
(exit 4). stdout carries only the transcript or the `--json` reply (the same
`transcript` status `dictation stop --print` uses); a progress line goes to
stderr only when it is a terminal. Ctrl-C ends the command and its service,
printing nothing, with exit 130. It never pastes, records History, runs mode
processing, or logs the transcript.

`completions <shell>` prints a completion script for `hex` to stdout and
nothing else. The script is
generated at runtime from the same clap definitions every command parses, so
a new command or flag is in it without anyone writing the script out again;
`bash`, `zsh`, `fish`, `elvish`, and `powershell` are the shells.

```sh
hex completions bash > ~/.local/share/bash-completion/completions/hex
mkdir -p ~/.zfunc && hex completions zsh > ~/.zfunc/_hex
hex completions fish > ~/.config/fish/completions/hex.fish
```

For zsh, put `~/.zfunc` on `fpath` before `compinit` runs, in `~/.zshrc`:
`fpath=(~/.zfunc $fpath)`. Elsewhere, write the script into a directory
already on `fpath`.

`model import`, `rename`, `repair`, and `remove` run in this process on every
OS; `hex models` is an alias for `hex model`. An import's id is `custom-` and
the first 16 hex digits of its SHA-256, and every model command takes it. One
that is missing or changed answers `model-unavailable` with the reason.
An import offers the languages its `general.languages` declares (`nb` is
Norwegian Bokmål); a Parakeet whose header carries a language prompt
(`stt.parakeet.prompt.dictionary.locales`) or a GigaAM whose header carries a
language table (`stt.gigaam.language.codes`, GigaAM Multilingual) is given the
selected language.
Importing the same file again rereads what its header declares.
`model list` also looks in the Hugging Face cache and says where each model
comes from (`download`, `hex`, `imported`, or `found: owner/name@abcdef1`); a
compatible file there that isn't a catalog model is listed as `custom-<first 16
hex of its blob>` `(not tested by Hex)`, and `model use` with that id checks it
in full and uses it where it is. `remove` deletes a downloaded catalog model
(or Hex's copy of an import) as the picker's Delete does, and refuses the
selected model; on a found file it only forgets it (see [Speech models](../README.md#speech-models)).
While remote dictation is active, `model list` clears `selected` on the local
entries so it does not star a local model. `model list --json` also gives each model `supports_language_detection`
(it offers `auto`), `accepts_language_hint` (whether the selected language
reaches transcription; `false` for models that transcribe every language they
know whatever is selected), `realtime` (seconds of speech per second of
transcription, `~33x` → `33`; `null` where Hex has no figure, as for imports),
and `architecture` (`parakeet`, `whisper`, `qwen3_asr`, `cohere_asr`,
`cohere_v2`, `gigaam`, `sensevoice`, `granite_speech5_ctc`, or `voxtral`). A
found file Hex hasn't checked reports `null` for the first three and the
architecture its header declares. All four are optional, so a reply from an
older Hex reads without them.

`model use` switches only to a downloaded model and checks it on disk; it never
downloads or repairs one (`model install` does). It changes only the local
`transcription` selection: choosing a local model never turns
`remote_transcription.use_for.dictation` off, and local speech and Remote
Dictation coexist. It keeps that model's own
remembered language, as the menu bar does; `--language`
overrides only the language, and must be one the model supports.
With Labs › Only my languages on, `--language` also takes a comma list such
as `en,es`: the model is set to Auto and `labs.auto_languages` to that list, so
a dictation is transcribed only in those languages. Every listed language must
be one the model supports, and the model's Auto must be one the lab can limit
(Whisper, Qwen3-ASR, and Cohere Transcribe 2 pick among the languages;
Parakeet v3, its kin, Nemotron 3.5, and Granite block alphabets none of them
use);
otherwise it answers `invalid-value`, and with the lab off `disabled`. The
list is shared by every model, and `hex settings set labs.auto_languages
en,es` (or a JSON list; `[]` clears it) sets it alone.

`model switch` asks the running Hex to swap the dictation model and
language with the other choice Labs › Model switch shortcut saved
(`model_switch_other`), exactly as its key does, through the same
installed-only preparation as `model use`. It answers `busy` while Hex
records or has accepted dictation jobs pending, and once the new model loads
both selections are saved together;
a failed preparation keeps the active model and the saved choice. Pressing
the key again, or running it again, swaps back. It never downloads: an other
model that isn't installed answers `not-installed`, a current model that
can't be the saved other choice (Apple Speech) answers `unavailable`, the
selection already running answers `changed: false`, and with the Lab off it
answers `unavailable`.

`vocabulary` edits the shared vocabulary through the
running Hex, which saves settings and reloads them as a window edit would.
Terms match in any case; `add` of a term already listed only merges new
spellings, and replies `changed: false` when there are none.

`quit` and `restart` without `--force` are refused with `busy` when the
listener doesn't answer whether it's recording; no listener, or one waiting for
setup, counts as idle. On Linux a Hex its systemd unit runs restarts through
the unit (after writing this desktop's `session.env`); elsewhere `restart`
waits for the old Hex to drain and exit, then runs `hex start`.

On Linux, an older Hex an update left running (from before `hex` commands
moved to the local API) answers only on its `service.sock`. Every control
command and `hex start` then answer `outdated` (exit 1) instead of
`not-running`, and `hex restart` restarts its systemd unit into the installed
build and waits for it to answer (#915); one not run by the unit has to be
quit from its window or tray.

`model install` with Hex running downloads in the background, as Settings
does; with no Hex running it downloads here (on macOS through an embedded
service, as `hex transcribe` does) and then selects the model, printing progress (the source-install step `hex model
install`). A Hex that starts while the download runs makes the switch instead.
`model status`, `devices`, `check`, and `model transcribe` are local tools on Linux
and Windows and take the selected model unless one is named; macOS answers
`unsupported`.

`start` and `restart` keep the `HEX_*` environment (`HEX_RETAIN_DICTATION_AUDIO`,
`HEX_ENABLE_LLM`, and so on): macOS opens apps without the caller's
environment, so Hex passes each `HEX_*` variable to `open --env`. `start`
takes them from the shell that runs it, `restart` from the running Hex. The
values are never logged.

`annotate` (or its old name `capture`) drives Annotate
in every macOS, Linux, and Windows build; with `capture.enabled` off it refuses with
`feature-off`. On Linux, `list`, `show`, `route`, and `send` run in the
`hex` process itself and `start`, `stop`, and `cancel` are handed to the
running Hex's listener, as is `status`. On Windows every `annotate` command
goes to the running Hex. `capture stop` replies at once with the bundle
path while the words and files are written in the background; `capture replay`
(macOS 27+, Dev Lab `annotate-replay` on) exports the rolling 15 s
`SCClipBufferingOutput` display buffer to `<bundle>/recording.mp4` and replies
with the bundle path while keyframes, clipboard copy, and routing finish on the
same queue (`unsupported` outside macOS 27+, `feature-off` while
`labs.annotate_replay` is off); `capture status`
lists bundles still writing and the last outcome (`last`: `bundle`, `stage`
of `done`, `failed`, or `cancelled`, and for a written bundle `words`, `gaps`,
`missing_transcript` (why it has no words), and `audio_stopped_at_ms` when Hex
had to stop keeping its audio, a streamed capture past its 8 h disk guard or a
failed audio write). A start or replay while two captures
are still writing is refused with `busy`. Every action is idempotent.

`<capture>` is a bundle name (`<id>.hexannotation` or `<id>.scrawl`, the extension
optional), a path, or `latest` (newest readable completed package, not a paste receipt).
`show` reads [both formats](hex-annotation.md) in place. `send` on legacy originals
is refused rather than modifying them. `list`, `show`, and `route` read the captures
folder without needing the listener; `send` needs Annotate on and a listening
Hex. `send` with `--to` takes a session ID; for the newest capture it also
takes a name its route lists, and it acts as the capsule's pick, so the
capsule's Undo follows it. Without `--to` it goes where the capture's route
(its rule, or its first guess) or its last send says. `--always`, for the
newest capture only, also saves a rule sending its site or app there, as the
capsule's ⇧⏎ does. Its reply says what became of it (`Sent to …`,
`Queued for …` when OpenCode didn't answer, which Hex retries). `route` is
what routing sees and decides (`--explain` is accepted); `--ask-jev` asks Jev
again, one network call. An unknown capture is refused with `not-found`.

`inspect`, `zoom`, `frames`, and `skill` are Labs › Agent tools for captures
(`labs.annotate_agent_tools`, off by default; `hex labs on
annotate-agent-tools`). They run in the `hex` process on every OS, with Hex
closed: they only read the bundle and decode its video, never starting a
capture, sending one, or writing a setting. `frames` extracts with `ffmpeg`
from PATH when one is installed, as the engine's own `extract_frames_range`
does. While the lab is off they refuse
with that switch's name. `inspect [<capture>]` prints `summary.md`; `--marks`
prints one line per mark (`#2 ✎② 0:09 circled · m2`), or `No marks`; `--json`
prints `annotation.json` (or legacy `scrawl.json`) pretty, or with `--marks` the marks as a JSON array.
`zoom [<capture>] (--at <M:SS|secs|phrase> | --mark <n|id> [--frame N])
[--span secs] [--frames N] [--full] [--json]` writes a dense sheet of frames around
that moment into `<bundle>/zoom/` and prints its path, `0:09.500 → 0:11.500,
12 frames: #1 0:09.500, …`, and `Said: “…”` when anything was said over the
window; for a mark it prints the mark's line first. `--frames 1` shows the moment itself
(a mark's start) rather than the window's start. `frames [<capture>]
--from <M:SS|secs> --to <M:SS|secs> [--fps 4] [--json]` writes one PNG per frame into
`<bundle>/zoom/range-*/`, clamped to the recording's length and at most 240
frames a call, and prints each path. With `--json`, `zoom` prints one object
(`path`, `from_ms`, `to_ms`, `cells` of `index`/`time_ms`/`time`, `said`, and
`mark` as `inspect --marks --json` gives it or `null`) and `frames` prints
`from_ms`, `to_ms`, `fps`, and `paths`; without it the text is unchanged. `skill` prints the
[`hex-annotate`](../skills/hex-annotate/SKILL.md) skill this Hex ships: the
same guide the Annotate pane's Agents section writes into a coding agent's
folder while Labs › Install agent skill from Annotate is on.

A CLI-started meeting is the same recording the menu bar starts: the menu-bar
state, the recording capsule, and Stop & Transcribe all apply to it.
`meetings record` replies once the recording has started (or after 8 s), and
`meetings stop` replies once the recorder is transcribing or has discarded a
recording with no speech (macOS answers a failure with its error; Linux and
Windows answer a stop that ends without transcribing as done); after 8 s it
answers anyway, and `meeting.state` may still read `stopping`. A stop leaves
the recorder finishing that meeting before it takes another — including a
stop asked while it is still starting — so until then `meeting.state` reads
`stopping` and `record` is refused with `busy` (exit 1), never "Already
recording" or "already starting". Once `meeting.state` is `transcribing`,
`record` is refused the same way, naming the transcription; only `idle`
starts a new recording.

`meetings stop --id <id>` (`meeting-stop` with `"id"`) stops only that
meeting, the id `meeting.id` in `hex status --json` and `hex meetings list
--json` print: a different meeting recording, or one still starting (it has no
id yet), is left running and the stop answers `meeting-mismatch` (exit 1), so a
caller's late stop never ends the next meeting. The recorder checks the id
again when it stops, so a meeting that ends and is followed by another between
the two checks keeps the new one running. Without `--id` it stops
whatever is recording, as before. A `meetings record` reply sent once the
recording has started carries that id as `"id"` (`--json`), ready for
`meetings stop --id`; the reply sent after 8 s without a confirmed recording
has no `"id"`.

`meetings mute` and `meetings unmute` (`meeting-microphone` with `"muted"`
and an optional `"id"`; Labs › Mute the microphone while recording,
`labs.meeting_microphone_mute`, macOS) are the recording capsule's
microphone switch: the recording leaves your microphone out, or takes it
back, while the call's audio keeps recording. `--id` acts only on that
meeting, as for `meetings stop --id`. Either answers at once; `changed` is
false when the microphone was already so. Each recording starts with the
microphone in, and the switch clears when it ends. So a caller never wrongly
believes the microphone is muted, nothing changes and the command exits 1
when the lab is off (`disabled`), Meetings is off (`feature-off`), no meeting
is recording (`not-recording`), the meeting is still starting or is stopping
(`busy`), or another meeting than `--id` records (`meeting-mismatch`). Linux
and Windows answer `disabled`. While a meeting records or stops with the lab
on, `hex status --json` reports `meeting.microphone_muted`.

`meetings delete <id>` is the Meetings pane's Delete, carried out by the
running Hex on every OS: it moves the meeting's exported Markdown, any
separate notes file Hex tracks, and then its recording folder to the Trash,
never removing anything outright, so an open Meetings window drops the row at
its next scan and the files stay recoverable from the Trash. The id is
exactly the one `hex meetings list --json` prints (no prefixes). An unknown
id, or a meeting that is recording, transcribing, writing notes, or waiting for
the final transcript of a run Hex quit during, is refused with its own code
(see Error codes) and exit 1, and nothing moves. It asks no confirmation and
works whether or not Meetings is on, so a caller should ask the person first
and offer the same two-step confirmation the pane does.

`meetings retranscribe <id> [--language L]` (Labs › Transcribe meetings again,
`labs.meeting_retranscribe`) transcribes a finished or failed meeting again
from its saved WAV tracks, in language code `L` (such as `de` or `auto`, one
the dictation model offers) or dictation's language, on the model dictation
has loaded: it runs between dictations and never loads a second copy. It
answers once the run is under way; the Meetings pane shows its progress and
any failure. Nothing changes until it succeeds. The new transcript replaces
the old one, rebuilds speaker names, clears the summary and chapters (a
summary is written again when meetings are summarized automatically), and
rewrites the exported Markdown unless it was edited. A meeting whose final
transcription failed can run too, as its retry: the run publishes its first
transcript, exports the Markdown, keeps its live chapters, and marks it
finished. The old transcript, with its summary and chapters, is kept in the
meeting's `previous/` folder until the meeting expires;
`meetings restore-transcript <id>` swaps the two back, and swapping again
returns the newer one. `--cancel` stops a run under way. It is refused, with
exit 1 and nothing changed, when the lab or Meetings is off (`disabled`), for
an unknown id (`not-found`), while a meeting records, another run is under
way, or Hex is writing the meeting's notes (`busy`), for a meeting that is
neither finished nor failed (`meeting-not-finished`), once its audio is gone
(`meeting-audio-gone`, see Keep audio in Meetings › Settings), for a language
the model doesn't take (`invalid-value`) or a model that isn't installed
(`not-installed`), and, for restore, when nothing was replaced
(`no-previous-transcript`). There is no model override: another model would
need a second copy in memory beside dictation's.

`meetings import <file> [--title T] [--started-at TIME]` (Labs › Import audio
from the command line, `labs.meeting_import_cli`, macOS) hands a WAV, M4A,
MP3, AIFF, or CAF file to the running Hex, which imports it exactly as
Meetings › Import audio… does: decoded, transcribed on the selected speech
model, then summarized and exported to Markdown like any meeting. The CLI
sends the file's full path, so a relative path works from any folder.
`--title` names the meeting instead of the file's name, on one line with its
whitespace collapsed as a rename's is, and notes never rename it. `--started-at` places it in the meetings list, in any form
`hex meetings list --since` reads (`2026-12-17T09:30` is local time); without
it the file's creation time (or, where the filesystem keeps none, its last
change) is used, never later than now. Retention counts from the import, so an old recording never
expires the moment it arrives. It answers once the import is under way, with
the new meeting's id in `"id"` (`--json`) for `hex meetings show <id>`; the
Meetings pane shows any later failure, as for the button. It is refused, with
exit 1 and nothing imported, when the lab is off (`disabled`), when Meetings
is off (`feature-off`), while a meeting records or transcribes or another
import runs (`busy`), when the selected speech model isn't installed
(`not-installed`), for a missing file (`not-found`), and for an unsupported
file or a start time in the future (`invalid-value`). Only one import runs at
a time, so a second command sent while one runs answers `busy` at once. A
symlink keeps its own name, which titles the meeting, and its extension.
Linux and Windows answer `unsupported`.

## `hex dev call-window` (dev builds, macOS)

`hex dev call-window` reads another app's windows through Accessibility and
reports what is there. It exists to measure, before Hex names speakers from a
call app's tiles, what those tiles expose and what a read costs.
It is not a control command and has no `/control` wire form.

Dev builds only: a stable `hex` leaves it out of `hex dev --help` and refuses
it as an unknown command (exit 2), and a stable Hex answers its route with
`404 accessibility-probe-unavailable`. macOS only: Windows and Linux Hex have
no Accessibility client (UI Automation, AT-SPI) to read another app with.

```ts
hex dev call-window
├── dump  (--app <bundle-id> | --pid <pid>) --out <file>   one snapshot of every window's tree, as JSON
└── watch (--app <bundle-id> | --pid <pid>) --out <file>   one JSON line per read, then a summary
    ├── --interval-ms N (250, at least 50)   --duration SECONDS (60, at most 3600)
    ├── --id-prefix P | --class-contains S | --label REGEX   report the elements any of these match
    └── --cue-every SECONDS                  print "Speak now" and mark the moment in the file
both:  --enable-web-accessibility            ask a Chromium or Electron app for its web tree
       --max-nodes N (dump 20000, watch 4000; at most 20000)
       --max-depth N (80; at most 200)       --deadline-ms N (dump 5000, watch 1000; at most 5000)
```

- **Where the read runs.** In the running Hex, on one of its local API workers,
  not in the `hex` command. macOS grants Accessibility to the app; a command
  started from a terminal is judged by that terminal's grant, and one over SSH
  has none. The command posts each read to `POST /dev/accessibility-probe`
  with the same discovery file and bearer token as every other route, and
  writes the reply to the file itself. Hex not running, or not allowed to use
  Accessibility, is an error (exit 1) that says which; nothing prompts.
- **It only reads.** It never clicks, focuses, raises or types, and it reads
  every window the app lists, in front or not. Hex's own window is refused
  (`own-process`).
- **Web content is off until asked.** A Chromium or Electron app (Slack, Teams,
  Chrome, Arc, Brave, Edge) builds its web accessibility tree only when an
  assistive app asks. The command asks only with
  `--enable-web-accessibility`, and only on its first read: that sets
  `AXManualAccessibility` on the app, which changes how it behaves until it
  quits (it keeps computing the tree, and may act as it does for a screen
  reader). Without the flag, a read with no web content says so and names the
  flag. With it, `dump` waits up to 3 s for the tree to appear.
- **Privacy.** The output holds other people's names and on-screen text. It is
  written only to `--out`, created or replaced with mode 0600; a path that is
  a symbolic link is refused. Hex's logs get counts and timings (`pid`,
  elements, elapsed, matches), never the tree, and no event is recorded. A
  password field's value is never asked for, nor anything below it; a value
  over 4,096 characters is not asked for, and other strings keep their first
  512 UTF-16 units.
- **Budgets.** One read asks at most `--max-nodes` elements across all windows,
  breadth first, `--max-depth` levels below a window, for `--deadline-ms`
  (checked between elements), with the Accessibility client's 0.25 s timeout on
  each message. An element costs two messages: its attributes and children
  together, then its value. One read runs at a time (`busy` otherwise).

`dump` writes one JSON object: `time_ms` (Unix), `pid`, `frontmost`,
`elapsed_ms` (the read alone, measured in Hex), `windows`, `nodes` (elements
asked), `unreadable` (elements that did not answer), `cut_short` (the budgets
that stopped it: `nodes`, `depth`, `deadline`; empty for a whole tree),
`web_areas`, `web_nodes` (elements below a web area), and `tree`: each window
as nested elements with `role`, `subrole`, `title`, `description`, `value`,
`dom_id`, `dom_classes` and `children`, empty ones left out.

`watch` writes one line per read, `{"type":"read", …}` with the same fields
but `matches` in place of `tree`: each matching element without its children,
and its `path` (the window's index, then each child's index on the way down,
so an element is below another when its path starts with the other's). A read
that fails after the first is `{"type":"error","code":…}` and is counted;
the first read's failure ends the watch. `--cue-every` adds
`{"type":"cue","time_ms":…}` lines. A read that overruns the interval skips
ticks rather than queueing reads. It ends by printing reads and failures,
median and worst elapsed milliseconds, median element count, reads cut short,
and reads with a match. Ctrl-C ends it without the summary; the lines written
stay.

```sh
hex dev call-window dump --app com.tinyspeck.slackmacgap --enable-web-accessibility --out ~/huddle-tree.json
hex dev call-window watch --app com.tinyspeck.slackmacgap --out ~/huddle-watch.jsonl \
  --duration 120 --interval-ms 100 --cue-every 15 \
  --id-prefix huddle-grid-gridcell- --class-contains active_speaker --label "profile|audio is"
```

## Exit codes

```ts
0  the command ran, or there was nothing to change (`changed: false`)
1  Hex refused or failed it (an error reply), or the transport failed
2  usage error (clap)
3  Hex isn't running (code `not-running`); control commands never launch it
4  `dictation start --print`, `dictation stop --print`, or `hex transcribe` heard no speech (code `no-speech`); nothing printed
130  `hex transcribe` or `hex model install` ended by Ctrl-C; nothing printed
```

A reader that stops early (`hex settings list --json | head`) ends the output
quietly and doesn't change the exit code.

## Transport

The CLI reads the owner-only discovery file
`~/Library/Application Support/hex/local-api.json` (`HEX_APPLICATION_SUPPORT_DIR`
overrides the folder), checks that its pid is alive, and sends one
`POST /control` to `127.0.0.1:<port>` with `Authorization: Bearer <token>`.
The route is on in the desktop apps on macOS, Linux, and Windows, and in
Linux's headless `hex service` (which runs the same app without a window); the
transcription-only `hex service` on macOS and Windows, and `service --embedded`
everywhere, doesn't offer it (`404 control-unavailable`). Linux and Windows
Hex publish the same local API (the discovery file lives in
`~/.local/share/hex` and `%APPDATA%\hex`) and answer `/control` through the
shared `control::host` adapter.

- Request bodies are JSON up to 64 KiB; replies are at most 1 MiB.
- Every command with a fixed wait answers within 10 s (`504
  control-timeout` otherwise); the CLI waits 15 s. `dictation start --print`
  gets 31 min 5 s, its recording cap, and the CLI waits 31 min 10 s.
  `dictation stop --print` has no fixed deadline: the CLI waits until the
  transcript, a failure, or a cancel answers it, so a remote request may take
  as long as the provider needs. A caller's own runtime may impose a limit.
- A waiting `dictation stop --print` runs on its own local API thread rather
  than one of the four connection workers, so `/health` and other routes keep
  answering; a CLI that goes away is answered harmlessly.
- A waiting `dictation start --print` holds one of the local API's four
  connection workers until its recording ends or it hits that cap, even if
  the CLI that asked is killed: it answers a dropped receiver harmlessly,
  never pastes, and frees the worker only then.
- Every answer the app gives is `200` with a `ControlResponse`, refusals
  included. Transport-level failures use HTTP status codes:
  `400 invalid-control-command` (malformed or unknown command),
  `404 control-unavailable` (no control host), `413 control-too-large`,
  `503 control-busy` (too many in flight) or `control-unavailable`, and
  `504 control-timeout`. Bad or missing tokens get `401` like every other
  route.

`hex transcribe` uses that same owner-only discovery file and bearer token
(or, with Hex stopped, the endpoint and token its embedded service prints),
but sends the file one 30 s piece at a time, as 16 kHz mono WAV, to
`POST /transcriptions?model=<id>&language=<code>` with `Content-Type:
audio/wav`. The route answers each piece's transcript
(`{"transcript": "…", "durationMs": …}`) or a code such as
`model-not-ready`, `unsupported-audio`, `queue-full`, or `resource-exhausted`.

## Wire format (version 6)

Requests are flat objects tagged by `command` (kebab-case):

```json
{"version": 6, "command": "meeting-record", "title": "Design sync"}
{"version": 6, "command": "settings-set", "key": "sound_effects", "value": "off"}
{"version": 6, "command": "dictation", "action": "start"}
{"version": 6, "command": "dictation", "action": "start", "print": true}
{"version": 6, "command": "dictation", "action": "stop", "print": true}
```

```ts
status | quit {force} | restart {force}
dictation {action, print?, raw?}                 action: start | stop | toggle | cancel;
                                                 print (start and stop) answers `transcript`
paste-last
typed-text
meeting-record {title?} | meeting-stop {id?} | meeting-copy-last | meeting-delete {id}
meeting-microphone {muted, id?}                  Labs › Mute the microphone while recording; macOS
meeting-retranscribe {id, language?} | meeting-retranscribe-cancel {id} | meeting-restore-transcript {id}
meeting-import {path, title?, started_at_ms?}     path absolute; macOS
settings-get {key?} | settings-set {key, value} | settings-apply {values}
model-list | model-use {model, language?} | model-switch {model, language?} | model-install {model, language?} | model-cancel
window-show {pane?} | window-hide | screenshot {action?}
onboarding-reset
history-clear | check-for-updates | launch-at-login {enabled?}
vocabulary-list | vocabulary-add {term, sounds_like} | vocabulary-remove {term}
scrawl-capture {action}                          action: start | stop | cancel | status; Annotate
scrawl-capture-list {limit?} | scrawl-capture-show {capture}
scrawl-capture-send {capture, to?, always?} | scrawl-capture-route {capture, ask_jev}
```

Optional fields may be left out. `hex start` and `hex logs` are local and have
no wire form. `history-clear` has no confirmation field: the CLI asks for
`--yes` before it sends it. `hex transcribe` also has no `/control` wire form:
it sends the WAV itself to `POST /transcriptions` (see Transport above).

Replies are tagged by `status`:

```json
{"version": 6, "status": "done", "message": "Recording “Design sync”; …", "changed": true,
  "id": "1790000500000-1002"}
{"version": 6, "status": "error", "code": "feature-off", "message": "Meetings are off; …"}
{"version": 6, "status": "settings", "settings": [{"key": "sound_effects", "value": true,
  "kind": "bool", "writable": true, "about": "Play recording and error tones"}]}
{"version": 6, "status": "models", "models": [{"id": "parakeet_v3", "name": "…",
  "languages": ["en", "…"], "size": "…", "installed": true, "selected": true,
  "streams": true, "vocabulary": "bias", "supports_recognition_hints": false,
  "source": "hex", "supports_language_detection": true, "accepts_language_hint": false,
  "realtime": 33.0, "architecture": "parakeet"}]}
{"version": 6, "status": "vocabulary", "entries": [{"term": "OpenCode",
  "sounds_like": ["open code"]}, {"term": "Rune"}]}
{"version": 6, "status": "scrawl-capture", "changed": true, "state": "idle",
  "bundle": "…/captures/1792933491953.scrawl", "elapsed_ms": null,
  "finishing": ["…/captures/1792933491953.scrawl"], "last": null}
{"version": 6, "status": "scrawl-captures", "captures": [{"id": "1792933491953.scrawl",
  "bundle": "…", "created_at_ms": 1792933491953, "duration_ms": 4000, "mode": "window",
  "app": "Brave", "words": 12, "sent_to": {"session": "ses_…", "title": "Hex"},
  "queued": false}]}
{"version": 6, "status": "scrawl-capture-detail", "id": "…", "…": "the list's fields",
  "window_title": "…", "transcript": "…", "note": null, "missing_transcript": null,
  "marks": 2, "keyframes": 3, "video": "…/video.mp4", "audio": null,
  "contact_sheet": "…/contact-sheet.jpg"}
{"version": 6, "status": "scrawl-capture-route", "explanation": "Capture   …"}
{"version": 6, "status": "transcript", "text": "Ship it."}
```

`done.changed` is `false` when the command found things already so ("Already
recording", "The window isn't open"). Setting `kind` is one of `bool`,
`number`, `integer`, `choice` (with `choices`), `text`, `shortcut`, `path`, or
`json`; `value` is `null` for an unset optional setting.

### Status

```json
{
  "version": 6, "status": "status",
  "app_version": "2.3.1", "pid": 31708, "memory_footprint_bytes": 412000000,
  "listener": {"running": true, "status": "Listening"},
  "capture": {"state": "idle", "recording": null, "pending_jobs": 0},
  "meeting": {"state": "recording", "id": "1790000500000-1002", "title": "Design sync",
              "elapsed_seconds": 723},
  "model": {"id": "parakeet_v3", "name": "…", "language": "en", "installed": true,
            "preparing": null, "downloaded_bytes": 0, "error": null,
            "backend": {"kind": "vulkan", "device": "AMD Radeon RX 9060 XT",
                        "crash_fallback": false},
            "fallback": null},
  "remote": {"backend": "console", "model": "gemini-helium",
             "readiness": {"state": "ready"},
             "use_for": {"dictation": true, "annotate": false}},
  "features": {"meetings": true, "release_microphone_while_idle": false,
               "history_retention": "week"},
  "permissions": {"ready": true, "microphone": "ready", "accessibility": "ready",
                  "transcription_model": true},
  "window": {"open": false, "pane": null},
  "update": "current",
  "labs": ["live-text"]
}
```

```ts
listener.status     Enabled | Waiting for setup | No microphone | Stopped (running false)
listener.shortcuts  Wayland portal only: [{"name": "Dictation", "trigger": "Super+D"}], the keys the desktop
                    granted (changed in its settings or not); trigger null when it refused one
capture.state       idle | recording | transcribing | unknown (the listener didn't answer or stopped)
capture.recording   dictation | service | null
meeting.state       idle | starting | recording | stopping | transcribing
                    (stopping: stop was asked and the recorder is finishing that
                    meeting, or the one it was still starting; a new recording
                    can start once it reads idle)
meeting.id          the recording's meeting id while recording or stopping (and, with Labs ›
                    Meeting events for other apps on, while transcribing), else null;
                    older Hex omits it
meeting.started_at_ms  Unix epoch milliseconds the recording started, the same on every poll,
                    while recording or stopping with Labs › Meeting status in the API on;
                    absent otherwise
meeting.microphone_muted  whether the recording leaves the microphone out, while recording or
                    stopping with Labs › Mute the microphone while recording on (macOS);
                    absent otherwise
meeting.transcription  {"transcribed_ms", "total_ms"} while transcribing with Labs › Meeting
                    status in the API on and audio left to read; absent otherwise
model               the saved selection; installed is about that model
model.backend       {"kind", "device", "crash_fallback"} for the model actually loaded, or null before a
                    load and once it unloads; kind is cpu, vulkan, cuda, rocm, metal, or another backend's
                    name, device is the backend's own description (usually the processor name on the CPU), and
                    crash_fallback is true when the GPU crashed twice starting and this launch stays on
                    the CPU. macOS omits it (null)
model.fallback      {"id", "name", "language", "reason": "missing" | "changed" | "labs-off"}, the
                    model Hex runs while the saved one can't, or null
remote              optional object when the Remote dictation lab is on: backend
                    (console | custom | opencode | opencode_remote), model (selected label or null),
                    readiness ({state:"ready"} | {state:"needs_setup", reason: "sign_in_required" |
                    "model_missing" | "invalid_server_url" | "invalid_base_url"} | {state:"blocked",
                    reason: "open_code_processing_disabled"}), and use_for ({dictation, annotate});
                    absent when the lab is off
permissions.*       ready | needs-request | needs-settings | needs-restart
window.pane         settings | modes | history | meetings | …
update              current | checking | available | unavailable
```

`memory_footprint_bytes` is the physical footprint Activity Monitor shows.
When `remote` is present, human `hex status` labels the local line
`Local model` (appending `, unloaded` when the installed local model has no
backend loaded), adds `Remote model` with the model, backend, and readiness
summary, and adds `Use remote` with the active routes (`dictation`,
`annotate`, `dictation, annotate`, or `none`); without `remote`, the upstream `Model` line is
unchanged. `permissions.transcription_model` is about the model Hex runs, the
fallback included, so a missing import with a downloaded fallback is ready;
while remote dictation is active (lab on, backend allowed,
`use_for.dictation` true), it instead reflects `remote_readiness(&settings).is_ready()`
(Console sign-in and selected model, model fields, or a valid `http(s)`
Remote OpenCode URL). `labs` lists the Labs features turned on; older Hex omits it.

### Error codes

```ts
not-running            Hex isn't running (CLI only; exit 3)
outdated               Linux: an older Hex an update left running; run `hex restart` (CLI only)
transport              the request couldn't reach Hex or its reply was unreadable (CLI only)
version-mismatch       this hex speaks another control version; use the running app's hex
unknown-setting        no such key (the message suggests a near match)
read-only              the key can't be set here (the message says where)
invalid-value          the value doesn't parse or is out of range
confirmation-required  clears history; pass --yes
shortcut-in-use        another Hex shortcut already uses that binding
not-found              no such capture (or no readable supported annotation manifest), no meeting with that id,
                       or no connected microphone for `dictation --mic`
meeting-recording      deleting a meeting that is still recording
meeting-mismatch       `meeting-stop` or `meeting-microphone` named an id, but another meeting (or one still
                       starting) is recording; it keeps recording
meeting-transcribing   deleting a meeting that is still transcribing
meeting-notes          deleting a meeting while Hex writes its notes
meeting-final-pending  deleting a meeting that is waiting for its final transcript
                       (Hex quit during it; the next launch finishes it)
meeting-not-finished   `meeting-retranscribe` on a meeting neither finished nor failed,
                       or `meeting-restore-transcript` on one not finished
meeting-audio-gone     `meeting-retranscribe` on a meeting whose WAV tracks are gone
no-previous-transcript `meeting-restore-transcript` with nothing replaced to restore
not-running            `meeting-retranscribe-cancel` with no run for that meeting
unknown-model          no such model id (`hex model list`)
model-unavailable      an imported model that is missing, changed, or behind its Labs toggle,
                       or one `hex transcribe` named that isn't downloaded or ready
not-installed          `model use` on a model that isn't downloaded (`hex model install`)
feature-off            the command needs an opt-in that is off (Meetings)
disabled               a Labs toggle the command needs is off (the message names it)
not-ready              Hex is waiting for setup (permissions or the dictation model)
meeting-active         quit/restart while a meeting records, stops, or transcribes (pass --force)
busy                   something is in progress (recording, a meeting stopping or
                       transcribing, a full queue), or the listener couldn't confirm
                       it's idle
resource-exhausted     a running Hex refused a `hex transcribe` piece as too large or too long
discarded              `stop` dropped the clip: no audio yet, or silent; nothing transcribes
no-speech              `dictation start --print` or `stop --print` heard no speech, or `hex transcribe`'s file had none; nothing printed (exit 4)
not-recording          `dictation stop --print` with nothing recording, or `meeting-microphone`
                       with no meeting recording
unavailable            a part of Hex the command needs isn't available
unsupported            this build or OS can't do it (e.g. restart from a development binary)
failed                 Hex tried and failed (the message has the cause)
internal               reading or saving settings failed
```

## Settings

Keys are dotted paths into `settings.json`. `hex settings list` prints every
key with its kind and description; `hex settings list --json` adds `choices`.
Changes go through the same rules as the window and are saved by the app,
which then reloads them live; an open window adopts the change unless it has
an unsaved edit.

`hex settings apply <file|->` reads one JSON object of key to value and applies
it all or none: undeclared settings keep their values, and dependent keys may
come in any order. `transcription.model` and `transcription.language` are
selected, never downloaded. With Hex running the values are saved and adopted
live as `set`; with it stopped they are written to `settings.json` under the
service lock (Linux), waiting up to 35 s for a Hex that holds it.

On macOS, Windows, and Linux on X11, `keyboard_model_switching.enabled` opts
into switching the shared speech-model picker on keyboard input-source changes.
The JSON setting `keyboard_model_switching.mappings` maps enabled input-source
IDs to a model and a language it supports, for example
`{"com.apple.keylayout.Spanish":{"model":"parakeet_v3","language":"es"}}`.
Source IDs are macOS input-source IDs, Windows keyboard layout handles
(`04190419` for Russian), or X11 XKB layouts (`ru`, `de(neo)`). Omit a source
for "Don't switch"; Apple Speech can't be mapped. Automatic switches load
installed models only; they never download them. A due switch waits while a
dictation or a meeting records, so a call keeps the model it started with.
Enabling or editing the active mapping applies it; launching Hex does not
reapply it. Wayland has no general
protocol for the active layout, so there Hex keeps the settings but does not
observe input-source changes or show these controls.

On macOS and Windows, `labs.app_model_switching` opts into switching the
shared speech-model picker per dictation mode. Each mode, Global included, may
carry `speech`, a model and a language it supports, for example
`{"model":"parakeet_v3","language":"es"}` in
`dictation_processing.default_mode` or `dictation_processing.modes[]`; omit it
for "Don't switch". When the app in front changes, Hex matches the mode by
application, waits 300 ms, then prepares its choice through the same
installed-only path as a manual pick; it never downloads a model and a
dictation or meeting recording holds a due switch until it is idle, so a call
keeps the model it started with. Matching is by application on
both macOS and Windows, and a mode's website rules are ignored, so a mode
chosen only by website never switches. Hex's own window, and a moment with no
app in front, are ignored: they neither schedule nor cancel a switch, so
enabling the lab while Hex is in front applies nothing until you next focus
another app. Editing a mode's choice applies when you next focus an app whose
mode carries it. With keyboard switching also on, the switch that is due
later wins, and an app switch wins a tie in the same tick. Linux does not
support this lab.

- Booleans take `on`/`off`, `true`/`false`, `yes`/`no`, or `1`/`0`.
- Optional settings take `none` to clear them.
- `microphone` takes a device name exactly as Settings lists it, or
  `system-default` (or `none`) to follow the OS default input.
- `avoid_bluetooth_microphone` (default on) makes System default record from
  the built-in microphone, else another wired or USB input, when the OS
  default is a Bluetooth headset, so its audio stays out of call quality (on
  Linux, Hex moves its PipeWire stream off a Bluetooth default source after
  opening it, so the headset may still switch to hands-free mode; see
  [Bluetooth headsets](linux.md#bluetooth-headsets)). A saved microphone and
  `--device` are always used as named.
- Shortcuts take text such as `option`, `right-command`, `option+shift+v`,
  `control+space`, `fn`, `f5`, or `left-option+right-option` (both Options
  held together). `left-` and `right-` apply to shortcuts without a key. On macOS, Windows and X11, `mouse4` and `option+mouse4`
  also work (Mouse 1/2/3 are left/right/middle). Key names resolve on the active keyboard
  layout, the OS's rules for Settings' recorder apply, and a binding another
  Hex shortcut uses is refused with `shortcut-in-use`. `double_tap_only`
  needs a key chord, as in Settings.
- On Linux with `labs.standalone_special_keys` on (`hex labs on
  special-keys`, off by default), a shortcut may use `menu`, `pause`, or
  `scrolllock`, alone or with modifiers, for example
  `hex settings set dictation_hotkey menu` after remapping Caps Lock to Menu.
  Off, they are refused with `invalid-value`, and turning the toggle off puts
  a shortcut on one back to its default. Elsewhere one alone still needs a
  modifier.
- On Windows, `capslock` may be a shortcut alone out of the box, for example
  `hex settings set dictation_hotkey capslock`. Hex keeps the Caps Lock
  presses it records or the shortcut fires on, so the lock does not flip.
  Only `insert`, `home`, `end`, `pageup`, and `pagedown` alone need
  Labs › Special keys alone.
- `second_dictation_hotkey` (unbound by default; `none` clears it) is a
  second shortcut that dictates exactly as `dictation_hotkey` does, such as a
  key on an external keyboard. It acts only while
  `labs.second_dictation_shortcut` is on (`hex labs on
  second-dictation-shortcut`) and shares no key with another shortcut. Linux
  and Windows need a key in it, as every shortcut there does.
- `model_switch_hotkey` (unbound by default; `none` clears it) swaps the
  dictation model and language with `model_switch_other`, and back. It acts
  only while `labs.model_switch_shortcut` is on
  (`hex labs on model-switch-shortcut`) and `model_switch_other` names an
  installed model and language, and shares no key with another shortcut.
  Every OS needs a key in it. Hex never downloads the other model for it:
  while it is missing, the key does nothing and says so.
- `extra_dictation_hotkeys` (macOS, an empty array by default) holds up to
  four more dictation shortcuts, each `{"binding": ..., "mode": ...}`. A row
  acts only while `labs.more_dictation_shortcuts` is on (`hex labs on
  more-dictation-shortcuts`) and shares no key with another active shortcut.
  `mode` is `hold_or_double_tap` (the default), `hold`, `tap`, or `double_tap`;
  `double_tap` needs a binding with a key and otherwise reads as
  `hold_or_double_tap`, except that Labs › Double-tap Option, Command, or Globe also
  allows a binding without one. Turning the Lab off keeps the rows saved.
- `json` settings (modes, extra dictation shortcuts, meeting providers,
  excluded calendars) take the JSON value the file stores.
- `ui_language` takes `en`, `pl`, `zh` (Simplified Chinese), `zh-Hant`
  (Traditional Chinese), `ja`, `de`, `es`, `uk`, `pt`, `fr`, `ru`, `hu`,
  `tr`, `it`, `nl`, or `none` (follow the system language), the same languages Settings offers.
  Following the system, a Chinese locale with the Hant script or the TW, HK,
  or MO region shows Traditional Chinese; other Chinese locales show
  Simplified.
- `updates.channel` takes `stable`, `dev`, or `none` (follow the build: the
  channel it was published on), and checks for updates at once. Choosing
  another channel than the build's offers that channel's current release
  ("Switch to Stable 2.3.1" in the window); Hex installs it only once you
  confirm there. Versions are never compared.
- **Labs › Remote dictation** (`labs.remote_dictation`, CLI
  `remote-dictation`) gates the Remote dictation row and remote routing
  (`remote_transcription.*` keys remain ordinary settings that can be read
  and written with the lab off). Local speech (`transcription`) and remote
  dictation coexist: General always shows the local Speech model and language
  rows, and choosing a local model never turns `use_for.dictation` off.
  Turning the lab off returns all dictation and Annotate routing to local while
  preserving the saved remote backend, model selections, sign-in, and
  `use_for` flags; turning it back on restores them.
  - `remote_transcription.backend` takes `console` (default), `custom`,
    `opencode`, or `opencode_remote`.
  - `remote_transcription.use_for.dictation` and
    `remote_transcription.use_for.annotate` (booleans, default false) choose
    the routes explicitly. Listener dictation uses the selected remote backend
    only when the lab is on, the backend is allowed by policy, and
    `use_for.dictation` is true; full Annotate captures (including replay) use
    it only when those conditions hold for `use_for.annotate` and
    `DisableAnnotate` is not set. An unconfigured or signed-out active remote
    route fails explicitly, never falling back to local.
  - Annotate image input is optional: if the selected backend/model does not
    accept images, Annotate sends audio-only to the remote model (no error and
    no silent local fallback). Meetings, `/transcriptions`, `/streams`,
    drop-transcribe, `hex transcribe`, Screenshots/standalone clips, phone
    captures, and History's local Transcribe again always stay local.
  - Remote dictation skips Silero VAD (keeping the pure-math LevelGate) and
    CleanupTagger; switching dictation to remote parks the local engine to free
    VRAM and cancels in-flight local preparation, while Meetings and
    `/streams` lazily reload it when needed. `labs.local_ocr` is strictly
    local-only and never adds OCR context to remote requests.
  - OpenCode Console: `remote_transcription.console.provider_key`,
    `remote_transcription.console.model_id`,
    `remote_transcription.console.variant`, and
    `remote_transcription.console.api` (`chat` or `transcription`).
  - Custom API: `remote_transcription.custom.provider_id` (a bundled
    models.dev v2 provider ID, `"custom"` for the manual Custom provider, or
    `""` for the legacy manual slot), `remote_transcription.custom.protocol`
    (`openai-chat`, `openai-responses`, `google-gemini`,
    `openai-transcriptions`, `google-transcriptions`, `deepgram`,
    `elevenlabs`, or `assemblyai`), `remote_transcription.custom.base_url`,
    `remote_transcription.custom.model_id`,
    `remote_transcription.custom.image_input` (default true),
    `remote_transcription.custom.variant`, and
    `remote_transcription.custom.extra_body` (Advanced JSON body, not accepted by
    Deepgram). The dialog's provider/model picker uses Hex's static bundled models.dev v2 snapshot
    (`src/models_dev/snapshot.json.gz`, offline only, regenerated by
    maintainers with `scripts/update-models-dev.py`), and Advanced sits on
    Card 1 above Card 2's Screenshot switch (Screenshot itself appears under
    **Use remote for › Dictation** when `use_for.dictation` is on and the
    model accepts images). API keys and custom headers are not settings or
    control fields: they stay in the owner-only `remote-secrets.json` file,
    isolated per provider (`api_key`/`headers` for the manual slot; per-provider
    `provider_api_keys`/`provider_headers` entries for catalog provider IDs).
  - OpenCode (local): `remote_transcription.opencode.provider_key`,
    `remote_transcription.opencode.model_id`,
    `remote_transcription.opencode.variant`, and
    `remote_transcription.opencode.api`.
  - Remote OpenCode: `remote_transcription.opencode_remote.base_url`
    (`http://` or `https://`; loopback bypasses the proxy),
    `remote_transcription.opencode_remote.provider_key`,
    `remote_transcription.opencode_remote.model_id`,
    `remote_transcription.opencode_remote.variant`, and
    `remote_transcription.opencode_remote.api`;
    `opencode_remote.image_input` is internal `settings.json` bookkeeping,
    not a CLI key. Its
    optional password is sent as Basic auth (`opencode:<password>`) and stays
    as `opencode_remote_password` in the owner-only `remote-secrets.json`,
    never in `settings.json` or `history.json`. Choosing Local or Remote in
    the dialog's OpenCode Server row persists `backend` as `opencode` or
    `opencode_remote`, and each slot keeps its own saved selection.
  - `remote_transcription.include_screenshot` is the context switch (drawn
    under **Use remote for › Dictation** on Card 2 when `use_for.dictation` is
    on and the model accepts images); hotkey remote dictation always includes
    canonical Vocabulary hotwords.
  - Full dictation failure messages appear in the in-app multi-line failure
    notice and the Settings status banner. `hex logs` tails `live.ndjson`, `hex logs --process`
    tails `process.log`, and Linux services also log to `journalctl`;
    passwords, tokens, and raw response bodies are never logged.
  - `use_for.dictation` and `use_for.annotate` both default to false when
    absent, keeping local speech active until explicitly enabled.
    `DisableOpenCodeProcessing` locks the OpenCode Console, local OpenCode, and
    Remote OpenCode backends (refusing those `backend` values as `managed`)
    but leaves Custom API and local speech available; `DisableLabs` closes the
    whole Lab and returns all routing to local; `DisableAnnotate` keeps Remote
    Dictation available for dictation and turns the remote Annotate route off.
- Annotate (`capture.enabled`, on by default) exposes `capture.*` keys:
  `capture.enabled`, `capture.hotkey` (default `option+shift+s`),
  `capture.replay_hotkey` (reopen the last capture's capsule),
  `capture.transcriber`, `capture.folder`, `capture.media_days`,
  `capture.bundle_days`, `capture.routing`,
  `capture.routing.agent_host` (`hex settings set capture.routing.agent_host <ssh-host>`
  when OpenCode runs on another computer over SSH; `HEX_AGENT_HOST` overrides
  at runtime), `capture.routing.agent_opencode` (`HEX_AGENT_OPENCODE`), and
  `capture.show_overlays_in_recordings` (default off; on lets screen
  recordings, Hex's captures included, show its overlays). Capture shortcuts
  require a non-modifier key and must not collide with active dictation or
  Paste Last bindings.
- Capture (Labs › Capture, `labs.capture`, off by default) turns on
  screenshots, OCR text copy, and screen recording with the unified capture
  bar and 30-second auto-close cards on macOS, and screen recording on
  Windows and Linux capture builds. Screenshots exposes `screenshots.*` keys
  (stills on macOS; screen recording on macOS, Windows and Linux). On macOS
  the defaults use `control+option+command` plus a number: 1 for
  `screenshots.hotkey` (Open capture toolbar), 2 for
  `screenshots.area_hotkey`, 3 for `screenshots.text_hotkey` (OCR), 4 for
  `screenshots.window_hotkey`, 5 for `screenshots.screen_hotkey`, 6 for
  `screenshots.history_hotkey`, and 7 for `screenshots.record_hotkey`. Off
  macOS `screenshots.hotkey` defaults to `control+shift+4` and
  `screenshots.text_hotkey` to `control+shift+2`.
  Other settings include `screenshots.folder`, `screenshots.format` (`png` or
  `jpeg`), `screenshots.jpeg_quality`, `screenshots.freeze_screen`,
  `screenshots.timer_seconds` (0, 2, 3, 5, or 10),
  `screenshots.window_wallpaper`, `screenshots.window_padding`,
  `screenshots.window_shadow`, `screenshots.image_1x`,
  `screenshots.toolbar_position` (`top` (default), `bottom`, `center`, or
  `none`), `screenshots.cursor_info`, and `screenshots.hide_desktop_icons`.
  The area, window, full-screen and text shortcuts bypass the toolbar
  without changing its saved position.
- Screenshots' still outputs are `screenshots.save_file` (on by default),
  `screenshots.copy_file` (on by default), `screenshots.quick_access` (on by
  default), and `screenshots.destination` (`none` (default), `markup`, or
  `pin`); at least one action must stay usable.
  `screenshots.confirm_delete` (off by default) asks before moving a
  quick-access card's file to Trash. With Labs › Remember redaction style
  (`labs.remember_redaction`, macOS, off by default), the editor keeps the
  last redaction choice in `screenshots.redaction_style` (`pixelate`,
  `secure`, `smooth`, or `black` (default)) and
  `screenshots.redaction_strength` (1 to 100; 40 by default).
  Labs › Numbered step markers (`labs.step_markers`, macOS, off by default)
  adds the editor's Step marker tool.
  Labs › Copy QR codes (`labs.copy_qr_codes`, macOS, off by default) makes
  Copy text copy what the QR codes in its selection contain, one per line,
  instead of the text. Without a QR code it copies the text as before.
  `screenshots.stack_corner`
  places quick-access cards at `bottom_left` (default), `bottom_right`,
  `top_left`, or `top_right`. Its opt-in private history is
  `screenshots.history_enabled` (off by default) with
  `screenshots.history_days` (`1`, `3`, `7` (default), or `30`); it keeps
  stills only and never deletes saved exports. `screenshots.copy_only` (off
  by default) copies a still as image bytes only without a file,
  quick-access card, or history.
- Screen recording (with Capture on; `screenshots.record_hotkey`, macOS,
  Windows and Linux) is independent of `capture.enabled`. Its shortcut is
  `control+option+command+7` by default on macOS, unbound by default on
  Windows and Linux, and `none` clears it. Recordings save to
  `screenshots.folder` (default `<Pictures>/Hex` on macOS, Windows and
  Linux). `screenshots.record_microphone` is `none` (None) or `default`
  (Same as dictation), plus an input device's name on macOS.
- On macOS, `screenshots.record_camera` selects the camera recordings use:
  `default` (the system default camera, and the default) or a camera's
  stable ID from the recording controls. It remembers only the selection
  and never turns the camera on; the camera starts off for every recording.
  `screenshots.record_camera_frame` chooses the camera overlay's shape:
  `circle` (default), `square`, or `portrait`. Values are trimmed and
  bounded, and `record_camera` refuses on/off words (`none`, `on`, `off`,
  `true`, `false`) and control characters.
- On macOS, `screenshots.show_clicks` and `screenshots.show_shortcuts`
  control whether the recording controls show the click and keyboard
  shortcut tiles. Both default to `true`. Each effect starts off for every
  recording. Hiding a tile turns its effect off; showing it again leaves the
  effect off. The **Recording effects** switches apply to the current take.
  Turning an effect off keeps its tile visible. Turning on an effect with a
  hidden tile also saves the preference to show that tile.
- On macOS, recording's outputs are `screenshots.record_save_file`
  (on by default), `screenshots.record_copy_file` (off by default),
  `screenshots.record_quick_access` (on by default), and
  `screenshots.record_open_editor` (off by default), with at least one
  enabled; encoding choices stay `screenshots.scale_to_1x`,
  `screenshots.max_resolution`, `screenshots.frame_rate` (`30` or `60`),
  `screenshots.record_codec` (`h264` or `hevc`), `screenshots.quality`
  (`high`, `medium`, or `low`), `screenshots.export_size`,
  `screenshots.record_kind`, and `screenshots.record_system_audio`.
- On Windows and Linux, `screenshots.record_save_file` (on by default) is
  required and saves the MP4 to `screenshots.folder`;
  `screenshots.record_copy_file` (off by default) copies the saved movie to
  the clipboard after saving. Hex embeds Same as
  dictation audio as AAC when available, otherwise writes a matching `.wav`
  beside the MP4. Quick-access cards are not offered there, and
  `screenshots.record_open_editor`, the encoding choices above, and
  `screenshots.record_system_audio` are macOS-only.
- `meetings.retention` is `day`, `week`, `month`, `forever`, or `none` (the
  default: meetings recorded since the default began are kept 7 days, and
  older ones stay until you choose). Hex moves meetings that ended longer
  ago than that to the Trash at launch and hourly (their recording folder; the
  exported Markdown stays), Meetings on or off, and
  `hex meetings` and `hex mcp` no longer list them.
- `meetings.audio_retention` is `day`, `week`, `month`, `forever`, or `none`
  (the default; Meetings › Settings › After a meeting › Keep audio). A
  finished meeting's WAVs move to the Trash on that window while its
  transcript, notes, summary, and Markdown stay; a meeting whose final
  transcript is missing keeps its WAVs. `none` follows
  `meetings.retention`.
- `transcription.model` and `transcription.language` are read-only here: use
  `hex model use`. `transcription_recents` and `meetings.calendar.connected`
  are read-only (connecting a calendar asks macOS for access from Settings).

`recording_audio_behavior` also accepts `duck` (Lower audio): macOS and Linux
lower the default output, Windows lowers other apps' audio sessions.
`recording_duck_volume` sets the fraction of the original output volume (0–1,
default 0.2), applied on the next intentional capture when ducking is selected.

Writable keys: `release_microphone_while_idle`,
`sound_effects`, `sound_effect_volume`, `sound_theme`, `microphone`,
`avoid_bluetooth_microphone`, `recording_audio_behavior`, `recording_duck_volume`, `double_tap_lock`, `double_tap_only`,
`shortcut_mode`, `dictation_hotkey`, `paste_last_hotkey`, `raw_dictation_hotkey`,
`second_dictation_hotkey`, `model_switch_hotkey`, `model_switch_other`,
`labs.model_switch_shortcut`, `extra_dictation_hotkeys`, `labs.second_dictation_shortcut`,
`labs.more_dictation_shortcuts`, `labs.standalone_special_keys`, `labs.app_model_switching`, `show_dock_icon`, `vocabulary_boost`,
`labs.keep_microphone_open`, `labs.keep_microphone_open_seconds`,
`labs.capture`, `labs.hud_height`, `labs.hud_bottom_gap`,
`dictation_processing.default_mode`, `dictation_processing.modes`,
`history_retention`, `meetings.enabled`,
`meetings.output_folder`, `meetings.summaries`, `meetings.opencode_model`,
`meetings.show_recording_indicator`, `meetings.recording_indicator_corner`,
`meetings.retention`, `meetings.audio_retention`, `meetings.default_policy`, `meetings.providers`, `meetings.calendar.excluded_calendars`,
`meetings.calendar.remind`, `meetings.calendar.lead_minutes`,
`experimental.hex_microphone`, `experimental.hex_microphone_mode`,
`experimental.hex_microphone_comfort_noise`,
`experimental.hex_microphone_strength`, `enable_on_launch`,
`paste_with_shift`, `ui_language`, `indicator_position`, `updates.channel`.

`transcription.recognition_hints` is deprecated: recognition hints merged into
the vocabulary. `get` returns the vocabulary's terms,
comma-separated, and `set` (or `apply`) adds the comma-separated names to it;
`list` leaves the key out. Model listings keep `supports_recognition_hints`
(true where the model reads the vocabulary as its prompt) beside the newer
`vocabulary`: `prompt`, `bias`, or `none`.

`meetings.summaries` chooses who titles and summarizes meetings: `off`, `mac`
(Apple Intelligence; nothing leaves this Mac, and nothing falls back to
OpenCode), or `opencode` (sends the transcript to `meetings.opencode_model`,
or OpenCode's own default model when that is `none`, never another provider).
Off a Mac it is `off` or `opencode`. The retired
`meetings.summarize_with_apple_intelligence` and
`meetings.summarize_with_opencode` are refused with the `meetings.summaries`
command to use instead.

`meetings.default_policy` is the answer a call gets when its app or website
has none of its own in `meetings.providers`: `ask` (Ask each time, the
default), `always_record` (Always record), or `never_offer` (Don't
offer); the window calls these the same names. Setting it changes only the
default; the Calls sheet's radios also move every entry that matched the old
one. The list of apps and websites Hex has seen a call in
(`seen-calls.json`) is not a setting and has no key.

A test (`control::settings::tests::every_persisted_setting_has_a_cli_key`)
fails when a new persisted setting has no key here.

## Compatibility

`CONTROL_VERSION` is 6. A change that breaks a request or reply shape
increments it; adding a command, an optional request field, or a reply field
does not. A `hex` from a different version gets `version-mismatch`; use the
`hex` inside the running Hex.app, or restart Hex after updating. Version 2
removed `permissions.input_monitoring` from the status reply; version 3 removed
`voice-action` and `features.voice_action`; version 4 removed `commands-retry`,
`settings-set.confirm`, `window-show` `commands`, `capture.recording` `voice`,
`features.commands`, and `features.command_model`; version 5 removed
`capture.capsule_flow`, the capsule prototypes' switch; version 6 removed
`window-story` and `labs.playground`.
