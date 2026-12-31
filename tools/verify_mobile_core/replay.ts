// Layer 1 differential replay. Each JSONL case has the shape Crucible cases use (`id`, `split`,
// `input`, `expected`), and `harness`, `verify`, and `play` plug straight into `Harness.fn`.

export type Json = null | boolean | number | string | Json[] | { [key: string]: Json }

export const Exit = { pass: 0, fail: 1, inconclusive: 2, budget: 3, admission: 4, infra: 5 } as const
export type ExitCode = (typeof Exit)[keyof typeof Exit]

/** The cases, controls, or arguments are unusable, so nothing was judged. */
export class AdmissionError extends Error {}

export type Split = "public" | "heldout" | "rl-train"

export interface Case {
  readonly id: string
  readonly split: Split
  readonly input: { readonly [key: string]: Json }
  readonly expected: Json
}

/** What the core answered: a value, or why it gave none. */
export type Reply = { value: Json } | { error: string }
export type Core = (inputs: Json[]) => Reply[]

export type Trial =
  | { caseId: string; harness: string; status: "ok"; score: number; pass: boolean; output: Json }
  | { caseId: string; harness: string; status: "error"; error: { class: "harness"; message: string; retryable: false } }

const CASE_ID = /^[A-Za-z0-9][A-Za-z0-9._-]{0,127}$/
const SPLITS = ["public", "heldout", "rl-train"]
const FIELDS = ["id", "split", "input", "expected"]

const isObject = (v: unknown): v is { [key: string]: Json } => typeof v === "object" && v !== null && !Array.isArray(v)

/** JSON with sorted keys and no whitespace. */
export function canonical(v: Json): string {
  if (Array.isArray(v)) return `[${v.map(canonical).join(",")}]`
  if (isObject(v)) return `{${Object.keys(v).sort().map((k) => `${JSON.stringify(k)}:${canonical(v[k])}`).join(",")}}`
  return JSON.stringify(v)
}

export function parseCases(text: string, source = "cases"): Case[] {
  const seen = new Set<string>()
  const cases: Case[] = []
  text.split("\n").forEach((line, i) => {
    if (!line.trim()) return
    const bad = (why: string) => new AdmissionError(`${source}:${i + 1}: ${why}`)
    let row: unknown
    try {
      row = JSON.parse(line)
    } catch (e) {
      throw bad(`not JSON (${(e as Error).message})`)
    }
    if (!isObject(row)) throw bad("not an object")
    for (const k of Object.keys(row)) if (!FIELDS.includes(k)) throw bad(`unknown field ${k}`)
    for (const k of FIELDS) if (!(k in row)) throw bad(`missing field ${k}`)
    if (typeof row.id !== "string" || !CASE_ID.test(row.id)) throw bad("invalid id")
    if (seen.has(row.id)) throw bad(`duplicate id ${row.id}`)
    if (typeof row.split !== "string" || !SPLITS.includes(row.split)) throw bad("invalid split")
    if (!isObject(row.input)) throw bad("input is not an object")
    seen.add(row.id)
    cases.push(row as unknown as Case)
  })
  if (!cases.length) throw new AdmissionError(`${source}: no cases`)
  return cases
}

export function verify(output: Json, ctx: { case: Case }): { score: boolean } {
  return { score: canonical(output) === canonical(ctx.case.expected) }
}

/** A value that differs from `v` as little as possible. */
export function corrupt(v: Json): Json {
  if (typeof v === "string") return v + "\u0000"
  if (typeof v === "number") return v + 1
  if (typeof v === "boolean") return !v
  if (Array.isArray(v)) return v.length ? [corrupt(v[0]), ...v.slice(1)] : [null]
  if (isObject(v)) {
    const [k] = Object.keys(v)
    return k === undefined ? { corrupted: true } : { ...v, [k]: corrupt(v[k]) }
  }
  return false
}

/** The controls `Play.fn` expects: one answer that must pass and one that must fail. */
export function play(c: Case) {
  return { good: { case: c, value: c.expected }, bad: { case: c, value: corrupt(c.expected) } }
}

/** One arm for `Harness.fn`. The core only ever sees `input`. */
export function harness(core: Core, name = "hex-core") {
  return {
    name,
    run: (c: Case): Json => {
      const [reply] = core([c.input])
      if (!reply) throw new Error("core gave no reply")
      if ("error" in reply) throw new Error(reply.error)
      return reply.value
    },
  }
}

