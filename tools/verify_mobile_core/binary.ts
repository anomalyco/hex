// Binary gates for the mobile core: banned imports, forbidden strings, and section sizes.
import { readFileSync } from "node:fs"

export type Format = "macho" | "elf"

export class RigError extends Error {}

function run(cmd: string[]): string {
  const r = Bun.spawnSync(cmd, { stdout: "pipe", stderr: "pipe", env: { ...process.env, LC_ALL: "C" } })
  if (r.exitCode !== 0) throw new RigError(`${cmd.join(" ")} exited ${r.exitCode}: ${r.stderr.toString().trim()}`)
  return r.stdout.toString()
}

function formatOf(b: Buffer): Format | undefined {
  if (b.length < 8) return undefined
  if (b.readUInt32BE(0) === 0x7f454c46) return "elf"
  if (b.readUInt32LE(0) === 0xfeedfacf) return "macho"
  return undefined
}

/** The object files inside an `ar` archive, or the file itself. */
export function members(b: Buffer): Buffer[] {
  if (b.subarray(0, 8).toString("latin1") !== "!<arch>\n") return [b]
  const out: Buffer[] = []
  let at = 8
  while (at + 60 <= b.length) {
    const name = b.subarray(at, at + 16).toString("latin1").trim()
    const size = Number(b.subarray(at + 48, at + 58).toString("latin1").trim())
    if (!Number.isInteger(size) || size < 0 || at + 60 + size > b.length) throw new RigError("corrupt archive")
    let body = b.subarray(at + 60, at + 60 + size)
    if (name.startsWith("#1/")) body = body.subarray(Number(name.slice(3)))
    if (formatOf(body)) out.push(body)
    at += 60 + size + (size % 2)
  }
  return out
}

export function load(path: string): { bytes: Buffer; format: Format; objects: Buffer[] } {
  let bytes: Buffer
  try {
    bytes = readFileSync(path)
  } catch (e) {
    throw new RigError(`cannot read ${path}: ${(e as Error).message}`)
  }
  const objects = members(bytes)
  const format = objects.length ? formatOf(objects[0]) : undefined
  if (!format) throw new RigError(`${path} is not a Mach-O or ELF binary or an archive of them`)
  return { bytes, format, objects }
}

// ---- Symbols ----

/** `U` is undefined, and `w` and `v` are weak undefined symbols and objects. */
const UNDEFINED = new Set(["U", "w", "v"])

/**
 * Definitions another object can link against: global absolute, bss, common, data, small data,
 * indirect, read-only, text, and weak symbols. Lowercase letters are local to one object.
 * `N` (debugging), `i` (an ifunc of either binding), `?`, and `-` never resolve an import.
 */
const GLOBAL = new Set(["A", "B", "C", "D", "G", "I", "R", "S", "T", "V", "W"])

/** `u` is a unique global symbol in ELF, for both GNU `nm` and `llvm-nm`. */
const resolves = (type: string, format: Format) => GLOBAL.has(type) || (format === "elf" && type === "u")

function normalize(raw: string, format: Format): string {
  const name = raw.replace(/@.*$/, "")
  return format === "macho" ? name.replace(/^_/, "").replace(/\$(INODE64|UNIX2003|NOCANCEL|DARWIN_EXTSN)$/, "") : name
}

/**
 * `nm -P` output to the names that are imported and the names that are defined. An import is
 * resolved only by a global definition of exactly the same raw name.
 */
export function parseNm(text: string, format: Format): { imported: Set<string>; defined: Set<string> } {
  const undefinedRaw = new Set<string>()
  const globalRaw = new Set<string>()
  const defined = new Set<string>()
  for (const line of text.split("\n")) {
    const m = /^(\S+) ([A-Za-z?-])(?: |$)/.exec(line.trim())
    if (!m || line.trim().endsWith(":")) continue
    const [, raw, type] = m
    if (UNDEFINED.has(type)) {
      undefinedRaw.add(raw)
      continue
    }
    if (resolves(type, format)) globalRaw.add(raw)
    defined.add(normalize(raw, format))
  }
  const imported = new Set<string>()
  for (const raw of undefinedRaw) if (!globalRaw.has(raw)) imported.add(normalize(raw, format))
  return { imported, defined }
}

