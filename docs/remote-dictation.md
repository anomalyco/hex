# Remote Dictation

Remote Dictation lives behind **Labs › Remote dictation**
(`labs.remote_dictation`, CLI name `remote-dictation`, Models group, every OS,
off by default). Local speech (`transcription`) and remote speech
(`remote_transcription`) coexist: General always shows the local Speech model
and language rows, and when the lab is on also shows a separate Remote
dictation row. Choosing a local model never turns `use_for.dictation` off.
Turning the lab off returns all dictation and Annotate routing to local while
preserving the saved remote backend, model selections, sign-in, and
`use_for` flags; turning it back on restores them.

The merged Lab covers General's Remote dictation row and dialog, OpenCode Console sign-in and
catalog choices, Custom API settings, local and Remote OpenCode backends, and
full Annotate screen recordings. `remote_transcription.backend` takes
`console` (default), `custom`, `opencode`, or `opencode_remote`, and
`use_for.dictation` and `use_for.annotate` both default to false so local
speech stays active until chosen.

## Backends and Explicit Routing

`remote_transcription.backend` selects one of four remote backends:
`console` (default), `custom`, `opencode` (local OpenCode), or
`opencode_remote` (Remote OpenCode). There is no `local` sentinel; local
speech is the separate `transcription` selection. Two explicit switches choose
which routes use the selected remote backend:

