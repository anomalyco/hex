# Internal keyboard research

`HEXMobileResearch` is a separate iPhone app (`anomaly.hex.mobile.research`) with
the real keyboard extension, built from the same `HEXKeyboard` and `HEXShared`
sources under the separate `HEXKeyboardResearch` bundle ID. It shares the existing
App Group for keyboard settings. Both research targets use `ResearchTypingLogs/`;
public targets use `TypingLogs/`. Reading, sharing and deleting research logs never
falls back to the public directory, including when no research logs exist.

The research targets' typing-log switch (`research.typingLogs`) and every
`KeyboardBridge` key (Full Access reports, presence, commands, snapshots) carry a
`research.` prefix, and Full Access is announced on its own Darwin notification. So
Start training never turns on logging in Hex Keyboard, and Hex Keyboard's Full
Access never marks Hex Research Keyboard ready. Other shared keyboard settings
(layout, swipe, languages) are still shared with Hex.

## Public builds have no research collector

Only the research host includes `HEXResearch/`. Both research targets define
`HEX_RESEARCH` in **Debug and Release** to select the isolated log directory.
The two call sites in the shared app UI are guarded with that flag. The research keyboard includes neither the research sources nor
the network transport. Public `HEXMobile` and `HEXKeyboard` never compile them.

`HEXMobile/PrivacyInfo.xcprivacy` is unchanged. The research host has its own
manifest. Every public **Release** build runs `scripts/audit-ios-privacy.sh`
after embedding extensions. The gate checks:

- Generated target dependencies, source/resource phases and all configurations.
- Global and inherited xcconfig flags, including optional local includes.
- The pinned public privacy manifest SHA-256 and bundled app/keyboard manifests.
- App/extension `Info.plist`, compiled `.strings` and `.loctable` contents.
- `nm` and `strings` on the public app and every embedded extension.
  Debug source/object/module records are checked by filename so a checkout's
  directory name cannot trigger a false alarm; real symbols and executable
  strings are checked verbatim.
- Absence of research vocabulary resources.
- Absence of the `hexresearch` setup URL scheme in the public source and built plist.

Both research targets disable `SWIFT_EMIT_LOC_STRINGS` so internal UI copy cannot
be extracted into the public app’s shared localization catalog.

The source-only check is useful before building, but is explicitly **not** binary proof:

```sh
xcodegen generate --spec ios/project.yml
scripts/audit-ios-privacy.sh --source-only
scripts/audit-ios-privacy.sh /path/to/HEX.app
```

## First round on an iPhone

1. Install the development-signed `HEXResearch.app`. With an unlocked, paired
   iPhone, the install command for the fetched build is:

   ```sh
   xcrun devicectl device install app --device "$HEX_IPHONE" .lab-output/research-device/HEXResearch.app
   ```

   Set `HEX_IPHONE` to the device identifier shown by `xcrun devicectl list devices`.
   Developer Mode and an Apple development profile covering that device are required.
   Unsigned simulator builds cannot be installed on an iPhone.

2. Open **Hex Research**. Until setup is done it shows a two-step checklist that
   checks itself off from live state and shows only the step that's missing:
   - **Turn on the keyboard.** **Open iOS Settings** goes to the app's page; tap
     Keyboards, turn on **Hex Research Keyboard** and **Allow Full Access** (so the
     extension can write local files to the shared App Group). Back in the app,
     switch to the keyboard once in the try box with the globe key; it confirms
     Full Access itself (`KeyboardSetupMonitor`).
   - **Connect uploads** (optional). Scan the invite QR, **Paste invite link**, or
     **Type it in instead**; every path ends in the receiver confirmation below.
     **Skip, practice without uploading** keeps rounds on the iPhone.
3. Choose a pack (Sentences, QWERTY, Fast thumbs, Swipe, Bilingual, Code) and tap
   **Start typing**. Starting turns on local typing logs; the home screen says so
   before the tap, and **Settings › Record typing logs** turns them off.
