---
"@kitlangton/hex": patch
---

`stream.pushSamples()` sends only the bytes of a Node `Buffer`, split at 256 KiB, instead of the `Buffer`'s whole backing memory.