export function replay(cases: Case[], core: Core, name = "hex-core"): Trial[] {
  const replies = core(cases.map((c) => c.input))
  if (replies.length !== cases.length) throw new Error(`core gave ${replies.length} replies for ${cases.length} cases`)
  return cases.map((c, i): Trial => {
    const reply = replies[i]
    if ("error" in reply) {
      return { caseId: c.id, harness: name, status: "error", error: { class: "harness", message: reply.error, retryable: false } }
    }
    const pass = verify(reply.value, { case: c }).score
    return { caseId: c.id, harness: name, status: "ok", score: pass ? 1 : 0, pass, output: reply.value }
  })
}

export function gate(trials: Trial[]): ExitCode {
  if (!trials.length) return Exit.inconclusive
  return trials.every((t) => t.status === "ok" && t.pass) ? Exit.pass : Exit.fail
}

/** Proves the verifier and the gate can tell right from wrong before any real result counts. */
export function admit(cases: Case[], judge: (t: Trial[]) => ExitCode = gate): void {
  const answers = (f: (c: Case) => Json): Core => () => cases.map((c) => ({ value: f(c) }))
  if (judge(replay(cases, answers((c) => play(c).good.value))) !== Exit.pass) {
    throw new AdmissionError("positive control failed: expected answers were rejected")
  }
  for (const i of new Set([0, cases.length - 1])) {
    let k = 0
    const trials = replay(cases, answers((c) => (k++ === i ? play(c).bad.value : c.expected)))
    if (judge(trials) !== Exit.fail) throw new AdmissionError(`negative control failed: a corrupted answer to ${cases[i].id} passed`)
  }
  if (judge(replay(cases, () => cases.map(() => ({ error: "control" })))) !== Exit.fail) {
    throw new AdmissionError("negative control failed: errors passed")
  }
  if (judge([]) === Exit.pass) throw new AdmissionError("negative control failed: an empty run passed")
}

/** Parses the host's replies. */
export function parseReplies(text: string): Reply[] {
  return text.split("\n").filter((l) => l.length).map((l) => {
    const r: unknown = JSON.parse(l)
    if (isObject(r) && "value" in r) return { value: r.value }
    if (isObject(r) && typeof r.error === "string") return { error: r.error }
    throw new Error(`malformed reply: ${l.slice(0, 200)}`)
  })
}

/** Every operation the probe answers. `surface.jsonl` must exercise each of them. */
export const SURFACE_OPS = [
  "atoms", "config", "decode", "draft_matches", "hexwords_read", "hexwords_write",
  "is_english", "numbers_only", "tokenize", "windows",
]

/** The operations of the core's surface that `cases` never call. */
export function uncovered(cases: Case[]): string[] {
  const seen = new Set(cases.map((c) => c.input.op))
  return SURFACE_OPS.filter((op) => !seen.has(op))
}

/** The largest `.hexwords` document the codec reads. `HEXWORDS_MAX_BYTES` in libs/hex/core must match. */
export const HEXWORDS_MAX_BYTES = 8_388_608

/** A valid `.hexwords` document of exactly `bytes` bytes. The spaces come first, so a cut-off
 * request loses the end of the document and cannot pass. */
export function paddedHexwords(bytes: number): string {
  const doc = JSON.stringify({ format: "hex.words", version: 1, vocabulary: [{ term: "OpenCode", soundsLike: ["open code"] }] })
  return doc.padStart(bytes, " ")
}

/** Cases too large to keep in a file: a document at the codec's limit and one byte past it. */
export function limitCases(): Case[] {
  const read = (id: string, bytes: number, expected: Json): Case =>
    ({ id, split: "public", input: { op: "hexwords_read", text: paddedHexwords(bytes) }, expected })
  return [
    read("limit-hexwords-max", HEXWORDS_MAX_BYTES, {
      version: "1", newer: false, app: "", app_version: "",
      vocabulary: [{ term: "OpenCode", sounds_like: ["open code"] }], keys: ["opencode"], replacements: [], skipped: [],
    }),
    read("limit-hexwords-over", HEXWORDS_MAX_BYTES + 1, { refused: "tooLarge" }),
  ]
}