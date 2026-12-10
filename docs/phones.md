# Phones dictate through this computer (Labs)

Labs › Phones can dictate through this computer (`labs.phones`, off by
default, every OS) lets a paired phone send its dictation audio to this
computer's Hex and get the text back. A low-end phone dictates on the
desktop's bigger model; the desktop's own dictation always goes first.
Requested in #3170, #2157, #729 and #957.

Code: `src/phones/` (networks, paired phones, `hex phones`) and
`src/local_api/phones.rs` (the listener and its routes).

## Where it listens

A second listener, separate from the owner's local API, on
`labs.phones_port` (47831 by default). It binds nothing while the lab is off,
and never `0.0.0.0`, `::`, or a public address. `labs.phones_network`:

| Value | Binds | Answers peers from | Encryption |
| --- | --- | --- | --- |
| `tailnet` (default) | this computer's Tailscale addresses | `100.64.0.0/10`, `fd7a:115c:a1e0::/48` | WireGuard |
| `local_network` | this computer's private address | `10/8`, `172.16/12`, `192.168/16`, `fc00::/7` | **none** |
| `this_computer` | `127.0.0.1` | loopback | your proxy's (`tailscale serve` gives HTTPS) |

Addresses come from the routing table: the source address this computer
would use for Tailscale's resolver (`100.100.100.100`, `fd7a:115c:a1e0::53`)
or for the default route. A tailnet IPv4 address counts only when the
`fd7a:115c:a1e0::/48` address is present too, so a carrier's `100.64/10`
address is never mistaken for a tailnet. The supervisor rescans every 5 s,
so Tailscale coming up, a new Wi-Fi network, or a settings change rebinds
within seconds.

A connection from outside the chosen network's ranges is closed unanswered.
`Host` is required and must be one of the bound addresses (with its port, if
given) or the host of `labs.phones_url`.

For `this_computer`, set `labs.phones_url` to the address phones use, for
example:

```sh
hex settings set labs.phones_network this_computer
tailscale serve --bg --https=443 http://127.0.0.1:47831
hex settings set labs.phones_url https://mac.your-tailnet.ts.net
```

## Pairing

```sh
hex labs on phones
hex phones pair      # QR code plus address and a one-time code
hex phones list
hex phones revoke <id>   # or --all
```

`hex phones pair` writes a one-time code to `phones.json` (owner-only,
beside `settings.json`). It is ten Crockford base-32 characters
(`ABCDE-FGHJK`; case, dashes and look-alike letters don't matter), works
once, expires after five minutes, and allows five wrong tries. The QR code
holds `hex-pair://v1?url=<address>&code=<code>`.

The phone sends:

```http
POST /pair
Content-Type: application/json

{"code": "ABCDE-FGHJK", "name": "Pixel 8"}
```

`200 {"token": "hexp_…", "id": "a1b2c3d4", "name": "Pixel 8", "apiVersion": "2"}`.
The token is shown once; Hex keeps only its SHA-256. Errors:
`403 pairing-not-started` (no code waiting, expired or used up),
`403 pairing-code-wrong`, `409 too-many-phones` (16).

## Routes

Every request but `/pair` sends `Authorization: Bearer hexp_…`. The owner's
local API token is refused here, and a phone token is refused on the owner's
API. Nothing else of the local API exists on this port: no `/control`,
`/dictations`, model preparation, meetings, or profiling (all `404`).

| Route | |
| --- | --- |
| `GET /health` | `{version, apiVersion}` |
| `GET /capabilities` | `{apiVersion, audioFormats, streams, model, language, maxClipMs}`: the model dictation holds |
| `POST /transcriptions` | `audio/wav`, at most 30 s and 6 MiB: `{transcript, durationMs}` |
| `POST /streams`, `/streams/{id}/…` | live streaming, exactly as [`streams.md`](streams.md) |

Phones get raw text: `process`, `timestamps` and `model` query parameters
answer `400 invalid-request`. A clip runs only on the model dictation holds:

| Status | Code | When |
| --- | --- | --- |
| 503 | `engine-unavailable` / `model-not-loaded` | no dictation engine, or no GGUF model loaded |
| 503 | `computer-busy` | dictation kept the engine busy for 20 s; fall back to the phone's own model |
| 413 | `clip-too-long` | over 30 s or 6 MiB; use `/streams` |
| 429 | `queue-full` | another clip is being transcribed |
| 429 | `rate-limited` | over 20 requests a second (bursts of 40) |
| 429 | `too-many-attempts` | 10 bad tokens or codes from this address in a minute; wait a minute |
| 401 | (no body) | missing, wrong, or revoked token |
| 403 | `invalid-host` | `Host` doesn't name this listener |

## OpenAI-compatible transcription

`POST /v1/audio/transcriptions` takes OpenAI's audio transcription request on
the same listener, so a client written for it (an OpenAI SDK with a custom base
URL, a self-hosted Whisper front end) can use this computer's Hex. Its API
key is a paired phone's token: pair once with `hex phones pair`, and use the
`token` that `POST /pair` returns.

```sh
curl http://100.101.1.2:47831/v1/audio/transcriptions \
  -H "Authorization: Bearer hexp_…" \
  -F file=@clip.m4a -F model=whisper-1
```

- `multipart/form-data` with `file`: WAV, MP3, M4A/AAC, FLAC, Ogg (Vorbis
  or Opus), or WebM/MKV audio, decoded in memory and never saved; at most
  30 s and 6 MiB.
- `model`, `language`, `prompt` and `temperature` are accepted and ignored:
  the model and language dictation holds decide.
- `response_format`: `json` (default, `{"text"}`), `text`, or `verbose_json`
  (`{task, language, duration, text, segments: []}`); others answer `400
  unsupported_response_format`.
- Errors use OpenAI's shape, `{"error": {"message", "type", "code"}}`, with
  the codes above in snake case (`computer_busy`, `audio_too_long`,
  `queue_full`, `model_not_loaded`).

## Sharing the engine

There is one model. A phone's clip waits for dictation and then runs on
dictation's loaded model (`Placement::SharedOnly`); unlike an owner's
`/transcriptions`, it never loads a copy of its own, so a clip over 30 s, a
different model, or a dictation that stays busy is refused instead.
`/streams` already yields to dictation and catches up afterwards. One live
stream exists at a time across the owner's apps and phones.

## Privacy and threat model

- Audio is never saved, and phone text isn't kept in History, Paste Last,
  or the clipboard. Logs record only that a phone paired (its id) and
  listener start and bind failures: never audio, text, names, or addresses.
- Someone else on the network needs a paired token; ten wrong tries lock
  their address out for a minute.
- A leaked token can only transcribe audio it sends itself; revoke it with
  `hex phones revoke`. A revoked phone's open stream ends within its 10 s
  lease.
- A photographed QR code goes stale after five minutes or one use.
- On `local_network`, audio, text, and the token cross the network
  unencrypted: anyone who can read the Wi-Fi traffic can read them. Use a
  tailnet, or `this_computer` behind `tailscale serve`, for encryption.
- Browsers: no CORS headers, a bearer header rather than a cookie, and the
  `Host` check, so a web page can't drive the listener.

## Not yet

- A pairing sheet with the QR code in the window (pairing is `hex phones
  pair` for now) and `hex status` reporting the listener.
- `hex service` (a headless box) serving phones.
- Global-mode processing and vocabulary for phones (#729).
- Hex on another computer as a client of this one (#957, #603).
