---
"@kitlangton/hex": patch
---

`host.close()` can be retried after it rejects with `shutdown-failed`: the next call checks the helper again and resolves once it has exited. Calls made while a shutdown is in progress still share it.