4. Type. The current sentence (or a line of six words) shows large, with the next
   one muted under it. The whole line goes into one text field, so Backspace
   crosses spaces (fix `ad dress` by deleting the space), double spaces are
   harmless, and the keyboard sees the line's earlier words as it would in
   Messages. Space after the line's last word, or Return, finishes it: the field
   clears once per line and the next line takes its place; a swiped word's held
   space arrives with the next swipe and still counts. There's no next button: the
   only other control is **Done**. `ResearchFlow.LineInput` keeps each word's
   window from the end of the word before it to the space that followed it, and
   updates it when Backspace reopens a word; a word edited behind the cursor (and
   the next word typed after that edit) is left out. Finished lines are aligned
   word by word against the prompt (`ResearchFlow.align`, a minimum-cost
   alignment where a substitution costs its letters' dissimilarity): a typo or
   autocorrect miss (`juno` for `jump`) stays paired with its target, while a
   skipped word, a word split by a stray space and a stray extra word are left out
   without shifting the rest of the line onto the wrong targets. The prompt shows
   a skipped word struck through and faint, so the highlight visibly stays on the
   word being typed. In the log, a word's boundary moves back onto the Space (or
   Return) finger-down that ended it, and touches go to the word their finger came
   down in, whole gestures included, so a two-thumb overlap (the next word's first
   key down before Space lifts) keeps every touch in exactly one word. Windowed
   exports ignore fingers already down at the start and discard fingers still down
   at the end, retaining only complete gestures.
