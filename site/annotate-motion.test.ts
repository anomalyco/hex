// Exercise the same caller-owned state the browser carries across input and score frames.
import { expect, test } from "bun:test"
import { pageBits, partId, slab, studio } from "./public/annotate/blood.js"
import { history, tap } from "./public/annotate/edits.js"
import { lines } from "./public/annotate/voice.js"

test("a quick slip on a letter is a click; a deliberate stroke consumes the following click", () => {
  const hand = slab(Float64Array, 12)
  const { ptr, len } = hand
  hand.data.fill(0)
  const title = partId("title")
  function gesture(dx: number, dy: number, ms: number, part = title, pen = false, shift = false) {
    studio.hex_gesture_origin(ptr, len, 7, 100, 200, 1000, .5, 0, shift, pen, part, !!part, 0)
    const move = studio.hex_gesture_move(ptr, len, 7, shift, 100 + dx, 200 + dy, .5, 1000 + ms)
    if (move >= 4) studio.hex_gesture_bind(ptr, len, 0, 0, 1)
    const end = studio.hex_gesture_end(ptr, len, 0, 7)
    const click = studio.hex_gesture_click(ptr, len, 1, 0, 0, 0, 0, part)
    return { drew: !!(end & 4), click }
  }
  try {
    expect(gesture(-8, 7, 67)).toEqual({ drew: false, click: title })
    expect(gesture(30, 0, 35)).toEqual({ drew: true, click: -1 })
    expect(gesture(0, 0, 19)).toEqual({ drew: false, click: title })
    expect(gesture(12, 0, 180).drew).toBe(true)
    expect(gesture(5, 0, 10, title, true).drew).toBe(true)
    expect(gesture(5, 0, 10, title, false, true).drew).toBe(true)
    expect(gesture(5, 0, 10, 0).drew).toBe(true)
  } finally {
    hand.free()
  }
})

test("rapid restyles and Undo keep one headline, even with the chrome still hot", () => {
  const log = history()
  log.commit([lines.ship])
  log.finish()
  const stage = slab(Float64Array, 49)
  const view = slab(Float64Array, 80)
  const paint = slab(Float64Array, 24)
  const revision = slab(Float64Array, 11)
  stage.data.fill(0)
  view.data.fill(0)
  view.data[2] = 800
  function render(heat: number) {
    studio.hex_studio_ground(stage.ptr, stage.len, view.ptr, view.len, paint.ptr, paint.len,
      1, 0, 0, 0, 0, 0, 0, 0, 0, heat)
    return !!paint.data[1]
  }
  try {
    for (const action of ["tap", "tap", "tap", "tap", "tap", "undo", "redo", "tap", "tap"]) {
      const before = pageBits(log.page)
      if (action === "tap") log.commit(tap(log.page, "title"))
      else log.move(action === "undo" ? -1 : 1)
      const after = pageBits(log.page)
      studio.hex_layout_revision(revision.ptr, revision.len, before, after, 1, 0)
      expect(revision.data[0]).not.toBe(1) // outgoing and incoming lines are for a change of wording
      const cue = studio.hex_studio_set(stage.ptr, stage.len, after, 0, 0, 1, 0)
      const retiring = !!(cue & 4)
      if (log.page.has("print") || log.page.has("echo")) expect(retiring).toBe(false)
      expect(render(1)).toBe(log.page.has("chrome") || retiring)
    }
    expect(render(0)).toBe(false)
    studio.hex_layout_revision(revision.ptr, revision.len, 0, pageBits(["name"]), 1, 0)
    expect(revision.data[0]).toBe(1)
  } finally {
    for (const buffer of [stage, view, paint, revision]) buffer.free()
  }
})

