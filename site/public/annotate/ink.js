// Blood writes the guide and the live pen to the same impression tape.
// Here we own the canvases, DOM anchors, clocks and the visitor's reusable
// point and stamp arrays. A settled tile needs no more uploads.
import { slab, studio } from './blood.js'
import { reduced } from './motion.js'
import { pointer } from './pointer.js'

export const ink = (() => {
  const param = new URLSearchParams(location.search).get('seed')
  const hasSeed = param != null && param.trim() !== '' && Number.isFinite(+param)
  const seed = hasSeed ? +param : 71
  const realClock = () => performance.now()
  const cv = document.createElement('canvas')
  cv.className = 'hx-inkc'
  cv.setAttribute('aria-hidden', 'true')
  const stage = document.getElementById('studio')
  stage.append(cv)
  const ctx = cv.getContext('2d')
  const loops = new Set(), strokes = []
  const cursor = pointer(stage, loops, strokes)
  let dpr = 0, raf = 0, layoutEpoch = 0, fseq = 0
  let writing, lastMark
  let dirty = false, moving = false, painted = false, paused = false

  const T = 64, PIXELS = T * T, STAMP = 8
  const tilePool = []
  const LUT = 1024
  const colours = slab(Uint8ClampedArray, 9 * LUT)
  const opacity = slab(Float32Array, 3 * LUT)
  const paper = slab(Float32Array, 512 * 512)
  const rgba = slab(Uint8ClampedArray, 4 * PIXELS)
  const packet = slab(Float64Array, 28)
  let tape = slab(Float64Array, STAMP * 512)
  let jobs = slab(Int32Array, 5 * 64)
  let track = slab(Float64Array, 1024)

  const materials = slab(Float64Array, 3 * 6)
  studio.hex_ink_palette(colours.ptr, colours.len, opacity.ptr, opacity.len, materials.ptr, materials.len)
  materials.free()
  const LIGHT = 0, DARK = 1, TURQUOISE = 2

  function grow(buf, n, Type = Float64Array) {
    if (n <= buf.len) return buf
    buf.free()
    return slab(Type, Math.max(n, buf.len * 2))
  }

  // The same staging packet serves a live sample or a whole playback
  // frame. Commit only a complete batch, including its random stream.
  function commit(state, n) {
    if (n * STAMP > tape.len) {
      tape = grow(tape, n * STAMP)
      return false
    }
    if (state) state.set(packet.data)
    return true
  }

  function size() {
    const d = Math.max(.125, Math.min(3, devicePixelRatio || 1))
    if (d !== dpr) {
      const lattice = slab(Float32Array, studio.hex_ink_lattice(d))
      studio.hex_ink_paper(paper.ptr, paper.len, lattice.ptr, lattice.len, d)
      lattice.free()
      dpr = d
      strokes.forEach(reraster)
    }
    cv.width = Math.round(innerWidth * dpr)
    cv.height = Math.round(innerHeight * dpr)
    cv.style.width = innerWidth + 'px'
    cv.style.height = innerHeight + 'px'
    kick()
  }

  const tileID = (x, y) => (x + 32768) * 65536 + (y + 32768)
  class Tile {
    pixels = slab(Float32Array, PIXELS * 2)
  }

  class Layer {
    constructor(pal) {
      this.tiles = new Map()
      this.dirty = new Set()
      this.pal = pal
    }

    tile(tx, ty) {
      const key = tileID(tx, ty)
      let t = this.tiles.get(key)
      if (!t) {
        t = tilePool.pop() || new Tile()
        t.pixels.data.fill(0)
        t.tx = tx
        t.ty = ty
        t.ready = false
        this.tiles.set(key, t)
      }
      return t
    }

    reset() {
      for (const t of this.tiles.values()) {
        if (tilePool.length < 128) tilePool.push(t)
        else t.pixels.free()
      }
      this.tiles.clear()
      this.dirty.clear()
    }

    // Blood bins the tape in first-touch order. Lend it one density
    // plate for every touched tile, across all strokes and flecks.
    press(count, x = 0, y = 0, scale = dpr) {
      if (!count) return
      const surface = this.pal
      let n
      for (;;) {
        n = studio.hex_ink_jobs(jobs.ptr, jobs.len, tape.ptr, count * STAMP, x, y, scale, dpr, surface)
        if (5 * n <= jobs.len) break
        jobs = grow(jobs, 5 * n, Int32Array)
      }
      for (let i = 0; i < 4 * n; i += 4) {
        const row = jobs.data
        const first = row[i + 2] * STAMP, len = row[i + 3] * STAMP - first
        const t = this.tile(row[i], row[i + 1])
        if (studio.hex_ink_press(t.pixels.ptr, t.pixels.len, tape.ptr + first * 8, len,
          paper.ptr, paper.len, t.tx, t.ty, x, y, scale, dpr, surface)) this.dirty.add(t)
      }
    }

    upload(t) {
      if (!t.cv) {
        t.cv = document.createElement('canvas')
        t.cv.width = t.cv.height = T
        t.cx = t.cv.getContext('2d')
        t.img = t.cx.createImageData(T, T)
      }
      const key = tileID(t.tx, t.ty)
      const above = this.tiles.get(key - 1)?.pixels
      const left = this.tiles.get(key - 65536)?.pixels
      const corner = this.tiles.get(key - 65537)?.pixels
      studio.hex_ink_upload(rgba.ptr, rgba.len, t.pixels.ptr, t.pixels.len,
        above?.ptr ?? 0, above?.len ?? 0, left?.ptr ?? 0, left?.len ?? 0,
        corner?.ptr ?? 0, corner?.len ?? 0, colours.ptr, colours.len, opacity.ptr, opacity.len, this.pal, dpr)
      t.img.data.set(rgba.data)
      t.cx.putImageData(t.img, 0, 0)
      t.ready = true
    }

    blit(x, y, alpha, sx = 1, sy = 1, out = ctx) {
      for (const t of this.dirty) this.upload(t)
      this.dirty.clear()
      out.globalAlpha = alpha
      for (const t of this.tiles.values()) {
        if (!t.ready) continue
        // Round shared edges, not widths, to avoid seams during a reflow.
        const x0 = x + t.tx * T * sx, y0 = y + t.ty * T * sy
        const l = Math.round(x0), top = Math.round(y0)
        out.drawImage(t.cv, l, top, Math.round(x0 + T * sx) - l, Math.round(y0 + T * sy) - top)
      }
      out.globalAlpha = 1
    }
  }

  // The cache owns one reference. A playing loop keeps its own reference
  // across eviction; it never shares a stamp cursor with another clock.
  const plans = new Map()
  function release(path) {
    path.refs--
    if (!path.refs) path.free()
  }
  function plan(kind, w, h, s = 1, dur = 1, pad = 0, random = 0) {
    const key = [kind, w, h, s, dur, pad, random].join()
    let path = plans.get(key)
    if (!path) {
      let len
      for (;;) {
        len = studio.hex_ink_plan(tape.ptr, tape.len, kind, w, h, s, dur, pad, random)
        if (len <= tape.len) break
        tape = grow(tape, len)
      }
      if (!len) throw RangeError('Invalid ink plan')
      path = slab(Float64Array, len)
      path.data.set(tape.data.subarray(0, len))
      path.refs = 1
      if (plans.size === 48) {
        const oldest = plans.keys().next().value
        release(plans.get(oldest))
        plans.delete(oldest)
      }
      plans.set(key, path)
    }
    path.refs++
    return path
  }

  // The margin note and the arrow belong to their controls. Each has a
  // separate canvas, so neither is picked up by a screenshot.
  function writeMark(canvas, path, animate, delay, styleWidth) {
    writing?.(Infinity)
    const layer = new Layer(DARK), state = new Float64Array(packet.len)
    canvas.width = Math.ceil(path.data[5] * dpr)
    canvas.height = Math.ceil(path.data[6] * dpr)
    if (styleWidth) canvas.style.width = canvas.width / dpr + 'px'
    const c = canvas.getContext('2d')
    function draw(dt) {
      let n
      do {
        packet.data.set(state)
        n = studio.hex_ink_write(packet.ptr, packet.len, path.ptr, path.len, tape.ptr, tape.len,
          dt, delay, canvas.width, canvas.height)
      } while (!commit(state, n))
      if (!state[17]) return
      layer.press(n)
      c.clearRect(0, 0, canvas.width, canvas.height)
      layer.blit(state[12], state[13], 1, 1, 1, c)
      if (!state[18]) {
        layer.reset()
        release(path)
        writing = undefined
      }
    }
    if (!animate || reduced.matches) return draw(Infinity)
    writing = draw
    lastMark = realClock()
    invalidate()
  }
  function imprint(canvas, box, write) {
    const kind = canvas.parentElement.id === 'spelling' ? 4 : 3
    writeMark(canvas, plan(kind, box.width, box.height), write, 0, true)
  }
  function arrow(canvas, delay = 0) {
    writeMark(canvas, plan(5, 0, 0), delay, delay, false)
  }

  function rect(el) {
    const { left, top, width:w, height:h } = el.getBoundingClientRect()
    return { x:left + w / 2 + scrollX, y:top + h / 2 + scrollY, w, h }
  }
  function locate(L) {
    L.epoch = layoutEpoch
    if (L.clip) L.bounds = L.clip.getBoundingClientRect()
    if (L.fade != null) return
    const r = rect(L.target)
    if (r.w && r.h) L.dest = r
  }
  function retire(L) {
    if (!loops.delete(L)) return
    L.layer.reset()
    release(L.path)
  }
  function loop(target, o = {}) {
    const clock = o.clock ?? realClock
    const origin = rect(target)
    const dark = o.surface ? o.surface === 'dark' : !!target.closest('.night')
    const kind = o.kind === 'underline' ? 2 : o.kind === 'block' ? 1 : 0
    const dur = o.dur || 600, s = o.scale || 1
    const L = {
      target, origin, dest:origin, clock, t0:o.at ?? clock() + (o.delay || 0), dur, s,
      path:plan(kind, origin.w, origin.h, s, dur, o.pad || 0, seed + (o.seed || 0)),
      part:o.part, pen:o.pointer !== false, hold:o.hold, borrow:o.borrow,
      layer:new Layer(o.borrow ? TURQUOISE : dark ? DARK : LIGHT), state:new Float64Array(packet.len),
      epoch:layoutEpoch, clip:o.clip, bounds:o.clip?.getBoundingClientRect(),
    }
    loops.add(L)
    invalidate()
    return {
      finish() { L.t0 = clock() - L.dur; L.pen = false; invalidate(); paint() },
      tip: () => L.tip || origin,
      drawing: () => clock() >= L.t0 && clock() < L.t0 + L.dur,
      cancel: () => { retire(L); invalidate() },
    }
  }
  function drawLoop(L, now) {
    if (L.epoch !== layoutEpoch || L.pen && now<L.t0) locate(L)
    const { dest:b, path, state } = L
    let n
    do {
      packet.data.set(state)
      n = studio.hex_ink_tick(packet.ptr, packet.len, path.ptr, path.len, tape.ptr, tape.len,
        now, L.t0, L.fade, b.x - scrollX, b.y - scrollY, b.w, b.h,
        +reduced.matches, +!!L.borrow, +!!strokes.at(-1)?.live)
    } while (!commit(state, n))
    if (state[17] < 0) return retire(L)
    if (state[19]) L.layer.reset()
    L.layer.press(n)
    if (L.fade == null) {
      L.tip = { x:state[5], y:state[6] }
      L.contact = state[7]
      L.lean = state[8]
      if (L.borrow) L.acting = { grip:state[9], shake:state[10], returning:!!state[11] }
    }
    L.moving = !!state[18]
    if (!state[17]) return
    if (L.bounds) {
      const r = L.bounds
      ctx.save()
      ctx.beginPath()
      ctx.rect(r.left * dpr, r.top * dpr, r.width * dpr, r.height * dpr)
      ctx.clip()
    }
    L.layer.blit(state[12] * dpr, state[13] * dpr, state[14], state[15], state[16])
    if (L.bounds) ctx.restore()
  }

  // Keep public strokes as ordinary arrays so the visitor's letter can
  // outlive the stage, its WASM buffers, a clear, and an Undo.
  const gestures = new WeakMap()
  const preview = new Layer(LIGHT)
  function sample(s, phase, x = 0, y = 0, pressure = 0, type, t = 0, seq = 0) {
    const state = gestures.get(s)
    let n
    do {
      packet.data.set(state)
      n = studio.hex_ink_pen(packet.ptr, packet.len, tape.ptr, tape.len,
        phase, x + scrollX, y + scrollY, pressure, +(type === 'pen'), t, seed, seq)
    } while (!commit(phase === 3 ? null : state, n))
    if (phase === 3) return preview.press(n)
    s.fx = state[0]
    s.fy = state[1]
    s.v = state[2]
    s.pr = state[3]
    s.sAcc = state[4]
    if (state[27]) {
      s.pts.push([state[9], state[10], state[11]])
      if (phase) { s.vx = state[7]; s.vy = state[8] }
    }
    if (state[27] === 2) s.knots++
    const a = tape.data
    for (let i = 0; i < n * STAMP; i += STAMP) {
      const stamp = [a[i], a[i + 1], a[i + 2], a[i + 3], a[i + 4]]
      if (!a[i + 6]) stamp.push(a[i + 5])
      s.stamps.push(stamp)
    }
    s.layer.press(n)
    if (state[27] === 2 || phase === 2) invalidate()
  }
  function strokeBegin(x, y, pressure, pointerType, now = realClock(), borrowed = false) {
    const pal = borrowed ? TURQUOISE : document.elementFromPoint(x, y)?.closest('.night') ? DARK : LIGHT
    const state = new Float64Array(packet.len)
    const s = {
      pts:[], knots:0, layer:new Layer(pal), stamps:[], fade:0, live:true,
      r() {
        packet.data.set(state)
        const value = studio.hex_ink_random(packet.ptr, packet.len)
        state[12] = packet.data[12]
        return value
      },
      trem: t => studio.hex_ink_tremor(state[13], t),
    }
    gestures.set(s, state)
    strokes.push(s)
    sample(s, 0, x, y, pressure, pointerType, now, hasSeed ? ++fseq : 0)
    return s
  }
  function strokeAdd(s, x, y, pressure, pointerType, t = realClock()) {
    if (s?.live) sample(s, 1, x, y, pressure, pointerType, t)
  }
  function erase(s) {
    const i = strokes.indexOf(s)
    if (i < 0) return
    s.live = false
    s.map = undefined
    strokes.splice(i, 1)
    s.layer.reset()
    invalidate()
  }
  function strokeEnd(s, cancel) {
    if (!s?.live) return
    if (cancel) return erase(s)
    s.live = false
    s.t1 = realClock()
    sample(s, 2)
  }
  function pack(stamps, map) {
    tape = grow(tape, stamps.length * STAMP)
    let n = 0
    for (const brush of stamps) {
      const p = map ? map(n) : brush
      if (!p) break
      const a = tape.data, i = n++ * STAMP
      a[i] = p[0]
      a[i + 1] = p[1]
      a[i + 2] = brush[2]
      a[i + 3] = brush[3]
      a[i + 4] = brush[4]
      a[i + 5] = brush[5]
      a[i + 6] = brush[5] == null
      a[i + 7] = map ? p[2] : 1
    }
    return n
  }
  function reraster(s) {
    s.layer.reset()
    s.layer.press(pack(s.stamps, s.map))
  }
  function autograph(page, lines, left, top, k) {
    const layer = new Layer(TURQUOISE)
    for (const strip of lines) layer.press(pack(strip), left, top, k)
    layer.blit(0, 0, 1, 1, 1, page.getContext('2d'))
    layer.reset()
  }
  function move(s, map) {
    s.map = map
    reraster(s)
    invalidate()
  }
  function drawStroke(s, alpha) {
    const x = -Math.round(scrollX * dpr), y = -Math.round(scrollY * dpr)
    s.layer.blit(x, y, alpha)
    if (s.live && s.knots > 1) {
      // One more sample will settle the far tangent. Until then put that
      // impression on a separate plate, never into the visitor's tape.
      preview.pal = s.layer.pal
      sample(s, 3)
      preview.blit(x, y, 1)
      preview.reset()
    }
  }

  function pause(value) {
    paused = value
    if (!paused) { lastMark = realClock(); invalidate() }
  }
  function invalidate() {
    dirty = true
    if (!raf && (writing || !cursor.playing && (loops.size || strokes.length || painted))) raf = requestAnimationFrame(frame)
  }
  function kick() {
    layoutEpoch++
    if (loops.size || strokes.length || painted) invalidate()
  }
  function frame(t) {
    raf = 0
    if (!cursor.playing) paint()
    if (writing && !paused) {
      writing(Math.max(0, t - lastMark))
      lastMark = t
      if (writing) invalidate()
    }
  }
  function paint() {
    if (!dirty && !moving) return
    dirty = moving = false
    if (!painted && !loops.size && !strokes.length) return
    ctx.clearRect(0, 0, cv.width, cv.height)
    let schedule = false
    for (const L of loops) {
      drawLoop(L, L.clock())
      if (L.moving && (!paused || L.fade != null) && loops.has(L)) moving = schedule = true
    }
    const now = realClock()
    for (let i = strokes.length - 1; i >= 0; i--) {
      const s = strokes[i]
      const alpha = studio.hex_ink_fade(now, s.fade, +reduced.matches)
      if (!alpha) {
        s.layer.reset()
        strokes.splice(i, 1)
      } else {
        drawStroke(s, alpha)
        if (s.cue) s.cue(ctx, now, dpr)
        if (s.fade || s.cue) schedule = true
      }
    }
    painted = loops.size || strokes.length
    if (!cursor.playing) cursor.sample()
    if (schedule) invalidate()
  }

  // Flatten at native resolution before reducing. Filtering each tile
  // separately would leave a hairline around every shared edge.
  function imprintActive(out, part, frame) {
    const plate = document.createElement('canvas')
    const w = plate.width = Math.ceil(frame.width * dpr)
    const h = plate.height = Math.ceil(frame.height * dpr)
    const c = plate.getContext('2d')
    const left = Math.round((frame.x + scrollX) * dpr), top = Math.round((frame.y + scrollY) * dpr)
    for (const L of loops) if (L.fade == null && L.part === part) {
      const b = L.dest
      L.layer.blit(b.x * dpr - left, b.y * dpr - top, 1, b.w / L.origin.w, b.h / L.origin.h, c)
    }
    for (const s of strokes) if (!s.fade && s.part === part) s.layer.blit(-left, -top, 1, 1, 1, c)
    out.save()
    out.imageSmoothingQuality = 'high'
    out.drawImage(plate, left / dpr - scrollX, top / dpr - scrollY, w / dpr, h / dpr)
    out.restore()
    plate.width = plate.height = 1
  }
  function trail(part, frame, k) {
    const x = frame.left + scrollX, y = frame.top + scrollY
    const steps = []
    let elapsed = 0
    function append(buf, len, b) {
      track = grow(track, len + 1)
      const n = studio.hex_ink_trail(track.ptr, track.len, buf.ptr, len, +!b, elapsed,
        x, y, k, b?.x, b?.y, b?.w, b?.h)
      const a = track.data
      elapsed = a[0]
      for (let i = 1; i < 4 * n; i += 4) steps.push([a[i], a[i + 1], a[i + 2], !!a[i + 3]])
    }
    for (const L of loops) if (L.fade == null && L.part === part) append(L.path, L.path.len, L.dest)
    for (const s of strokes) if (!s.fade && s.part === part) {
      const n = pack(s.stamps)
      append(tape, n * STAMP)
    }
    return steps
  }

  // Release the pigment on the browser clock, even on a paused score.
  function lift(L) {
    if (L.fade != null) return
    const age = L.clock() - L.t0
    L.clock = realClock
    L.fade = realClock()
    L.t0 = L.fade - age
  }
  function fade(s) {
    if (!s.fade) {
      s.fade = realClock()
      invalidate()
    }
  }
  function claim(part) {
    for (const L of loops) if (L.part === part && L.fade == null) {
      lift(L)
      invalidate()
    }
  }
  function clear(animate = true, keep) {
    for (const L of loops) {
      if (animate) lift(L)
      else retire(L)
    }
    for (const s of strokes) {
      if (animate && s === keep) continue
      if (animate) s.fade ||= realClock()
      else s.layer.reset()
    }
    if (!animate) strokes.length = 0
    invalidate()
    if (!animate) {
      fseq = 0
      if (raf) cancelAnimationFrame(raf)
      raf = 0
      paint()
    }
  }
  function points(part) {
    return strokes.filter(s => !s.fade && s.part === part).flatMap(s => s.pts)
  }
  function nib() {
    const s = strokes.at(-1)
    if (s?.live) return { x:s.fx - scrollX, y:s.fy - scrollY, force:s.pr, held:true }
    return cursor.contact
  }
  function letter() {
    return strokes.filter(s => s.part && !s.fade && !s.live).map(s => s.stamps)
  }

  addEventListener('resize', size)
  addEventListener('scroll', kick, { passive:true })
  const relayout = new ResizeObserver(kick)
  relayout.observe(document.getElementById('page'))
  relayout.observe(document.getElementById('bar'))
  size()
  return { cursor, loop, letter, autograph, imprint, arrow, imprintActive, claim, points, trail, nib, paint, pause, clear, fade, move, erase, strokeBegin, strokeAdd, strokeEnd }
})()
