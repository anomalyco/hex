// bun test tools/verify_mobile_core/
import { afterAll, beforeAll, describe, expect, test } from "bun:test"
import { chmodSync, mkdtempSync, readFileSync, rmSync, statSync, writeFileSync } from "node:fs"
import { tmpdir } from "node:os"
import { join } from "node:path"
import { bannedSymbols, judge, parseNm, scan, sizes } from "./binary.ts"
import { AdmissionError, admit, canonical, corrupt, Exit, gate, harness, HEXWORDS_MAX_BYTES, limitCases, parseCases, parseReplies, play, replay, SURFACE_OPS, uncovered, verify } from "./replay.ts"

const here = import.meta.dir
let dir: string

function cc(name: string, src: string, flags = ["-c"]): string {
  const c = join(dir, `${name}.c`)
  const o = join(dir, `${name}.o`)
  writeFileSync(c, src)
  const r = Bun.spawnSync([process.env.CC ?? "cc", ...flags, c, "-o", o], { stderr: "pipe" })
  if (r.exitCode !== 0) throw new Error(r.stderr.toString())
  return o
}

function cli(...args: string[]) {
  const r = Bun.spawnSync([process.execPath, join(here, "main.ts"), ...args], { stdout: "pipe", stderr: "pipe" })
  return { code: r.exitCode, out: r.stdout.toString() + r.stderr.toString() }
}

function put(name: string, text: string, mode = 0o644): string {
  const p = join(dir, name)
  writeFileSync(p, text)
  chmodSync(p, mode)
  return p
}

const CLEAN = `#include <string.h>
__thread int tls_a = 1;
__thread char tls_b[64];
int data = 3;
unsigned long f(const char *s) { return strlen(s) + tls_a + tls_b[0] + data; }`

beforeAll(() => { dir = mkdtempSync(join(tmpdir(), "hex-core-test-")) })
afterAll(() => rmSync(dir, { recursive: true, force: true }))

