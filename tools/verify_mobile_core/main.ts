// bun main.ts COMMAND [options]. See README.md.
import { readFileSync, writeFileSync } from "node:fs"
import { join } from "node:path"
import { parseArgs } from "node:util"
import { inspect, load, RigError, sizes } from "./binary.ts"
import { AdmissionError, admit, canonical, type Case, type Core, Exit, type ExitCode, gate, type Json, limitCases, parseCases, parseReplies, replay, SURFACE_OPS, uncovered } from "./replay.ts"

const DEFAULT_MAX_BYTES = 2_000_000
const MIB = 1_048_576

const USAGE = `usage: bun main.ts COMMAND [options]
  scan FILE [--allow-known-upstream]
  size FILE [--baseline FILE] [--max-bytes N]
  surface --host BIN [--cases FILE]
  limits --host BIN
  replay --host BIN [--cases FILE] [--reference FILE] [--out FILE]
  mem --host BIN [--max-growth-bytes N] [--max-retained-bytes N]
exit codes: 0 pass, 1 gate failed, 2 nothing to judge, 3 over budget, 4 bad input or failed control, 5 infrastructure`

function spawn(cmd: string[], input?: string, env: Record<string, string> = {}): string {
  let r
  try {
    r = Bun.spawnSync(cmd, { stdin: input === undefined ? "ignore" : Buffer.from(input), stdout: "pipe", stderr: "pipe", env: { ...process.env, ...env } })
  } catch (e) {
    throw new RigError(`cannot run ${cmd[0]}: ${(e as Error).message}`)
  }
  if (r.exitCode !== 0) throw new RigError(`${cmd.join(" ")} exited ${r.exitCode ?? r.signalCode}: ${r.stderr.toString().trim()}`)
  return r.stdout.toString()
}

function read(path: string): string {
  try {
    return readFileSync(path, "utf8")
  } catch (e) {
    throw new AdmissionError(`cannot read ${path}: ${(e as Error).message}`)
  }
}

function count(name: string, v: string | undefined, fallback: number): number {
  if (v === undefined) return fallback
  if (!/^[0-9]+$/.test(v) || !Number.isSafeInteger(Number(v))) throw new AdmissionError(`--${name} needs a whole number of bytes`)
  return Number(v)
}

const signed = (n: number) => (n >= 0 ? `+${n}` : `${n}`)

function scanCmd(path: string, allow: boolean): ExitCode {
  const judge = inspect(path)
  // Negative controls on the real contents: planted strings and imports must be caught.
  if (judge(false, "proc_pid_rusage").ok) throw new AdmissionError("negative control failed: a planted proc_pid_rusage passed")
  if (!judge(true, "ResearchControl").privacy.includes("ResearchControl")) {
    throw new AdmissionError("negative control failed: a planted research string passed")
  }
  if (!judge(true, "PrivateFrameworks").privateApi.includes("PrivateFrameworks")) {
    throw new AdmissionError("negative control failed: a planted PrivateFrameworks passed")
  }
  for (const name of ["_getentropy", "__getdirentries64"]) {
    if (!judge(true, undefined, name).banned.some((n) => n.includes(name.replace(/^_+/, "")))) {
      throw new AdmissionError(`negative control failed: a planted ${name} import passed`)
    }
  }
  const r = judge(allow)
  const list = (label: string, xs: string[], verdict: string) => xs.length && console.log(`${verdict} ${label}: ${xs.join(", ")}`)
  list("banned imports", r.banned, "FAIL")
  list("privacy strings", r.privacy, "FAIL")
  list("private API strings", r.privateApi, "FAIL")
  list("known upstream", r.knownUpstream, allow ? "ALLOWED" : "FAIL")
  console.log(`${r.ok ? "PASS" : "FAIL"} scan ${path} (${r.format}, ${r.imports} imports)`)
  return r.ok ? Exit.pass : Exit.fail
}

function sizeCmd(path: string, baseline: string | undefined, max: number): ExitCode {
  const total = load(path).bytes.length
  const base = baseline ? load(baseline).bytes.length : 0
  const s = sizes(path)
  const b = baseline ? sizes(baseline) : { text: 0, data: 0, tls: 0 }
  const delta = total - base
  const ok = delta <= max
  console.log(`${ok ? "PASS" : "FAIL"} size delta=${delta} B budget=${max} B (${signed(delta - max)} B against budget) total=${total} B baseline=${base} B`)
  console.log(`     __TEXT=${s.text} B (${signed(s.text - b.text)}) __DATA=${s.data} B (${signed(s.data - b.data)}) TLS=${s.tls} B (${signed(s.tls - b.tls)})`)
  return ok ? Exit.pass : Exit.budget
}

/** Answers recorded from another implementation, as JSONL rows of `{caseId, output}`. */
function reference(path: string): Map<string, Json> {
  const out = new Map<string, Json>()
  read(path).split("\n").forEach((line, i) => {
    if (!line.trim()) return
    let row: { caseId?: unknown; output?: Json }
    try {
      row = JSON.parse(line)
    } catch {
      throw new AdmissionError(`${path}:${i + 1}: not JSON`)
    }
    if (!row || typeof row.caseId !== "string" || row.output === undefined) throw new AdmissionError(`${path}:${i + 1}: needs caseId and output`)
    if (out.has(row.caseId)) throw new AdmissionError(`${path}:${i + 1}: duplicate caseId ${row.caseId}`)
    out.set(row.caseId, row.output)
  })
  return out
}

function hostCore(host: string): Core {
  return (inputs) => parseReplies(spawn([host, "replay"], inputs.map((v) => JSON.stringify(v) + "\n").join("")))
}

