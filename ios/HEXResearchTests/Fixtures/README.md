# Crucible reference fixtures

Generated against Crucible commit `0c91ae2824df65385ec1c8760465c0f7a4bf7409`.

- `crucible-features.json`: `fromTypingLogs` in
  `src/dataset/keyboard-bridge.ts`, given `ResearchSieveTests.fixture`, phone/60 Hz,
  primary `en`, partner `es`.
- `crucible-envelope.json`: the feature payload wrapped in the schema-v2 drop
  envelope. `Dataset.contentHash` supplies the canonical content hash. The
  complete object passes `Schema.decodeUnknownSync(Dataset.DropEnvelope,
  { onExcessProperty: "error" })` and `Admit.admit` with a holdout/private record,
  no blobs, and the collector's zero-prose policy digest explicitly pinned.

The Swift tests compare their actual emitted JSON against these objects; only
the random drop ID is excluded from the envelope comparison. The fixture's date,
participant pseudonym and record identifiers are synthetic.