describe("scan", () => {
  test("passes a clean object", () => {
    const r = cli("scan", cc("clean", CLEAN))
    expect(r.out).toContain("PASS scan")
    expect(r.code).toBe(Exit.pass)
  })

  test("catches banned imports in an archive", () => {
    const o = cc("bad", `int fork(void); int system(const char *); void abort(void);
int g(void) { if (fork()) abort(); return system("x"); }`)
    const a = join(dir, "libbad.a")
    expect(Bun.spawnSync(["ar", "rcs", a, o, cc("clean2", CLEAN)]).exitCode).toBe(0)
    expect(scan(a).banned).toEqual(["abort", "fork", "system"])
    expect(cli("scan", a).code).toBe(Exit.fail)
  })

  test("proc_pid_rusage fails unless allowed", () => {
    const o = cc("upstream", `const char *s = "proc_pid_rusage";`)
    expect(cli("scan", o).code).toBe(Exit.fail)
    const r = cli("scan", o, "--allow-known-upstream")
    expect(r.code).toBe(Exit.pass)
    expect(r.out).toContain("ALLOWED")
  })

  test("research strings always fail", () => {
    const o = cc("research", `const char *s = "ResearchFoo";`)
    expect(scan(o).privacy).toEqual(["ResearchFoo"])
    expect(cli("scan", o, "--allow-known-upstream").code).toBe(Exit.fail)
  })

  // An asm label fixes the exact symbol name on both ELF and Mach-O.
  const importing = (name: string, symbol: string) =>
    cc(name, `extern int injected(void) __asm__("${symbol}");\nint g(void) { return injected(); }`)
  const holding = (name: string, text: string) => cc(name, `const char *s = "${text}";`)

  test.each(["_getentropy", "getentropy", "__getdirentries64", "___getdirentries64", "fdatasync", "_fdatasync", "proc_pidinfo", "_proc_pidinfo"])(
    "import %s always fails",
    (symbol) => {
      const o = importing(`imp${symbol}`, symbol)
      for (const allow of [false, true]) {
        const r = scan(o, allow)
        expect(r.ok).toBe(false)
        expect(r.banned).toHaveLength(1)
        expect(r.banned[0]).toContain(symbol.replace(/^_+/, ""))
      }
      expect(cli("scan", o, "--allow-known-upstream").code).toBe(Exit.fail)
    },
  )

  test.each(["PrivateFrameworks", "proc_pidinfo", "__getdirentries64", "__ulock_wait", "FSEventStreamCreate", "SecTrustSettingsCopyCertificates"])(
    "string %s always fails",
    (text) => {
      const o = holding(`str${text}`, text)
      for (const allow of [false, true]) {
        const r = scan(o, allow)
        expect(r.ok).toBe(false)
        expect(r.privateApi).toHaveLength(1)
        expect(text).toContain(r.privateApi[0])
      }
    },
  )

  test("finds strings outside the C string section", () => {
    const o = cc("section", `#ifdef __APPLE__
#define SECTION "__DATA,__planted"
#else
#define SECTION ".planted"
#endif
__attribute__((section(SECTION), used)) char planted[] = {'P','r','i','v','a','t','e','F','r','a','m','e','w','o','r','k','s'};`)
    expect(scan(o, true).privateApi).toEqual(["PrivateFrameworks"])
  })

  test("known upstream imports and knobs fail only in strict mode", () => {
    for (const symbol of ["dlsym", "_dlsym", "pthread_atfork", "_pthread_atfork"]) {
      const o = importing(`known${symbol}`, symbol)
      expect(scan(o).ok).toBe(false)
      expect(scan(o).knownUpstream).toHaveLength(1)
      expect(scan(o, true).ok).toBe(true)
    }
    for (const knob of ["BLOOD_PROFILE_STATS_FD", "BLOOD_RT_NOCACHE"]) {
      const o = holding(`knob${knob}`, knob)
      expect(scan(o).ok).toBe(false)
      expect(scan(o, true).knownUpstream).toEqual([knob])
      expect(scan(o, true).ok).toBe(true)
    }
  })

  test("a known upstream finding never excuses a banned one", () => {
    const known = new Set(["dlsym", "pthread_atfork"])
    const text = "proc_pid_rusage\0BLOOD_RT_NOCACHE"
    for (const format of ["macho", "elf"] as const) {
      expect(judge(format, known, text, true).ok).toBe(true)
      for (const name of ["getentropy", "_getentropy", "__getdirentries64", "___getdirentries64"]) {
        expect(judge(format, new Set([...known, name]), text, true).ok).toBe(false)
      }
      for (const bad of ["__getdirentries64", "PrivateFrameworks", "Research", "ResearchFoo_1"]) {
        expect(judge(format, known, `${text}\0${bad}`, true).ok).toBe(false)
      }
    }
  })
  test("refuses files it cannot inspect", () => {
    expect(cli("scan", put("text", "not a binary at all")).code).toBe(Exit.infra)
    expect(cli("scan", join(dir, "missing")).code).toBe(Exit.infra)
    expect(cli("scan").code).toBe(Exit.admission)
    expect(cli("nope").code).toBe(Exit.admission)
  })

  test("reads Mach-O names and ignores symbols the archive defines", () => {
    const nm = "lib.a(x.o):\n_fork U \n_stat$INODE64 U \n_OBJC_CLASS_$_UIApplication U \n_helper U \n_helper T 0\n_memcpy U \n__exit U \n"
    const { imported } = parseNm(nm, "macho")
    expect([...imported].sort()).toEqual(["OBJC_CLASS_$_UIApplication", "_exit", "fork", "memcpy", "stat"])
    expect(bannedSymbols(imported)).toEqual(["OBJC_CLASS_$_UIApplication", "fork", "stat"])
  })

  const mixed = (a: string, b: string) => `lib.a(one.o):\n${a}\n\nlib.a(two.o):\n${b}\n`

  test.each(["_getentropy", "__getdirentries64"])("a local definition never hides an import of %s", (symbol) => {
    for (const format of ["macho", "elf"] as const) {
      for (const ref of ["U", "w", "v"]) {
        for (const local of ["t", "d", "b", "s", "r", "n", "a", "g", "c", "i", "N", "?", "-"]) {
          const { imported } = parseNm(mixed(`${symbol} ${ref} `, `${symbol} ${local} 0 0`), format)
          expect(imported.size).toBe(1)
          for (const allow of [false, true]) {
            const r = judge(format, imported, "", allow)
            expect(r.ok).toBe(false)
            expect(r.banned).toHaveLength(1)
          }
        }
      }
    }
  })

  test("a global definition in another member resolves an import", () => {
    for (const format of ["macho", "elf"] as const) {
      for (const global of ["T", "D", "B", "R", "S", "C", "W", "V", "G", "A", "I"]) {
        for (const ref of ["U", "w", "v"]) {
          const { imported, defined } = parseNm(mixed(`_helper ${ref} `, `_helper ${global} 0 0`), format)
          expect(imported.size).toBe(0)
          expect(defined.size).toBe(1)
        }
      }
    }
    expect(parseNm(mixed("helper U", "helper u 0"), "elf").imported.size).toBe(0)
    expect(parseNm(mixed("_helper U", "_helper u 0"), "macho").imported.size).toBe(1)
  })

  test("imports are resolved before names are normalized", () => {
    expect([...parseNm(mixed("_getentropy U", "getentropy T 0"), "macho").imported]).toEqual(["getentropy"])
    expect([...parseNm(mixed("_stat$INODE64 U", "_stat T 0"), "macho").imported]).toEqual(["stat"])
    expect([...parseNm(mixed("fork@GLIBC_2.2.5 U", "fork T 0"), "elf").imported]).toEqual(["fork"])
    // A binary with only local symbols still has a symbol table.
    expect([...parseNm("_only t 0\n", "macho").defined]).toEqual(["only"])
  })

  test.each(["_getentropy", "__getdirentries64"])("a static %s in a real archive does not hide the import", (symbol) => {
    const user = importing(`user${symbol}`, symbol)
    const local = cc(`local${symbol}`, `static int hidden(void) __asm__("${symbol}");
static int hidden(void) { return 1; }
int (*keep(void))(void) { return hidden; }`)
    const shared = cc(`shared${symbol}`, `int shared(void) __asm__("${symbol}");\nint shared(void) { return 1; }`)
    const archive = (name: string, ...objects: string[]) => {
      const a = join(dir, `${name}${symbol}.a`)
      expect(Bun.spawnSync(["ar", "rcs", a, ...objects]).exitCode).toBe(0)
      return a
    }
    for (const a of [archive("masked", user, local), archive("masked-rev", local, user)]) {
      const r = scan(a, true)
      expect(r.ok).toBe(false)
      expect(r.banned).toHaveLength(1)
      const run = cli("scan", a, "--allow-known-upstream")
      expect(run.code).toBe(Exit.fail)
      expect(run.out).toContain("FAIL banned imports")
    }
    const resolved = scan(archive("resolved", user, shared), true)
    expect(resolved.imports).toBe(0)
    expect(resolved.banned).toEqual([])
  })

  test("bans every listed family", () => {
    const names = ["fork", "vfork", "execve", "execvp", "posix_spawn", "posix_spawnp", "dlopen", "__ulock_wait", "proc_pid_rusage",
      "system", "popen", "abort", "exit", "stat", "fstat", "lstat", "fstatat", "statx", "__xstat", "pthread_create",
      "getentropy", "__getdirentries64", "proc_pidinfo", "proc_pidpath", "fdatasync", "syscall", "__ulock_wake", "execvP",
      "posix_spawn_file_actions_init", "OBJC_CLASS_$_UIApplication", "UIApplication"]
    expect(bannedSymbols(names)).toEqual([...names].sort())
    // Mach-O spellings, both through the parser and as given.
    const macho = names.map((n) => `_${n}`)
    expect(bannedSymbols(parseNm(macho.map((n) => `${n} U `).join("\n"), "macho").imported)).toEqual([...names].sort())
    // A bare `_exit` is ambiguous outside the parser and stays allowed.
    const given = macho.filter((n) => n !== "_exit")
    expect(bannedSymbols(given)).toEqual([...given].sort())
    expect(bannedSymbols(["memcpy", "dlsym", "_exit", "pthread_atfork", "static_init"])).toEqual([])
    expect(judge("macho", new Set(), "__ulock_wake", true).ok).toBe(false)
    for (const name of ["fstat", "syscall"]) {
      expect(judge("elf", new Set([name]), "", false).ok).toBe(false)
      expect(judge("elf", new Set([name]), "", true).ok).toBe(true)
      expect(judge("macho", new Set([name]), "", true).ok).toBe(false)
    }
  })
})

