---
"@kitlangton/hex": patch
---

`stream.events()` delivers the `final` event of long streams instead of failing with `invalid-response` once it passes 64 Ki characters. Stream events are now bounded at 16 Mi characters; other event streams keep their 64 Ki limit.
