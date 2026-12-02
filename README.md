# Hex Preview for Android

**[Download Hex Preview 0.2.3 (build 2675)](https://github.com/anomalyco/hex/releases/download/android-preview-2675/HexPreview-0.2.3-preview.2675.apk)** · 75 MB · Android 12 or later · 2026-12-02

Hex Preview is the [Hex keyboard](https://anoma.ly/hex) for Android, before it reaches Google Play. It installs as its own app beside Hex from Google Play, and it finds its own updates: it checks this page's `latest.json` when you open it and at most once a day from the keyboard, shows what changed, and **Download update** opens the new build in your browser.

## Install

1. Open the download link above on your phone and download the APK.
2. Open it. Android asks whether your browser or Files app may install apps: tap **Settings**, turn on **Allow from this source**, then go back, tap the download again and tap **Install**.
3. Open Hex Preview and follow its setup: the microphone, Hex Preview as your keyboard, and the 190 MB speech model.

Updates install the same way: open the APK that Download update downloads and tap **Update** when Android asks.

## Check a download

- APK SHA-256: `295f9fb91e8e21a1b7c75e7a033a97bf91f2fb0ddfb43352277459490a3977be`
- Signing certificate SHA-256: `13:35:68:F6:F0:61:4F:E5:7B:C8:8D:AE:CA:32:AF:A7:2C:6A:B7:40:20:26:29:F7:52:FA:A0:33:BE:35:D9:8E`

Every Hex Preview build is signed with this certificate; Android refuses an update signed with any other. Check with `apksigner verify --print-certs` or `keytool -printcert -jarfile`.

## What changed

- A dictation is no longer lost when an app hides the keyboard: it goes into its field, or Hex offers Insert dictation.
- English now knows names, days, places and newer words: swipe or type Claude, Monday, ChatGPT.
- Russian keys (ЙЦУКЕН; keys only for now, no autocorrect or swipe yet). Hex is in Turkish when your phone is set to Turkish.
- Hex says when your phone has muted the microphone, instead of "No speech heard".
- Fixes: Enter in one-line fields, tapping a suggestion with text after the cursor, password chips on key colors, and the navigation bar in light and dark mode.
- Xiaomi HyperOS phones: a fix meant to keep dictation fast. Tell us if it is still slow.
- New in Labs, all off until you turn them on: Clipboard history, Emoji search, Hold space to move the cursor, Hold delay, Delete words when held, Key click volume, Dictation sounds.
- Also in Labs: SwiftKey layout, SwiftKey words, Learn new words, a compact German layout, Pick the English model for this phone, and a chip for what you just copied.

Earlier builds are on the [releases page](https://github.com/anomalyco/hex/releases?q=android-preview) (tags `android-preview-<build>`). Typing and dictation stay on the phone; the update check asks GitHub for this file and carries nothing about you.