test("the writing hand can be redirected mid-flight and releases its last press in place", () => {
  const hand = slab(Float64Array, 22)
  const tip = slab(Float64Array, 15)
  // A live tape sample at the end of a stroke, including pressure and lean.
  tip.data.set([210, 185, .6, -2, 915, 920, 1.15, 100, 0, 0, 0, 0, 0, 0, 0])
  function sample(mode: number, ms: number, left = 0, changed = false, x = 0, y = 0) {
    studio.hex_ink_cursor(hand.ptr, hand.len, tip.ptr, mode === 1 ? tip.len : 0, 1326, 837,
      0, mode, ms, left, changed, x, y, 120, 44)
    const [px, py, , load, , opacity] = hand.data
    return { x: px, y: py, load, opacity }
  }
  try {
    for (const hz of [60, 120]) {
      hand.data.fill(0)
      let last = sample(1, 0)
      expect(last).toEqual({ x: 210, y: 185, load: .6, opacity: 1 })
      let peak = 0, faintest = 1
      for (let i = 0; i <= 2 * hz; i++) {
        const ms = 1000 * i / hz
        const redirect = i === hz / 2
        const point = i < hz / 2
          ? sample(2, ms, 1400 - ms, i === 0, 800, 690)
          : sample(2, ms, 2000 - ms, redirect, 490, 360)
        if (redirect) expect(point).toEqual(last)
        peak = Math.max(peak, Math.hypot(point.x - last.x, point.y - last.y))
        faintest = Math.min(faintest, point.opacity)
        last = point
      }
      expect(peak * hz / 60).toBeLessThan(24)
      expect(faintest).toBe(1)
      expect(last.x > 490 && last.x < 610 && last.y > 360 && last.y < 404).toBe(true)
      expect(last.load).toBe(1)
      expect(sample(3, 2000)).toEqual(last)
      const release = sample(3, 2160)
      expect(release.load).toBe(0)
      expect(release.opacity).toBeGreaterThan(0)
      expect(release.opacity).toBeLessThan(1)
      expect(sample(3, 2350).opacity).toBe(0)
    }

    // Clicking the chevron 100 ms into its approach skips the score to
    // the picker. The next display frame should still carry the downswing.
    const tick = 1000 / 120
    studio.hex_ink_depart(hand.ptr, hand.len, 975, 125)
    const approach = (t: number) => sample(2, t, 1060 - t, t === 0, 812, 704)
    approach(0)
    const before = approach(100 - tick)
    const crossing = approach(100)
    const picker = (t: number) => sample(2, 1060 + t, 2500 - t, t === 0, 624, 380)
    expect(picker(0)).toEqual(crossing)
    const speed = crossing.y - before.y
    expect(speed).toBeGreaterThan(2)
    expect(picker(tick).y - crossing.y).toBeGreaterThan(speed * .75)
    expect(picker(120).y).toBe(picker(300).y)
    expect(picker(2500).load).toBe(1)
  } finally {
    hand.free()
    tip.free()
  }
})

test("rapid changes don't fade the description away between clicks", () => {
  const track = slab(Float64Array, 26)
  function sample(from: number, to: number, ms: number) {
    studio.hex_presence(track.ptr, track.len, from, to, 0, 1)
    const [duration, delay, ...alpha] = track.data
    const at = Math.max(0, Math.min(1, (ms - delay) / duration)) * (alpha.length - 1)
    const left = Math.floor(at), right = Math.ceil(at)
    return alpha[left] + (alpha[right] - alpha[left]) * (at - left)
  }
  try {
    // The three copy variants are real spans. A tap can reclaim a span
    // before its previous exit has finished, or interrupt its arrival.
    for (const gap of [50, 83, 125]) {
      const runs = [1, 0, 0].map(value => ({ from: value, to: value, start: 0 }))
      const visible = (i: number, ms: number) => {
        const { from, to, start } = runs[i]
        return sample(from, to, ms - start)
      }
      let faintest = 1, jump = 0
      for (let i = 0; i < 9; i++) {
        const t = i * gap
        for (const to of [0, 1]) {
          const key = (i + to) % 3
          const from = visible(key, t)
          runs[key] = { from, to, start: t }
          jump = Math.max(jump, Math.abs(visible(key, t) - from))
        }
        for (let ms = 0; ms < gap; ms += 1000 / 60) {
          faintest = Math.min(faintest, visible(0, t + ms) + visible(1, t + ms) + visible(2, t + ms))
        }
      }
      expect(jump).toBeLessThan(.01)
      expect(faintest).toBeGreaterThan(.4)
      expect(runs.map((_, i) => visible(i, 9 * gap + 300))).toEqual([1, 0, 0])
    }
  } finally {
    track.free()
  }
})