describe("size", () => {
  test("reports sections and enforces the budget", () => {
    const o = cc("sized", CLEAN)
    const s = sizes(o)
    expect(s.text).toBeGreaterThan(0)
    expect(s.data).toBeGreaterThan(0)
    expect(s.tls).toBeGreaterThanOrEqual(68)
    const total = statSync(o).size
    const ok = cli("size", o)
    expect(ok.code).toBe(Exit.pass)
    expect(ok.out).toContain(`delta=${total} B budget=2000000 B`)
    expect(ok.out).toMatch(/__TEXT=\d+ B .*__DATA=\d+ B .*TLS=\d+ B/)
    expect(cli("size", o, "--max-bytes", String(total)).code).toBe(Exit.pass)
    const over = cli("size", o, "--max-bytes", String(total - 1))
    expect(over.code).toBe(Exit.budget)
    expect(over.out).toContain("+1 B against budget")
    expect(cli("size", o, "--baseline", o, "--max-bytes", "0").code).toBe(Exit.pass)
    expect(cli("size", o, "--max-bytes", "2MB").code).toBe(Exit.admission)
  })
})

describe("replay", () => {
  const row = (id: string, expected: unknown) => JSON.stringify({ id, split: "public", input: { op: "x", text: id }, expected })
  const text = [row("a", "A"), row("b", { n: [1, true] })].join("\n") + "\n"
  const cases = parseCases(text)
  const host = (name: string, ...replies: unknown[]) =>
    put(name, `#!/bin/sh\ncat >/dev/null\ncat <<'EOF'\n${replies.map((r) => JSON.stringify(r)).join("\n")}\nEOF\n`, 0o755)

  test("the built-in cases are valid", () => {
    const builtIn = parseCases(readFileSync(join(here, "cases.jsonl"), "utf8"))
    expect(builtIn.length).toBeGreaterThan(50)
    admit(builtIn)
  })

  test("rejects malformed cases", () => {
    for (const bad of ["", "{", "[]", row("a", 1) + "\n" + row("a", 1), row("-a", 1),
      '{"id":"a","split":"public","input":{}}', '{"id":"a","split":"x","input":{},"expected":1}',
      '{"id":"a","split":"public","input":{},"expected":1,"extra":1}']) {
      expect(() => parseCases(bad)).toThrow(AdmissionError)
    }
  })

  test("controls catch a gate that always passes or always fails", () => {
    admit(cases)
    expect(() => admit(cases, () => Exit.pass)).toThrow(AdmissionError)
    expect(() => admit(cases, () => Exit.fail)).toThrow(AdmissionError)
    expect(gate([])).toBe(Exit.inconclusive)
  })

  test("fits the Harness.fn shape", () => {
    const seen: unknown[] = []
    const arm = harness((inputs) => { seen.push(...inputs); return [{ value: "A" }] })
    expect(verify(arm.run(cases[0]), { case: cases[0] }).score).toBe(true)
    expect(seen).toEqual([cases[0].input])
    const { good, bad } = play(cases[1])
    expect(verify(good.value, good).score).toBe(true)
    expect(verify(bad.value, bad).score).toBe(false)
    for (const v of [null, true, 0, "", [], {}, [1], { a: null }]) expect(canonical(corrupt(v))).not.toBe(canonical(v))
    expect(canonical({ b: 1, a: [true] })).toBe('{"a":[true],"b":1}')
  })

  test("errors and missing replies fail", () => {
    expect(gate(replay(cases, (i) => i.map(() => ({ error: "trap 4" }))))).toBe(Exit.fail)
    expect(() => replay(cases, () => [])).toThrow()
    expect(() => parseReplies("{}\n")).toThrow()
  })

  test("the surface self-test covers every probe operation", () => {
    const surface = parseCases(readFileSync(join(here, "surface.jsonl"), "utf8"))
    admit(surface)
    expect(uncovered(surface)).toEqual([])
    const probe = readFileSync(join(here, "probe/probe.blood"), "utf8")
    const body = probe.slice(probe.indexOf("priv fn answer"))
    const ops = [...body.slice(0, body.indexOf("\n}\n")).matchAll(/"([a-z_]+)" =>/g)].map((m) => m[1])
    expect(ops.sort()).toEqual([...SURFACE_OPS].sort())

    const good = host("surface-good", ...surface.map((c) => ({ value: c.expected })))
    const ok = cli("surface", "--host", good)
    expect(ok.code).toBe(Exit.pass)
    expect(ok.out).toContain(`PASS surface ${surface.length}/${surface.length}`)
    const dropped = host("surface-dropped", ...surface.map((c) => (c.input.op === "tokenize" ? { error: "code -3" } : { value: c.expected })))
    const bad = cli("surface", "--host", dropped)
    expect(bad.code).toBe(Exit.fail)
    expect(bad.out).toContain("FAIL surface-tokenize")
    const partial = cli("surface", "--host", good, "--cases", put("partial.jsonl", text))
    expect(partial.code).toBe(Exit.admission)
    expect(partial.out).toContain("never calls")
  })
  test("command line", () => {
    const file = put("cases.jsonl", text)
    const good = host("good", { value: "A" }, { value: { n: [1, true] } })
    const out = join(dir, "trials.jsonl")
    expect(cli("replay", "--host", good, "--cases", file, "--out", out).code).toBe(Exit.pass)
    expect(JSON.parse(readFileSync(out, "utf8").split("\n")[0])).toEqual({ caseId: "a", harness: "hex-core", output: "A", pass: true, score: 1, status: "ok" })

    const corrupted = put("corrupted.jsonl", text.replace('"A"', '"B"'))
    const r = cli("replay", "--host", good, "--cases", corrupted)
    expect(r.code).toBe(Exit.fail)
    expect(r.out).toContain("FAIL replay 1/2")

    const ref = put("ref.jsonl", '{"caseId":"a","output":"A"}\n{"caseId":"b","output":{"n":[1,true]}}\n')
    expect(cli("replay", "--host", good, "--cases", corrupted, "--reference", ref).code).toBe(Exit.pass)
    expect(cli("replay", "--host", good, "--cases", file, "--reference", put("short.jsonl", '{"caseId":"a","output":"A"}\n')).code).toBe(Exit.admission)
    expect(cli("replay", "--host", host("short", { value: "A" }), "--cases", file).code).toBe(Exit.infra)
    expect(cli("replay", "--host", good, "--cases", put("broken.jsonl", "{")).code).toBe(Exit.admission)
  })
})