/** Runs the cases and reports each mismatch. Returns how many passed and the verdict. */
function run(cases: Case[], core: Core, outPath?: string): { passed: number; code: ExitCode } {
  const trials = replay(cases, core)
  if (outPath) writeFileSync(outPath, trials.map((t) => canonical(t as unknown as Json) + "\n").join(""))
  let passed = 0
  trials.forEach((t, i) => {
    if (t.status === "ok" && t.pass) passed++
    else if (t.status === "ok") console.log(`FAIL ${t.caseId}\n  want ${canonical(cases[i].expected)}\n  got  ${canonical(t.output)}`)
    else console.log(`FAIL ${t.caseId}: ${t.error.message}`)
  })
  return { passed, code: gate(trials) }
}

function replayCmd(host: string, casesPath: string, refPath: string | undefined, outPath: string | undefined): ExitCode {
  let cases = parseCases(read(casesPath), casesPath)
  if (refPath) {
    const ref = reference(refPath)
    cases = cases.map((c) => {
      const expected = ref.get(c.id)
      if (expected === undefined) throw new AdmissionError(`${refPath}: no answer for ${c.id}`)
      return { ...c, expected }
    })
  }
  admit(cases)
  const { passed, code } = run(cases, hostCore(host), outPath)
  console.log(`${code === Exit.pass ? "PASS" : "FAIL"} replay ${passed}/${cases.length} (controls passed)`)
  return code
}

/** Proves every part of the core survived linking and still answers. */
function surfaceCmd(host: string, casesPath: string): ExitCode {
  const cases = parseCases(read(casesPath), casesPath)
  const missing = uncovered(cases)
  if (missing.length) throw new AdmissionError(`${casesPath} never calls ${missing.join(", ")}`)
  admit(cases)
  const { passed, code } = run(cases, hostCore(host))
  console.log(`${code === Exit.pass ? "PASS" : "FAIL"} surface ${passed}/${cases.length} (${SURFACE_OPS.length} operations)`)
  return code
}

/** Proves documents at the codec's size limit reach the core whole and are judged there. */
function limitsCmd(host: string): ExitCode {
  const cases = limitCases()
  admit(cases)
  const { passed, code } = run(cases, hostCore(host))
  console.log(`${code === Exit.pass ? "PASS" : "FAIL"} limits ${passed}/${cases.length}`)
  return code
}

function memCmd(host: string, maxGrowth: number, maxRetained: number): ExitCode {
  // Keep the system allocator from hiding what blood_thread_leave() releases.
  const m = JSON.parse(spawn([host, "mem"], undefined, { MallocLargeCache: "0", MALLOC_MMAP_THRESHOLD_: "131072" }))
  for (const k of ["errors", "warm", "steady", "beforeBurst", "held", "afterLeave"]) {
    if (typeof m[k] !== "number") throw new RigError(`memory report lacks ${k}`)
  }
  const growth = m.steady - m.warm
  const held = m.held - m.beforeBurst
  const retained = m.afterLeave - m.beforeBurst
  const checks: [boolean, string][] = [
    [m.errors === 0, `errors=${m.errors}`],
    [growth <= maxGrowth, `steady growth=${growth} B (max ${maxGrowth})`],
    [retained <= maxRetained, `retained after blood_thread_leave=${retained} B (max ${maxRetained}, ${held} B held before)`],
  ]
  for (const [ok, text] of checks) console.log(`${ok ? "PASS" : "FAIL"} mem ${text}`)
  const ok = checks.every(([c]) => c)
  console.log(`${ok ? "PASS" : "FAIL"} mem (${m.metric})`)
  return ok ? Exit.pass : Exit.fail
}

function main(argv: string[]): ExitCode {
  let parsed
  try {
    parsed = parseArgs({
      args: argv,
      allowPositionals: true,
      options: {
        "allow-known-upstream": { type: "boolean", default: false },
        baseline: { type: "string" },
        "max-bytes": { type: "string" },
        host: { type: "string" },
        cases: { type: "string" },
        reference: { type: "string" },
        out: { type: "string" },
        "max-growth-bytes": { type: "string" },
        "max-retained-bytes": { type: "string" },
      },
    })
  } catch (e) {
    throw new AdmissionError(`${(e as Error).message}\n${USAGE}`)
  }
  const { values: o, positionals: [cmd, file, ...rest] } = parsed
  const need = <T>(v: T | undefined, what: string): T => {
    if (v === undefined || rest.length) throw new AdmissionError(`${cmd} needs ${what}\n${USAGE}`)
    return v
  }
  switch (cmd) {
    case "scan":
      return scanCmd(need(file, "FILE"), o["allow-known-upstream"])
    case "size":
      return sizeCmd(need(file, "FILE"), o.baseline, count("max-bytes", o["max-bytes"], DEFAULT_MAX_BYTES))
    case "surface":
      return surfaceCmd(need(o.host, "--host"), o.cases ?? join(import.meta.dir, "surface.jsonl"))
    case "limits":
      return limitsCmd(need(o.host, "--host"))
    case "replay":
      return replayCmd(need(o.host, "--host"), o.cases ?? join(import.meta.dir, "cases.jsonl"), o.reference, o.out)
    case "mem":
      return memCmd(need(o.host, "--host"), count("max-growth-bytes", o["max-growth-bytes"], 2 * MIB), count("max-retained-bytes", o["max-retained-bytes"], 2 * MIB))
    default:
      throw new AdmissionError(USAGE)
  }
}

try {
  process.exitCode = main(process.argv.slice(2))
} catch (e) {
  console.error(`ERROR ${(e as Error).message}`)
  process.exitCode = e instanceof AdmissionError ? Exit.admission : Exit.infra
}