- `remote_transcription.use_for.dictation` (off by default) routes listener
  dictation (a shortcut, `hex dictation`, or the local API's `/dictations`).
- `remote_transcription.use_for.annotate` (off by default) routes full
  Annotate screen captures (including replay).

The lab must also be on and the backend allowed by managed policy. When the
lab is off, the backend is blocked, or the matching `use_for` switch is off,
that route stays local while the saved remote settings remain intact. A
capture pins its backend, model, variant, and context before audio starts; a
later change does not affect it. When remote routing is active, a missing
model, credential, or configuration is an explicit failure, never a silent
fallback to local inference.

The card has three tabs: **Console**, **OpenCode**, and **Custom API**. The
OpenCode tab merges local and Remote OpenCode behind a **Server** row with
`Local | Remote` segments. That choice is persisted in
`remote_transcription.backend` as `opencode` or `opencode_remote`; the
separate `remote_transcription.opencode.*` and
`remote_transcription.opencode_remote.*` slots keep their own saved model
selections, with no transient Local side state.

Console and both OpenCode servers share one searchable **Model** row listing
every model from every provider, with the provider shown as secondary text.
The catalog's preferred default is listed first and marked recommended,
followed by OpenCode's managed provider and then other providers; pricing
appears under the Model row and reasoning effort in a separate Variant row.

Listener dictation follows the selected remote backend only when
`labs.remote_dictation` is on, the backend is allowed, and
`use_for.dictation` is true. Hotkey remote dictation always includes
canonical Vocabulary hotwords, while programmatic `/dictations` captures are
audio-only and never collect hotwords or Screenshot context.

Full Annotate captures use the selected remote backend only when the lab is
on, the backend is allowed, `use_for.annotate` is true, and
`DisableAnnotate` is not set; they send annotated frames without hotwords.
Image input is optional: when the selected backend/model does not accept
images (`effective_image_input()` is false), Annotate sends the narration
audio only to the remote model, with no error and no silent local fallback.

Everything else stays local even while remote dictation is active: Meetings,
the read-only local APIs (`/streams` and `/transcriptions`),
drop-transcribe, `hex transcribe`, Screenshots/standalone clips, phone
captures, and History's local Transcribe again.

### OpenCode Console (`console`)

Sign in with Console's OAuth device authorization: the card shows the user
code and same-origin verification URL, opens it, and polls until approval,
cancellation, or expiry. Login, refresh, catalog, and logout run on background
threads. Tokens and device codes live only in the owner-only
`console-session.json` (`0600`, refuses a final symlink); no token, device
code, transcript, image, base64 body, or full verification URL is logged. UI
and dictation workers share one process-wide session owner that single-flights
refresh; a 401 is replayed at most once inside the same device-login family.
There is no Console URL or API-key field.

The catalog is `GET /api/v1/models` with Bearer auth and optional `x-org-id`.
It is one flat list sorted by provider ID then model ID (byte-lexicographic,
case-sensitive). It accepts audio chat models (chat-completions or
generate-content protocols) and managed `opencode` transcription models
(`type: transcription`, `transcriptions` protocol); both need text output and
WAV-compatible audio input. Chat models may also declare image input for
Screenshot; image input is never a requirement for listing or capturing.
Zero-priced models, including managed Free-only entries and zero-priced BYOK
entries, are kept alongside paid models. Reasoning variants come from
`capabilities.reasoning.effort` when supported: trimmed, non-empty, without
`default`, deduplicated, in catalog order. Display names come from
provider/model names with key/ID fallbacks; selection and wire requests use
keys and IDs.

Balance reads `GET /api/billing/drawer/status` against Console
(`https://opencode.ai/console` in the official build), with `?fresh=true` on a
manual refresh so the read uses the writer. Amounts are USD micro-cents
decimal strings (1 USD = 100,000,000): owners and admins see
`balanceMicroCents` and `billingMode` inside `billing` (non-admin members get
`billing: null`); everyone gets top-level `funded` and `overdue` flags plus
`autoRecharge.enabled`. Parsing is allowlist-only and errors
never echo the response body.

Inference sends Chat Completions (`/chat/completions`, non-streaming, optional
top-level `reasoning_effort` for a chosen chat variant) or managed
transcription (`/audio/transcriptions` on the Console inference base,
multipart with a 16 kHz mono 16-bit PCM WAV and optional plain `prompt`).
Screenshot is an independent default-off switch under **Use remote for ›
Dictation** (Card 2), shown only when `use_for.dictation` is on and the
selected model accepts images. Hotkey dictation always includes canonical
Vocabulary hotwords (there is no Hotwords switch). **Labs › Read text from
screen** (`labs.local_ocr`) is strictly local-only and never adds OCR context
to remote requests.
`Lock::OpenCodeProcessing` disables the Console backend.

### Custom API (`custom`)

Custom API is configured on Card 1 of the Remote dictation dialog (backend
`custom`), powered by the `opencode-ai` crate over Hex's `src/net` stack
(platform roots and system proxy behavior are preserved). Its provider and
model picker uses Hex's static, bundled models.dev v2 snapshot
(`src/models_dev/snapshot.json.gz` plus built-in ASR providers, embedded at
compile time and offline-only: no network, disk cache, or hot-update runs in
Hex; maintainers regenerate the snapshot with `scripts/update-models-dev.py`).
A manual **Custom provider** mode covers custom endpoints. Both `http://` and
`https://` base URLs are allowed; other schemes are rejected. Loopback hosts
(`localhost`,
`127.0.0.0/8`, `::1`) bypass the proxy. Redirects are not followed, the
connect timeout stays 15 seconds, and the exchange itself has no Hex-imposed
deadline (responses are capped at 64 MiB).

Eight protocols are supported:

- **Chat:** `openai-chat` (default), `openai-responses`, `google-gemini`.
- **ASR:** `openai-transcriptions`, `google-transcriptions`, `deepgram`,
  `elevenlabs`, `assemblyai`.

Default base URLs: OpenAI protocols use `https://api.openai.com/v1`; Gemini
protocols use `https://generativelanguage.googleapis.com/v1beta`; Deepgram
`https://api.deepgram.com`; ElevenLabs `https://api.elevenlabs.io`; AssemblyAI
`https://api.assemblyai.com`.

Card 1 shows the provider/model picker (or model ID field for the manual
Custom provider) and collapsible **Advanced**: `base_url` (trimmed; blank
uses the provider or protocol default; with Reset), `protocol` (when multiple
options apply), `image_input` (default true; effective only for chat
protocols, always false for ASR), `variant` (manual model reasoning effort
for chat protocols; empty or `default` is omitted), and JSON `headers` and
`body`. `headers` is an object of string values; `body` is a JSON object
merged into the provider request body (stored as
`remote_transcription.custom.extra_body`; not accepted by Deepgram).
`remote_transcription.custom.provider_id` records the chosen provider
(`"custom"` for the manual Custom provider, a models.dev provider ID for a
catalog provider, or `""` from an older manual config). **Screenshot** is
not on Card 1: it is a separate default-off switch under **Use remote for ›
Dictation** on Card 2, shown only when `use_for.dictation` is on and the
selected model accepts images, so Advanced is always above Screenshot, never
below it.

API keys and custom headers are stored only in the owner-only `0600`
`remote-secrets.json` file beside the Console session (atomic, refuses a
final symlink, preserves malformed bytes as an unreadable backup) — never in
`settings.json`, `history.json`, CLI/control fields, or diagnostic logs.
Secrets are isolated per provider: the manual slot (`""` or `"custom"`) uses
the top-level `api_key` and `headers` fields, while each catalog provider ID
uses its own `provider_api_keys` and `provider_headers` entries so switching
providers never mixes keys or headers across providers.

`Lock::OpenCodeProcessing` does **not** block Custom API: it stays usable when
OpenCode requests are disabled.

### OpenCode (local) (`opencode`)

Reuses an already-running OpenCode server discovered through the existing
`service*.json` loopback/WSL discovery; Hex never launches, probes, or
searches for an OpenCode binary. If no compatible server is running, the
backend fails explicitly.

The catalog reads `GET /api/provider` and
`GET /api/model?types=chat&types=transcription` (10-second discovery and
request deadlines) with allowlist-only decoding: provider/model overlays,
settings, headers, and bodies are ignored so provider secrets never enter
memory or diagnostics. Models stay when enabled and not deprecated.
Transcription models map to ASR; chat or untyped models require WAV-compatible
audio input and text output, with image input recognized for Screenshot;
zero-cost models are kept. Variants come from `variants[].id` (trimmed,
non-empty, not `default`, deduplicated in order). The result is sorted by
provider then model ID.

Inference is stateless: `POST /api/experimental/generate/transcription` with
the selected provider/model/variant, base64 WAV audio, optional context images,
and optional prompt. It supports both ASR models and audio-chat models.
`Lock::OpenCodeProcessing` disables this backend too.

### Remote OpenCode (`opencode_remote`)

A user-supplied OpenCode V2 server, configured with `base_url` in the Remote
Dictation card. Both `http://` and `https://` URLs are allowed; other schemes
are rejected. Loopback hosts (`localhost`, `127.0.0.0/8`, `::1`) bypass the
proxy; other hosts use Hex's `src/net` platform roots and system proxy
behavior. Redirects are not followed, connecting keeps the 15-second cap, and
the base URL may include a path prefix (trailing slashes are stripped).

When a password is stored, requests send `Authorization: Basic
base64("opencode:<password>")` (username `opencode`); a blank password sends no
password header. The password lives only as `opencode_remote_password` in the
owner-only `0600` `remote-secrets.json` file beside the Console session —
never in `settings.json`, `history.json`, CLI/control fields, or logs, and it
is redacted from errors. The backend reads `GET /api/info` first (a 401 reports
a rejected password or token; a 404 means an outdated server), then the same
allowlist-only provider and model catalog endpoints as the local OpenCode
backend, ignoring overlays, settings, headers, and bodies. Model filtering,
variants, and error mapping match the local OpenCode backend.

Inference uses the same stateless
`POST /api/experimental/generate/transcription` request with audio, optional
context images, prompt, and variant over an unbounded exchange (16 MiB response
cap). It supports ASR and audio-chat models. `Lock::OpenCodeProcessing` locks
this backend too.

## Capture and Queue

Remote captures are whole-clip and non-streaming: live words, Faster live
text, Stop phrase, and live-typing previews are unavailable, and `partials`
yields nothing. Remote dictation skips Silero VAD (the pure-math LevelGate
still discards numerically silent clips) and the CleanupTagger; switching
dictation to remote parks the local transcription engine to free VRAM and
cancels in-flight local preparation, while Meetings and `/streams` lazily
reload it when needed. Output processing, personal transforms, History, and
paste are unchanged. Remote jobs share one serial worker queue (two waiting
jobs plus one active; excess work fails safely). Queue wait and the exchange
have no fixed overall deadline; connecting is still bounded by the same
15-second cap as other Hex requests. A panicking or stopped worker fails its
waiter; there is no automatic retry.

Programmatic `/dictations` captures are Service jobs: never processed or pasted, and
`/finish` waits 120 seconds only for a local pin while remote pins wait
unbounded. A remote programmatic capture has no partials and its 201 reply
(and SDK `recording.backend`) reports `local` for local captures, or
`console`, `custom`, `opencode`, or `opencode_remote` for remote ones.

## Failures and Diagnostics

Failed remote dictations show the full diagnostic message in the in-app
multi-line failure notice and the Settings status banner.
For diagnosis, `hex logs` tails `live.ndjson` and `hex logs --process` tails
`process.log`; on Linux the service journal is also available through
`journalctl`. Failure messages include the HTTP status and sanitized server
error fields, preserve newlines, and never include passwords, tokens, or raw
response bodies.

## Settings, Control, and Policy

General always shows the local Speech model and language rows; when Labs ›
Remote dictation is on it adds a Remote dictation row that opens the compact
Remote dictation dialog (header with title and close `x` button, settings
body, and no footer or lab toggle inside the dialog). The lab switch is Labs ›
Remote dictation (`labs.remote_dictation`), which the Labs pane or CLI sets;
the dialog edits these ordinary settings keys:

- `remote_transcription.backend` (`console` (default), `custom`,
  `opencode`, or `opencode_remote`).
- `remote_transcription.use_for.dictation` and
  `remote_transcription.use_for.annotate` (booleans, default false): explicit
  routing for dictation and Annotate.
- Console: `remote_transcription.console.provider_key`,
  `remote_transcription.console.model_id`,
  `remote_transcription.console.variant`, and
  `remote_transcription.console.api` (`chat` or `transcription`).
- Custom: `remote_transcription.custom.provider_id` (models.dev provider ID,
  `"custom"` for the manual Custom provider, or `""` for the legacy manual
  slot), `remote_transcription.custom.protocol`,
  `remote_transcription.custom.base_url`,
  `remote_transcription.custom.model_id`,
  `remote_transcription.custom.image_input` (default true),
  `remote_transcription.custom.variant`, and
  `remote_transcription.custom.extra_body`.
- OpenCode: `remote_transcription.opencode.provider_key`,
  `remote_transcription.opencode.model_id`,
  `remote_transcription.opencode.variant`, and
  `remote_transcription.opencode.api`; `opencode.image_input` is internal
  bookkeeping.
- Remote OpenCode: `remote_transcription.opencode_remote.base_url`,
  `remote_transcription.opencode_remote.provider_key`,
  `remote_transcription.opencode_remote.model_id`,
  `remote_transcription.opencode_remote.variant`, and
  `remote_transcription.opencode_remote.api`;
  `opencode_remote.image_input` is internal bookkeeping.
- Context: `remote_transcription.include_screenshot` (under **Use remote for ›
  Dictation** on Card 2 when `use_for.dictation` is on and the model accepts
  images). `labs.local_ocr` is local-only and never adds OCR context to remote
  requests.

`hex status` shows `Local model`, `Remote model` (model, backend, and
readiness state or summary), and `Use remote` (active `dictation` /
`annotate` routes, or `none`) when Labs › Remote dictation is on; the
upstream single `Model` line is unchanged when the lab is off. `StatusReport`
keeps `CONTROL_VERSION = 6` and adds an optional `remote` object
(`backend`, `model`, `readiness`, `use_for`) when the lab is on. `permissions.transcription_model` reflects remote readiness while
remote dictation is active, and `hex model list` does not mark a local model
selected while remote dictation handles dictation.

Console tokens, device codes, catalog data, session JSON, the Custom API
keys, custom headers, and `opencode_remote_password` are deliberately not
settings or `/control` fields. They stay in `remote-secrets.json`, with
per-provider API keys and headers isolated by `provider_id`.

An organization's `DisableLabs` lock closes the whole Remote Dictation Lab:
`labs.remote_dictation` is forced off in memory while saved settings remain
on disk, and all dictation and Annotate routing returns to local.
`DisableOpenCodeProcessing` (`Lock::OpenCodeProcessing`) disables the
OpenCode Console, local OpenCode, and Remote OpenCode backends:
`remote_transcription.backend` set to `console`, `opencode`, or
`opencode_remote` is refused as `managed`, while Custom API and local speech
remain usable and saved choices stay on disk. `DisableAnnotate` leaves Remote
Dictation itself usable, keeps `labs.remote_dictation` on in memory, and
turns the remote Annotate route off (the runtime gate reads `Lock::Annotate`;
there is no separate annotations setting to change or report as `managed`).