5. With a receiver connected and **Settings › Auto-send practice drills** on (the
   default), each finished line uploads in the background while you keep typing.
   A batch is read only once its last word is 2.6 s old, after `TypingLogger`'s
   2-second flush, so a gesture is never caught half-written; a live read ignores a
   log line whose newline isn't down yet. If the log hasn't caught up the batch
   waits for the next pass, and after a few passes (or once the keyboard is
   dismissed) it gives up, counting its words as skipped with the reason (no log
   file from Hex Research Keyboard yet, an unreadable log, or no touches for those
   words). An envelope over 30,000 bytes is halved, down to single words, so
   swipe-heavy batches stay under the receiver's 32 KiB limit. Encoded envelopes
   wait in `Application Support/HEXResearchPendingDrops/` (owner-only, readable
   after first unlock, at most 200 files / 10 MB) until the receiver answers, so a
   send cut short by iOS or a lost connection goes out on the next launch or
   return to the foreground. Refusals that would repeat (4xx other than 408/429)
   are deleted and reported with the receiver's own reason (`HTTP 400 ·
   unpinned_policy_hash`). A quiet counter (`24 words · 18 sent ✓`, `sending…`,
   `1 skipped`) shows progress, amber when something needs a look. **Done**
   (or leaving the app, which holds a background task at once) dismisses the
   keyboard, flushing its log, and sends what's left; the summary never says
   "Session sent" unless every word went out: otherwise it says Sending…, Partially
   sent, Upload refused or Nothing sent, with the reason. It also shows words,
   accuracy and words per minute, with
   **Keep going**. With auto-send off or no receiver, nothing leaves the iPhone   while you type: Done reads the session into one review (several request bodies
   if it's long) behind **Review & Send**, which opens the review sheet with
   **Approve & Send**, the exact bodies under **Inspect full JSON**, Export, or
   connect uploads. **Review last 60 seconds** and real-typing drops always need
   that review.6. Turn local logging off in Settings when finished. The existing raw day files
   remain local, with their existing 14-day retention and Delete all control.

The six packs cover everyday sentences (the default), QWERTY words, fast/fat-finger
taps and double letters, swipe paths, English alternating with
Spanish/German/French/Norwegian, and developer-word autocorrect traps. Sentences
are lowercase with no punctuation, so Space alone moves on. A pack deals its
prompts in shuffled passes: everything comes up once before anything repeats.
Configure languages and swipe through **Settings › Keyboard behavior** before a
Bilingual or Swipe session; turning the keyboard on stays in iOS Settings. Leaving
the app ends the session the same way as **Done**. **Settings › Prompt set** switches Train and
Holdout; a Holdout badge shows on the home screen while it's on.

Training and holdout prompt *words* are disjoint in pack metadata, within each pack
and across all of them (so holdout sentences use their own function words). Both splits use the
single committed `HEXResearch/vocabulary.json` index table: a UTF-8 JSON array,
sorted by UTF-16 code units, plus one newline. Its exact bytes are SHA-256 hashed;
unit tests check that every pack token is covered and both splits use the same
fingerprint. Index 0 means unknown. The encoder never
hashes or exports a free-typed word as a label. Holdout drops have
`trainingAllowed: false` and scope `["eval", "arena"]`.

## Session drops and wire contract

**Settings › Review last 60 seconds** (also **Drop last 60s session** in the
research build's Typing logs screen) selects the latest **research** session with touches in that wall-clock
interval and honors the selected Train/Holdout split. The log screen has its own
split picker, initialized from the lab selection.
The previous day's file is also read for midnight crossings. The day-file layout
dictionary is retained so a slice can refer to geometry logged earlier. NDJSON
is parsed once per round or session drop; all attempts and summary calculations
reuse the parsed rows.

`ResearchSieve` constructs fresh typed values matching Crucible's
`src/core/keyboard.ts` and `src/dataset/keyboard-bridge.ts`. It does not serialize
input dictionaries. String context, document IDs, dictation transcripts and candidate
words have no output fields. **Per-touch key codes and coordinates are included
and can reveal what was typed.** Unsupported keys become 255; unsupported
languages become `other`.
Layout definitions reject unsupported/duplicate IDs rather than invent geometry.

- Key IDs: ASCII, the bridge's fixed multilingual table at 128+, controls at
  240–250, outside/unknown at 255.
- Geometry: integer points, int16 bounds, JavaScript-compatible rounding.
- Layout identity: 16-hex FNV-1a over sorted sanitized keys in the bridge's exact
  `id,x,y,width,height` JSON order.
- Touch times: monotonic milliseconds relative to the first exported touch.
- Swipe latency: integer microseconds; confidence scores rounded to int16.
  Feature-only `chosenRank` is the **committed reading rank**, not correctness.
  In a prompt drill it is the known target's position in the top four.
- Autocorrect: observed edit/key distance, dictionary membership, undo route and
  microseconds. Legacy logs missing evidence omit the metric; they never imply
  a zero or a miss.
- Bounds: 16 layouts, 200 events, 512 touches/event, 64 language switches,
  30 KiB compact payload and 32 KiB request. An oversized session is rejected.
- A drill attempt is one token; multiple completed swipes in one attempt are
  rejected instead of mislabeling a retry as a successful trajectory.

The summary's target offset is mean radial distance in points, measured only when
tap count aligns with target letters. Swipe accuracy has a known-target
denominator. Decode percentiles combine observed insert, correction, and swipe
timings. The current Crucible contract has no standalone tap-latency field:
uncorrected tap `decode_us` contributes to the local summary, while correction and
swipe `decodeUs` travel in the payload. No metric is synthesized when absent.

The exact previewed/exported bytes are a schema-v2 `DropEnvelope` containing
`KeyboardTouchPayload`, domain-separated canonical content SHA-256, explicit
consent, licence restrictions, a coarse UTC day, and a random installation
pseudonym stored in Keychain. No device identifier, filename, absolute timestamp,
or raw session ID is sent. The receiver assigns dataset splits; it must honor the
licence and consent restrictions.

## Receiver setup

### Ten-second teammate setup

1. Install **Hex Research** from the **Hex Internal** TestFlight group.
2. Scan the team's setup QR with the iPhone **Camera** app and tap its link.
   Alternatively, copy the link and tap **Paste invite link** (setup checklist,
   Settings, or a review sheet), or **Type it in instead** and tap **Review invite
   link**. The typed field masks the credential; the app never shows the clipboard.
3. Check the exact HTTPS receiver host and path, masked token tail, and receiver
   policy digest. Tap **Save to Keychain**, or **Cancel** to leave settings alone.
   Opening a URL never saves credentials or sends a request. Saving replaces the
   receiver/token together in one device-only Keychain item. Every drop still
   requires its separate preview and approval, except practice drills while
   auto-send is on (the confirmation sheet says so).

The QR contains a `hexresearch://configure` URL with percent-encoded query values:

