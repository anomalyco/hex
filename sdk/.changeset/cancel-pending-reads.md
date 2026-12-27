---
"@kitlangton/hex": patch
---

`create()` no longer rejects a valid startup handshake when the helper's later stdout arrives in the same chunk; the 16 KiB limit applies to the handshake line only. Aborting `models.prepare()` and calling `return()` on a dictation stream now end a body read that is still waiting for bytes, even with a custom `fetch` that does not tie the response body to the request signal.
