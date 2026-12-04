# Build and test

Part of [Hex for iPhone](../README.md).

Prerequisites: Xcode 26+ and [XcodeGen](https://github.com/yonaskolb/XcodeGen) 2.46.0+.

```sh
cd ios
xcodegen generate
xcodebuild test -project HEXMobile.xcodeproj -scheme HEXMobile -destination "id=<SIM_UDID>"
```

The emoji index files are generated and committed: after changing
`scripts/emoji-aliases-en.txt` or the sources, run `scripts/build-emoji-data.py`
(it downloads the pinned Unicode and CLDR files, or reads them from `--sources`).

The cleanup tagger's schema-3 Core ML package (`CleanupTaggerV3.mlpackage`, ~28.5 MB)
is downloaded on demand by the host app (`CleanupV3ModelStore`, release
`model-cleanup-tagger-3`) into `Application Support/models/cleanup-v3/`; neither
`HEX.app` nor `HEXKeyboard.appex` bundles its weights.

### Replaying real typing

`TypingReplayTests` runs converted swipe or tap recordings through the live key plane,
Swipe typing or Spatial autocorrect, and spacing. Prefix runner variables with
`TEST_RUNNER_` (`HEX_SWIPE_REPLAY`, `HEX_TAP_REPLAY`, optional `HEX_REPLAY_LIMIT` and
`HEX_REPLAY_OUT`):

```sh
TEST_RUNNER_HEX_SWIPE_REPLAY=/path/swipes.json xcodebuild test \
  -project HEXMobile.xcodeproj -scheme HEXMobile -destination "id=<SIM_UDID>" \
  -only-testing:HEXMobileTests/TypingReplayTests
```

See [`benchmark/typing-replay/README.md`](../benchmark/typing-replay/README.md) for the
JSON schemas, scoring metrics, public datasets, and `convert.py` commands.
