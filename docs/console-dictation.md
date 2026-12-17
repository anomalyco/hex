# OpenCode Console

OpenCode Console lives behind **Labs › OpenCode Console**
(`labs.console_dictation`, CLI name `console-dictation`, Models group, every OS,
off by default). The merged Lab covers General's **OpenCode Console** card and
sign-in/model choices, Console dictation, and History Retry; when enabled, it
adds an **OpenCode Console** card to General's Speech model picker and sends
listener dictation (a shortcut, `hex dictation`, or the local API's
`/dictations`) to the signed-in Console model while Meetings, Annotate (unless
the secondary **OpenCode Console annotations** switch inside the same card is
also on), the read-only local APIs (`/streams` and `/transcriptions`), and
local model preparation stay local. Annotations is a secondary switch inside
the Lab's card (`labs.annotate_console`, off by default).

Separately, replace-on-start, cancel-after-submit, recovery audio and History
Retry, and holding the Cancel key while a dictation is finishing are gated by
**Labs › Replace and recover dictations** (`labs.dictation_recovery`, CLI
`dictation-recovery`, History group, every OS, off by default). With it off,
cancelled recordings are discarded and cancelled or failed dictations keep
neither a recovery entry nor a WAV
(macOS's independent Labs › Keep cancelled words is unchanged), a new start
does not cancel an earlier unfinished user dictation, `cancel` only stops an
active recording, the Cancel key is grabbed only while recording, and
existing recovery entries stay readable with Retry disabled. The unbounded
Console wait (no fixed overall deadline, keeping the 15-second connect cap)
and `POST /dictations` / the SDK's `recording.backend` remain governed by
Labs › OpenCode Console, not `labs.dictation_recovery`.

While **Labs › OpenCode Console** is off (the default):
- General's Speech model picker hides the Console card and macOS's menu bar
  hides the Console row and its separator.
- Hex never constructs `console::shared()`, reads the Console session file,
  starts Console login/catalog workers, or starts a Console `RemoteWorker` for
  dictation, History Retry, or a full Annotate capture; annotations also require
  the merged Lab on as well as the secondary switch.
- Turning the Lab off while `remote_transcription.backend` is `console` does not
  rewrite `remote_transcription.backend`, model, variant, context switches,
  `labs.annotate_console`, or the Console session file. Dictation projects back
  to the retained local model, automatic keyboard/app model switching resumes,
  and any in-flight Console login/catalog poll is cancelled. Turning the Lab
  back on restores Console dictation with the saved choices intact.
- Saved Console History recovery entries and their pinned retry metadata remain
  readable, while Console Retry is disabled with a hint to enable **Labs ›
  OpenCode Console**; Local recovery Retry keeps working while Labs › Replace
  and recover dictations is on.

While the Lab is on, General's Speech model picker includes an **OpenCode
Console** card alongside the local cards. While Local is selected the card is a
compact entry whose **Use** selects Console and expands its account, catalog,
variant, Refresh models, Clipboard, Hotwords, and Screenshot controls. Opening Compare
under Local starts no Console session or catalog read. Choosing any local card
selects Local. The persisted `remote_transcription.backend` field is that
card-selection state, defaulting to Local. The ordinary `transcription` pair
remains the retained local choice, so returning from Console does not download
or replace it. While Console is active (`labs.console_dictation` on and
`remote_transcription.backend == console`), no local card reads In use, General
names the Console model and account state, and the local Language row is hidden.

On macOS's menu bar, Speech Model lists **OpenCode Console** above the downloaded
models. From Local, a saved session and model let it select Console and keep
the local pair; without one it opens General's Console card to sign in and
pick one. While Console is selected without a usable session and pair, the row
stays enabled and choosing it opens General's Console card to fix it. While
Console runs no local row is checked, and choosing one saves Local before it
prepares, so returning from Console does not download or replace the pair. The
picker, a local model row, `hex model use`, and the Labs model-switch shortcut
all save Local before local work starts; automatic keyboard and app switching
starts no local preparation while Console is selected. A failed save leaves
Console selected and starts no local work.

The source choice is pinned before the capture's audio stream begins; a later
capture sees a card change. A missing Console model or login is an explicit
failure, never a silent fallback to local inference. Local keeps every existing
path. A `hex dictation` capture shares the shortcut path. A local API
`/dictations` capture pins the same choice when it starts, but is audio-only: it
never collects the card's Clipboard, Hotwords, or Screenshot context. Its 201 reply, and
the TypeScript SDK's `recording.backend`, report the resolved pin. Meetings,
Annotate, and the read-only local APIs `/streams` and `/transcriptions` never
use the Console backend. Console has no `TranscriptionModelId` and does not
enter local downloads, readiness, recents, or model lifecycle.

```ts
Console dictation capture
├── Start -> pin provider/model/variant and independently enabled Clipboard, Hotwords, and Screenshot context
│   -> no local live stream, model load, unload, or reload for this capture
├── Release -> bounded context finish -> serial RemoteWorker queue
│   -> two waiting requests plus one active request; excess work fails safely
│   -> a newer user start replaces the previous unfinished user dictation
│   -> one non-streaming Chat Completions request, source=remote
│   -> inference wait -> ordered processing/History/paste as usual
└── Busy, missing model/login, cancellation, shutdown, or HTTP/provider error
    -> visible privacy-safe failure; a newer microphone capture still starts
```

With Labs › Replace and recover dictations on, a user start while the newest
previous user dictation is still finishing or transcribing cancels that one
instead of queueing behind it. The replaced dictation becomes a Cancelled
History recovery entry and never pastes or resubmits; if its paste was
already under way, that paste stands. The new recording still starts.
Programmatic `/dictations` Service captures are outside this rule: a user
start never cancels one, and their requests may still wait in the worker
queue. With the Lab off, a user start does not cancel an earlier unfinished
dictation.

On Linux and Windows the output worker finishes the pinned context and submits
the request; on macOS the existing dictation inference worker does, so the
shortcut path never waits for an attachment or the network. macOS's remote
network wait does not hold the local dictation inference guard, so Meetings and
Annotate can use their own local model meanwhile. Queue wait and the HTTP
exchange have no fixed deadline: a long recording, a slow upload, or a
provider that reasons for minutes may take as long as it needs. On the
Console path, Hex adds no fixed request, job, or finish deadline of its own,
and never aborts a stuck exchange; only connecting is bounded, by the same
15-second cap as every other HTTPS request, so a dead or blackholed host
fails instead of holding the dictation. A caller's HTTP client or runtime
may still impose one. This unbounded wait is governed by Labs › OpenCode
Console, not `labs.dictation_recovery`. With Labs › Replace and recover
dictations on, an accepted cancel suppresses that dictation's paste, success
History entry, and done tone. A cancelled queued job never runs; an exchange
already in flight cannot be interrupted, so cancelling it discards its
eventual text. The cancelled or failed capture's audio is kept in History
for a manual Retry, even while Labs › Keep recordings is off (unless History
retention is Off); Retry sends the saved audio only, with the pinned
provider, model, variant, and API kind (or the current Console selection when
the capture pinned none; an absent API kind means Chat, and a transcription
retry sends no variant), and never replays clipboard, hotwords, or screenshot
context, which were not saved. With it off, a cancel only stops an active
recording and cancelled or failed captures keep neither a recovery entry nor a
WAV.
A panicking or stopped worker fails its waiter instead of hanging. Genuine
transport, HTTP, and provider failures still return to the output stage;
there is no automatic retry.

The local API's `POST /dictations` follows the same pin, and remains part of
Labs › OpenCode Console, not `labs.dictation_recovery`. It is audio-only: a
programmatic capture builds the same provider, model, and variant pin, but
never the Clipboard, Hotwords, or Screenshot context, before any attachment
worker would start. Its 201 reply adds `"backend": "local" | "console"`, which
the TypeScript SDK exposes as `recording.backend`; a host that predates the
field always transcribed locally, so an absent value decodes as `"local"`.
Unlike a shortcut, the capture keeps the service output target: it never
processes, pastes, updates Paste Last, or records History. A programmatic
capture is a Service job: Hex's Cancel binding, including the latest-dictation
cancel after submit when Labs › Replace and recover dictations is on, never
targets it, and it creates no History recovery entry; its own cancel works
only before finish. `/dictations/{id}/finish` waits 120 seconds for a
local pin. A Console pin has no deadline: it answers
once the capture loop has the transcript or a real error, or
`503 service-capture-unavailable` / `503 shutting-down` if the capture loop or
Hex stops first. It waits on its own admitted thread, so `/health` and
`/heartbeat` stay available while the provider works. A caller that
disconnects or times out can leave that waiter running until the capture
answers or Hex shuts down; retries should call the idempotent finish and must
not assume Hex applied a network deadline. A repeated finish is idempotent
and answers the remembered result; every finish error, including
`503 service-capture-busy`, `409`, and a local `504 dictation-timeout`,
keeps that dictation's pin for the retry. The API remembers recent
Console-pinned ids, so a finish retried after a newer start still waits
without a deadline.
`POST /dictations/{id}/cancel` after a finish was submitted answers
`409 dictation-finishing` and does not withdraw the request. Where the host
streams partials, a Console capture started with `"partials": true` is
accepted but publishes none, and its stream ends at finish; macOS does not
provide client partials at all, so its iterable ends without a value.

Sign in uses Console's device authorization: the card shows the user code and
same-origin verification URL, opens that URL, and polls until approval,
cancellation, or expiry. Login, refresh, catalog, and logout run on background
threads. There is no URL or API-key field. UI and all dictation workers clone
one process-wide Console/session owner, which single-flights refresh. A 401 may
be replayed only inside the same device-login family; a new login, logout, or
invalidated session reports `session changed` instead of sending the old
recording under another account. The owner-only session file refuses symlinks;
logout unlinks only the session path and never resolves or removes a link's
target. No token, device code, transcript, clipboard text, image, base64 body,
or full verification URL is logged.

The live catalog is grouped by provider, then model. It accepts audio chat
models (`chat-completions` or `generate-content`) and managed `opencode`
transcription models (`type: transcription`, `transcriptions` API). Both require
text output and audio input compatible with the WAV Hex sends (generic audio,
`audio/*`, or `audio/wav`); chat models may declare generic image, `image/*`,
or `image/jpeg` for Screenshot. Transcription models never expose variants or
image input; an image-required catalog read (Annotate) excludes all
transcription models. OpenCode-managed Free-only entries are excluded without
removing zero-priced BYOK/self-hosted models; traditional ASR entries are
accepted only from the managed `opencode` provider.

A chat model's reasoning variants come only from catalog
`capabilities.reasoning.effort` when `supported` is true: IDs are trimmed,
empty values and the `default` pseudo-choice are dropped, duplicates are
removed, and catalog order is kept. The Variant row offers translated
**Default** first, then those IDs; Default stores an empty variant and sends no
`reasoning_effort`. Choosing an ID stores it and adds one top-level
`reasoning_effort` to the Chat Completions body, leaving `model` as the same
wire ID (never `model#variant`). Hex does not read `/api/v2/config` overlays.
The Variant row is hidden for transcription models and when a chat model has no
variants and no saved variant; a saved variant the current catalog no longer
lists is shown and sent as its own ID, never silently shown as Default.
Choosing a different provider/model stores its lowest effort (`none`,
`minimal`, `low`, `medium`, `high`, `xhigh`, `max`, case-insensitive;
custom efforts rank after those in catalog order); re-selecting the same model
keeps its variant.

On a successful catalog load the default choice prefers
`opencode`/`gemini-4-hydrogen`, then the first managed chat model, then the
first managed transcription model, then the first remaining chat model, then
anything else. A fresh sign-in, an empty saved model, or a saved provider that
disappeared selects that default and its lowest effort; a known provider whose
model disappeared keeps the provider and clears only model, variant, and API
capability. A valid saved pair is never replaced; the catalog syncs its
persisted API and image capability, and clears a transcription variant. A
deliberate **Choose a model** or provider switch suppresses default migration
until a concrete model is chosen or a new sign-in; this suppression is
runtime-only. Model choices are never filtered by Screenshot.

Clipboard, Hotwords, and Screenshot are independent, default-off opt-ins on
the Console card. The saved switches remain, but Screenshot is hidden for
non-image models (and when no model is selected), Clipboard is hidden for
transcription models (and when no model is selected), and Hotwords stays visible
for both Chat and Transcription. Hiding a row never clears its saved switch.
At capture start a hotkey skips a saved Screenshot for a non-image model and
skips saved Clipboard for a transcription model instead of failing closed.
Programmatic `POST /dictations` captures and History Retry stay audio-only.
Hotwords has no image capability: it does not depend on the Screenshot switch
or on the platform's screenshot support, and toggling it never changes the
provider, model, or variant. Collection starts with the
recording on helper threads where needed, is bounded at submission by a shared
two-second cap, and belongs only to that recording.
Clipboard text is capped at 16 KiB and only plain-text clipboard MIME types
are requested, so an image-only or other binary clipboard is empty rather than
decoded as text; every focused-window JPEG is capped at
2 MiB and has a long edge of at most 1280 pixels. macOS uses ScreenCaptureKit;
turning Screenshot on uses the existing watched Screen Recording state and
permission control. When that read is Off, Hex asks macOS once per process, on a
background thread, to register Hex and show its Screen Recording prompt and
settings entry; a granted read never requests, and later checks do not
request again. A denial leaves the switch on and shows the shared Screen
Recording control: **Allow** opens System Settings with the guide (**Still
grey? Fix it** clears a stale entry), a grant made there appears in the watched
read within seconds, and a grant that needs a restart offers **Restart Hex**. A
capture without the grant still fails closed. Linux offers the Screenshot
switch with an explicit support matrix: X11 uses `_NET_ACTIVE_WINDOW` and
`XGetImage`; Sway 1.12+, river, wayfire, and labwc use only their approved
foreign-toplevel/image-copy protocols; KDE uses KWin's ScreenShot2 active-window
call. GNOME on Wayland, Hyprland, niri, and unknown Wayland desktops return
Unsupported; an X11 session uses the X11 path. This is not a claim that every
Wayland compositor is supported, and no unknown environment gets a full-screen
or portal fallback. Windows captures the focused window through
Windows.Graphics.Capture: one frame of the window in front at the shortcut's
press, with no picker and no permission prompt. That one-shot reads the frame
back through a staging texture and scales it on the CPU, so it does not enter
the Annotate recorder's scaler or need a D3D11 video processor. Its 1.2-second
budget covers only the wait for that frame: creating the capture device and
session before it, and encoding the JPEG after it, are outside that budget.
Clipboard works on all three. A requested capture that is unsupported, denied,
timed out, or fails aborts the request before any audio/context is sent and
shows a safe status rather than pretending the attachment was included. The
backend budgets are 1.2 seconds for X11, Sway, and Windows' frame wait (after
its device and session setup) and 1.5 seconds for KDE; the shared two-second
cap is counted from submission, so a backend still working then has only the
remainder, and a late result is detached, never reused. Only a Disabled
screenshot is omitted; Empty or any other non-captured screenshot state aborts
the request. Empty clipboard content still means no text part. No attachment
is written to disk, History, or the clipboard. A successful request logs one
INFO metadata line after collection and one after preparation: attachment
statuses, byte counts, part count, Hotwords attached/byte/term counts, the
attached reasoning variant (or `default`), and the exact body size (comparable
to the server's content length), never text, hotword terms, media bytes,
session id, or token.

Hotwords sends only canonical spelling hints from the active dictation mode's
Vocabulary (`term` values), then the shared Vocabulary (`term` values), and,
when this capture's existing Words on screen read already found them, that
capture's screen terms last. Each entry is trimmed, empty entries are skipped,
and duplicates are removed case-insensitively while keeping the first canonical
spelling. At most 128 terms and 4 KiB of joined UTF-8 list text are sent; the
cap stops before a whole term that would exceed it and never splits UTF-8. The
list is computed and pinned when a shortcut or `hex dictation` capture starts,
so later settings or mode changes affect only the next capture. On macOS, only
if Labs › Words on screen already ran for this same capture, its existing
high-confidence terms join at submission; no new screen read, permission,
screenshot, or window scrape starts for Hotwords. Linux and Windows have no
Words on screen reader, so their hotword lists contain only saved active-mode
and shared Vocabulary terms. The active mode is selected at capture start from
the existing foreground application context; no browser URL or screen content
is read just for Hotwords, so website-only mode rules may fall back to an
application mode or Global. On macOS, Words on screen terms join only when
that existing reader was enabled for this capture and had already found them
(for example, the retained local model uses vocabulary); otherwise none join.

Only `Vocabulary.term` entries are sent. "Sounds like" spellings, misheard
replacements, raw correction pairs, History text (raw or final), mode
replacements' `matched_phrase` values, personal transformations, caret text,
and rewrite prompts are never included; learned corrections only count after
they are already saved as a canonical Vocabulary term. Building a hotword list
never mutates the saved Vocabulary.

When the switch is off, or when the pinned list has no terms, the request body
bytes and part count are identical to a request without Hotwords. When on with
at least one term, the request adds one text part before the audio (after a
non-empty Clipboard part, if any, and before a Screenshot image, if any) with
this exact shape:

<TRANSCRIPTION_CONTEXT>
The following hotwords are canonical spellings of terms that may occur
in the audio. When a corresponding term is actually spoken, transcribe it
with the exact spelling below. Never insert a hotword that was not spoken.

<hotwords>
anomalyco/hex
labs.console_dictation
OpenCode
DeepSeek V4.1 Flash
</hotwords>
</TRANSCRIPTION_CONTEXT>

This part is instruction context for the remote transcription model's output
spelling, not local ASR decoding bias: local models, local vocabulary
boost/prompt behavior, and output processing are unchanged. Programmatic
`POST /dictations` captures and History Retry never include hotwords; a
programmatic capture is audio-only, and Retry sends saved audio only without
replaying or persisting hotwords.

Chat models send one non-streaming Chat Completions JSON request with the
hotword context part above. When Labs › Read text from screen (`labs.local_ocr`,
off by default) is explicitly on, a hotkey Console chat request that does not
attach a screenshot (Screenshot off, or the model does not accept images) also
includes local OCR text from the focused window as a text part right after
Clipboard and before Hotwords and `<audio-starts>`, capped at 16 KiB. A
request that attaches a screenshot never runs local OCR. OCR failures are
fail-open and leave the request without OCR; the text is recorded on the
dictation's History entry (`ocr_prompt`) and never written to diagnostic logs.
Programmatic `POST /dictations`, History Retry, and Annotate Console never run
or attach local OCR.

Managed transcription models use OpenAI-standard `POST /audio/transcriptions`
on the Console inference base with an RFC 7578 multipart body: `model` (bare
wire ID), `response_format=json`, an optional plain-text `prompt`, and `file`
(`dictation.wav`, `audio/wav`, 16 kHz mono 16-bit PCM WAV). The prompt carries
only a hotkey capture's canonical hotwords joined by `", "` unless
`labs.local_ocr` is explicitly on and the hotkey Console capture has local OCR
text: OCR comes first (whitespace-normalized and truncated to fit a 500-char
budget, or to 500 chars alone) and full hotwords come last, so Whisper's
trailing prompt window keeps them; when hotwords themselves reach 498 chars,
OCR is omitted and hotwords remain untruncated. The prompt has no XML wrapper,
clipboard text, or non-standard `keywords[]`. It never sends
`reasoning_effort`, `stream`, `language`, image, or clipboard parts. Multipart
bodies over 25 MiB fail locally before upload, and HTTP 413 surfaces a clear
too-large error. The response is a JSON object with string `text` (absent
`usage`/`language`/`duration` tolerated; whitespace-only becomes empty like
Chat), and HTTP errors read `{"error":{"type","message"}}`. Some upstream
adapters may ignore or reject `prompt`.

Console is whole-clip and non-streaming: hotkey live words, Faster live text,
Stop phrase, and Linux live-typing previews are unavailable; the Live text,
Faster live text, and Stop phrase cards say so. Without live text to overrule
the speech detector, a Console dictation that passes the level silence gate is
kept for its model even when the detector hears no speech; digital silence and
quiet clips that fail the level gate are still discarded. Output processing,
personal transforms, History, and paste are unchanged. `source=remote` distinguishes
its logs from local `offline`. On macOS submission time remains the end-to-end
latency origin and inference waiting has a separate start, so earlier output
work cannot inflate it; Linux and Windows keep their single output worker's
baseline timing.

Checks: `console_dictation_requires_the_lab_and_preserves_saved_choices_across_toggles`,
`console_dictation_owns_the_annotations_companion_key_and_merged_title`,
`annotate_console_gate_requires_both_switches`,
`annotate_console_is_opt_in_and_projects_local_under_managed_locks`,
`retired_annotate_console_becomes_console_dictation_once`,
`console_annotations_switch_sits_inside_the_console_lab`,
`the_console_card_selects_remote_and_a_local_card_selects_local`,
`hotwords_context_part_is_exact_and_off_or_empty_keeps_the_body_bytes`,
`hotkey_hotwords_are_pinned_canonical_only_and_ignore_later_settings`,
`hotwords_off_ignores_terms_and_programmatic_stays_audio_only`,
`console_hotwords_toggle_keeps_model_variant_and_is_independent`,
`console_hotwords_switch_says_whether_it_is_on`,
`console_dictation_is_locked_by_opencode_processing_and_labs_without_losing_saved_backend`,
`console_history_retry_is_blocked_with_lab_off_and_restored_with_lab_on`,
`turning_the_lab_off_cancels_in_flight_console_work`,
`console_menu_entry_is_checked_and_named_only_while_console_runs`,
`console_menu_needs_a_signed_in_saved_model`,
`a_local_model_stays_clickable_while_console_dictates`, the catalog
fixtures in `console::catalog`, the session-family/symlink tests in
`console::session`, request-shape and `Source::Remote` tests, serial queue,
cancellation, panic, slow-exchange, and in-flight-cancellation tests in
`transcription::remote_worker`,
provider/model choices, transcription catalog and request-shape tests,
lowest-variant/stale-variant and default-model tests, hidden-context runtime
skip tests, pure Linux backend-dispatch/error-mapping tests, and the General
Console picker goldens. A real Linux Console smoke succeeded before this UI move; no
new production inference is claimed for the move.

Real Linux capture checks on 2026-11-29 covered headless Sway 1.12 on wlroots
0.20.2 (native xdg_toplevel pixels, scaling, focus, and clipboard
text/image/mixed/empty), Xvfb + i3 X11 window pixels and clipboard (including
the fixed xclip binary-served-as-`STRING` guard, 156/156 checks), KWin 6.7.5
ScreenShot2 capture with its authorization and alpha paths plus
ext-data-control clipboard, and a physical Sway XWayland BGR888 window that
reached Console with HTTP 200. These are Linux proof only: KWin 6.8, other
wlroots compositors, HiDPI/multi-output, GNOME Wayland (Unsupported), and macOS
remain unverified. A Windows run on 2026-11-30 covered the same focused-window path on
Windows 10 LTSC 21H2 with WARP and no GPU, including the Hex attachment chain
up to the request it prepared before signing out
([windows](windows.md)); protected windows, HDR, and ARM64 remain
unverified there. Real device login, real microphone-to-Console dictation, the
macOS menu bar's Console row, and three-OS end-to-end coverage remain unverified
here.

## Isolation From Annotate, Meetings, and Local Models

Choosing OpenCode Console in General's Speech model picker does not reroute
Annotate narration by itself: Annotate uses its local speech engine unless
**OpenCode Console annotations** (`labs.annotate_console`, the secondary
switch inside Labs › OpenCode Console, off by default) is also on alongside the
merged Lab. That switch applies only to full Annotate screen captures
(including replay): each non-silent `<=30 s` audio piece is sent to the
OpenCode Console model chosen in General's speech model picker along with one
image of the annotated frames for that time window. The image carries the
screen background and the user's ink, pins, lasers, and click marks, cropped
like the saved keyframes; multiple frames in one piece are composed into a
contact sheet. The model must accept images; transcription and audio-only
chat models fail explicitly, never falling back to local inference. Console
answers text only, so
Annotate's word times are estimated, spoken-cue keyframes are not cut from
them, and the transcript records source `remote` with the wire model. No
annotated frame, model, session, or login is an explicit failure, never a
silent fallback to local inference; the bundle still saves with a missing
transcript. Screenshots clips and phone narration stay local. Turning the
secondary annotations switch off returns Annotate to its saved local
transcriber and preserves saved Console choices; turning the whole Lab off
does the same while cancelling Console dictation.

Sign in and choose the Console model through General's Console card, which
the merged Labs › OpenCode Console Lab gates; `labs.annotate_console` shares
that saved model choice and requires `labs.console_dictation` to be on.

Console's separate optional frontmost-window attachment uses a quiet
ScreenCaptureKit read on macOS, the approved Linux X11, Sway
1.12+/river/wayfire/labwc, and KDE backends, or Windows.Graphics.Capture; it
is one dictation's context, never an Annotate recording. Meetings and the
read-only local APIs (`/streams`, `/transcriptions`) likewise never use the
Console backend; only `/dictations` follows the card.

With Console selected, listener start does not require a local model and the
local engine starts parked; hotkey model preparation and reload stay out of
the remote path. The retained local `transcription` pair does not become
active or enter a new lifecycle. Choosing a local card selects it again and
saves Local before local work starts; a failed settings save leaves Console
selected and starts no local work. A missing Console model or login is an
explicit failure, never a silent fallback to local inference.

## Recovery and Shutdown

The card selection is pinned before capture, and accepted local or remote jobs
still drain in submission order. A requested screenshot that is empty,
unsupported, denied, timed out, or failed aborts the Console request instead of
sending audio without it; the approved backends fail closed with no portal or
full-screen fallback. Successful focused-window context is a memory-only JPEG
of at most 2 MiB with a 1280-pixel long edge; a backend still working after
the shared two-second finish wait is detached, so its late result is never
attached to a newer recording.

Listener shutdown stops Console work before joining its worker: Linux and
Windows shut the remote worker down before joining the single output worker,
and macOS does so before draining inference, so a waiting job fails at once
instead of holding Quit. A blocking exchange already in flight cannot be
interrupted; it is left running and discarded when Hex exits. A cancelled
queued job never runs; macOS also fails a submission that races shutdown
instead of starting a new worker. On macOS, Labs › Keep cancelled words (off
by default) lets a local shortcut capture's cancel save one entry with its
local words, WAV, and Retry target; a Console capture never invokes that local
writer.

## Settings and Control Surface

General's Console card persists `labs.console_dictation` (the merged
**OpenCode Console** Labs opt-in switch, Models group, off by default), and
`labs.annotate_console` is the card's secondary **OpenCode Console
annotations** switch (off by default, requiring `labs.console_dictation` to be
on and sharing the saved Console model choice from General), alongside
`remote_transcription.backend`,
`remote_transcription.console.provider_key`,
`remote_transcription.console.model_id`,
`remote_transcription.console.variant`,
`remote_transcription.console.api` (`chat` or `transcription`; the
catalog-synced image capability is bookkeeping),
`remote_transcription.include_screenshot`,
`remote_transcription.include_clipboard`, and
`remote_transcription.include_hotwords` in the ordinary settings registry.
Both persisted booleans keep their names, so existing settings files load
directly. The one-time `annotate-console-merge` migration sets
`labs.console_dictation` on once when an older file only turned
`labs.annotate_console` on, and records its migration ID so a later choice to
turn the merged Lab off sticks. The backend records which General card is
selected and defaults to Local; the variant is empty for the model's Default;
all three context switches default to off.
`remote_transcription.include_hotwords` is also a boolean CLI/control key;
turning Labs › OpenCode Console off and on preserves it, and the Local backend
ignores all three Console context switches. Console tokens, device codes, login
state, catalog data, and session JSON are deliberately not settings keys or
`/control` fields, and there is no CLI free-form Console URL or API-key
setting.

An organization's `DisableOpenCodeProcessing` or `DisableLabs` lock closes
the whole OpenCode Console Lab: `labs.console_dictation` is forced off in
memory, and the secondary `labs.annotate_console` switch is also forced off in
memory (while the saved switches, `remote_transcription.backend`,
provider/model/variant, and all context switches stay preserved on disk).
`hex settings set labs.console_dictation on` and
`hex settings set remote_transcription.backend console` are refused as
`managed`, and leaving Console for Local stays allowed.

`DisableAnnotate` locks only the secondary annotations switch: in memory
`labs.annotate_console` reads off and `hex settings set labs.annotate_console
on` is refused as `managed`, while `labs.console_dictation` stays on and
Console dictation remains usable. The secondary switch's saved value and the
local `capture.transcriber` choice stay on disk. `labs.annotate_console` is
also locked by `DisableLabs` and `DisableOpenCodeProcessing`, which close
both switches.