describe("host limits", () => {
  const MAX_FRAME = 64 * 1024 * 1024
  const SLOW = 60_000
  let host: string

  // The real host.c over a stand-in probe. The first byte of a request picks the reply:
  // `n` its length, `e` an echo, `r<N>` a string of N bytes, `x` an impossible length,
  // `g` a length that grows on the retry, and `{` the .hexwords size rule.
  beforeAll(() => {
    put("probe.h", `#include <stddef.h>
#include <stdint.h>
uint32_t hex_probe_abi_version(void);
int64_t hex_probe_call(const uint8_t *req, size_t len, uint8_t *out, size_t cap);
uint64_t hex_probe_alloc_burst(uint64_t mib);
int32_t blood_last_trap_code(void);
void blood_thread_leave(void);
`)
    const stub = put("stub.c", `#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include "probe.h"
uint32_t hex_probe_abi_version(void) { return 1; }
uint64_t hex_probe_alloc_burst(uint64_t mib) { return mib; }
int32_t blood_last_trap_code(void) { return 0; }
void blood_thread_leave(void) {}
static int64_t emit(const void *s, size_t n, uint8_t *out, size_t cap) {
    memcpy(out, s, n < cap ? n : cap);
    return (int64_t)n;
}
int64_t hex_probe_call(const uint8_t *req, size_t len, uint8_t *out, size_t cap) {
    char buf[64] = {0};
    if (!req || !len) return -3;
    switch (req[0]) {
    case 'n': return emit(buf, (size_t)snprintf(buf, sizeof buf, "%zu", len), out, cap);
    case 'e': return emit(req + 1, len - 1, out, cap);
    case 'x': return INT64_MAX;
    case 'g': return (int64_t)cap + 1;
    case 'r': {
        memcpy(buf, req + 1, len - 1 < 32 ? len - 1 : 32);
        size_t n = (size_t)strtoull(buf, NULL, 10);
        size_t m = n < cap ? n : cap;
        memset(out, 'a', m);
        out[0] = '"';
        if (n <= cap) out[n - 1] = '"';
        return (int64_t)n;
    }
    case '{': {
        const char *key = "\\"text\\":\\"";
        const uint8_t *p = memchr(req, 't', len);
        if (!p || (size_t)(req + len - p) < 10 || memcmp(p - 1, key, 8)) return -3;
        size_t doc = 0;
        for (p += 7; p < req + len && *p != '"'; p++, doc++) if (*p == '\\\\') p++;
        if (p[-1] != '}') return -3;
        const char *s = getenv(doc > ${HEXWORDS_MAX_BYTES} ? "STUB_OVER" : "STUB_FITS");
        return s ? emit(s, strlen(s), out, cap) : -3;
    }
    }
    return -3;
}
`)
    host = join(dir, "stub-host")
    const r = Bun.spawnSync([process.env.CC ?? "cc", "-std=c11", "-O2", "-Wall", "-Wextra", "-Werror", "-I", dir, join(here, "host.c"), stub, "-o", host], { stderr: "pipe" })
    if (r.exitCode !== 0) throw new Error(r.stderr.toString())
  })

  const send = (input: string | Buffer) => {
    const r = Bun.spawnSync([host, "replay"], { stdin: Buffer.from(input), stdout: "pipe", stderr: "pipe" })
    return { code: r.exitCode, out: r.stdout.toString(), err: r.stderr.toString() }
  }
  const filled = (head: string, n: number, tail = "\n") => {
    const b = Buffer.alloc(n + tail.length, "a")
    b.write(head, 0)
    b.write(tail, n)
    return b
  }

  test("the generated cases sit on the codec's limit", () => {
    const codec = readFileSync(join(here, "../../libs/hex/core/hexwords/read.blood"), "utf8")
    const limit = /HEXWORDS_MAX_BYTES: u64 = ([0-9_]+)/.exec(codec)?.[1].replaceAll("_", "")
    expect(Number(limit)).toBe(HEXWORDS_MAX_BYTES)
    expect(HEXWORDS_MAX_BYTES).toBe(8_388_608)
    const cases = limitCases()
    admit(cases)
    expect(cases.map((c) => Buffer.byteLength(c.input.text as string))).toEqual([8_388_608, 8_388_609])
    expect(JSON.parse(cases[0].input.text as string).format).toBe("hex.words")
    expect(cases[1].expected).toEqual({ refused: "tooLarge" })
  })

  test("the limits gate carries both documents through the host", () => {
    const [fits, over] = limitCases().map((c) => JSON.stringify(c.expected))
    const limits = (STUB_FITS: string, STUB_OVER: string) => {
      const r = Bun.spawnSync([process.execPath, join(here, "main.ts"), "limits", "--host", host], {
        stdout: "pipe", stderr: "pipe", env: { ...process.env, STUB_FITS, STUB_OVER },
      })
      return { code: r.exitCode, out: r.stdout.toString() + r.stderr.toString() }
    }
    const ok = limits(fits, over)
    expect(ok.out).toContain("PASS limits 2/2")
    expect(ok.code).toBe(Exit.pass)
    const swapped = limits(over, fits)
    expect(swapped.out).toContain("FAIL limit-hexwords-max")
    expect(swapped.out).toContain("FAIL limit-hexwords-over")
    expect(swapped.code).toBe(Exit.fail)
    expect(cli("limits").code).toBe(Exit.admission)
  }, SLOW)

  test("requests grow past the old 1 MiB buffer up to the cap", () => {
    // Every byte of an oversized document escaped as six, inside its envelope.
    const escaped = 6 * (HEXWORDS_MAX_BYTES + 1) + 1024
    const sizes = [1, 65535, 65536, 65537, 1 << 20, (1 << 20) + 1, escaped, 3, MAX_FRAME]
    const r = send(Buffer.concat(sizes.map((n) => filled("n", n))))
    expect(r.err).toBe("")
    expect(r.code).toBe(0)
    expect(parseReplies(r.out)).toEqual(sizes.map((value) => ({ value })))
    expect(parseReplies(send(filled("n", 2 << 20, "")).out)).toEqual([{ value: 2 << 20 }])

    const over = send(filled("n", MAX_FRAME + 1))
    expect(over.code).toBe(Exit.infra)
    expect(over.err).toContain("request too long")
  }, SLOW)

  test("replies grow up to the cap and never past it", () => {
    const sizes = [2, 65536, 65537, 3 << 20, MAX_FRAME]
    const r = send("g\n" + sizes.map((n) => `r${n}\n`).join("") + `r${MAX_FRAME + 1}\nx\nn\n`)
    expect(r.code).toBe(0)
    const replies = parseReplies(r.out)
    expect(replies[0]).toEqual({ error: "code -103" })
    expect(replies.slice(1, sizes.length + 1).map((v) => ("value" in v ? (v.value as string).length + 2 : -1))).toEqual(sizes)
    expect(replies.slice(sizes.length + 1)).toEqual([{ error: "reply too long" }, { error: "reply too long" }, { value: 1 }])
  }, SLOW)

  test("the runner carries large requests and replies whole", () => {
    const echo = put("echo-host", `#!/bin/sh\nsed 's/^/e/' | exec "${host}" replay\n`, 0o755)
    const input = { op: "x", text: "\u0001\"\\\u00e9".repeat(1 << 20) }
    const file = put("large.jsonl", JSON.stringify({ id: "large", split: "public", input, expected: input }) + "\n")
    const r = cli("replay", "--host", echo, "--cases", file)
    expect(r.out.slice(0, 200)).toContain("PASS replay 1/1")
    expect(r.code).toBe(Exit.pass)
  }, SLOW)
})

describe("mem", () => {
  const report = (name: string, over: object) => put(name, `#!/bin/sh\necho '${JSON.stringify({ metric: "m", errors: 0, warm: 100, steady: 100, beforeBurst: 100, held: 9_000_000, afterLeave: 100, ...over })}'\n`, 0o755)
  test("judges growth, retention, and errors", () => {
    expect(cli("mem", "--host", report("m0", {})).code).toBe(Exit.pass)
    expect(cli("mem", "--host", report("m1", { afterLeave: 9_000_000 })).code).toBe(Exit.fail)
    expect(cli("mem", "--host", report("m2", { steady: 9_000_000 })).code).toBe(Exit.fail)
    expect(cli("mem", "--host", report("m3", { errors: 1 })).code).toBe(Exit.fail)
    expect(cli("mem", "--host", report("m4", { held: null })).code).toBe(Exit.infra)
  })
})
