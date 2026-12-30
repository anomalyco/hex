// Exercise the live page's revision history, audio cuts and WASM bridges.
import { expect, test } from "bun:test"
import { readFileSync } from "node:fs"
import { join } from "node:path"
import { ANNOTATE_CARD, ANNOTATE_VOICE, annotateHead, browserAssets, packedPreloads, runtimeFiles, stripHead } from "./scripts/annotate/bundle"
import { ANNOTATE_DESCRIPTION, ANNOTATE_QUESTIONS, ANNOTATE_TITLE, annotateJsonLd, finishAnnotate } from "./src/annotate-page"
import { ANNOTATE_PATH } from "./src/base"
import worker from "./worker"
import { instruments, synthesize } from "./public/annotate/audio.js"
import { flight } from "./public/annotate/motion.js"
import { clean, history, lesson, revise, suggest, pick, tap, levelAt } from "./public/annotate/edits.js"
import { alphabet, lines, notes, voice } from "./public/annotate/voice.js"
import { conductor } from "./public/annotate/conductor.js"
import { closeup } from "./public/annotate/grin.js"
import { globeSpin, rig } from "./public/annotate/poses.js"
import { notation } from "./public/annotate/signature.js"
import { beatAt, burst, clutch, dismissal, downbeat, music, nib, walkthrough } from "./public/annotate/sequence.js"
import { score } from "./public/annotate/orchestra.js"
import { stringNote, walls } from "./public/annotate/synth.js"
import { harp } from "./public/annotate/harp.js"
import { airAt } from "./public/annotate/resonance.js"

const dir = new URL("./public/annotate/", import.meta.url).pathname
const html = readFileSync(join(dir, "index.html"), "utf8")
const env = () => ({ CANONICAL_HOST: "anoma.ly" }) as unknown as Parameters<typeof worker.fetch>[1]

test("the page names only files it ships, the demo's scripts and voice clips included", () => {
  const bundle = runtimeFiles(dir)
  expect(bundle.missing).toEqual([])
  for (const file of ["annotate.js", "ink.js", "capture.js", "guide.js", "studio.wasm", "annotate-sfx.wasm", "lacquer.js", ...ANNOTATE_VOICE]) {
    expect(bundle.files).toContain(file)
  }
})

test("every shipped file is one the page loads, or its card", () => {
  const loaded = new Set([...runtimeFiles(dir).files, ANNOTATE_CARD])
  const shipped = [...new Bun.Glob("**/*").scanSync({ cwd: dir, dot: true })]
  expect(shipped.filter((file) => !loaded.has(file))).toEqual([])
})

test("the interactive demo, voice and page fit together in one MiB without video", async () => {
  expect(html).not.toMatch(/<video|<source|\.mp4|\.webm|poster=/i)
  for (const script of runtimeFiles(dir).files.filter(file => file.endsWith(".js"))) expect(readFileSync(join(dir, script), "utf8")).not.toMatch(/<video|\.mp4|getUserMedia|getDisplayMedia|SpeechRecognition/)
  const shipped = [...new Bun.Glob("**/*").scanSync({ cwd: dir, dot: true })]
  for (const file of shipped.filter(path => /\.(html|css|js)$/.test(path))) {
    expect(readFileSync(join(dir, file), "utf8")).not.toMatch(/cursor\s*:\s*(url\(|none)|hx-stylus|sb-badge/i)
  }
  expect(shipped.filter((file) => /\.(mp4|webm|mov|vtt)$/.test(file))).toEqual([])
  const assets = await browserAssets(dir, shipped)
  const origin = "https://anoma.ly/hex"
  const page = finishAnnotate(packedPreloads(html).replace("</head>", annotateHead(origin) + "</head>"), origin)
  let total = Buffer.byteLength(page)
  for (const { size } of assets.values()) {
    expect(size).toBeLessThan(25 * 1024 * 1024)
    total += size
  }
  expect(total).toBeLessThan(1024 * 1024)
  expect(html).toContain('<canvas id="portrait"')
})

test("an attachment lands on time without a size jump on short flights", () => {
  for (const [width, height, budget] of [[317, 77, Infinity], [789, 312, 215], [270, 517, 320]]) {
    const from = { left: 26, top: 420, width, height }
    const to = { left: 81, top: 647, width: 44, height: 42 }
    const { duration, path } = flight(from, to, budget)
    expect(duration).toBeLessThanOrEqual(budget)
    const scale = path.map(frame => Number(frame.transform.match(/scale\(([^)]+)\)/)![1]))
    expect(scale.at(-1)).toBeCloseTo(Math.min(to.width / width, to.height / height))
    // Linear interpolation between compositor keyframes. Bound the steepest
    // segment, even if the 60 Hz display missed the exact mid-point.
    const peak = Math.max(...scale.slice(1).map((s, i) => Math.abs(s - scale[i])))
    const step = peak * Math.max(width, height) * (path.length - 1) / duration * (1000 / 60)
    expect(step).toBeLessThan(12)
  }
})