/** Imports that are never allowed. */
export const BANNED: RegExp[] = [
  /^v?fork$/,
  /^f?exec/,
  /^posix_spawn/,
  /^dlopen$/,
  /^_{1,2}ulock_/,
  /^proc_pid/,
  /^getentropy$/,
  /^_{1,2}getdirentries64$/,
  /^(fdatasync|syscall)$/,
  /UIApplication/,
  /^(system|popen|abort|exit)$/,
  /^(f|l)?stat(64|at|at64|fs|fs64|vfs|vfs64|x)?$/,
  /^__(f|l)?xstat(64)?$|^__fxstatat(64)?$/,
  /^pthread_create$/,
]

/** Imports the Blood runtime needs today. They fail in strict mode and honor `--allow-known-upstream`. */
export const KNOWN_UPSTREAM_IMPORTS = new Set(["dlsym", "pthread_atfork"])

/** The same, for imports the runtime needs only on Linux, where `syscall` reaches futexes. Never allowed on Mach-O. */
export const KNOWN_UPSTREAM_ELF_IMPORTS = new Set(["fstat", "syscall"])

/**
 * The spellings of one import: as given, and without a leading underscore, so a Mach-O
 * spelling is caught wherever it appears. `_exit` is a different call from `exit` and keeps its name.
 */
function spellings(name: string): string[] {
  return name.startsWith("_") && name !== "_exit" ? [name, name.slice(1)] : [name]
}

export function bannedSymbols(names: Iterable<string>): string[] {
  return [...names].filter((n) => spellings(n).some((s) => BANNED.some((re) => re.test(s)))).sort()
}

function knownImport(format: Format, name: string): boolean {
  return spellings(name).some((s) => KNOWN_UPSTREAM_IMPORTS.has(s) || (format === "elf" && KNOWN_UPSTREAM_ELF_IMPORTS.has(s)))
}

// ---- Strings ----

/** The binary rule of `scripts/audit-ios-privacy.py` on `dev`. */
export const PRIVACY =
  /HEX_RESEARCH|Research[A-Za-z0-9_]*|TypingLab|PromptDrill|KeyboardTouchPayload|hex[.]keyboard[.]research|hex-research-|[.]research(?:[.]keyboard)?|\/v1\/drops\/|real_drop_features|prompt_drill/g

/** Private or unavailable API names that are never allowed. */
export const PRIVATE_API =
  /proc_pidinfo|getdirentries64|__ulock_[A-Za-z0-9_]*|FSEventStream[A-Za-z0-9_]*|SecTrustSettings[A-Za-z0-9_]*|PrivateFrameworks|UIApplication/g

/** Strings the Blood runtime still embeds. Only these honor `--allow-known-upstream`. */
export const KNOWN_UPSTREAM = /proc_pid_rusage|BLOOD_(?:PROFILE|RT)_[A-Za-z0-9_]*/g

export interface ScanResult {
  format: Format
  imports: number
  banned: string[]
  privacy: string[]
  privateApi: string[]
  knownUpstream: string[]
  ok: boolean
}

const uniq = (text: string, re: RegExp) => [...new Set(text.match(re) ?? [])].sort()

export function judge(format: Format, imported: Set<string>, text: string, allowKnownUpstream: boolean): ScanResult {
  const names = [...imported].sort()
  const known = names.filter((n) => knownImport(format, n))
  const banned = bannedSymbols(names.filter((n) => !knownImport(format, n)))
  const privacy = uniq(text, PRIVACY)
  const privateApi = uniq(text, PRIVATE_API)
  const knownUpstream = [...known.map((n) => `import ${n}`), ...uniq(text, KNOWN_UPSTREAM)]
  const ok = !banned.length && !privacy.length && !privateApi.length && (allowKnownUpstream || !knownUpstream.length)
  return { format, imports: imported.size, banned, privacy, privateApi, knownUpstream, ok }
}

