# Windows PE Packaging Tools

Zero-dependency C11 helpers (only `kernel32.dll` plus the C runtime) used when
packaging Blood Hex on Windows.

## Build

Compile with Clang (MSVC target) and `lld-link`. Use `-fms-runtime-lib=static`
(`/MT`) so the shipped `blood-hex.com` has no `VCRUNTIME140.dll` dependency:

```sh
CFLAGS="-std=c11 -O2 -DWIN32_LEAN_AND_MEAN -DNOMINMAX -DUNICODE -D_UNICODE -D_CRT_SECURE_NO_WARNINGS -Wall -Wextra -Werror -fuse-ld=lld -fms-runtime-lib=static"
clang $CFLAGS tools/win/stamp_res.c -o stamp_res.exe
clang $CFLAGS tools/win/cli_shim.c  -o blood-hex.com
```

## `stamp_res.c`

Blood 0.0.23 refuses `.rc`/`.res` inputs in `package.blood` and auto-embeds
default `RT_VERSION` (`ProductName=Blood`, `FileVersion=0.0.23.0`) and
`RT_MANIFEST` entries with no icon.

```sh
stamp_res.exe [--verify] <target.exe> <compiled.res>
stamp_res.exe --verify <target.exe>
```

- Parses a 32-bit `.res` binary produced by `rc.exe` or `llvm-rc.exe` before
  touching `<target.exe>`, rejecting truncated or malformed files.
- Removes prior entries (across all languages, including `0x0000`) for managed
  types present in `<compiled.res>` (`RT_ICON` and `RT_GROUP_ICON` together,
  `RT_VERSION`, `RT_MANIFEST`), preserving unrelated resource types.
- Retries briefly on `ERROR_SHARING_VIOLATION`, `ERROR_ACCESS_DENIED`, and
  `ERROR_LOCK_VIOLATION`, then calls `FlushFileBuffers` so subsequent spawning
  or signing does not hit dirty-page stalls.
- Verifies every written record byte-for-byte and confirms no stale managed
  entries remain. With `--verify`, also requires `RT_GROUP_ICON` `#1`,
  `RT_VERSION` `#1`, and `RT_MANIFEST` `#1` to be readable and non-empty.

## `cli_shim.c`

Console-subsystem companion placed as `<name>.com` beside the
`/SUBSYSTEM:WINDOWS` `<name>.exe` (for example `blood-hex.com` beside
`blood-hex.exe`). Because `PATHEXT` resolves `.COM` before `.EXE`, GUI launches
stay free of console flashes while terminal invocations work normally.

- **No arguments:** starts `<name>.exe` without waiting, without inheriting
  caller handles, and without a kill-on-close job, then exits `0` (matching
  Rust Hex's `hex.com`).
- **With arguments:** forwards the raw UTF-16 argument tail after `argv[0]`,
  passes deduplicated inheritable standard handles via
  `PROC_THREAD_ATTRIBUTE_HANDLE_LIST`, assigns a
  `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE` job object (with graceful fallback in
  non-breakaway jobs), waits, and returns the exact exit code.
- **Interactive console handles:** Windows clears `condrv` console handles
  inherited by a `/SUBSYSTEM:WINDOWS` child (and UCRT binds fds 0-2 before
  `main()` can call `AttachConsole`). When `stdout` or `stderr` is a real
  console handle (`GetConsoleMode` succeeds), the shim relays it through an
  anonymous pipe (sharing one pipe when `stdout == stderr`). Redirected pipes,
  files, and `NUL` pass through directly with no relay thread. Console `stdin`
  is left `NULL` so the shim never steals keystrokes from the shell.
- **Ctrl+C / Ctrl+Break:** stays alive to forward the child's exit code if the
  child attached to the console; otherwise exits via the default handler so the
  job terminates the unattached GUI child instead of hanging.