test("the packed page delivers the exact Blood modules and a self-contained browser binding", async () => {
  const assets = await browserAssets(dir, runtimeFiles(dir).files)
  const served = packedPreloads(html)
  const loader = await assets.get("annotate.js")!.text()
  const binding = [...assets.keys()].find(file => file.startsWith("bindings-"))!
  expect(loader).toContain(binding)
  expect(loader).toContain('document.documentElement.dataset.static=""')
  for (const file of ["page.css", "guide.css"]) expect(readFileSync(join(dir, file), "utf8")).toContain("[data-static]")
  const code = new TextDecoder().decode(Bun.gunzipSync(new Uint8Array(await assets.get(binding)!.arrayBuffer())))
  // A module loaded from a blob has no relative base for workers or imports.
  expect(code).not.toContain("import.meta.url")
  expect(code).not.toMatch(/import\(["'`]\.\//)
  for (const file of ["synth.js", "orchestra.js", "lacquer.js", "archive.js"]) {
    expect(code).toContain(file)
    expect(assets.has(file)).toBe(true)
  }
  for (const file of ["studio.wasm", "annotate-sfx.wasm"]) {
    const name = file + ".pack"
    expect(assets.has(file)).toBe(false)
    expect(served).toContain(`href="${name}?`)
    expect(code).toContain(name)
    const stream = assets.get(name)!.stream().pipeThrough(new DecompressionStream("gzip"))
    const bytes = await new Response(stream).arrayBuffer()
    expect(Buffer.compare(Buffer.from(bytes), readFileSync(join(dir, file)))).toBe(0)
  }
})

test("the packed lighting library keeps GLSL version directives on their own line", async () => {
  const assets = await browserAssets(dir, runtimeFiles(dir).files)
  const archive = [...assets].find(([name]) => name.endsWith(".bin"))![1]
  const bytes = Bun.gunzipSync(new Uint8Array(await archive.arrayBuffer()))
  const blocks = new TextDecoder().decode(bytes).split("\0")
  const shaders = blocks.filter(code => code.startsWith("#version"))
  expect(shaders.length).toBeGreaterThan(0)
  for (const code of shaders) expect(code).toMatch(/^#version 300 es\n/)
})

test("the committed page carries no session id, private string, or social tags of its own", () => {
  expect(stripHead(html)).toBe(html)
  for (const file of new Bun.Glob("**/*.{html,js,css,json,svg,wasm}").scanSync({ cwd: dir })) {
    const text = readFileSync(join(dir, file), "utf8")
    for (const secret of ["opencode-session", "ses_", "/Users/", "ts.net"]) expect([file, secret, text.includes(secret)]).toEqual([file, secret, false])
  }
})

test("Download Hex stays a real download throughout the demo", () => {
  expect(html).toContain('<a class="dl" id="dl" data-edit="link" href="/hex/download/macos-arm64-dmg">')
  for (const target of ["/hex/download/windows-x64-setup", "/hex/download/windows-arm64-setup", "/hex/linux"]) expect(html).toContain(target)
  // No download attribute: the link follows the Worker's redirect to the installer.
  expect(html).not.toMatch(/id="dl"[^>]*\sdownload[\s=>]/)
  // Without scripts, hide the macOS link and point the static hero at every OS.
  const noscript = html.match(/<noscript>([\s\S]*?)<\/noscript>/)?.[1] ?? ""
  expect(noscript).toContain(".download-row")
  expect(html).toMatch(/<div class="no-js">[\s\S]*?<a class="dl" href="#download">/)
})

test("the draft can be marked out of order and several details can ship in one prompt", () => {
  const edits = history()
  const draft = edits.page
  expect(suggest(draft).target).toBe("title")
  const face = suggest(draft, "face")
  edits.commit([face, suggest(draft, "link")])
  expect(edits.page).toEqual(new Set(["solid", "button"]))
  expect(suggest(edits.page).target).toBe("title")
  expect(suggest(edits.page, "face").id).toBe("shades")
  expect(draft.size).toBe(0)
  edits.move(-1)
  expect(edits.page).toBe(draft)
  expect(edits.redo).toBe(true)
  edits.commit([suggest(edits.page, "copy")])
  expect(edits.redo).toBe(false)
  expect(edits.page.has("button")).toBe(false)
  edits.reset()
  expect(edits.undo || edits.redo).toBe(false)
})

test("one send fixes two independent regions, without repeating a correction made by hand", () => {
  const log = history()
  const first = lesson(log.page)
  expect(first.map(n => n.target)).toEqual(["title", "link"])
  log.commit(first)
  const corrected = log.page
  expect(lesson(corrected).map(n => n.target)).toEqual(["title", "face"])
  log.move(-1)
  expect(log.page.size).toBe(0)
  log.move(1)
  expect(log.page).toBe(corrected)
  log.commit([suggest(log.page, "face")])
  expect(lesson(log.page)).toEqual([lines.name])
  log.commit(lesson(log.page))
  log.commit(lesson(log.page))
  expect(log.page).toEqual(new Set(["typo", "button", "name", "solid", "how", "sound"]))
  expect(suggest(log.page)).toBe(lines.shades)
})

function displayClock() {
  let now = 0, frame: (() => void) | undefined
  return {
    performance: { now: () => now },
    requestAnimationFrame(fn: () => void) { frame = fn; return 1 },
    cancelAnimationFrame() { frame = undefined },
    advance(ms: number) {
      now += ms
      const redraw = frame
      frame = undefined
      redraw?.()
    },
  }
}

test("one Play opens the composite and session choice, then reaches the last edit without another click", () => {
  const { cues } = walkthrough()
  const events: string[] = []
  const voices: string[] = []
  const display = displayClock()
  const log = history()
  const noop = () => {}
  const show = conductor({
    start: cue => voices.push(...cue.notes?.map(n => n.id) ?? [cue.id]),
    peek: cue => events.push("inspect " + cue.id),
    apply(cue) {
      events.push(cue.id)
      if (cue.id !== "auto") log.commit(cue.notes)
    },
    finish: noop, pause: noop, resume: noop, pose: noop,
    done: () => { log.finish(); events.push("done") },
  }, display)
  const { advance } = display
  show.resume()
  advance(1_400)
  expect(voices).toEqual([])
  expect(cues[0].start - show.time()).toBeLessThan(600)
  advance(cues[0].peek - show.time())
  show.pause()
  advance(8_000)
  expect(log.page.size).toBe(0)
  expect(events).toEqual(["inspect button"])
  show.resume()
  advance(-show.time() - 1)
  expect(events).toEqual(["inspect button", "button", "inspect solid", "solid"])
  expect([...log.page]).toEqual(["typo", "button", "name", "solid"])
  advance(1)
  expect(events.at(-1)).toBe("auto")
  const rule = cues.find(c => c.id === "auto")!
  expect(rule.turns[0].note.target).toBe("aside")
  expect(rule.send).toBe(false)
  advance(music.end)
  expect(voices).not.toContain("send")
  expect(voices.slice(-13)).toEqual(["change", "select", "everything", "likeness", "sun", "mountains", "grass", "grin", "smiles", "buddy", "no", "make", "ship"])
  expect(events.slice(-6)).toEqual(["likeness", "sun", "mountains", "grass", "ship", "done"])
  expect(log.page).toEqual(clean)
  expect(log.finished).toBe(true)
  expect(log.undo || log.redo).toBe(false)
})

test("the live buttons advance their own cue once, without turning the performance into a manual edit", () => {
  const { begin, cues } = walkthrough()
  const [first, second, rule] = cues
  const display = displayClock()
  const noop = () => {}
  const events: string[] = []
  const show = conductor({
    start: cue => events.push("read " + cue.id),
    peek: cue => events.push("show " + cue.id),
    apply: cue => events.push("apply " + cue.id),
    finish: noop, pause: noop, resume: noop, pose: noop, done: noop,
  }, display)
  const go = (time: number) => display.advance(time - show.time())
  show.resume()
  show.press("send")
  expect(show.time()).toBe(begin)
  go(first.end + 1)
  show.pause()
  show.press("send")
  expect(events).toEqual(["read button"])
  show.resume()
  show.press("send")
  show.press("send")
  expect(show.time()).toBe(first.hit)
  expect(events).toEqual(["read button", "show button", "apply button"])
  go(second.end + 1)
  show.press("save")
  expect(show.time()).toBe(second.end + 1)
  show.press("choose")
  expect(show.time()).toBe(second.peek)
  show.press("send")
  expect(show.time()).toBe(second.hit)
  go(rule.start + 25)
  show.press("save")
  expect(show.time()).toBe(rule.start + 25)
  go(rule.end + 1)
  show.press("save")
  expect(show.time()).toBe(0)
  go(cues[3].end + 1)
  show.press("send")
  expect(show.time()).toBe(cues[3].end + 1)
  expect(events.slice(3)).toEqual(["read solid", "show solid", "apply solid", "read auto", "apply auto", "read sound"])
})

test("Undo and Reset return to the finished page, not an earlier scene in the performance", () => {
  const log = history()
  const { cues } = walkthrough()
  const mine = cues.findIndex(c => c.id === "mine")
  for (const cue of cues.slice(0, mine + 1)) if (cue.send) log.commit(cue.notes)
  expect(log.page.has("mine")).toBe(true)
  const endingCues = cues.slice(mine + 1)
  expect(endingCues.filter(c => c.send).map(c => c.id)).toEqual(["likeness", "sun", "mountains", "grass"])
  expect(endingCues.filter(c => c.start > music.cut).map(c => c.id)).toEqual(["buddy", "no", "make", "ship"])
  for (const cue of endingCues) if (cue.send) log.commit(cue.notes)
  const undone = revise(log.page, [lines.space])
  expect(["mine", "likeness", "sun", "mountains", "grass"].some(id => undone.has(id))).toBe(false)
  log.commit(endingCues.at(-1)!.notes)
  expect(log.page).toEqual(clean)
  // Don't expose the end page or its controls until the score stops.
  expect(log.finished).toBe(false)
  const ending = log.page
  log.finish()
  expect(log.finished).toBe(true)
  expect(log.undo || log.redo).toBe(false)
  log.move(-1)
  expect(log.page).toBe(ending)
  log.commit(tap(log.page, "guest"))
  const choir = log.page
  expect(choir.has("friends")).toBe(true)
  log.commit([lines.retro])
  expect(log.page.has("retro") && log.page.has("friends")).toBe(true)
  log.move(-1)
  expect(log.page).toBe(choir)
  log.rewind()
  expect(log.page).toBe(ending)
  log.move(1)
  expect(log.page).toBe(choir)
  log.reset()
  expect(log.finished || log.undo || log.redo).toBe(false)
  expect(log.page.size).toBe(0)
})

test("free play gives each click a new look and keeps edits on other parts of the page", () => {
  const log = history()
  log.commit([lines.ship])
  log.finish()
  const ending = log.page
  const click = (part: string) => {
    const before = log.page
    log.commit(tap(before, part))
    expect(log.page).not.toEqual(before)
    expect(log.finished).toBe(true)
  }
  for (const [part, length] of [["title", 4], ["copy", 3], ["face", 5], ["ground", 3]] as const) {
    const looks = new Set<string>()
    for (let i = 0; i < length; i++) {
      click(part)
      looks.add([...log.page].sort().join(" "))
    }
    expect(looks.size).toBe(length)
    expect(log.page).toEqual(ending)
  }
  click("title")
  click("title")
  click("copy")
  click("ground")
  for (let i = 0; i < 5; i++) click("earth")
  expect(log.page).toEqual(new Set([...clean, "print", "steps", "space"]))
  log.move(-1)
  expect(log.page.has("mine")).toBe(true)
  click("ground")
  expect(log.page.has("mine") || log.redo).toBe(false)
  log.rewind()
  expect(log.page).toBe(ending)
})

test("a later Earth mark in the same capture restores the sky it needs", () => {
  const page = new Set(["sound", "space"])
  const ground = suggest(page, "ground")
  const globe = suggest(page, "earth")
  const selected = revise(page, [ground, globe])
  expect(selected.has("planet") && selected.has("space")).toBe(true)
  expect(suggest(selected, "earth")).toBe(lines.together)
  const away = revise(page, [globe, ground])
  expect(away.has("planet") || away.has("space")).toBe(false)
})

test("every capture has time to land, including the two the visitor can send", () => {
  const { cues, begin } = walkthrough()
  let last = begin
  const edits = new Set<string>()
  for (const cue of cues) {
    expect(cue.start).toBeGreaterThanOrEqual(last)
    // The hanging chord, crescendo and cracking shell have no dialogue.
    if (!["mine", "buddy", "ship"].includes(cue.id)) expect(cue.start - last).toBeLessThan(2_000)
    if (cue.send) {
      expect(cue.hit - cue.end).toBeGreaterThan(420)
      for (const note of cue.notes) {
        expect(edits.has(note.id)).toBe(false)
        edits.add(note.id)
      }
    }
    last = Math.max(cue.end, cue.hit ?? cue.end)
  }
  expect(cues[0].peek).toBeGreaterThan(cues[0].end)
  expect(cues[1].peek).toBeLessThan(cues[1].hit)
  expect(cues[2].hit).toBe(0)
})

test("pause can hold the last objection and a dropped frame never plays a late explosion", () => {
  const display = displayClock()
  const lines: string[] = [], deliveries: string[] = [], clicks: string[] = []
  const noop = () => {}
  const show = conductor({
    start: cue => lines.push(cue.id),
    pull: id => clicks.push(id),
    apply: cue => deliveries.push(cue.id),
    finish: noop, pause: noop, resume: noop, done: noop, pose: noop,
  }, display)
  const { advance } = display
  show.resume()
  advance(music.cut + 3_000 - show.time())
  expect(lines.at(-1)).toBe("buddy")
  expect(deliveries.at(-1)).toBe("grass")
  show.pause()
  advance(11_000)
  expect(show.time()).toBeCloseTo(music.cut + 3_000)
  show.resume()
  advance(500)
  expect(lines.at(-1)).toBe("buddy")
  advance(music.cut + clutch - show.time())
  expect(lines.slice(-3)).toEqual(["buddy", "no", "make"])
  expect(clicks).toEqual(["catch"])
  show.pause()
  advance(5_000)
  expect(clicks).toEqual(["catch"])
  show.resume()
  advance(music.end - show.time() + 1_000)
  expect(clicks).toEqual(["catch"])
  expect(lines.at(-1)).toBe("ship")
  expect(deliveries.slice(-2)).toEqual(["grass", "ship"])
})

test("the mouth corners pull a frown into a grin before the smaller singer escapes", () => {
  const take = rig()
  const view = { width: 375, height: 740 }
  const camera = { x: 187, y: 173, d: .86 }
  const sample = (after: number) => {
    const p = take(1 / 60, new Set([...clean, "space", "mine"]), 0, 0, 0, 0, 0, music.cut + after)
    const singer = { ...p.people[5], smile: -.5, opacity: 1 }
    const frame = { survivor: singer, narrow: true }
    closeup(frame, view, camera, after)
    return singer
  }
  const caught = sample(clutch)
  const mask = sample(burst - 1)
  const runner = sample(dismissal - 1)
  expect(caught.smile).toBeLessThan(0)
  expect(mask.smile).toBeGreaterThan(1)
  expect(mask.wide).toBeGreaterThan(caught.wide)
  expect(runner.r).toBeGreaterThan(0)
  expect(runner.r).toBeLessThan(mask.r / 2)
  expect(runner.smile).toBeLessThan(0)
  expect(runner.role).toBe(caught.role)
  expect(runner.opacity).toBe(1)
})

test("the choir reads pitch from handwriting, preserving direction, pen lifts and rests", () => {
  const stamp = (x: number, y: number, t: number) => [x, y, 3, 2, 1, t]
  function sing(samples: number, goingUp: boolean) {
    const line = Array.from({ length: samples + 1 }, (_, i) => {
      const f = i / samples
      return stamp(60, 332 * (goingUp ? 1 - f : f), f * 800)
    })
    return notation([line]).notes.map(n => n.key)
  }
  const up = sing(332, true)
  expect(up[0]).toBe(0)
  expect(up.at(-1)).toBe(5)
  expect(sing(24, true)).toEqual(up)
  expect(sing(332, false)).toEqual([...up].reverse())
  const rest = notation([[stamp(5, 21, 0)], [stamp(5, 4, 660)]]).notes
  expect(rest.map(v => v.key)).toEqual([0, 5])
  expect(rest[1].at - rest[0].at).toBeGreaterThan(400)
  expect(notation([[stamp(5, 5, 32)]]).notes).toHaveLength(1)
})

test("a swipe on Earth does not depend on whether the display runs twice as fast as the mouse", () => {
  function coast(hz: number) {
    const spin = globeSpin()
    let frame = { r: 70, x: 0, y: 0, pitch: .2, clouds: 0, spin: 0 }
    for (let i = 0; i < hz * 2; i++) {
      const report = Math.min(60, Math.floor(i * 60 / hz))
      frame = { ...frame, pitch: .2, spin: 0, clouds: 0 }
      spin({ earth: frame, merge: 0 }, 1 / hz, { x: 106 * (report / 60 - .5), y: 1, held: true })
    }
    return frame.spin
  }
  const turn = coast(60)
  expect(turn).toBeLessThan(-.1)
  expect(Math.abs(coast(120) - turn)).toBeLessThan(.005)
})

test("a loop can start outside the target; an underline and a bare patch of the grid also work", () => {
  const boxes = {
    title: { left: 50, top: 330, width: 313, height: 126, bottom: 456 },
    copy: { left: 45, top: 481, width: 331, height: 66, bottom: 547 },
    link: { left: 131, top: 579, width: 151, height: 44, bottom: 623 },
  }
  expect(pick([[374, 364], [281, 310], [39, 323], [32, 434], [116, 465], [353, 462], [377, 364]], boxes)).toBe("title")
  expect(pick([[42, 552], [230, 555], [369, 549]], boxes)).toBe("copy")
  expect(pick([[150, 615], [143, 578], [266, 577], [280, 610], [161, 624]], boxes)).toBe("link")
  expect(pick([[5, 62], [40, 44], [42, 73]], boxes)).toBe("ground")
})

test("every independent note fits its AAC cut and contains its word cues and amplitude envelope", () => {
  const bytes = readFileSync(join(dir, voice))
  const header = bytes.indexOf("mvhd")
  expect(header).toBeGreaterThan(0)
  expect(bytes[header + 4]).toBe(0)
  const end = 1000 * bytes.readUInt32BE(header + 20) / bytes.readUInt32BE(header + 16)
  expect(runtimeFiles(dir).files.filter(file => file.endsWith(".m4a"))).toEqual([voice])
  let last = 0
  for (const note of notes) {
    expect(note.offset).toBeGreaterThanOrEqual(last)
    expect(note.words).toHaveLength(note.text.split(" ").length)
    expect(note.words).toEqual([...new Set(note.words)].sort((a, b) => a - b))
    expect(note.words[0]).toBeGreaterThan(0)
    expect(note.words.at(-1)).toBeLessThan(note.duration)
    expect(note.envelope).toHaveLength(Math.ceil(note.duration / 25))
    expect(note.envelope).toMatch(/^[0-9a-f]+$/)
    if (note.target !== "choir") {
      expect(note.air).toHaveLength(Math.ceil(note.envelope.length / 2))
      expect([...note.air].every(k => alphabet.includes(k))).toBe(true)
      expect(airAt(note, note.duration)).toBe(0)
      expect(note.delivery).toHaveLength(note.envelope.length)
      expect([...note.delivery].every(k => alphabet.includes(k))).toBe(true)
      expect((note.closures ?? []).every(t => t > 0 && t < note.duration)).toBe(true)
    }
    expect(levelAt(note, -1)).toBe(0)
    expect(levelAt(note, note.duration)).toBe(0)
    // The /k/ of “Closer!” is followed by a short gap before the vowel.
    // Check each word's attack window, including the leading consonant.
    for (const ms of note.words) {
      const attack = Array.from({ length: 11 }, (_, i) => levelAt(note, ms - 50 + 25 * i))
      expect(Math.max(...attack), note.id).toBeGreaterThan(.32)
    }
    last = note.offset + note.duration
    expect(last).toBeLessThanOrEqual(end)
  }
})

test("the Worker delivers both import-free Blood modules to instantiateStreaming", async () => {
  for (const [file, entry] of [
    ["studio.wasm", ["hex_lacquer", "hex_project", "hex_ribbon", "hex_emboss", "hex_tissue", "hex_chart", "hex_basis", "hex_sky", "hex_transport", "hex_revise", "hex_frame", "hex_choice", "hex_contact_sheet"]],
    ["annotate-sfx.wasm", ["hex_sfx_render", "hex_spring_step", "hex_answer", "hex_overdub", "hex_hall", "hex_score_notes", "hex_score_render", "hex_sound_sample"]],
  ] as const) {
    const response = await worker.fetch(new Request(`https://anoma.ly/hex/annotate/${file}?v=1`), {
      ...env(),
      ASSETS: {
        fetch: async (r: Request) => {
          expect(new URL(r.url).pathname).toBe(`/annotate/${file}`)
          return new Response(readFileSync(join(dir, file)), { headers: { "Content-Type": "application/octet-stream" } })
        },
      },
    })
    expect(response.headers.get("content-type")).toBe("application/wasm")
    const { module } = await WebAssembly.instantiateStreaming(response, {})
    expect(WebAssembly.Module.imports(module)).toEqual([])
    const names = WebAssembly.Module.exports(module).map(x => x.name)
    for (const name of ["memory", "blood_alloc", "blood_free", ...entry]) expect(names).toContain(name)
  }
})

test("the Blood model projects both eyes in front, shades a transparent silhouette and never writes past a caller slice", async () => {
  const { instance: { exports: w } } = await WebAssembly.instantiate(readFileSync(join(dir, "studio.wasm")))
  if (typeof w.__wasm_call_ctors === "function") w.__wasm_call_ctors()
  const size = 120, n = size * size
  const ptr = w.blood_alloc((n + 1) * 4, 16)
  try {
    const words = new Uint32Array(w.memory.buffer, ptr, n + 1)
    const points = new Float32Array(w.memory.buffer, ptr, 6)
    words[n] = 0x1234abcd
    expect(w.hex_lacquer(ptr, n - 1, size)).not.toBe(0)
    expect(w.hex_lacquer(ptr, n, size)).toBe(0)
    expect(words[0]).toBe(0)
    expect(words[(n + size) / 2] >>> 24).toBe(255)
    expect(words[n]).toBe(0x1234abcd)
    points.set([-.27, -.118, 0, .27, -.118, 0])
    expect(w.hex_project(ptr, 6, .14, 0)).toBe(0)
    expect(points[0]).toBeLessThan(0)
    expect(points[3]).toBeGreaterThan(.27)
    expect(points[2]).toBeGreaterThan(points[5])
    expect(points[5]).toBeGreaterThan(0)
    expect(w.hex_ribbon(ptr, n - 1, size, 1, 0, 0)).not.toBe(0)
    expect(w.hex_ribbon(ptr, n, size, 1, 0, 0)).toBe(0)
    const rest = words.slice(0, n)
    expect(w.hex_ribbon(ptr, n, size, 1, 1, 0)).toBe(0)
    expect(words.subarray(0, n)).not.toEqual(rest)
    expect(new Float32Array(w.memory.buffer, ptr, n).every(Number.isFinite)).toBe(true)
    expect(words[n]).toBe(0x1234abcd)
  } finally {
    w.blood_free(ptr, (n + 1) * 4)
  }
})

test("every Blood foley voice renders finite, centred, click-free planar stereo PCM at browser sample rates", async () => {
  const { instance: { exports: w } } = await WebAssembly.instantiate(readFileSync(join(dir, "annotate-sfx.wasm")))
  if (typeof w.__wasm_call_ctors === "function") w.__wasm_call_ctors()
  // Use the page's slice bridge, including allocation, copying and freeing.
  for (const sr of [44_100, 48_000]) for (const name in instruments) {
    const takes = new Set()
    for (let variant = 0; variant < 8; variant++) {
      const samples = synthesize(w, name, variant, sr)
      takes.add(Bun.hash(samples))
      const frames = Math.round(instruments[name][1] * sr)
      const tag = `${name}:${variant} at ${sr} Hz`
      expect(samples.length, tag).toBe(2 * frames)
      const left = samples.subarray(0, frames), right = samples.subarray(frames)
      expect(Bun.hash(left), tag).not.toEqual(Bun.hash(right))
      for (const channel of [left, right]) {
        let peak = 0, sum = 0, energy = 0
        for (const s of channel) {
          peak = Math.max(peak, Math.abs(s))
          sum += s
          energy += s * s
        }
        expect(Number.isFinite(energy), tag).toBe(true)
        expect(Math.sqrt(energy / frames), tag).toBeGreaterThan(.001)
        expect(peak, tag).toBeLessThan(.95)
        expect(Math.abs(sum / frames), tag).toBeLessThan(.0001)
        expect(Math.max(Math.abs(channel[0]), Math.abs(channel.at(-1)!)), tag).toBe(0)
        if (name === "fibre") {
          const pre = Math.round(.04 * sr)
          // The interior loop ends on the preceding sample, including slope.
          for (let j = 1; j <= 3; j++) {
            expect(channel[frames - pre - j], tag).toBeCloseTo(channel[pre - j], 4)
          }
        }
      }
    }
    expect(takes.size, name).toBe(8)
  }
})

test("all six voices finish their chord before the first connection grows", () => {
  const page = new Set([...clean, "space", "planet", "together", "near", "merge", "voice"])
  const pose = rig()
  const sample = (beat: number) => {
    const time = downbeat(beat)
    return pose(1 / 60, page, 0, 0, 0, 5, time / 1000, time)
  }
  for (let i = 0; i < 150; i++) sample(82 + i / 60)
  const a = sample(94)
  expect(a.earth.live).toBe(0)
  expect(a.people).toHaveLength(6)
  for (const singer of a.people) {
    expect(singer.smile).toBeGreaterThan(0)
    expect(singer.open).toBeGreaterThan(.2)
    expect(singer.song).toBeGreaterThan(.5)
    expect(singer.cord).toBe(0)
    expect(singer.live).toBe(0)
  }
  const chord = score().filter(n => n.start < downbeat(94) && n.stop > downbeat(94))
  expect(chord).toHaveLength(6)
  expect(new Set(chord.map(n => n.pan)).size).toBe(6)
  const mine = walkthrough().cues.find(c => c.id === "mine")!
  expect(Math.max(...chord.map(n => n.stop))).toBeLessThan(mine.start)
  expect(sample(beatAt(mine.start)).graft).toBe(0)
  expect(sample(beatAt(mine.hit)).graft).toBeGreaterThan(.9)
  page.add("mine")
  // The host goes between two singers on the way in. Their cheeks
  // touch, but he must not pass through somebody else's face.
  let clearance = Infinity
  for (let i = 0; i < 65; i++) {
    const { hero, people } = sample(beatAt(mine.hit + i * 1000 / 60))
    for (const singer of people) {
      const distance = Math.hypot(hero.x - singer.x, hero.y - singer.y)
      clearance = Math.min(clearance, distance / (hero.r + singer.r))
    }
  }
  expect(clearance).toBeGreaterThan(.7)
  const possessed = sample(104)
  expect(possessed.earth.live).toBeGreaterThan(.8)
  expect(possessed.people.every(a => a.cord > .95 && a.live > .8 && a.song === 0)).toBe(true)
})

test("the host glides between the singers and each face yields in its own time", () => {
  for (const hz of [60, 120]) {
    const pose = rig()
    const page = new Set([...clean, "space", "planet", "together", "near", "merge", "voice"])
    const hit = downbeat(99)
    const dt = 1 / hz
    const arrivals = new Map<number, number>()
    let last: { x: number; y: number }[] = []
    let step = 0, clearance = Infinity
    for (let i = -4 * hz; i < 2 * hz; i++) {
      const ms = hit + i * 1000 / hz
      if (ms >= hit) page.add("mine")
      const { hero, people } = pose(dt, page, 0, 0, 0, 7, ms / 1000, ms)
      const cast = [hero, ...people]
      if (ms >= hit) {
        for (const [j, a] of cast.entries()) {
          step = Math.max(step, Math.hypot(a.x - last[j].x, a.y - last[j].y) * hz / 60)
          if (j === 0) continue
          if (a.fuse >= .5 && !arrivals.has(j)) arrivals.set(j, ms)
          clearance = Math.min(clearance, Math.hypot(hero.x - a.x, hero.y - a.y) / (hero.r + a.r))
        }
      }
      last = cast.map(({ x, y }) => ({ x, y }))
    }
    expect(arrivals.size).toBe(6)
    expect(Math.max(...arrivals.values()) - Math.min(...arrivals.values())).toBeGreaterThan(200)
    expect(Math.max(...arrivals.values())).toBeLessThan(downbeat(103))
    expect(clearance).toBeGreaterThan(.7)
    // Stage units per 60 Hz frame. The fastest head used to cover
    // almost six, changing direction sharply to clear the narrator.
    expect(step).toBeLessThan(3.5)
  }
})

test("the orchestra and every spoken edit hit the same clock, with silence for one reply", () => {
  const parts = score()
  const { cues } = walkthrough()
  for (const beat of [-26, 0, 35.5, 36, 63.75, 64, 88, 92, 93.5, 95, 104, 118, 142, 166, 178, 186]) {
    expect(beatAt(downbeat(beat))).toBeCloseTo(beat, 6)
  }
  expect(parts.every(n => n.start >= music.begin && n.start < n.stop && n.stop <= music.cut)).toBe(true)
  expect(Math.max(...parts.map(n => n.stop))).toBe(music.cut)
  const call = (id: string) => cues.find(n => n.id === id)!
  expect(call("change").end).toBeLessThan(call("select").start)
  expect(call("smiles").end).toBeLessThan(music.cut)
  expect(music.cut - call("smiles").end).toBeLessThan(5_000)
  expect(call("mine").start - call("voice").hit).toBeCloseTo(3_000)
  for (const id of ["likeness", "sun", "mountains", "grass"]) {
    const cue = call(id)
    expect(cue.send).toBe(true)
    expect(parts.some(n => n.start === cue.hit)).toBe(true)
  }
  expect(call("buddy").start - music.cut).toBeGreaterThan(1_500)
  expect(call("make").start - call("no").end).toBeGreaterThan(600)
  expect(call("make").end).toBeLessThan(music.cut + clutch)
  expect(call("ship").start - music.cut - burst).toBeGreaterThan(1_100)
  expect(call("ship").start - music.cut - burst).toBeLessThan(1_700)
  const strokes = cues.filter(c => c.send).flatMap(c => c.notes)
  for (const n of strokes) {
    const { delay, length } = nib(n)
    expect(length).toBeGreaterThan(0)
    expect(delay + length).toBeLessThan(n.duration)
  }
})

test("a cancelled touch lets a wire spring back silently; releasing a held wire plays once", () => {
  const notes: number[] = []
  const loom = harp(13, 49, { unlock() {}, pluck: (_beat: number, key: number) => notes.push(key) })
  const head = { x: 0, y: 0, r: 80 }
  const touch = (y: number) => ({ x: .5, y, slop: .033, pan: .6 })
  // A bank of parallel wires. Pull the middle one off its rest.
  const rest = Float32Array.from({ length: 13 * 49 }, (_, i) => (Math.floor(i / 49) - 6) * .025)
  const centre = 6 * 49 + 36
  const pull = (t: number) => {
    loom.strike(rest, null, head, t, -60)
    const grip = loom.grab(touch(0))
    const held = rest.slice()
    grip.move(touch(.071))
    loom.strike(held, null, head, t + .2, -60)
    expect(held[centre]).toBeGreaterThan(.05)
    return { grip, height: held[centre] }
  }
  const first = pull(0)
  first.grip.end(true)
  loom.step(.21)
  expect(loom.field[centre]).toBeGreaterThan(first.height * .8)
  expect(notes).toEqual([])
  loom.step(1.3)
  expect(loom.field.every((v: number) => v === 0)).toBe(true)
  const second = pull(1.3)
  second.grip.move(touch(.159))
  second.grip.end(false)
  expect(notes).toEqual([3])
})

test("the borrowed voice and live strings respect caller-owned audio and browser rates", async () => {
  const { instance: { exports: w } } = await WebAssembly.instantiate(readFileSync(join(dir, "annotate-sfx.wasm")))
  if (typeof w.__wasm_call_ctors === "function") w.__wasm_call_ctors()
  for (const rate of [32_000, 44_100, 48_000]) {
    const n = Math.round(rate * lines.no.duration / 1_000)
    const ptr = w.blood_alloc((2 * n + 1) * 4, 16)
    try {
      const samples = new Float32Array(w.memory.buffer, ptr, 2 * n + 1)
      const mono = samples.subarray(0, n)
      for (let i = 0; i < n; i++) mono[i] = Math.sin(2 * Math.PI * 110 * i / rate)
      const dry = mono.slice()
      samples[2 * n] = 1234
      expect(w.hex_answer(ptr, 2 * n - 1, rate, 110)).not.toBe(0)
      expect(w.hex_answer(ptr, 2 * n, rate, 0)).not.toBe(0)
      const answers = new Set()
      for (const hz of [73.4162, 110, 184.998]) {
        expect(w.hex_answer(ptr, 2 * n, rate, hz)).toBe(0)
        const reply = samples.subarray(n, 2 * n)
        expect(reply.every(Number.isFinite)).toBe(true)
        expect(reply.some(x => Math.abs(x) > .01)).toBe(true)
        answers.add(Bun.hash(reply))
      }
      expect(answers.size).toBe(3)
      expect(mono).toEqual(dry)
      expect(samples[2 * n]).toBe(1234)
    } finally {
      w.blood_free(ptr, (2 * n + 1) * 4)
    }
    // A stereo return, not a second copy of the dry voice.
    const room = walls(w, rate)
    expect(room.every(Number.isFinite)).toBe(true)
    const left = room.subarray(0, room.length / 2), right = room.subarray(room.length / 2)
    for (const ear of [left, right]) {
      expect(ear.subarray(0, rate * .024).every((x: number) => x === 0)).toBe(true)
      expect(ear.some((x: number) => Math.abs(x) > .01)).toBe(true)
      expect(Math.abs(ear.at(-1))).toBeLessThan(1e-6)
    }
    expect(left).not.toEqual(right)
    const wire = stringNote(w, rate, 440)
    expect(wire.every(Number.isFinite)).toBe(true)
    expect(wire.some(x => Math.abs(x) > .1)).toBe(true)
    expect(Math.abs(wire[0])).toBeLessThan(1e-6)
    expect(Math.abs(wire.at(-1))).toBeLessThan(1e-6)
  }
})

// Independent double-precision reference for the f32 spring compiled by Blood.
function analytical(t: number, duration: number, bounce: number, from: number, velocity: number, to: number) {
  if (!(t > 0)) return { x: from, v: velocity }
  if (t >= 120) return { x: to, v: 0 }
  const w = 2 * Math.PI / Math.max(.01, Math.min(1e6, duration))
  const b = Math.max(-.999, Math.min(.999, bounce))
  const z = b < 0 ? 1 / (1 + b) : 1 - b
  const a = from - to
  if (Math.abs(z - 1) < .0001) {
    const k = velocity + w * a, e = Math.exp(-w * t)
    return { x: to + (a + k * t) * e, v: (velocity - w * k * t) * e }
  }
  if (z < 1) {
    const decay = z * w, f = w * Math.sqrt(1 - z * z), k = (velocity + decay * a) / f
    const e = Math.exp(-decay * t), s = Math.sin(f * t), c = Math.cos(f * t)
    return { x: to + e * (a * c + k * s), v: e * (velocity * c - (a * f + decay * k) * s) }
  }
  const sum = z + Math.sqrt(z * z - 1), slow = -w / sum, fast = -w * sum
  const k = (velocity - fast * a) / (slow - fast)
  const l = k * Math.exp(slow * t), r = (a - k) * Math.exp(fast * t)
  return { x: to + l + r, v: l * slow + r * fast }
}

test("the Blood spring tracks the closed form through a retarget in all damping regimes", async () => {
  const bytes = readFileSync(join(dir, "annotate-sfx.wasm"))
  const { instance: { exports: w } } = await WebAssembly.instantiate(bytes)
  if (typeof w.__wasm_call_ctors === "function") w.__wasm_call_ctors()
  if (typeof w.blood_alloc !== "function" || typeof w.blood_free !== "function" || typeof w.hex_spring_step !== "function") throw Error("Missing sampler")
  const ptr = w.blood_alloc(8, 16)
  const pose = new Float32Array((w.memory as WebAssembly.Memory).buffer, ptr, 2)
  try {
    for (const b of [-.32, 0, .22, .48]) {
      for (const t of [0, .012, .125, .375, 2]) {
        expect(w.hex_spring_step(ptr, 2, .38, b, -1, 2.2, 3, t)).toBe(0)
        const p = analytical(t, .38, b, -1, 2.2, 3)
        expect(pose[0]).toBeCloseTo(p.x, 4)
        expect(pose[1]).toBeCloseTo(p.v, 3)
        const [x, v] = pose
        w.hex_spring_step(ptr, 2, .24, b, x, v, -3, 0)
        expect([...pose]).toEqual([x, v])
      }
    }
  } finally { w.blood_free(ptr, 8) }
})

test("the build writes the canonical address and the card for its origin", () => {
  const head = annotateHead("https://anoma.ly/hex")
  expect(head).toContain('<link rel="canonical" href="https://anoma.ly/hex/annotate/">')
  expect(head).toContain('<meta property="og:image" content="https://anoma.ly/hex/annotate/og-annotate.png">')
  expect(head).toContain('<meta name="twitter:card" content="summary_large_image">')
  expect(head).toContain('<meta property="og:title" content="Hex Annotate">')
  expect(head).toContain('<meta property="og:type" content="website">')
  expect(head).not.toContain("og:video")
  expect(stripHead(html.replace("</head>", head + "</head>"))).toBe(html)
})

test("the built page adds the crawlable section, title, and structured data", () => {
  const built = finishAnnotate(html, "https://anoma.ly/hex")
  expect(built).toContain(`<title>${ANNOTATE_TITLE}</title>`)
  expect(built).toContain(ANNOTATE_DESCRIPTION.slice(0, 40))
  expect(built.indexOf('<section class="mx"')).toBeLessThan(built.indexOf('<footer class="site-footer">'))
  for (const phrase of ["How Hex Annotate works", "Which session gets it?", "Save a rule", "on your computer", "Page URL", "Desktop app", "Terminal folder", ".hexannotation", "summary.md", "contact-sheet.webp", "annotation.json", "Does Hex send it automatically?", "Claude Code, Codex or Pi", "hex annotate inspect"]) {
    expect(built).toContain(phrase)
  }
  expect(built).toContain('aria-label="Operating system"')
  expect(built).toContain('<span class="sr-only">Option</span>')
  expect(built).toContain('<span class="sr-only">Shift</span>')
  expect(built).not.toContain('class="keys" aria-label=')
  expect(built).not.toContain("Ctrl Alt V")
  expect(built).toContain('id="mx-how" tabindex="-1"')
  for (const q of ANNOTATE_QUESTIONS) expect(built).toContain(q.question)
  for (const { text } of notes.slice(0, 2)) expect(built).toContain(text)
  const ld = annotateJsonLd("https://anoma.ly/hex").match(/<script type="application\/ld\+json">([\s\S]*?)<\/script>/)?.[1]
  const graph = (JSON.parse(ld as string) as { "@graph": Array<Record<string, unknown>> })["@graph"]
  expect(graph.map((node) => node["@type"])).toEqual(["SoftwareApplication", "FAQPage"])
  expect((graph[1] as { mainEntity: unknown[] }).mainEntity).toHaveLength(ANNOTATE_QUESTIONS.length)
})

test("/hex/annotate redirects to its trailing-slash address", async () => {
  expect(ANNOTATE_PATH).toBe("/hex/annotate")
  const response = await worker.fetch(new Request("https://anoma.ly/hex/annotate?x=1"), env())
  expect(response.status).toBe(301)
  expect(response.headers.get("Location")).toBe("https://anoma.ly/hex/annotate/?x=1")
})

test("every page links Annotate exactly once in the shared header, and every agent file and the sitemap name it", () => {
  const read = (path: string) => readFileSync(new URL(path, import.meta.url), "utf8")
  expect(read("./src/App.tsx").match(/annotate\/`\}>\s*Annotate/g)?.length).toBe(1)
  expect(read("./public/meetings/index.html").match(/href="\/hex\/annotate\/"/g)?.length).toBe(1)
  const annotate = read("./public/annotate/index.html")
  expect(annotate.match(/href="\/hex\/annotate\/"/g)?.length).toBe(1)
  expect(annotate).toContain('<nav class="install__os section-switch" aria-label="Hex" data-at="annotate"')
  expect(annotate).toContain('<a href="/hex/annotate/" aria-current="page">Annotate</a>')
  expect(annotate).toContain('<a href="/hex/">Dictation</a>')
  expect(annotate).toContain('<a href="/hex/meetings/">Meetings</a>')
  expect(annotate).toContain('<a class="skip" href="#mx-how">Skip the demo</a>')
  expect(annotate).toContain('class="anomaly-nav-home"')
  expect(annotate).toContain('class="anomaly-github"')
  expect(annotate).toContain("M32.000000000,1.750000000")
  // The official build passes the header through, and its shell keeps the guide behind Skip the demo while hiding the
  // demo's own header copies (the old mark, GitHub text link and How it works link).
  const built = finishAnnotate(html, "https://anoma.ly/hex")
  expect(built.split('<header class="header hex-shell" id="header">').length - 1).toBe(1)
  expect(built.match(/href="\/hex\/annotate\/"/g)?.length).toBe(1)
  expect(built).toContain('class="skip" href="#mx-how">Skip the demo</a>')
  const shell = read("./public/annotate/shell.css")
  expect(shell).toMatch(/#studio \.top \.mark, #studio \.top \.links a\[href\^="https:"\] \{ display: none; \}/)
  expect(shell).toMatch(/#studio \.top \.links a\[href="#mx-how"\] \{ display: none; \}/)
  expect(read("./public/sitemap.xml")).toContain("<loc>__ORIGIN__/annotate/</loc>")
  for (const file of ["./public/llms.txt", "./public/llms-full.txt", "./public/skill.md"]) expect(read(file)).toContain("https://anoma.ly/hex/annotate/")
  expect(read("./scripts/build.ts")).toContain("scripts/annotate/build.ts")
})

test("the agent docs name the real capture files, timing, and send paths", () => {
  const read = (path: string) => readFileSync(new URL(path, import.meta.url), "utf8")
  for (const file of ["./public/llms-full.txt", "./public/skill.md"]) {
    expect(read(file)).toContain("contact-sheet.webp")
    expect(read(file)).not.toContain("contact-sheet.png")
  }
  const full = read("./public/llms-full.txt")
  expect(full).toContain("3-second Undo ring")
  expect(full).not.toContain("1.5-second Undo ring")
  const index = read("./public/llms.txt")
  expect(index).toContain("send the capture to OpenCode or paste it into Claude Code, Codex, or Pi")
  expect(index).not.toContain("Hex sends the capture to OpenCode, Claude Code, Codex, or Pi")
  const skill = read("./public/skill.md")
  expect(skill).toContain("Run `hex annotate list` for the newest captures first.")
  const gated = skill.slice(skill.indexOf("With Labs › Agent tools for captures on"), skill.indexOf("The capture is the bug report"))
  expect(gated).not.toContain("hex annotate list")
})