/** Reads the symbols and strings of a binary once. `planted` and `plantedImport` add negative controls. */
export function inspect(path: string): (allowKnownUpstream: boolean, planted?: string, plantedImport?: string) => ScanResult {
  const { bytes, format } = load(path)
  const nm = process.env.NM ?? "nm"
  const table = run([nm, "-P", path])
  const { imported, defined } = parseNm(table, format)
  if (!imported.size && !defined.size) throw new RigError(`${path} has no symbol table, so its imports cannot be checked`)
  // Every byte of every section is scanned, like `strings -a` and without its minimum length.
  // Blood literals with no terminator can sit in `__const` instead of `__cstring`.
  const text = table + "\n" + bytes.toString("latin1")
  return (allowKnownUpstream, planted, plantedImport) => {
    const names = plantedImport ? new Set([...imported, ...parseNm(`${plantedImport} U \n`, format).imported]) : imported
    return judge(format, names, planted ? `${text}\0${planted}` : text, allowKnownUpstream)
  }
}

export function scan(path: string, allowKnownUpstream = false): ScanResult {
  return inspect(path)(allowKnownUpstream)
}

// ---- Sizes ----

export interface Sizes {
  text: number
  data: number
  tls: number
}

const cstr = (b: Buffer, at: number, len: number) => b.subarray(at, at + len).toString("latin1").replace(/\0.*$/s, "")

function machoSizes(b: Buffer, s: Sizes) {
  const ncmds = b.readUInt32LE(16)
  let at = 32
  for (let i = 0; i < ncmds; i++) {
    const cmd = b.readUInt32LE(at)
    const size = b.readUInt32LE(at + 4)
    if (cmd === 0x19) {
      const nsects = b.readUInt32LE(at + 64)
      for (let k = 0; k < nsects; k++) {
        const h = at + 72 + k * 80
        const seg = cstr(b, h + 16, 16)
        const len = Number(b.readBigUInt64LE(h + 40))
        const type = b.readUInt32LE(h + 64) & 0xff
        if (seg === "__TEXT") s.text += len
        else if (seg.startsWith("__DATA")) s.data += len
        // S_THREAD_LOCAL_REGULAR, S_THREAD_LOCAL_ZEROFILL, S_THREAD_LOCAL_VARIABLES
        if (type === 0x11 || type === 0x12 || type === 0x13) s.tls += len
      }
    }
    if (size < 8) throw new RigError("corrupt Mach-O load command")
    at += size
  }
}

function elfSizes(b: Buffer, s: Sizes) {
  if (b[4] !== 2 || b[5] !== 1) throw new RigError("only 64-bit little-endian ELF is supported")
  const shoff = Number(b.readBigUInt64LE(0x28))
  const entsize = b.readUInt16LE(0x3a)
  const count = b.readUInt16LE(0x3c)
  for (let i = 0; i < count; i++) {
    const h = shoff + i * entsize
    const type = b.readUInt32LE(h + 4)
    const flags = Number(b.readBigUInt64LE(h + 8))
    const len = Number(b.readBigUInt64LE(h + 32))
    if (!(flags & 0x2)) continue // SHF_ALLOC
    if (flags & 0x400) {
      s.tls += len
      if (type !== 8) s.data += len
    } else if (flags & 0x1) s.data += len
    else s.text += len
  }
}

/** Bytes in allocated sections. `tls` overlaps `data` for initialized thread-local storage. */
export function sizes(path: string): Sizes {
  const s = { text: 0, data: 0, tls: 0 }
  for (const o of load(path).objects) {
    try {
      if (formatOf(o) === "macho") machoSizes(o, s)
      else elfSizes(o, s)
    } catch (e) {
      throw e instanceof RigError ? e : new RigError(`corrupt binary ${path}`)
    }
  }
  return s
}
