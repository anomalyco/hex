---
"@kitlangton/hex": patch
---

Overlapping `stream.pushSamples()` calls send their audio in call order instead of interleaving requests of chunks over 256 KiB, and `heartbeat()` and `finish()` go after every push called before them, so a push that is not awaited is never overtaken or lost. `cancel()` is still sent at once, so it can stop a pending push or `finish()`. `pushSamples()` copies its samples before it returns, so the caller may reuse its buffer at once. A failed call rejects only its own promise; later calls still run.