```text
hexresearch://configure?endpoint=https%3A%2F%2Freceiver.example%2Fv1%2Fdrops%2Fkeyboard.touch&token=EXAMPLE-ONLY-NOT-A-REAL-TOKEN&label=anomaly-dev
```

Use a URL builder (such as `URLComponents` and `URLQueryItem`) to encode each
value, then render that URL as a QR **locally**. The example is not a credential.
The real link/QR contains a credential: distribute it privately, never put it in
issues, public docs, analytics, or a third-party QR generator. Issue write-only
tokens at the receiver; the app can validate their syntax, not their permissions.

The endpoint must be HTTPS with a nonempty host and the exact literal path
`/v1/drops/keyboard.touch`, without user credentials, query or fragment. The token
is trimmed and must contain 16–256 printable, non-whitespace ASCII characters.
The optional label accepts 1–32 ASCII letters, digits or `._-`. Duplicate and
unknown parameters, other routes and redirects are refused. Labels never replace
the displayed destination. Only **Hex Research** registers `hexresearch`.

### Manual setup

Configure the **complete** HTTPS endpoint ending in
`/v1/drops/keyboard.touch` and a **write-only** Bearer token in the research UI.
Both are stored in this app's device-only Keychain. There is no default endpoint,
embedded token or GET/list client. Redirects are refused. Export remains
available without a connection. The only automatic uploads are practice drills
while **Auto-send practice drills** is on; those retry a failed send in the
background and wait on disk until the receiver answers. Nothing else is sent without a review.

The receiver must explicitly pin both digests shown under **Receiver policy**:
`ResearchDrop.policy` (`hex-keyboard-zero-prose/v1`, `preview-required`, SHA-256
`af3707125c169826d6fdc854cedf2fd0a8e6fe4743e8668f6131f3cb5abb67b9`) for every
previewed upload, and `ResearchDrop.drillAutoPolicy` (`hex-keyboard-zero-prose/v2`,
`drill-auto-send`, SHA-256
`f28bb587707c59f480dad1bba5b3e9c9e9e3e62e9165eff20f5ea958b0c1d0d5`) for practice
drills sent without one. The encoder refuses the v2 policy for anything but a
`prompt_drill` payload, and `consent.mode` stays `prompt-drill` either way. Both
describe the versioned closed, zero-prose projection. This is an
internal feature-only policy, not an attestation that an unrelated server policy
or an audio/prose scanner ran. Do not copy an arbitrary server policy hash into
this collector. A receiver with a different pinned policy should reject it.
No live upload is necessary to run the drill or export a drop.

## Internal TestFlight releases

Create a **separate Xcode Cloud workflow** for the research app in App Store
Connect / Xcode. This is a one-time administrative setup; the GitHub workflow
only cuts the tag and does not create or change Cloud configuration.

1. Register the research app (`anomaly.hex.mobile.research`) and keyboard
   (`anomaly.hex.mobile.research.keyboard`), with signing and the existing App
   Group entitlement available to both. Create the research App Store Connect
   app record and its **Hex Internal** internal TestFlight group; add teammates.
2. Use `anomalyco/hex`, project `ios/HEXMobile.xcodeproj`, scheme
   **HEXMobileResearch**. The existing `ios/ci_scripts/ci_post_clone.sh` generates
   the project and restores the pinned Swift packages. Use the same supported
   Xcode version as the public workflow, and Archive in **Release** for iOS.
3. Set the start condition to **tag changes matching `ios-research-*` only**.
   Disable branch/PR/scheduled starts on this workflow. Keep the public workflow
   restricted to `ios-beta-*`; it must never match research tags.
4. Add the post-action **TestFlight Internal Testing → Hex Internal** for the
   research app. Xcode Cloud manages build numbers and signing. Do not enable
   external testing or App Store distribution on this workflow.
5. After the change lands on `dev`, manually run **Release Hex Research**
   (`release-ios-research.yml`) from `dev` in GitHub Actions. It creates the
   prerelease `ios-research-<sha12>`. Re-dispatching the same commit leaves the
   existing release alone. Confirm the Cloud build uses **HEXMobileResearch**
   and appears in the research app's **Hex Internal** group.