test("a saved page keeps the witness at his full stop across FRIENDS and Undo", () => {
  const state = slab(Float64Array, 29)
  const a = slab(Float64Array, 40)
  const host = slab(Float64Array, 40)
  const notes = slab(Uint32Array, 45)
  state.data.fill(0)
  notes.data.fill(0)
  const revision = (page: number, changed: number, previous: number, known: number) =>
    studio.hex_closing_revision(state.ptr, state.len, notes.ptr, notes.len, page, changed, previous, known, 0)
  const witness = (near: number, dt: number) =>
    studio.hex_closing_witness(state.ptr, state.len, a.ptr, a.len, host.ptr, host.len,
      dt, 0, 0, 1, 0, 0, 0, 0, near, 0, 0, 0)
  try {
    expect(revision(0, 1, 1, 0)).toBe(1)
    studio.hex_closing_measure(state.ptr, state.len, 100, 100, 40, 0, 0, 0)
    const dot = state.data[6]
    for (let i = 0; i < 120; i++) witness(1, 1 / 60)
    expect(state.data[21]).toBeGreaterThan(.95)
    expect(state.data[23]).toBeGreaterThan(.95)
    // FRIENDS sends the survivor back to his seat and clears stale springs.
    revision(65536, 1, 1, 1)
    expect(state.data[1]).toBe(0)
    expect(state.data[20]).toBeGreaterThan(.95)
    expect(state.data[21]).toBe(0)
    expect(state.data[23]).toBe(0)
    // Undo to the saved page starts at the dot, not at the old peek radius.
    revision(0, 0, 0, 1)
    expect(state.data[1]).toBe(1)
    witness(0, 1 / 60)
    expect(state.data[21]).toBeCloseTo(0, 6)
    expect(a.data[26]).toBeCloseTo(dot, 4)
  } finally {
    for (const buffer of [state, a, host, notes]) buffer.free()
  }
})

test("reduced motion wakes the lettering to fade once the last word has been written", () => {
  const h = slab(Float64Array, 20)
  const face = slab(Float64Array, 14)
  h.data.fill(0)
  for (let i = 0; i < 8; i++) h.data[i] = 80 + i * 4
  const capacity = studio.hex_band_help(h.ptr, h.len, 0, 0, 400, 120, 0, 0, 0, 0, 1)
  expect(capacity).toBeGreaterThan(0)
  const pen = slab(Float64Array, capacity * 8)
  try {
    expect(studio.hex_band_nibs(h.ptr, h.len, pen.ptr, pen.len)).toBeGreaterThan(0)
    studio.hex_band_impress(h.ptr, h.len, pen.ptr, pen.len)
    const early = studio.hex_band_write(h.ptr, h.len, pen.ptr, pen.len, 1227 + 500)
    expect(h.data[18]).toBe(500)
    expect(early & 4).toBe(0)
    expect(studio.hex_band_gulp(h.ptr, h.len, face.ptr, face.len, 1)).toBe(0)
    const late = studio.hex_band_write(h.ptr, h.len, pen.ptr, pen.len, 1227 + 600)
    expect(h.data[18]).toBe(600)
    expect(late & 4).toBe(4)
    expect(studio.hex_band_gulp(h.ptr, h.len, face.ptr, face.len, 1)).toBe(-1)
  } finally {
    pen.free()
    face.free()
    h.free()
  }
})