The GitHub workflow has no schedule, defaults to read-only permissions, and gives
only the tag job `contents: write`. It uses the public workflow's pinned checkout
action. It never cuts `ios-beta-*` tags or builds/distributes the public app.

## Verification

Run Xcode work on an admitted worker:

```sh
hivemind run --kind xcode-test --fetch -- sh -c \
  'xcodegen generate --spec ios/project.yml && xcodebuild test -project ios/HEXMobile.xcodeproj -scheme HEXMobileResearch -only-testing:HEXResearchTests CODE_SIGNING_ALLOWED=NO'

hivemind run --kind xcode-build -- sh -c \
  'xcodegen generate --spec ios/project.yml && xcodebuild build -project ios/HEXMobile.xcodeproj -scheme HEXMobile -configuration Release -destination "generic/platform=iOS" CODE_SIGNING_ALLOWED=NO'

hivemind run --kind xcode-build -- sh -c \
  'xcodegen generate --spec ios/project.yml && xcodebuild build -project ios/HEXMobile.xcodeproj -scheme HEXMobileResearch -configuration Release -destination "generic/platform=iOS" CODE_SIGNING_ALLOWED=NO'
```

The sieve tests include fake passwords, OTP digits, medical prose, UUIDs, malicious
language/key labels, malformed input, missing/duplicate geometry, incomplete
gestures at both window boundaries, reversed clocks, multiple sessions, shared
vocabulary fingerprints, isolated log directories, split
disjointness, consent, request hashing and transport URL validation. The public
keyboard's existing real-input log replay test checks tap/correction timings;
a separate test checks swipe scores and the bilingual partner.

`ResearchSetupLinkTests` cover the URL/token/label grammar, ambiguous parameters,
redirect refusal, masked display values, no writes on open/cancel/invalid links,
confirmation identity, replay refusal, and explicit retry after a Keychain error.
Run the privacy-gate regressions with
`python3 -m unittest discover -s scripts -p 'test_audit_ios_privacy.py'`.

`ResearchFlowTests` cover the checklist state from live keyboard and receiver
status, the shuffled deck, the receiver label/host display and the daily sent
count. `ResearchAlignmentTests` cover word alignment (typos kept, skipped, split,
joined and stray words left out without shifting), word windows through double
spaces, Backspace across a space and edits behind the cursor, held-space swipes
arriving together, line rollover on Space after the last word or Return, one
batch per finished line, and words per minute. `DrillUploaderTests` cover the
disk outbox (saved before sending, reloaded on launch, deleted on 2xx or a final
4xx), the receiver's refusal reason, giving up on an unreadable log instead of
retrying forever, the summary headline and live counter, live log reads that
skip a half-written line, and two-thumb overlaps keeping every touch in one word. `DrillAutoSendTests` pin both
policy digests, check that only auto-sent prompt drills carry the v2 policy, and
split a swipe-heavy batch under the envelope limit with the real encoders.
`ResearchSieveTests` check that `vocabulary.json` is byte-for-byte the encoder's
table for every pack word, with no unknown targets.

`HEXResearchUITests` launch with `--research-reset` and a faked keyboard state
(`--snap-state`). They check that the checklist shows only the missing step,
that a ready keyboard goes straight to training, that a whole sentence typed into
one field counts word by word and rolls into the next on Space after its last
word (a skipped word left out) with no next button, that Done shows the summary and Keep
going starts the next session, and that a typed setup link
still needs the confirmation (Cancel exits without saving). The checked-in
visual references are `HEXResearchUITests/Goldens/research-setup-checklist.png`,
`research-home.png` and `research-setup-confirmation.png`. These are for human review, not a
pixel-tolerance assertion. The reference JSON fixtures also compare the Swift
projection and complete envelope with Crucible's bridge, closed schema and
admission gate (the fixture README records the reference commit).

Simulator tests prove projection and build isolation. A physical iPhone is still
the acceptance test for extension enablement, touch feel,
and the first approved upload to the configured receiver.
